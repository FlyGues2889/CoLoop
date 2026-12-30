//! 编排事件日志（Event Journal）：任务执行生命周期的事实来源。
//!
//! 每个任务的关键节点写成 append-only 事件（`.project-os/journal.db`，SQLite）：
//! `turn_started` → `turn_ended`（模型回合结束）→ `finalized`（状态落盘、收尾完成）。
//! 「模型回合结束」与「收尾完成」是两个独立里程碑：前者在 provider 返回后立刻记录（带上结果快照，
//! 崩溃后据此判断这一轮到底跑到哪），后者连同 outbox（主分支同步 / AI 验收 / 清理等后续副作用）
//! 在同一个事务里提交。outbox 任务逐个执行并回写状态；应用重启时把上一进程遗留的 pending
//! 标为 interrupted，并用 `unfinalized_tasks` 找出「回合已结束但收尾没完成」的任务。

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const EV_TURN_STARTED: &str = "turn_started";
pub const EV_TURN_ENDED: &str = "turn_ended";
pub const EV_FINALIZED: &str = "finalized";
pub const EV_ORPHAN_RECOVERED: &str = "orphan_recovered";
pub const EV_CHECKPOINT_CAPTURED: &str = "checkpoint_captured";
pub const EV_CHECKPOINT_REVERTED: &str = "checkpoint_reverted";
pub const EV_OUTBOX_DONE: &str = "outbox_done";
pub const EV_OUTBOX_FAILED: &str = "outbox_failed";
pub const EV_TASK_DELEGATED: &str = "task_delegated";
/// 人工确认外部副作用结果已生效（覆盖结算状态为 complete）
pub const EV_RESULT_CONFIRMED: &str = "result_confirmed";
/// 派发上下文清单（任务书 / 契约 / 知识记忆 / 引用回复 / 上轮回复 / MCP·Skill 注入来源）
pub const EV_DISPATCH_CONTEXT: &str = "dispatch_context";

/// 外部副作用类收尾步骤：结果不明时标 uncertain，不自动重试。
/// 这类步骤一旦中断，无法确认外部操作（主分支推送 / worktree 删除）是否已经生效。
pub const EXTERNAL_SIDE_EFFECT_KINDS: &[&str] = &["sync_main", "cleanup_worktree"];

/// 安全可重试集合：仅这些 kind 的 failed 步骤允许人工触发重放（幂等 / 可重复执行）。
pub const RETRYABLE_KINDS: &[&str] = &[
    "sync_main",
    "verify_acceptance",
    "cascade_refs",
    "cleanup_worktree",
];

pub fn is_external_side_effect(kind: &str) -> bool {
    EXTERNAL_SIDE_EFFECT_KINDS.contains(&kind)
}

/// 结果不明的失败：外部副作用步骤遇到超时 / 连接中断 / 网络错误时，无法确认外部操作是否已生效，
/// 标 uncertain（不标 failed、绝不自动重试）。
pub fn is_unclear_failure(kind: &str, msg: &str) -> bool {
    if !is_external_side_effect(kind) {
        return false;
    }
    let low = msg.to_lowercase();
    [
        "超时",
        "timeout",
        "连接",
        "中断",
        "断开",
        "disconnect",
        "connection",
        "network",
        "reset",
        "eof",
        "pipe",
        "broken pipe",
    ]
    .iter()
    .any(|k| low.contains(k))
}

pub fn is_retryable_kind(kind: &str) -> bool {
    RETRYABLE_KINDS.contains(&kind)
}

/// 生命周期事件种类（用于「最后状态」判定）
const LIFECYCLE_KINDS: &[&str] = &[
    EV_TURN_STARTED,
    EV_TURN_ENDED,
    EV_FINALIZED,
    EV_ORPHAN_RECOVERED,
];

pub fn db_path(root: &Path) -> PathBuf {
    root.join(".project-os").join("journal.db")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewOutbox {
    pub kind: String,
    #[serde(default)]
    pub payload: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewEvent {
    #[serde(default)]
    pub task_id: String,
    pub kind: String,
    #[serde(default)]
    pub payload: serde_json::Value,
    #[serde(default)]
    pub outbox: Vec<NewOutbox>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JournalEvent {
    pub id: i64,
    pub ts: i64,
    pub task_id: String,
    pub kind: String,
    pub payload: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OutboxItem {
    pub id: i64,
    pub event_id: i64,
    pub task_id: String,
    pub kind: String,
    pub payload: serde_json::Value,
    /// pending | done | failed | interrupted | uncertain
    pub status: String,
    pub attempts: i64,
    pub created_at: i64,
    pub done_at: i64,
    pub result: String,
}

fn open(root: &Path) -> Result<Connection, String> {
    let p = db_path(root);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建 .project-os 失败：{e}"))?;
    }
    let conn = Connection::open(&p).map_err(|e| format!("打开事件日志失败：{e}"))?;
    conn.busy_timeout(std::time::Duration::from_millis(3000))
        .map_err(|e| format!("配置事件日志失败：{e}"))?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         CREATE TABLE IF NOT EXISTS events (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            ts INTEGER NOT NULL,
            task_id TEXT NOT NULL DEFAULT '',
            kind TEXT NOT NULL,
            payload TEXT NOT NULL DEFAULT '{}'
         );
         CREATE INDEX IF NOT EXISTS idx_events_task ON events(task_id, id);
         CREATE TABLE IF NOT EXISTS outbox (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            event_id INTEGER NOT NULL,
            task_id TEXT NOT NULL DEFAULT '',
            kind TEXT NOT NULL,
            payload TEXT NOT NULL DEFAULT '{}',
            status TEXT NOT NULL DEFAULT 'pending',
            attempts INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL,
            done_at INTEGER NOT NULL DEFAULT 0,
            result TEXT NOT NULL DEFAULT ''
         );
         CREATE INDEX IF NOT EXISTS idx_outbox_status ON outbox(status, id);
         CREATE INDEX IF NOT EXISTS idx_outbox_task ON outbox(task_id, id);",
    )
    .map_err(|e| format!("初始化事件日志失败：{e}"))?;
    Ok(conn)
}

fn now_ts() -> i64 {
    chrono::Utc::now().timestamp()
}

/// 追加一个事件；`outbox` 里的副作用任务与事件在同一个事务里提交（要么都写进去，要么都不写）。
pub fn append(root: &Path, ev: &NewEvent) -> Result<i64, String> {
    let mut conn = open(root)?;
    let ts = now_ts();
    let payload_text = serde_json::to_string(&ev.payload).unwrap_or_else(|_| "{}".to_string());
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| format!("开启事件事务失败：{e}"))?;
    tx.execute(
        "INSERT INTO events (ts, task_id, kind, payload) VALUES (?1, ?2, ?3, ?4)",
        params![ts, ev.task_id, ev.kind, payload_text],
    )
    .map_err(|e| format!("写入事件失败：{e}"))?;
    let event_id = tx.last_insert_rowid();
    for o in &ev.outbox {
        let p = serde_json::to_string(&o.payload).unwrap_or_else(|_| "{}".to_string());
        tx.execute(
            "INSERT INTO outbox (event_id, task_id, kind, payload, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![event_id, ev.task_id, o.kind, p, ts],
        )
        .map_err(|e| format!("写入 outbox 失败：{e}"))?;
    }
    tx.commit().map_err(|e| format!("提交事件事务失败：{e}"))?;
    Ok(event_id)
}

fn parse_payload(text: &str) -> serde_json::Value {
    serde_json::from_str::<serde_json::Value>(text).unwrap_or(serde_json::Value::Null)
}

fn row_to_event(row: &rusqlite::Row<'_>) -> rusqlite::Result<JournalEvent> {
    let payload_text: String = row.get(4)?;
    Ok(JournalEvent {
        id: row.get(0)?,
        ts: row.get(1)?,
        task_id: row.get(2)?,
        kind: row.get(3)?,
        payload: parse_payload(&payload_text),
    })
}

/// 事件列表（按 id 升序）。传 `task_id` 只看某个任务；传 `limit` 取最近 limit 条（仍按升序返回）。
pub fn list_events(
    root: &Path,
    task_id: Option<&str>,
    limit: Option<usize>,
) -> Result<Vec<JournalEvent>, String> {
    let conn = open(root)?;
    let lim = limit.unwrap_or(500).max(1) as i64;
    let mut out: Vec<JournalEvent> = Vec::new();
    match task_id {
        Some(id) => {
            let mut stmt = conn
                .prepare("SELECT id, ts, task_id, kind, payload FROM events WHERE task_id = ?1 ORDER BY id DESC LIMIT ?2")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![id, lim], row_to_event)
                .map_err(|e| e.to_string())?;
            for r in rows {
                out.push(r.map_err(|e| e.to_string())?);
            }
        }
        None => {
            let mut stmt = conn
                .prepare(
                    "SELECT id, ts, task_id, kind, payload FROM events ORDER BY id DESC LIMIT ?1",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![lim], row_to_event)
                .map_err(|e| e.to_string())?;
            for r in rows {
                out.push(r.map_err(|e| e.to_string())?);
            }
        }
    }
    out.reverse();
    Ok(out)
}

fn row_to_outbox(row: &rusqlite::Row<'_>) -> rusqlite::Result<OutboxItem> {
    let payload_text: String = row.get(4)?;
    Ok(OutboxItem {
        id: row.get(0)?,
        event_id: row.get(1)?,
        task_id: row.get(2)?,
        kind: row.get(3)?,
        payload: parse_payload(&payload_text),
        status: row.get(5)?,
        attempts: row.get(6)?,
        created_at: row.get(7)?,
        done_at: row.get(8)?,
        result: row.get(9)?,
    })
}

/// 某个任务的 outbox 项（按 id 升序）
pub fn list_outbox(root: &Path, task_id: &str) -> Result<Vec<OutboxItem>, String> {
    let conn = open(root)?;
    let mut stmt = conn
        .prepare("SELECT id, event_id, task_id, kind, payload, status, attempts, created_at, done_at, result FROM outbox WHERE task_id = ?1 ORDER BY id ASC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![task_id], row_to_outbox)
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// 所有待执行的 outbox 项（按 id 升序）
pub fn pending_outbox(root: &Path) -> Result<Vec<OutboxItem>, String> {
    let conn = open(root)?;
    let mut stmt = conn
        .prepare("SELECT id, event_id, task_id, kind, payload, status, attempts, created_at, done_at, result FROM outbox WHERE status = 'pending' ORDER BY id ASC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], row_to_outbox)
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// 回写 outbox 项结果：`ok = true` → done，否则 failed（重试次数 +1）
pub fn finish_outbox(root: &Path, id: i64, ok: bool, result: &str) -> Result<(), String> {
    let conn = open(root)?;
    let status = if ok { "done" } else { "failed" };
    let text: String = result.chars().take(2000).collect();
    conn.execute(
        "UPDATE outbox SET status = ?1, done_at = ?2, attempts = attempts + 1, result = ?3 WHERE id = ?4",
        params![status, now_ts(), text, id],
    )
    .map_err(|e| format!("回写 outbox 失败：{e}"))?;
    Ok(())
}

/// 把结果不明的外部副作用步骤标为 uncertain：绝不自动重试，需人工确认或重试。
pub fn mark_outbox_uncertain(root: &Path, id: i64, result: &str) -> Result<(), String> {
    let conn = open(root)?;
    let text: String = result.chars().take(2000).collect();
    conn.execute(
        "UPDATE outbox SET status = 'uncertain', done_at = ?1, result = ?2 WHERE id = ?3",
        params![now_ts(), text, id],
    )
    .map_err(|e| format!("标记 uncertain 失败：{e}"))?;
    Ok(())
}

/// 应用启动时调用：上一进程遗留的 pending outbox 收尾。
/// 外部副作用类步骤（sync_main / cleanup_worktree）中断时无法确认外部操作是否已生效，
/// 标 uncertain；其余内部步骤（验收 / 级联）可重复执行，标 interrupted。不自动重放副作用。
pub fn interrupt_pending_outbox(root: &Path, note: &str) -> Result<usize, String> {
    let conn = open(root)?;
    let mut stmt = conn
        .prepare("SELECT id, kind FROM outbox WHERE status = 'pending'")
        .map_err(|e| format!("查询遗留 outbox 失败：{e}"))?;
    let rows: Vec<(i64, String)> = stmt
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| format!("查询遗留 outbox 失败：{e}"))?
        .filter_map(|r| r.ok())
        .collect();
    let n = rows.len();
    for (id, kind) in rows {
        let status = if is_external_side_effect(&kind) {
            "uncertain"
        } else {
            "interrupted"
        };
        conn.execute(
            "UPDATE outbox SET status = ?1, done_at = ?2, result = ?3 WHERE id = ?4",
            params![status, now_ts(), note, id],
        )
        .map_err(|e| format!("清理遗留 outbox 失败：{e}"))?;
    }
    Ok(n)
}

/// 找出「回合已结束（turn_ended 已记录）但收尾没完成（没有 finalized / orphan_recovered）」的任务：
/// 返回每个任务最后一条生命周期事件（kind = turn_ended），payload 里有当轮结果快照。
pub fn unfinalized_tasks(root: &Path) -> Result<Vec<JournalEvent>, String> {
    let conn = open(root)?;
    let mut stmt = conn
        .prepare(
            "SELECT e.id, e.ts, e.task_id, e.kind, e.payload FROM events e
             JOIN (
                SELECT task_id, MAX(id) AS mid FROM events
                WHERE kind IN ('turn_started','turn_ended','finalized','orphan_recovered')
                GROUP BY task_id
             ) m ON e.id = m.mid
             WHERE e.kind = 'turn_ended'
             ORDER BY e.id ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], row_to_event)
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    let _ = LIFECYCLE_KINDS; // 文档用途：生命周期事件集合与 SQL 保持一致
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("coloop-journal-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn append_is_transactional_with_outbox_and_milestones_are_distinct() {
        let root = temp_root("tx");
        let started = append(
            &root,
            &NewEvent {
                task_id: "t-1".into(),
                kind: EV_TURN_STARTED.into(),
                payload: serde_json::json!({"kind":"dispatch","agent":"opencode"}),
                outbox: vec![],
            },
        )
        .unwrap();
        assert!(started > 0);
        // turn_ended 只记录里程碑 1；这是「回合已结束但未收尾」的状态
        let ended = append(
            &root,
            &NewEvent {
                task_id: "t-1".into(),
                kind: EV_TURN_ENDED.into(),
                payload: serde_json::json!({"stop_reason":"end_turn","reply":"done"}),
                outbox: vec![],
            },
        )
        .unwrap();
        assert!(ended > started);
        assert_eq!(unfinalized_tasks(&root).unwrap().len(), 1);
        assert_eq!(unfinalized_tasks(&root).unwrap()[0].kind, EV_TURN_ENDED);

        // finalized 与副作用 outbox 同事务写入
        append(
            &root,
            &NewEvent {
                task_id: "t-1".into(),
                kind: EV_FINALIZED.into(),
                payload: serde_json::json!({"status":"review"}),
                outbox: vec![
                    NewOutbox {
                        kind: "sync_main".into(),
                        payload: serde_json::json!({}),
                    },
                    NewOutbox {
                        kind: "verify_acceptance".into(),
                        payload: serde_json::json!({}),
                    },
                ],
            },
        )
        .unwrap();
        assert!(unfinalized_tasks(&root).unwrap().is_empty());
        let pending = pending_outbox(&root).unwrap();
        assert_eq!(pending.len(), 2);
        assert_eq!(pending[0].kind, "sync_main");
        assert_eq!(pending[0].status, "pending");

        finish_outbox(&root, pending[0].id, true, "已并入主分支").unwrap();
        finish_outbox(&root, pending[1].id, false, "AI 超时").unwrap();
        let ob = list_outbox(&root, "t-1").unwrap();
        assert_eq!(ob[0].status, "done");
        assert_eq!(ob[0].attempts, 1);
        assert_eq!(ob[1].status, "failed");
        assert_eq!(ob[1].result, "AI 超时");

        // 另一任务有 pending：外部副作用步骤启动清理标 uncertain，内部步骤标 interrupted
        append(
            &root,
            &NewEvent {
                task_id: "t-2".into(),
                kind: EV_FINALIZED.into(),
                payload: serde_json::json!({}),
                outbox: vec![
                    NewOutbox {
                        kind: "sync_main".into(),
                        payload: serde_json::json!({}),
                    },
                    NewOutbox {
                        kind: "verify_acceptance".into(),
                        payload: serde_json::json!({}),
                    },
                ],
            },
        )
        .unwrap();
        assert_eq!(
            interrupt_pending_outbox(&root, "应用退出，未执行").unwrap(),
            2
        );
        assert!(pending_outbox(&root).unwrap().is_empty());
        let ob2 = list_outbox(&root, "t-2").unwrap();
        assert_eq!(ob2[0].status, "uncertain");
        assert_eq!(ob2[1].status, "interrupted");

        let evs = list_events(&root, Some("t-1"), Some(2)).unwrap();
        assert_eq!(evs.len(), 2);
        assert_eq!(evs[0].kind, EV_TURN_ENDED);
        assert_eq!(evs[1].kind, EV_FINALIZED);
        assert_eq!(evs[1].payload["status"], "review");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn uncertain_items_are_neither_pending_nor_retried_as_failed() {
        let root = temp_root("uncertain");
        append(
            &root,
            &NewEvent {
                task_id: "t-u".into(),
                kind: EV_FINALIZED.into(),
                payload: serde_json::json!({}),
                outbox: vec![
                    NewOutbox {
                        kind: "sync_main".into(),
                        payload: serde_json::json!({}),
                    },
                    NewOutbox {
                        kind: "cascade_refs".into(),
                        payload: serde_json::json!({}),
                    },
                ],
            },
        )
        .unwrap();
        let pending = pending_outbox(&root).unwrap();
        assert_eq!(pending.len(), 2);
        mark_outbox_uncertain(&root, pending[0].id, "超时，无法确认是否已推送").unwrap();
        // uncertain 不再出现在待执行队列；不被当作 failed 自动重试
        let still_pending = pending_outbox(&root).unwrap();
        assert_eq!(still_pending.len(), 1);
        let ob = list_outbox(&root, "t-u").unwrap();
        assert_eq!(ob[0].status, "uncertain");
        assert!(!is_retryable_kind("uncertain"));
        assert!(is_retryable_kind("verify_acceptance"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unclear_failure_only_flags_external_side_effects() {
        assert!(is_unclear_failure(
            "sync_main",
            "超时，推送未能确认是否生效"
        ));
        assert!(is_unclear_failure(
            "cleanup_worktree",
            "connection reset by peer"
        ));
        assert!(!is_unclear_failure("sync_main", "本地有未解决冲突"));
        assert!(!is_unclear_failure("verify_acceptance", "超时未返回结果"));
    }

    #[test]
    fn orphan_recovered_closes_unfinished_turn() {
        let root = temp_root("orphan");
        append(
            &root,
            &NewEvent {
                task_id: "t-9".into(),
                kind: EV_TURN_ENDED.into(),
                payload: serde_json::json!({}),
                outbox: vec![],
            },
        )
        .unwrap();
        assert_eq!(unfinalized_tasks(&root).unwrap().len(), 1);
        append(
            &root,
            &NewEvent {
                task_id: "t-9".into(),
                kind: EV_ORPHAN_RECOVERED.into(),
                payload: serde_json::json!({"reason":"app_restart"}),
                outbox: vec![],
            },
        )
        .unwrap();
        assert!(unfinalized_tasks(&root).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
