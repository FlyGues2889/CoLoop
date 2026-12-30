use super::cancel::CancelToken;
use super::connection::ConnectionHandle;
use super::*;
use coloop_core::runner::{PermRecord, RunOutcome, RunRequest};
use std::sync::Arc;
use std::time::Duration;
pub(crate) struct AttemptResult {
    pub(crate) outcome: RunOutcome,
    pub(crate) connection_lost: bool,
    pub(crate) loss_reason: String,
}

/// 执行一次会话：`resume` 为 None 时新建会话，为 Some(session_id) 时用 `session/load` 续聊。
/// 途中若检测到 Agent 平台 / 本地电脑连接中断，会自动重连（沿用原会话续聊）并把连接事件写入事件流。
#[allow(clippy::type_complexity)]
pub async fn run_session_ext(
    req: RunRequest,
    resume: Option<String>,
    cancel: Option<CancelToken>,
    conn: Option<ConnectionHandle>,
    on_session: Option<Arc<dyn Fn(&str) + Send + Sync>>,
) -> RunOutcome {
    let started_at = chrono::Utc::now().to_rfc3339();
    let conn = conn.unwrap_or_default();
    let agent_id = req.agent.id().to_string();
    conn.set_agent(&agent_id);
    let max_attempts = reconnect_max_attempts();
    let quiet = req.quiet;

    let mut acc_text = String::new();
    let mut acc_perms: Vec<PermRecord> = vec![];
    let mut acc_updates = 0usize;
    let mut acc_session = String::new();
    let mut stop_reason = String::new();
    let final_error: Option<String>;
    let mut attempt: u32 = 0;
    let mut resume_now = resume.clone();
    let mut prompt_now = req.prompt.clone();

    loop {
        let res = super::run_once::run_once(
            &req,
            resume_now.clone(),
            prompt_now.clone(),
            cancel.clone(),
            conn.clone(),
            attempt,
            on_session.clone(),
        )
        .await;
        // 事件挂在会话 id 下：优先本次尝试拿到的，其次此前累计的
        let ev_sid = if !res.outcome.session_id.trim().is_empty() {
            res.outcome.session_id.clone()
        } else {
            acc_session.clone()
        };
        acc_updates += res.outcome.updates;
        acc_perms.extend(res.outcome.perms.clone());
        if !res.outcome.assistant_text.is_empty() {
            // 重连 / 续聊后的新回答直接替换旧内容，不按轮次拼接或追加
            acc_text = res.outcome.assistant_text.clone();
        }
        if !res.outcome.session_id.trim().is_empty() {
            acc_session = res.outcome.session_id.clone();
        }
        if !res.outcome.stop_reason.is_empty() {
            stop_reason = res.outcome.stop_reason.clone();
        }

        let cancelled = cancel.as_ref().is_some_and(|c| c.is_cancelled());
        if cancelled {
            final_error = None;
            if !stop_reason.starts_with("Cancelled") {
                stop_reason = "Cancelled（用户取消）".to_string();
            }
            break;
        }
        if res.outcome.error.is_none() && !res.connection_lost {
            final_error = None;
            break;
        }

        let full_reason = if res.loss_reason.trim().is_empty() {
            res.outcome
                .error
                .clone()
                .unwrap_or_else(|| "连接中断".to_string())
        } else {
            res.loss_reason.clone()
        };
        let short = short_reason(&full_reason);

        if res.connection_lost && attempt < max_attempts {
            let next = attempt + 1;
            conn.mark_lost(&full_reason);
            emit_connection_event(
                &req.audit,
                &req.on_event,
                &agent_id,
                &ev_sid,
                "lost",
                &format!("Agent 平台连接中断：{short}；准备第 {next}/{max_attempts} 次重连"),
                next,
                Some(&short),
            );
            crate::commands::diagnostics::record_ws_event("reconnect", &agent_id);
            if !quiet {
                coloop_core::log_debug!("[conn] 连接中断：{short}；{next}/{max_attempts} 后重连");
            }
            // 退避等待：用户取消则停止；刷新检测要求立即重连则提前结束等待
            if !wait_retry(reconnect_delay(attempt), cancel.as_ref(), &conn).await {
                final_error = None;
                if !stop_reason.starts_with("Cancelled") {
                    stop_reason = "Cancelled（用户取消）".to_string();
                }
                break;
            }
            conn.mark_reconnecting(next, &full_reason);
            emit_connection_event(
                &req.audit,
                &req.on_event,
                &agent_id,
                &ev_sid,
                "reconnecting",
                &format!("正在重新连接 Agent 平台（第 {next}/{max_attempts} 次）"),
                next,
                Some(&short),
            );
            attempt = next;
            if !acc_session.trim().is_empty() && req.agent.supports_session_resume() {
                // 已建立过会话且支持续聊：用 session/load 续聊，让 Agent 从中断处接着做
                resume_now = Some(acc_session.clone());
                prompt_now = format!(
                    "与 Agent 平台的连接中途断开（{short}）。请沿用原会话上下文继续完成尚未完成的任务，不要重复已经完成的修改与操作。"
                );
            } else if !acc_session.trim().is_empty() {
                // 不支持 session/load：开新会话并带上原任务与中断续做提示
                resume_now = None;
                prompt_now = format!(
                    "{}\n\n（注意：与 Agent 平台的连接中途断开：{short}。请基于当前工作区已有状态继续完成尚未完成的任务，不要重复已经完成的修改与操作。）",
                    req.prompt
                );
            } else {
                resume_now = resume.clone();
                prompt_now = req.prompt.clone();
            }
            continue;
        }

        // 非连接类错误，或重连次数用尽
        if res.connection_lost {
            conn.mark_failed(&full_reason);
            emit_connection_event(
                &req.audit,
                &req.on_event,
                &agent_id,
                &ev_sid,
                "failed",
                &format!("重新连接失败：已尝试 {attempt} 次，{short}"),
                attempt,
                Some(&short),
            );
            final_error = Some(format!(
                "Agent 平台连接中断，已重连 {attempt} 次仍失败：{short}"
            ));
        } else {
            let err = res
                .outcome
                .error
                .clone()
                .unwrap_or_else(|| "执行失败".to_string());
            conn.mark_failed(&err);
            final_error = res.outcome.error.clone();
        }
        break;
    }

    RunOutcome {
        session_id: acc_session,
        stop_reason,
        assistant_text: acc_text,
        perms: acc_perms,
        updates: acc_updates,
        started_at,
        ended_at: chrono::Utc::now().to_rfc3339(),
        error: final_error,
    }
}

async fn wait_retry(
    delay: Duration,
    cancel: Option<&CancelToken>,
    conn: &ConnectionHandle,
) -> bool {
    let mut seen = conn.recheck_seq();
    let deadline = tokio::time::Instant::now() + delay;
    tokio::select! {
        _ = wait_cancelled(cancel) => false,
        _ = conn.recheck_after(&mut seen) => {
            let _ = conn.take_recheck();
            true
        }
        _ = tokio::time::sleep_until(deadline) => true,
    }
}
