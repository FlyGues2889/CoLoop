//! 任务结算状态派生：只读 journal，统一供 enrich / 孤儿回收 / 崩溃恢复使用。
//!
//! 判定口径见共享契约「4. settlement」：
//! 取该任务最近一条 `finalized` 事件及其事务内关联的 outbox 行（`outbox.event_id` 对齐）；
//! 优先级 confirmed > uncertain > interrupted > partial > complete。
//! 进行中任务（running / draft / awaiting_approval）不产出结算状态（`None`）。

use coloop_core::journal::{self, JournalEvent, OutboxItem};
use coloop_core::task::Task;
use serde::Serialize;
use std::path::Path;

/// 进行中状态：这些状态不产出结算状态。
fn is_active_status(status: &str) -> bool {
    matches!(status, "running" | "draft" | "awaiting_approval")
}

/// 终态状态：没有 finalized 事件时按 interrupted 结算。
fn is_terminal_status(status: &str) -> bool {
    matches!(status, "failed" | "terminated" | "merged" | "completed")
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SettlementItem {
    pub kind: String,
    pub status: String,
    pub result: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Settlement {
    pub state: String,
    pub confirmed: bool,
    pub total: i64,
    pub done: i64,
    pub failed: i64,
    pub interrupted: i64,
    pub uncertain: i64,
    pub pending: i64,
    pub retryable: bool,
    pub confirmable: bool,
    pub items: Vec<SettlementItem>,
}

/// 找到任务最近一条 finalized 事件及其之后的 result_confirmed 事件。
fn last_finalized(events: &[JournalEvent]) -> Option<(&JournalEvent, bool)> {
    let finalized = events
        .iter()
        .rev()
        .find(|e| e.kind == journal::EV_FINALIZED)?;
    let confirmed = events
        .iter()
        .any(|e| e.kind == journal::EV_RESULT_CONFIRMED && e.id > finalized.id);
    Some((finalized, confirmed))
}

/// 派生结算状态；进行中任务或尚未收尾的任务返回 `None`。
pub fn derive(root: &Path, task: &Task) -> Option<Settlement> {
    if is_active_status(&task.status) {
        return None;
    }
    let events = journal::list_events(root, Some(&task.id), None).unwrap_or_default();
    let (finalized, confirmed) = match last_finalized(&events) {
        Some(v) => v,
        None => {
            // 无 finalized：终态任务按 interrupted 结算；其余仍在流转，不出结算状态。
            return if is_terminal_status(&task.status) {
                Some(Settlement {
                    state: "interrupted".into(),
                    confirmed: false,
                    total: 0,
                    done: 0,
                    failed: 0,
                    interrupted: 0,
                    uncertain: 0,
                    pending: 0,
                    retryable: false,
                    confirmable: true,
                    items: vec![],
                })
            } else {
                None
            };
        }
    };

    let rows: Vec<OutboxItem> = journal::list_outbox(root, &task.id)
        .unwrap_or_default()
        .into_iter()
        .filter(|o| o.event_id == finalized.id)
        .collect();

    let mut done = 0i64;
    let mut failed = 0i64;
    let mut interrupted = 0i64;
    let mut uncertain = 0i64;
    let mut pending = 0i64;
    let mut items: Vec<SettlementItem> = Vec::with_capacity(rows.len());
    let mut retryable = false;
    for o in &rows {
        match o.status.as_str() {
            "done" => done += 1,
            "failed" => {
                failed += 1;
                if journal::is_retryable_kind(&o.kind) {
                    retryable = true;
                }
            }
            "interrupted" => interrupted += 1,
            "uncertain" => uncertain += 1,
            _ => pending += 1,
        }
        items.push(SettlementItem {
            kind: o.kind.clone(),
            status: o.status.clone(),
            result: o.result.clone(),
        });
    }
    let total = rows.len() as i64;

    // 优先级判定：confirmed > uncertain > interrupted > partial > complete
    let state: String = if confirmed {
        "complete".into()
    } else if uncertain > 0 {
        "uncertain".into()
    } else if interrupted > 0 || pending > 0 {
        "interrupted".into()
    } else if failed > 0 && done > 0 {
        "partial".into()
    } else if failed > 0 {
        // 全部失败、无成功步骤：按部分失败处理（部分完成：有步骤失败）。
        "partial".into()
    } else {
        "complete".into()
    };

    let confirmable = state != "complete";
    Some(Settlement {
        state,
        confirmed,
        total,
        done,
        failed,
        interrupted,
        uncertain,
        pending,
        retryable,
        confirmable,
        items,
    })
}

/// 精简版结算：去掉 items（列表摘要使用）。
pub fn settle_slim(root: &Path, task: &Task) -> Option<serde_json::Value> {
    let mut s = derive(root, task)?;
    s.items = vec![];
    Some(serde_json::to_value(s).unwrap_or(serde_json::Value::Null))
}

#[cfg(test)]
mod tests {
    use super::*;
    use coloop_core::journal::{NewEvent, NewOutbox};
    use coloop_core::task::{AcceptanceItem, Task};

    fn temp_root(tag: &str) -> std::path::PathBuf {
        let root =
            std::env::temp_dir().join(format!("coloop-settlement-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn mk_task(id: &str, status: &str) -> Task {
        Task {
            id: id.into(),
            title: "示例".into(),
            goal: "g".into(),
            status: status.into(),
            acceptance: vec![AcceptanceItem {
                text: "a".into(),
                done: false,
                note: None,
            }],
            ..Default::default()
        }
    }

    fn finalized(root: &Path, id: &str, outbox: Vec<NewOutbox>) {
        journal::append(
            root,
            &NewEvent {
                task_id: id.into(),
                kind: journal::EV_FINALIZED.into(),
                payload: serde_json::json!({"status": "review"}),
                outbox,
            },
        )
        .unwrap();
    }

    #[test]
    fn active_task_has_no_settlement() {
        let root = temp_root("active");
        let t = mk_task("t-a", "running");
        assert!(derive(&root, &t).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn all_done_is_complete() {
        let root = temp_root("complete");
        finalized(
            &root,
            "t-1",
            vec![
                NewOutbox {
                    kind: "sync_main".into(),
                    payload: serde_json::json!({}),
                },
                NewOutbox {
                    kind: "verify_acceptance".into(),
                    payload: serde_json::json!({}),
                },
            ],
        );
        let ob = journal::list_outbox(&root, "t-1").unwrap();
        journal::finish_outbox(&root, ob[0].id, true, "ok").unwrap();
        journal::finish_outbox(&root, ob[1].id, true, "ok").unwrap();
        let t = mk_task("t-1", "review");
        let s = derive(&root, &t).unwrap();
        assert_eq!(s.state, "complete");
        assert!(!s.retryable);
        assert!(!s.confirmable);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn mixed_done_and_failed_is_partial_retryable() {
        let root = temp_root("partial");
        finalized(
            &root,
            "t-1",
            vec![
                NewOutbox {
                    kind: "sync_main".into(),
                    payload: serde_json::json!({}),
                },
                NewOutbox {
                    kind: "verify_acceptance".into(),
                    payload: serde_json::json!({}),
                },
            ],
        );
        let ob = journal::list_outbox(&root, "t-1").unwrap();
        journal::finish_outbox(&root, ob[0].id, true, "ok").unwrap();
        journal::finish_outbox(&root, ob[1].id, false, "AI 超时").unwrap();
        let t = mk_task("t-1", "review");
        let s = derive(&root, &t).unwrap();
        assert_eq!(s.state, "partial");
        assert_eq!(s.done, 1);
        assert_eq!(s.failed, 1);
        assert!(s.retryable);
        assert!(s.confirmable);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn uncertain_outranks_partial() {
        let root = temp_root("uncertain");
        finalized(
            &root,
            "t-1",
            vec![
                NewOutbox {
                    kind: "sync_main".into(),
                    payload: serde_json::json!({}),
                },
                NewOutbox {
                    kind: "verify_acceptance".into(),
                    payload: serde_json::json!({}),
                },
            ],
        );
        let ob = journal::list_outbox(&root, "t-1").unwrap();
        journal::mark_outbox_uncertain(&root, ob[0].id, "超时，无法确认").unwrap();
        journal::mark_outbox_uncertain(&root, ob[1].id, "连接中断").unwrap();
        let t = mk_task("t-1", "review");
        let s = derive(&root, &t).unwrap();
        assert_eq!(s.state, "uncertain");
        assert_eq!(s.uncertain, 2);
        // uncertain 步骤不进可重试集合，绝不自动重试
        assert!(!s.retryable);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn pending_outbox_for_non_running_task_is_interrupted() {
        let root = temp_root("pending");
        finalized(
            &root,
            "t-1",
            vec![NewOutbox {
                kind: "cascade_refs".into(),
                payload: serde_json::json!({}),
            }],
        );
        let t = mk_task("t-1", "failed");
        let s = derive(&root, &t).unwrap();
        assert_eq!(s.state, "interrupted");
        assert_eq!(s.pending, 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn interrupted_outbox_is_interrupted() {
        let root = temp_root("interrupted");
        finalized(
            &root,
            "t-1",
            vec![NewOutbox {
                kind: "cascade_refs".into(),
                payload: serde_json::json!({}),
            }],
        );
        // 模拟启动回收：内部步骤标 interrupted
        journal::interrupt_pending_outbox(&root, "应用退出").unwrap();
        let t = mk_task("t-1", "failed");
        let s = derive(&root, &t).unwrap();
        assert_eq!(s.state, "interrupted");
        assert_eq!(s.interrupted, 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn result_confirmed_overrides_to_complete() {
        let root = temp_root("confirmed");
        finalized(
            &root,
            "t-1",
            vec![NewOutbox {
                kind: "sync_main".into(),
                payload: serde_json::json!({}),
            }],
        );
        let ob = journal::list_outbox(&root, "t-1").unwrap();
        journal::mark_outbox_uncertain(&root, ob[0].id, "无法确认").unwrap();
        let t = mk_task("t-1", "review");
        let before = derive(&root, &t).unwrap();
        assert_eq!(before.state, "uncertain");
        // 人工确认
        journal::append(
            &root,
            &NewEvent {
                task_id: "t-1".into(),
                kind: journal::EV_RESULT_CONFIRMED.into(),
                payload: serde_json::json!({"note": "确认已推送"}),
                outbox: vec![],
            },
        )
        .unwrap();
        let after = derive(&root, &t).unwrap();
        assert_eq!(after.state, "complete");
        assert!(after.confirmed);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn terminal_task_without_finalized_is_interrupted() {
        let root = temp_root("nofinalized");
        let t = mk_task("t-1", "failed");
        let s = derive(&root, &t).unwrap();
        assert_eq!(s.state, "interrupted");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn orphan_recovery_and_enrich_agree_on_same_derive() {
        // 同一任务在 enrich 与回收路径都走 derive，结果一致（这里只校验函数可复用、形状一致）。
        let root = temp_root("shared");
        finalized(
            &root,
            "t-1",
            vec![NewOutbox {
                kind: "verify_acceptance".into(),
                payload: serde_json::json!({}),
            }],
        );
        let t = mk_task("t-1", "review");
        let a = derive(&root, &t).unwrap();
        let b = derive(&root, &t).unwrap();
        assert_eq!(a, b);
        let slim = settle_slim(&root, &t).unwrap();
        assert!(slim.get("items").unwrap().as_array().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
