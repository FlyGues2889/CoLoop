//! 任务存储：`.project-os/coloop.db`（SQLite，WAL）。
//!
//! 旧版 `.project-os/tasks.json` 首次打开时自动单事务导入（标记落库，不删旧文件）；
//! 任务按行 upsert / update / delete，不再全量读写。
//! 状态机：draft → running → review → merged / completed / terminated / failed。

use crate::task_db;
use rusqlite::{params, Connection, Transaction};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub fn status_label(s: &str) -> &'static str {
    match s {
        "draft" => "草稿",
        "awaiting_approval" => "待审批",
        "running" => "执行中",
        "review" => "待审查",
        "merged" => "已合并",
        "completed" => "已完成",
        "terminated" => "已终止",
        "failed" => "失败",
        _ => "未知",
    }
}

pub fn is_done_status(s: &str) -> bool {
    s == "merged" || s == "completed"
}

pub const STATUSES: &[&str] = &[
    "draft",
    "awaiting_approval",
    "running",
    "review",
    "merged",
    "completed",
    "terminated",
    "failed",
];

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AcceptanceItem {
    pub text: String,
    #[serde(default)]
    pub done: bool,
    /// AI 逐条验收后的说明（可选）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Agent 提出的板块建议（需人工审批后才允许开工）
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SectorProposal {
    /// 建议的板块 id（必须来自项目地图的板块 id）
    pub sectors: Vec<String>,
    /// Agent 原始回复（截断保存）
    pub raw: String,
    pub at: i64,
}

/// 任务完成时生成的知识候选：在任务内确认（写入知识库）或忽略
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct KnowledgeCandidate {
    pub text: String,
    /// norm（规范）| consensus（共识）
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub at: i64,
}

/// 由任务标题与正文生成一条知识候选（通知与状态判断留在任务里，不直接写入知识库）
pub fn make_knowledge_candidate(title: &str, goal: &str) -> KnowledgeCandidate {
    let brief: String = goal.trim().chars().take(120).collect();
    let text = format!("任务「{}」完成：{}", title.trim(), brief.replace(['\n', '\r'], " "));
    KnowledgeCandidate {
        text: text.chars().take(200).collect(),
        kind: "norm".to_string(),
        at: chrono::Utc::now().timestamp(),
    }
}

/// 接力计划中的单步执行配置（Agent / 模型 / 思考强度）。
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct RelayStep {
    pub agent: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub thought_level: Option<String>,
    #[serde(default)]
    pub thought_config_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Task {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub goal: String,
    #[serde(default)]
    pub acceptance: Vec<AcceptanceItem>,
    /// 验收标准来源：ai（AI 生成）| manual（手工填写）
    #[serde(default)]
    pub acceptance_mode: String,
    /// Agent id：opencode / workbuddy / dsh
    #[serde(default)]
    pub agent: String,
    /// 最近一次派发时该 Agent 生效的模型
    #[serde(default)]
    pub model: Option<String>,
    /// 思考强度配置项 id（来自 Agent 的 ACP configOptions，例如 thought_level）
    #[serde(default)]
    pub thought_config_id: Option<String>,
    /// 思考强度配置值（例如 low / medium / high），None = 平台默认
    #[serde(default)]
    pub thought_level: Option<String>,
    /// 主板块 id（来自项目地图；兼容旧任务，取多选列表第一个）
    #[serde(default)]
    pub sector: Option<String>,
    /// 多选板块 id 列表
    #[serde(default)]
    pub sectors: Vec<String>,
    /// 板块决定方式：fixed（人工选择，默认）| agent（Agent 提案 + 人工审批）
    #[serde(default)]
    pub sector_mode: String,
    /// Agent 模式下是否已审批通过
    #[serde(default)]
    pub sector_approved: bool,
    /// Agent 提出的板块建议
    #[serde(default)]
    pub proposal: Option<SectorProposal>,
    /// draft | running | review | merged | terminated | failed
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub worktree: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    /// 最近一次执行结束时 AI 的最终回复
    #[serde(default)]
    pub last_reply: Option<String>,
    /// 最近一次执行错误（如果有）
    #[serde(default)]
    pub last_error: Option<String>,
    /// 最近一次执行修改的文件（相对项目根目录）
    #[serde(default)]
    pub changed_files: Vec<String>,
    /// 引用的旧任务 id：本任务完成/合并时，这些任务一并标记为已完成
    #[serde(default)]
    pub refs: Vec<String>,
    /// 被后续任务引用并一并完成时，记录来源任务 id
    #[serde(default)]
    pub resolved_by: Option<String>,
    /// 绑定的协作契约 id（同一协作组的子任务共享同一契约）
    #[serde(default)]
    pub contract_id: Option<String>,
    /// 派发时锁定的契约版本（契约升版后旧版本任务需重新对齐）
    #[serde(default)]
    pub contract_version: u32,
    /// 本任务负责的契约条款号，如 C1
    #[serde(default)]
    pub contract_clause: Option<String>,
    /// 任务完成时生成的知识候选（在任务内确认或忽略）
    #[serde(default)]
    pub knowledge_candidate: Option<KnowledgeCandidate>,
    /// 所属对比批次 id（`cb-` + 8hex）；普通 / 接力任务为空
    #[serde(default)]
    pub collab_batch_id: Option<String>,
    /// 对比批次角色：`candidate`（候选）/ `primary`（已晋升主任务）
    #[serde(default)]
    pub collab_role: Option<String>,
    /// 批次内候选序号（1 起）
    #[serde(default)]
    pub candidate_index: Option<u32>,
    /// 接力计划（有序）；非接力任务为空
    #[serde(default)]
    pub relay_plan: Option<Vec<RelayStep>>,
    /// 当前接力回合在 `relay_plan` 中的下标（0 起）
    #[serde(default)]
    pub relay_index: Option<u32>,
}

/// 旧版 JSON 路径（仅用于首次自动迁移与兜底读取，新数据不落 JSON）。
pub fn tasks_path(root: &Path) -> PathBuf {
    root.join(".project-os").join("tasks.json")
}

pub fn new_task_id() -> String {
    format!(
        "t-{:08x}",
        (chrono::Utc::now().timestamp_millis() as u64) & 0xffff_ffff
    )
}

/// 归一化引用任务 id 列表：去除空白与重复、剔除自引用，并兼容旧数据里被按字符拆开的 id 数组
pub fn normalize_refs(raw: &[String], self_id: Option<&str>) -> Vec<String> {
    let parts: Vec<String> = raw
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let mut out: Vec<String> = if !parts.is_empty() && parts.iter().all(|x| x.chars().count() <= 1) {
        let joined = parts.concat();
        let mut ids = Vec::new();
        let mut cur = String::new();
        for ch in joined.chars() {
            if ch == 't' && !cur.is_empty() && (cur.starts_with("t-") || cur.len() > 2) {
                ids.push(cur);
                cur = ch.to_string();
            } else {
                cur.push(ch);
            }
        }
        if !cur.is_empty() {
            ids.push(cur);
        }
        if ids.is_empty() {
            vec![joined]
        } else {
            ids
        }
    } else {
        parts
    };
    let mut dedup: Vec<String> = Vec::new();
    for id in out.drain(..) {
        if self_id.map(|s| s == id).unwrap_or(false) {
            continue;
        }
        if !dedup.contains(&id) {
            dedup.push(id);
        }
    }
    dedup
}

// ---------- SQLite 存取 ----------

fn open_conn(root: &Path) -> Result<Connection, String> {
    let mut conn = task_db::open(root)?;
    migrate_tasks_json(&mut conn, root)?;
    Ok(conn)
}

/// 首次打开：旧 tasks.json 单事务导入 SQLite；已迁移或无旧文件时只落标记，幂等。
fn migrate_tasks_json(conn: &mut Connection, root: &Path) -> Result<(), String> {
    if task_db::kv_get(conn, task_db::KV_TASKS_MIGRATED).is_some() {
        return Ok(());
    }
    let legacy: Vec<Task> = std::fs::read_to_string(tasks_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<Task>>(&t).ok())
        .unwrap_or_default();
    let tx = conn.transaction().map_err(task_db::err)?;
    for (i, t) in legacy.iter().enumerate() {
        let data = serde_json::to_string(t).map_err(task_db::err)?;
        tx.execute(
            "INSERT OR REPLACE INTO tasks (id, status, created_at, updated_at, contract_id, seq, data)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![t.id, t.status, t.created_at, t.updated_at, cid(t), i as i64, data],
        )
        .map_err(task_db::err)?;
    }
    task_db::kv_set_tx(&tx, task_db::KV_TASKS_MIGRATED, "1")?;
    tx.commit().map_err(task_db::err)?;
    Ok(())
}

fn normalize_loaded(t: &mut Task) {
    t.refs = normalize_refs(&t.refs, Some(&t.id));
    /* 旧数据兼容：创建时间就是第一次更新时间；缺任一项时用另一项补齐 */
    if t.created_at == 0 {
        t.created_at = t.updated_at;
    }
    if t.updated_at == 0 {
        t.updated_at = t.created_at;
    }
}

fn cid(t: &Task) -> String {
    t.contract_id.as_deref().unwrap_or("").trim().to_string()
}

fn row_to_task(row: &rusqlite::Row) -> rusqlite::Result<Task> {
    let data: String = row.get("data")?;
    let mut t: Task = serde_json::from_str(&data).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(e),
        )
    })?;
    normalize_loaded(&mut t);
    Ok(t)
}

/// 兜底：库打不开时回退读旧 JSON（与历史形状一致）。
fn legacy_json(root: &Path) -> Vec<Task> {
    let mut list = std::fs::read_to_string(tasks_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<Task>>(&t).ok())
        .unwrap_or_default();
    for t in &mut list {
        normalize_loaded(t);
    }
    list
}

/// 分页读取任务；`limit` / `offset` 为 None 时返回全量（向后兼容）。
pub fn load_tasks_paged(
    root: &Path,
    limit: Option<usize>,
    offset: Option<usize>,
) -> Vec<Task> {
    let conn = match open_conn(root) {
        Ok(c) => c,
        Err(_) => return legacy_json(root),
    };
    let mut sql = "SELECT data FROM tasks ORDER BY seq DESC, rowid DESC".to_string();
    let lim = limit.unwrap_or(0) as i64;
    let off = offset.unwrap_or(0) as i64;
    if limit.is_some() {
        sql.push_str(" LIMIT ?1 OFFSET ?2");
    }
    let stmt = conn.prepare(&sql).map_err(task_db::err);
    let mut stmt = match stmt {
        Ok(s) => s,
        Err(_) => return legacy_json(root),
    };
    let rows = if limit.is_some() {
        stmt.query_map(params![lim, off], row_to_task)
    } else {
        stmt.query_map([], row_to_task)
    };
    let rows = match rows {
        Ok(r) => r,
        Err(_) => return legacy_json(root),
    };
    rows.filter_map(|r| r.ok()).collect()
}

pub fn load_tasks(root: &Path) -> Vec<Task> {
    load_tasks_paged(root, None, None)
}

/// 全量写回（保留旧签名；内部走 SQLite 事务整表替换）。
pub fn save_tasks(root: &Path, tasks: &[Task]) -> Result<(), String> {
    let mut conn = open_conn(root)?;
    let tx = conn.transaction().map_err(task_db::err)?;
    tx.execute("DELETE FROM tasks", []).map_err(task_db::err)?;
    let n = tasks.len() as i64;
    for (i, t) in tasks.iter().enumerate() {
        let data = serde_json::to_string(t).map_err(task_db::err)?;
        tx.execute(
            "INSERT INTO tasks (id, status, created_at, updated_at, contract_id, seq, data)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![t.id, t.status, t.created_at, t.updated_at, cid(t), n - i as i64, data],
        )
        .map_err(task_db::err)?;
    }
    tx.commit().map_err(task_db::err)?;
    Ok(())
}

fn upsert_row_tx(tx: &Transaction<'_>, t: &Task) -> Result<(), String> {
    let data = serde_json::to_string(t).map_err(task_db::err)?;
    tx.execute(
        "INSERT INTO tasks (id, status, created_at, updated_at, contract_id, seq, data)
         VALUES (?1, ?2, ?3, ?4, ?5, COALESCE((SELECT seq FROM tasks WHERE id = ?1), (SELECT COALESCE(MAX(seq),0)+1 FROM tasks)), ?6)
         ON CONFLICT(id) DO UPDATE SET
            status = excluded.status,
            created_at = excluded.created_at,
            updated_at = excluded.updated_at,
            contract_id = excluded.contract_id,
            data = excluded.data",
        params![t.id, t.status, t.created_at, t.updated_at, cid(t), data],
    )
    .map_err(task_db::err)?;
    Ok(())
}

/// 新建或更新任务；`task.id` 为空时新建。返回最新任务列表（新任务排最前）
pub fn upsert_task(root: &Path, task: &Task) -> Result<Vec<Task>, String> {
    let mut conn = open_conn(root)?;
    let now = chrono::Utc::now().timestamp();
    let mut t = task.clone();
    if t.acceptance_mode.trim().is_empty() {
        t.acceptance_mode = if t.acceptance.is_empty() {
            "ai".to_string()
        } else {
            "manual".to_string()
        };
    }
    let tx = conn.transaction().map_err(task_db::err)?;
    if t.id.trim().is_empty() {
        // 并行新建可能落在同一毫秒：顺延毫秒位直到 id 唯一
        let mut millis = chrono::Utc::now().timestamp_millis() as u64;
        loop {
            let candidate = format!("t-{:08x}", millis & 0xffff_ffff);
            let exists = tx
                .query_row("SELECT 1 FROM tasks WHERE id = ?1", params![candidate], |_| Ok(()))
                .is_ok();
            if !exists {
                t.id = candidate;
                break;
            }
            millis += 1;
        }
        t.created_at = now;
        if t.status.trim().is_empty() {
            t.status = "draft".to_string();
        }
        t.updated_at = now;
        t.refs = normalize_refs(&t.refs, Some(&t.id));
        upsert_row_tx(&tx, &t)?;
    } else {
        t.updated_at = now;
        t.refs = normalize_refs(&t.refs, Some(&t.id));
        let existing: Option<(i64, i64, String)> = tx
            .query_row(
                "SELECT created_at, updated_at, data FROM tasks WHERE id = ?1",
                params![t.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .ok();
        match existing {
            Some((old_created, old_updated, _)) => {
                /* 创建时间只认第一次落库的时间：调用方没带时沿用旧记录，绝不用本次更新时间覆盖 */
                if t.created_at == 0 {
                    t.created_at = if old_created > 0 {
                        old_created
                    } else if old_updated > 0 {
                        old_updated
                    } else {
                        t.updated_at
                    };
                }
                upsert_row_tx(&tx, &t)?;
            }
            None => {
                if t.created_at == 0 {
                    t.created_at = t.updated_at;
                }
                upsert_row_tx(&tx, &t)?;
            }
        }
    }
    tx.commit().map_err(task_db::err)?;
    Ok(load_tasks(root))
}

pub fn delete_task(root: &Path, id: &str) -> Result<Vec<Task>, String> {
    let conn = open_conn(root)?;
    conn.execute("DELETE FROM tasks WHERE id = ?1", params![id])
        .map_err(task_db::err)?;
    Ok(load_tasks(root))
}

fn is_unexecuted_for_contract(t: &Task, contract_id: &str) -> bool {
    t.contract_id.as_deref().map(str::trim) == Some(contract_id)
        && matches!(t.status.trim(), "" | "draft" | "awaiting_approval")
}

/// 删除绑定到某契约且尚未执行的任务（草稿 / 待审批 / 旧数据空状态），返回被删除的任务 id。
/// 已开始执行或已有结果的任务不在这里处理，删除协作组时仍保留。
pub fn delete_unexecuted_for_contract(root: &Path, contract_id: &str) -> Result<Vec<String>, String> {
    let cid = contract_id.trim();
    if cid.is_empty() {
        return Ok(Vec::new());
    }
    let mut conn = open_conn(root)?;
    let candidates: Vec<Task> = {
        let mut stmt = conn
            .prepare(
                "SELECT data FROM tasks WHERE contract_id = ?1
                 AND (status = '' OR status = 'draft' OR status = 'awaiting_approval')",
            )
            .map_err(task_db::err)?;
        let rows = stmt.query_map(params![cid], row_to_task).map_err(task_db::err)?;
        rows.filter_map(|r| r.ok()).collect()
    };
    let removed: Vec<String> = candidates
        .into_iter()
        .filter(|t| is_unexecuted_for_contract(t, cid))
        .map(|t| t.id)
        .collect();
    if removed.is_empty() {
        return Ok(Vec::new());
    }
    let tx = conn.transaction().map_err(task_db::err)?;
    for id in &removed {
        tx.execute("DELETE FROM tasks WHERE id = ?1", params![id])
            .map_err(task_db::err)?;
    }
    tx.commit().map_err(task_db::err)?;
    Ok(removed)
}

/// 删除绑定到某契约、尚未执行且仍停留在旧版本的遗留任务（契约升版后无法再派发），
/// 当前版本与已开始执行的任务保留。
pub fn delete_stale_unexecuted_for_contract(
    root: &Path,
    contract_id: &str,
    keep_version: u32,
) -> Result<Vec<String>, String> {
    let cid = contract_id.trim();
    if cid.is_empty() {
        return Ok(Vec::new());
    }
    let mut conn = open_conn(root)?;
    let candidates: Vec<Task> = {
        let mut stmt = conn
            .prepare(
                "SELECT data FROM tasks WHERE contract_id = ?1
                 AND (status = '' OR status = 'draft' OR status = 'awaiting_approval')",
            )
            .map_err(task_db::err)?;
        let rows = stmt.query_map(params![cid], row_to_task).map_err(task_db::err)?;
        rows.filter_map(|r| r.ok()).collect()
    };
    let removed: Vec<String> = candidates
        .into_iter()
        .filter(|t| is_unexecuted_for_contract(t, cid) && t.contract_version != keep_version)
        .map(|t| t.id)
        .collect();
    if removed.is_empty() {
        return Ok(Vec::new());
    }
    let tx = conn.transaction().map_err(task_db::err)?;
    for id in &removed {
        tx.execute("DELETE FROM tasks WHERE id = ?1", params![id])
            .map_err(task_db::err)?;
    }
    tx.commit().map_err(task_db::err)?;
    Ok(removed)
}

pub fn get_task(root: &Path, id: &str) -> Option<Task> {
    let conn = open_conn(root).ok()?;
    conn.query_row("SELECT data FROM tasks WHERE id = ?1", params![id], row_to_task)
        .ok()
}

pub fn set_status(root: &Path, id: &str, status: &str, patch: impl FnOnce(&mut Task)) -> Option<Task> {
    let mut conn = open_conn(root).ok()?;
    let tx = conn.transaction().ok()?;
    let data: String = tx
        .query_row("SELECT data FROM tasks WHERE id = ?1", params![id], |r| r.get(0))
        .ok()?;
    let mut t: Task = serde_json::from_str(&data).ok()?;
    t.status = status.to_string();
    t.updated_at = chrono::Utc::now().timestamp();
    patch(&mut t);
    let out = t.clone();
    let data = serde_json::to_string(&t).ok()?;
    tx.execute(
        "UPDATE tasks SET status = ?2, updated_at = ?3, data = ?4 WHERE id = ?1",
        params![id, t.status, t.updated_at, data],
    )
    .ok()?;
    tx.commit().ok()?;
    Some(out)
}

/// 原子更新单个任务（按 id 回读最新状态后只改该任务，避免覆盖并行任务写入的其他字段）
pub fn update_task(
    root: &Path,
    id: &str,
    patch: impl FnOnce(&mut Task),
) -> Result<Option<Task>, String> {
    let mut conn = open_conn(root)?;
    let tx = conn.transaction().map_err(task_db::err)?;
    let existing = tx
        .query_row("SELECT data FROM tasks WHERE id = ?1", params![id], |r| r.get::<_, String>(0))
        .ok();
    let Some(data) = existing else {
        return Ok(None);
    };
    let mut t: Task = serde_json::from_str(&data).map_err(|e| e.to_string())?;
    patch(&mut t);
    t.updated_at = chrono::Utc::now().timestamp();
    let out = t.clone();
    let data = serde_json::to_string(&t).map_err(|e| e.to_string())?;
    tx.execute(
        "UPDATE tasks SET status = ?2, updated_at = ?3, contract_id = ?4, data = ?5 WHERE id = ?1",
        params![id, t.status, t.updated_at, cid(&t), data],
    )
    .map_err(task_db::err)?;
    tx.commit().map_err(task_db::err)?;
    Ok(Some(out))
}

fn append_note(t: &mut Task, note: &str) {
    let note = note.trim();
    if note.is_empty() {
        return;
    }
    t.note = Some(match t.note.take() {
        Some(n) if !n.trim().is_empty() => {
            if n.contains(note) {
                n
            } else {
                format!("{n}；{note}")
            }
        }
        _ => note.to_string(),
    });
}

/// 从 `source_id` 起按引用关系级联完成：被引用的任务一并标记为已完成（含传递引用与循环保护）
fn cascade_refs(tasks: &mut Vec<Task>, source_id: &str, now: i64) -> Vec<Task> {
    let mut changed: Vec<Task> = Vec::new();
    let mut queue: Vec<(String, String)> = vec![(source_id.to_string(), String::new())];
    let mut visited: Vec<String> = vec![source_id.to_string()];
    let mut head = 0;
    while head < queue.len() {
        let (sid, origin_title) = queue[head].clone();
        head += 1;
        let Some(src) = tasks.iter().find(|t| t.id == sid) else {
            continue;
        };
        if !is_done_status(&src.status) {
            continue;
        }
        let refs = normalize_refs(&src.refs, Some(&src.id));
        let src_raw = src.title.trim();
        let src_title = if origin_title.is_empty() {
            if src_raw.is_empty() {
                src.id.clone()
            } else {
                src_raw.to_string()
            }
        } else {
            origin_title
        };
        for rid in refs {
            if visited.contains(&rid) {
                continue;
            }
            visited.push(rid.clone());
            let Some(idx) = tasks.iter().position(|t| t.id == rid) else {
                continue;
            };
            if is_done_status(&tasks[idx].status) {
                queue.push((rid, src_title.clone()));
                continue;
            }
            let prev_status = tasks[idx].status.clone();
            tasks[idx].status = "completed".to_string();
            for a in &mut tasks[idx].acceptance {
                a.done = true;
            }
            tasks[idx].resolved_by = Some(sid.clone());
            tasks[idx].updated_at = now;
            let note = format!(
                "已随任务「{}」完成（原状态：{}）一并完成",
                src_title,
                status_label(if prev_status.trim().is_empty() {
                    "未知"
                } else {
                    prev_status.as_str()
                })
            );
            append_note(&mut tasks[idx], &note);
            changed.push(tasks[idx].clone());
            queue.push((rid, src_title.clone()));
        }
    }
    changed
}

/// 标记任务完成（可附带备注），并级联完成它引用的旧任务
pub fn complete_task(root: &Path, id: &str, note: Option<&str>) -> Result<(Task, Vec<Task>), String> {
    let mut conn = open_conn(root)?;
    let mut tasks = load_tasks(root);
    let idx = tasks
        .iter()
        .position(|t| t.id == id)
        .ok_or_else(|| format!("任务不存在：{id}"))?;
    let now = chrono::Utc::now().timestamp();
    if !is_done_status(&tasks[idx].status) {
        tasks[idx].status = "completed".to_string();
        for a in &mut tasks[idx].acceptance {
            a.done = true;
        }
        tasks[idx].updated_at = now;
    }
    if let Some(n) = note {
        append_note(&mut tasks[idx], n);
    }
    if tasks[idx].knowledge_candidate.is_none() {
        tasks[idx].knowledge_candidate =
            Some(make_knowledge_candidate(&tasks[idx].title, &tasks[idx].goal));
    }
    let cascaded = cascade_refs(&mut tasks, id, now);
    let tx = conn.transaction().map_err(task_db::err)?;
    upsert_row_tx(&tx, &tasks[idx])?;
    for c in &cascaded {
        upsert_row_tx(&tx, c)?;
    }
    tx.commit().map_err(task_db::err)?;
    Ok((tasks[idx].clone(), cascaded))
}

/// 任务已处于已合并/已完成状态后，级联完成它引用的旧任务
pub fn cascade_referenced(root: &Path, source_id: &str) -> Result<Vec<Task>, String> {
    let mut conn = open_conn(root)?;
    let mut tasks = load_tasks(root);
    let now = chrono::Utc::now().timestamp();
    let changed = cascade_refs(&mut tasks, source_id, now);
    if !changed.is_empty() {
        let tx = conn.transaction().map_err(task_db::err)?;
        for c in &changed {
            upsert_row_tx(&tx, c)?;
        }
        tx.commit().map_err(task_db::err)?;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_crud_roundtrip() {
        let root = std::env::temp_dir().join(format!("coloop-task-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mut t = Task {
            title: "示例".into(),
            goal: "做点什么".into(),
            agent: "opencode".into(),
            acceptance: vec![AcceptanceItem {
                text: "文件存在".into(),
                done: false,
                ..Default::default()
            }],
            ..Default::default()
        };
        let list = upsert_task(&root, &t).unwrap();
        assert_eq!(list.len(), 1);
        assert!(list[0].id.starts_with("t-"));
        assert_eq!(list[0].status, "draft");
        let id = list[0].id.clone();

        t.id = id.clone();
        t.title = "改过".into();
        let list = upsert_task(&root, &t).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].title, "改过");

        let got = get_task(&root, &id).unwrap();
        assert_eq!(got.title, "改过");

        let list = delete_task(&root, &id).unwrap();
        assert!(list.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn delete_unexecuted_for_contract_only_removes_unstarted() {
        let root = std::env::temp_dir().join(format!(
            "coloop-task-contract-cleanup-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mk = |cid: &str, status: &str| Task {
            contract_id: Some(cid.into()),
            status: status.into(),
            ..Default::default()
        };
        let draft = upsert_task(&root, &mk("c-1", "draft")).unwrap()[0].id.clone();
        let awaiting = upsert_task(&root, &mk("c-1", "awaiting_approval")).unwrap()[0].id.clone();
        let legacy = upsert_task(&root, &mk("c-1", "")).unwrap()[0].id.clone();
        let running = upsert_task(&root, &mk("c-1", "running")).unwrap()[0].id.clone();
        let completed = upsert_task(&root, &mk("c-1", "completed")).unwrap()[0].id.clone();
        let other = upsert_task(&root, &mk("c-2", "draft")).unwrap()[0].id.clone();

        let removed = delete_unexecuted_for_contract(&root, "c-1").unwrap();
        assert_eq!(removed.len(), 3);
        assert!(removed.contains(&draft));
        assert!(removed.contains(&awaiting));
        assert!(removed.contains(&legacy));
        let left: Vec<String> = load_tasks(&root).into_iter().map(|t| t.id).collect();
        assert!(left.contains(&running));
        assert!(left.contains(&completed));
        assert!(left.contains(&other));
        assert!(!left.contains(&draft));
        assert!(!left.contains(&awaiting));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn delete_stale_unexecuted_for_contract_keeps_current_and_started() {
        let root = std::env::temp_dir().join(format!(
            "coloop-task-contract-stale-cleanup-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mk = |cid: &str, status: &str, version: u32| Task {
            contract_id: Some(cid.into()),
            status: status.into(),
            contract_version: version,
            ..Default::default()
        };
        let old_draft = upsert_task(&root, &mk("c-1", "draft", 1)).unwrap()[0].id.clone();
        let old_awaiting = upsert_task(&root, &mk("c-1", "awaiting_approval", 1)).unwrap()[0].id.clone();
        let old_running = upsert_task(&root, &mk("c-1", "running", 1)).unwrap()[0].id.clone();
        let current_draft = upsert_task(&root, &mk("c-1", "draft", 3)).unwrap()[0].id.clone();
        let other = upsert_task(&root, &mk("c-2", "draft", 1)).unwrap()[0].id.clone();

        let removed = delete_stale_unexecuted_for_contract(&root, "c-1", 3).unwrap();
        assert_eq!(removed.len(), 2);
        assert!(removed.contains(&old_draft));
        assert!(removed.contains(&old_awaiting));
        let left: Vec<String> = load_tasks(&root).into_iter().map(|t| t.id).collect();
        assert!(left.contains(&old_running));
        assert!(left.contains(&current_draft));
        assert!(left.contains(&other));
        assert!(!left.contains(&old_draft));
        assert!(!left.contains(&old_awaiting));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn refs_complete_cascade_and_transitive() {
        let root = std::env::temp_dir().join(format!("coloop-task-refs-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mk = |title: &str, status: &str, refs: Vec<String>| Task {
            title: title.into(),
            goal: "g".into(),
            agent: "opencode".into(),
            status: status.into(),
            acceptance: vec![AcceptanceItem {
                text: "a".into(),
                done: false,
                ..Default::default()
            }],
            refs,
            ..Default::default()
        };
        let old2 = upsert_task(&root, &mk("旧任务2", "failed", vec![])).unwrap()[0].clone();
        let mut old1_src = mk("旧任务1", "review", vec![old2.id.clone()]);
        old1_src.id = String::new();
        let old1 = upsert_task(&root, &old1_src).unwrap()[0].clone();
        let mut fix_src = mk("解决冲突", "draft", vec![old1.id.clone()]);
        fix_src.id = String::new();
        let fix = upsert_task(&root, &fix_src).unwrap()[0].clone();
        assert_ne!(fix.id, old1.id);

        // 新任务还没完成时不级联
        assert!(cascade_referenced(&root, &fix.id).unwrap().is_empty());

        let (saved, cascaded) = complete_task(&root, &fix.id, Some("已手动标记完成")).unwrap();
        assert_eq!(saved.status, "completed");
        assert_eq!(cascaded.len(), 2);
        let o1 = get_task(&root, &old1.id).unwrap();
        assert_eq!(o1.status, "completed");
        assert_eq!(o1.resolved_by.as_deref(), Some(fix.id.as_str()));
        assert!(o1.acceptance.iter().all(|a| a.done));
        assert!(o1.note.as_deref().unwrap_or("").contains("一并完成"));
        let o2 = get_task(&root, &old2.id).unwrap();
        assert_eq!(o2.status, "completed");
        assert!(o2.note.as_deref().unwrap_or("").contains("一并完成"));

        // 循环引用不会死循环
        let mut cyc = get_task(&root, &old2.id).unwrap();
        cyc.refs = vec![fix.id.clone()];
        upsert_task(&root, &cyc).unwrap();
        assert!(cascade_referenced(&root, &fix.id).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn legacy_json_is_migrated_into_sqlite() {
        let root = std::env::temp_dir().join(format!("coloop-task-migrate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(".project-os")).unwrap();
        // 旧版 JSON：两条任务
        std::fs::write(
            tasks_path(&root),
            r#"[{"id":"t-old-1","title":"旧任务1","status":"done","refs":[]},{"id":"t-old-2","title":"旧任务2","goal":"g"}]"#,
        )
        .unwrap();

        let list = load_tasks(&root);
        assert_eq!(list.len(), 2);
        assert!(list.iter().any(|t| t.id == "t-old-1"));
        assert!(list.iter().any(|t| t.id == "t-old-2"));

        // 迁移幂等：再读一次不报错、不重复
        let again = load_tasks(&root);
        assert_eq!(again.len(), 2);
        // 旧 JSON 文件保留不删
        assert!(tasks_path(&root).exists());

        // 新增一条后，旧迁移数据仍在
        upsert_task(
            &root,
            &Task { title: "新".into(), ..Default::default() },
        )
        .unwrap();
        assert_eq!(load_tasks(&root).len(), 3);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn row_update_does_not_touch_other_rows() {
        let root = std::env::temp_dir().join(format!("coloop-task-isolate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let a = upsert_task(
            &root,
            &Task { title: "A".into(), goal: "ga".into(), ..Default::default() },
        )
        .unwrap()[0]
        .id
        .clone();
        let b = upsert_task(
            &root,
            &Task { title: "B".into(), goal: "gb".into(), ..Default::default() },
        )
        .unwrap()[0]
        .id
        .clone();
        update_task(&root, &a, |t| t.title = "A2".into()).unwrap();
        let b_after = get_task(&root, &b).unwrap();
        assert_eq!(b_after.title, "B");
        assert_eq!(b_after.goal, "gb");
        let a_after = get_task(&root, &a).unwrap();
        assert_eq!(a_after.title, "A2");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn paged_load_respects_limit_and_offset() {
        let root = std::env::temp_dir().join(format!("coloop-task-paged-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        for i in 0..5 {
            upsert_task(
                &root,
                &Task { title: format!("t{i}"), ..Default::default() },
            )
            .unwrap();
        }
        let all = load_tasks_paged(&root, None, None);
        assert_eq!(all.len(), 5);
        let page1 = load_tasks_paged(&root, Some(2), Some(0));
        assert_eq!(page1.len(), 2);
        let page2 = load_tasks_paged(&root, Some(2), Some(2));
        assert_eq!(page2.len(), 2);
        let page3 = load_tasks_paged(&root, Some(2), Some(4));
        assert_eq!(page3.len(), 1);
        // 分页结果互不重叠
        let first: Vec<String> = page1.iter().map(|t| t.id.clone()).collect();
        assert!(!first.contains(&page2[0].id));
        let _ = std::fs::remove_dir_all(&root);
    }
}
