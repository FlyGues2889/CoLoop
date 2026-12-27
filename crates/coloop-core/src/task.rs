//! 任务存储：`.project-os/tasks.json`（随 Git 版本化）。
//! 状态机：draft → running → review → merged / completed / terminated / failed。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// 任务状态文件读写锁：并行任务结束时各自回写状态，避免互相覆盖
static STORE_LOCK: Mutex<()> = Mutex::new(());

fn lock_store() -> std::sync::MutexGuard<'static, ()> {
    STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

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
}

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

pub fn load_tasks(root: &Path) -> Vec<Task> {
    let mut list = std::fs::read_to_string(tasks_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<Task>>(&t).ok())
        .unwrap_or_default();
    for t in &mut list {
        t.refs = normalize_refs(&t.refs, Some(&t.id));
        /* 旧数据兼容：创建时间就是第一次更新时间；缺任一项时用另一项补齐 */
        if t.created_at == 0 {
            t.created_at = t.updated_at;
        }
        if t.updated_at == 0 {
            t.updated_at = t.created_at;
        }
    }
    list
}

pub fn save_tasks(root: &Path, tasks: &[Task]) -> Result<(), String> {
    let p = tasks_path(root);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建 .project-os 失败：{e}"))?;
    }
    let text = serde_json::to_string_pretty(tasks).map_err(|e| format!("序列化任务失败：{e}"))?;
    std::fs::write(&p, text).map_err(|e| format!("写入任务失败：{e}"))
}

/// 新建或更新任务；`task.id` 为空时新建。返回最新任务列表（新任务排最前）
pub fn upsert_task(root: &Path, task: &Task) -> Result<Vec<Task>, String> {
    let _guard = lock_store();
    let mut tasks = load_tasks(root);
    let now = chrono::Utc::now().timestamp();
    let mut t = task.clone();
    if t.acceptance_mode.trim().is_empty() {
        t.acceptance_mode = if t.acceptance.is_empty() {
            "ai".to_string()
        } else {
            "manual".to_string()
        };
    }
    if t.id.trim().is_empty() {
        // 并行新建可能落在同一毫秒：顺延毫秒位直到 id 唯一
        let mut millis = chrono::Utc::now().timestamp_millis() as u64;
        loop {
            let candidate = format!("t-{:08x}", millis & 0xffff_ffff);
            if !tasks.iter().any(|x| x.id == candidate) {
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
        tasks.insert(0, t);
    } else {
        t.updated_at = now;
        t.refs = normalize_refs(&t.refs, Some(&t.id));
        if let Some(slot) = tasks.iter_mut().find(|x| x.id == t.id) {
            /* 创建时间只认第一次落库的时间：调用方没带时沿用旧记录，绝不用本次更新时间覆盖 */
            if t.created_at == 0 {
                t.created_at = if slot.created_at > 0 {
                    slot.created_at
                } else if slot.updated_at > 0 {
                    slot.updated_at
                } else {
                    t.updated_at
                };
            }
            *slot = t;
        } else {
            if t.created_at == 0 {
                t.created_at = t.updated_at;
            }
            tasks.insert(0, t);
        }
    }
    save_tasks(root, &tasks)?;
    Ok(tasks)
}

pub fn delete_task(root: &Path, id: &str) -> Result<Vec<Task>, String> {
    let _guard = lock_store();
    let mut tasks = load_tasks(root);
    tasks.retain(|t| t.id != id);
    save_tasks(root, &tasks)?;
    Ok(tasks)
}

fn is_unexecuted_for_contract(t: &Task, contract_id: &str) -> bool {
    t.contract_id.as_deref().map(str::trim) == Some(contract_id)
        && matches!(t.status.trim(), "" | "draft" | "awaiting_approval")
}

/// 删除绑定到某契约且尚未执行的任务（草稿 / 待审批 / 旧数据空状态），返回被删除的任务 id。
/// 已开始执行或已有结果的任务不在这里处理，删除协作组时仍保留。
pub fn delete_unexecuted_for_contract(root: &Path, contract_id: &str) -> Result<Vec<String>, String> {
    let _guard = lock_store();
    let cid = contract_id.trim();
    if cid.is_empty() {
        return Ok(Vec::new());
    }
    let tasks = load_tasks(root);
    let (removed, kept): (Vec<Task>, Vec<Task>) = tasks
        .into_iter()
        .partition(|t| is_unexecuted_for_contract(t, cid));
    if removed.is_empty() {
        return Ok(Vec::new());
    }
    save_tasks(root, &kept)?;
    Ok(removed.into_iter().map(|t| t.id).collect())
}

/// 删除绑定到某契约、尚未执行且仍停留在旧版本的遗留任务（契约升版后无法再派发），
/// 当前版本与已开始执行的任务保留。
pub fn delete_stale_unexecuted_for_contract(
    root: &Path,
    contract_id: &str,
    keep_version: u32,
) -> Result<Vec<String>, String> {
    let _guard = lock_store();
    let cid = contract_id.trim();
    if cid.is_empty() {
        return Ok(Vec::new());
    }
    let tasks = load_tasks(root);
    let (removed, kept): (Vec<Task>, Vec<Task>) = tasks.into_iter().partition(|t| {
        is_unexecuted_for_contract(t, cid) && t.contract_version != keep_version
    });
    if removed.is_empty() {
        return Ok(Vec::new());
    }
    save_tasks(root, &kept)?;
    Ok(removed.into_iter().map(|t| t.id).collect())
}

pub fn get_task(root: &Path, id: &str) -> Option<Task> {
    load_tasks(root).into_iter().find(|t| t.id == id)
}

pub fn set_status(root: &Path, id: &str, status: &str, patch: impl FnOnce(&mut Task)) -> Option<Task> {
    let _guard = lock_store();
    let mut tasks = load_tasks(root);
    let slot = tasks.iter_mut().find(|t| t.id == id)?;
    slot.status = status.to_string();
    slot.updated_at = chrono::Utc::now().timestamp();
    patch(slot);
    let out = slot.clone();
    let _ = save_tasks(root, &tasks);
    Some(out)
}

/// 原子更新单个任务（按 id 回读最新状态后只改该任务，避免覆盖并行任务写入的其他字段）
pub fn update_task(
    root: &Path,
    id: &str,
    patch: impl FnOnce(&mut Task),
) -> Result<Option<Task>, String> {
    let _guard = lock_store();
    let mut tasks = load_tasks(root);
    let Some(slot) = tasks.iter_mut().find(|t| t.id == id) else {
        return Ok(None);
    };
    patch(slot);
    slot.updated_at = chrono::Utc::now().timestamp();
    let out = slot.clone();
    save_tasks(root, &tasks)?;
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
    let _guard = lock_store();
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
    save_tasks(root, &tasks)?;
    Ok((tasks[idx].clone(), cascaded))
}

/// 任务已处于已合并/已完成状态后，级联完成它引用的旧任务
pub fn cascade_referenced(root: &Path, source_id: &str) -> Result<Vec<Task>, String> {
    let _guard = lock_store();
    let mut tasks = load_tasks(root);
    let now = chrono::Utc::now().timestamp();
    let changed = cascade_refs(&mut tasks, source_id, now);
    if !changed.is_empty() {
        save_tasks(root, &tasks)?;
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
}
