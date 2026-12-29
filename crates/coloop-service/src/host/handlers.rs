use super::guards::{ConfirmGuard, ElicitGuard};
use super::notify::taskbar_notify;
use super::state::{PendingElicit, PendingPerm, PermGate};
use super::*;
use crate::session;
use chrono::Utc;
use coloop_core::runner::{
    AskAnswer, AskHandler, AskPrompt, ElicitationAnswer, ElicitationHandler, ElicitationPrompt,
};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::oneshot;
// ---------- 权限 / 提问回调 ----------

pub(crate) fn make_ask_handler(
    host: Host,
    gate: Arc<Mutex<PermGate>>,
    task_id: Option<String>,
    key: String,
) -> AskHandler {
    Arc::new(move |p: AskPrompt| {
        let host = host.clone();
        let gate = gate.clone();
        let task_id = task_id.clone();
        let key = key.clone();
        Box::pin(async move {
            // 本会话无限制 / 无人值守：直接放行（含高危操作），不弹窗也不发通知
            if let Some(reason) = gate.lock().unwrap().unlimited.get(&key).cloned() {
                return AskAnswer {
                    allow: true,
                    remember: true,
                    reason,
                };
            }
            let req_id = format!(
                "perm-{}",
                Utc::now().timestamp_nanos_opt().unwrap_or_default()
            );
            let (tx, rx) = oneshot::channel::<AskAnswer>();
            gate.lock().unwrap().pending.insert(
                req_id.clone(),
                PendingPerm {
                    tx,
                    key: key.clone(),
                },
            );
            let kind_label = match p.kind.as_str() {
                "read" => "读取",
                "edit" => "写入",
                "execute" => "命令",
                "fetch" => "网络",
                _ => "操作",
            };
            let sector_reason = p
                .danger_reason
                .as_deref()
                .and_then(|r| r.strip_prefix(session::SECTOR_REQUEST_PREFIX))
                .map(|s| s.to_string());
            let sector_outside = sector_reason.is_some();
            let tool_label = p.tool.clone().unwrap_or_else(|| kind_label.to_string());
            let detail = if !p.title.trim().is_empty() {
                p.title.clone()
            } else {
                p.command.clone().unwrap_or_default()
            };
            let body = if sector_outside {
                if detail.trim().is_empty() {
                    format!("{tool_label} 申请跨出板块限制")
                } else {
                    format!("{tool_label} 申请跨出板块限制：{detail}")
                }
            } else if detail.trim().is_empty() {
                format!("{tool_label} 请求{kind_label}权限")
            } else {
                format!("{tool_label} 请求{kind_label}权限：{detail}")
            };
            let short: String = body.chars().take(180).collect();
            let _confirm_guard = ConfirmGuard::new(&host, &req_id);
            taskbar_notify(
                &host,
                NoticeKind::Confirm,
                Some(&req_id),
                if sector_outside {
                    "CoLoop · 跨出板块申请"
                } else {
                    "CoLoop · 权限请求"
                },
                &short,
            );
            let payload = serde_json::json!({
                "id": req_id,
                "taskId": task_id,
                "tool": p.tool,
                "kind": p.kind,
                "title": p.title,
                "paths": p.paths,
                "command": p.command,
                "timeoutSecs": p.timeout_secs,
                "dangerous": p.dangerous,
                "dangerReason": p.danger_reason,
                "permissionPreset": p.permission_preset,
                "sectorOutside": sector_outside,
                "sectorReason": sector_reason,
            });
            host.emit("permission-request", payload);

            match tokio::time::timeout(Duration::from_secs(p.timeout_secs), rx).await {
                Ok(Ok(ans)) => ans,
                Ok(Err(_)) => AskAnswer::deny("请求已取消"),
                Err(_) => {
                    gate.lock().unwrap().pending.remove(&req_id);
                    AskAnswer::deny(format!("{} 秒无响应，自动拒绝", p.timeout_secs))
                }
            }
        })
    })
}

/// 等待取消令牌（None 时永不触发）
async fn wait_cancel_token(tok: Option<session::CancelToken>) {
    match tok {
        Some(t) => t.cancelled().await,
        None => std::future::pending::<()>().await,
    }
}

/// 结构化提问处理回调：无论只读询问任务还是无人值守模式，都挂起等待人工回答，绝不自动代答。
/// 超时自动 cancel（不自动 accept），任务取消时立即 cancel。
pub(crate) fn make_elicitation_handler(
    host: Host,
    gate: Arc<Mutex<PermGate>>,
    task_id: Option<String>,
    key: String,
    cancel: Option<session::CancelToken>,
) -> ElicitationHandler {
    Arc::new(move |p: ElicitationPrompt| {
        let host = host.clone();
        let gate = gate.clone();
        let task_id = task_id.clone();
        let key = key.clone();
        let cancel = cancel.clone();
        Box::pin(async move {
            let req_id = p.id.clone();
            let (tx, rx) = oneshot::channel::<ElicitationAnswer>();
            gate.lock().unwrap().elicit_pending.insert(
                req_id.clone(),
                PendingElicit {
                    tx,
                    key: key.clone(),
                },
            );
            let short: String = p
                .message
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(180)
                .collect();
            let _confirm_guard = ConfirmGuard::new(&host, &req_id);
            taskbar_notify(
                &host,
                NoticeKind::Confirm,
                Some(&req_id),
                "CoLoop · 提问待回答",
                &short,
            );
            let mut payload = serde_json::to_value(&p).unwrap_or_else(|_| serde_json::json!({}));
            if let Some(obj) = payload.as_object_mut() {
                obj.insert("taskId".to_string(), serde_json::json!(task_id));
            }
            host.emit("elicitation-request", payload);

            let mut guard = ElicitGuard {
                host: host.clone(),
                gate: gate.clone(),
                id: req_id.clone(),
                task_id: task_id.clone(),
                action: "cancel".to_string(),
            };
            let timeout_secs = p.timeout_secs.max(1);
            let answer = {
                let rx_fut = rx;
                tokio::select! {
                    res = tokio::time::timeout(Duration::from_secs(timeout_secs), rx_fut) => match res {
                        Ok(Ok(a)) => a,
                        Ok(Err(_)) => ElicitationAnswer::cancel("请求已结束"),
                        Err(_) => ElicitationAnswer::cancel(format!("{timeout_secs} 秒无响应，已自动取消")),
                    },
                    _ = wait_cancel_token(cancel) => ElicitationAnswer::cancel("任务已取消"),
                }
            };
            guard.action = answer.action.as_str().to_string();
            drop(guard);
            answer
        })
    })
}
