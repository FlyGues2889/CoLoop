//! 回合检查点与运行记录命令：
//! - `task_checkpoints`：某任务的回合检查点列表（隐藏 git ref 快照 + 每回合文件 / 增删行数）
//! - `task_checkpoint_diff`：按回合查看相对上一回合的 diff 文本
//! - `task_checkpoint_revert`：安全回退到某回合结束时的文件状态（不动任务分支）
//! - `task_journal`：任务的事件日志、outbox 收尾任务与「回合结束 / 收尾完成」两个里程碑

use crate::*;
use coloop_core::checkpoint;
use coloop_core::journal;

/// 某任务的回合检查点（无记录时返回空结构）
#[tauri::command]
pub(crate) fn task_checkpoints(root: String, id: String) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let ck = checkpoint::list(&root_p, &id);
    Ok(serde_json::to_value(ck).unwrap_or(serde_json::Value::Null))
}

/// 某个回合相对上一回合的 diff 文本
#[tauri::command]
pub(crate) async fn task_checkpoint_diff(
    root: String,
    id: String,
    turn: u32,
) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        checkpoint::diff_turn(&root_p, &id, turn)
    })
    .await
    .map_err(|e| format!("读取回合差异失败：{e}"))?
}

/// 回退到第 `turn` 回合结束时的文件状态。
///
/// 安全约束（在改动任何文件之前校验，任一不满足直接拒绝）：
/// - 任务不在执行中、不在解决合并冲突；
/// - 任务 worktree 仍存在、没有未解决冲突、没有未提交改动；
/// - 快照对象仍在对象库里。
///
/// Agent 的对话没法回退：回退成功后任务被标记 `session_desynced`，下一次「继续会话」会改开新会话
/// 并带上交接说明（由 task_dispatch_impl 处理）；任务分支 HEAD 保持不动，回退后的文件差异
/// 作为工作区改动留在任务分支里，等下一次提交 / 继续会话时自然收进提交。
#[tauri::command]
pub(crate) async fn task_checkpoint_revert(
    app: AppHandle,
    root: String,
    id: String,
    turn: u32,
) -> Result<serde_json::Value, String> {
    let emit_root = clean_dir(&root);
    let emit_id = id.clone();
    let out = tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        if t.status == "running" {
            return Err("任务正在执行中，等执行结束再回退".to_string());
        }
        let meta = taskmeta::get(&root_p, &id);
        if meta.merge_state.is_some() {
            return Err("任务正在解决合并冲突，先放弃或完成冲突解决再回退".to_string());
        }
        if taskmeta::is_inquiry_category(&meta.category) {
            return Err("询问任务不产生文件改动，没有可回退的回合".to_string());
        }
        let wt = t
            .worktree
            .clone()
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .or_else(|| {
                t.branch
                    .as_deref()
                    .and_then(|b| coloop_core::gitops::worktree_of(&root_p, b))
                    .filter(|p| p.is_dir())
            })
            .ok_or_else(|| {
                "任务 worktree 不存在或已清理（只有 worktree 还在的任务可以回退文件）".to_string()
            })?;
        let ck = checkpoint::revert(&root_p, &wt, &id, turn)?;
        let now = chrono::Utc::now().timestamp();
        let _ = taskmeta::update(&root_p, &id, |m| {
            m.session_desynced = true;
            m.reverted_turn = turn;
        });
        let _ = journal::append(
            &root_p,
            &journal::NewEvent {
                task_id: id.clone(),
                kind: journal::EV_CHECKPOINT_REVERTED.into(),
                payload: serde_json::json!({
                    "turn": turn, "at": now, "remaining_turns": ck.turns.len()
                }),
                outbox: vec![],
            },
        );
        let saved = task::get_task(&root_p, &id).unwrap_or(t);
        Ok(serde_json::json!({
            "task": taskmeta::enrich_task(&root_p, &saved),
            "checkpoints": ck,
        }))
    })
    .await
    .map_err(|e| format!("回退失败：{e}"))??;
    emit_task_changed(&app, &emit_root, "task_checkpoint_reverted", Some(&emit_id));
    Ok(out)
}

/// 任务的事件日志 + outbox 收尾任务 + 两个里程碑的时间点
#[tauri::command]
pub(crate) async fn task_journal(
    root: String,
    id: String,
    limit: Option<usize>,
) -> Result<serde_json::Value, String> {
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        let events = journal::list_events(&root_p, Some(&id), Some(limit.unwrap_or(100)))?;
        let outbox = journal::list_outbox(&root_p, &id)?;
        let turn_ended_at = events
            .iter()
            .rev()
            .find(|e| e.kind == journal::EV_TURN_ENDED)
            .map(|e| e.ts)
            .unwrap_or(0);
        let finalized_at = events
            .iter()
            .rev()
            .find(|e| e.kind == journal::EV_FINALIZED)
            .map(|e| e.ts)
            .unwrap_or(0);
        let pending = outbox.iter().filter(|o| o.status == "pending").count();
        let failed = outbox.iter().filter(|o| o.status == "failed").count();
        Ok(serde_json::json!({
            "events": events,
            "outbox": outbox,
            "turn_ended_at": turn_ended_at,
            "finalized_at": finalized_at,
            "pending": pending,
            "failed": failed,
        }))
    })
    .await
    .map_err(|e| format!("读取运行记录失败：{e}"))?
}