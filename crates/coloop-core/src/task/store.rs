//! SQLite 存取：`.project-os/coloop.db`（WAL），旧版 `tasks.json` 首次打开自动迁移。

use crate::task_db;
use rusqlite::{Connection, Transaction, params};
use std::path::Path;

use super::model::{Task, is_done_status, make_knowledge_candidate, normalize_refs, status_label};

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
    let legacy: Vec<Task> = std::fs::read_to_string(super::model::tasks_path(root))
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
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })?;
    normalize_loaded(&mut t);
    Ok(t)
}

/// 兜底：库打不开时回退读旧 JSON（与历史形状一致）。
fn legacy_json(root: &Path) -> Vec<Task> {
    let mut list = std::fs::read_to_string(super::model::tasks_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<Task>>(&t).ok())
        .unwrap_or_default();
    for t in &mut list {
        normalize_loaded(t);
    }
    list
}

/// 分页读取任务；`limit` / `offset` 为 None 时返回全量（向后兼容）。
pub fn load_tasks_paged(root: &Path, limit: Option<usize>, offset: Option<usize>) -> Vec<Task> {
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
            params![
                t.id,
                t.status,
                t.created_at,
                t.updated_at,
                cid(t),
                n - i as i64,
                data
            ],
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
                .query_row(
                    "SELECT 1 FROM tasks WHERE id = ?1",
                    params![candidate],
                    |_| Ok(()),
                )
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
pub fn delete_unexecuted_for_contract(
    root: &Path,
    contract_id: &str,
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
        let rows = stmt
            .query_map(params![cid], row_to_task)
            .map_err(task_db::err)?;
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
        let rows = stmt
            .query_map(params![cid], row_to_task)
            .map_err(task_db::err)?;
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
    conn.query_row(
        "SELECT data FROM tasks WHERE id = ?1",
        params![id],
        row_to_task,
    )
    .ok()
}

pub fn set_status(
    root: &Path,
    id: &str,
    status: &str,
    patch: impl FnOnce(&mut Task),
) -> Option<Task> {
    let mut conn = open_conn(root).ok()?;
    let tx = conn.transaction().ok()?;
    let data: String = tx
        .query_row("SELECT data FROM tasks WHERE id = ?1", params![id], |r| {
            r.get(0)
        })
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
        .query_row("SELECT data FROM tasks WHERE id = ?1", params![id], |r| {
            r.get::<_, String>(0)
        })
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
fn cascade_refs(tasks: &mut [Task], source_id: &str, now: i64) -> Vec<Task> {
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
pub fn complete_task(
    root: &Path,
    id: &str,
    note: Option<&str>,
) -> Result<(Task, Vec<Task>), String> {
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
        tasks[idx].knowledge_candidate = Some(make_knowledge_candidate(
            &tasks[idx].title,
            &tasks[idx].goal,
        ));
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
