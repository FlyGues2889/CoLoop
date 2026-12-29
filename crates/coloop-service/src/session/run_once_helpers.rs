use super::cancel::CancelToken;
use super::connection::is_connection_loss_text;
use super::permission::State;
use super::runner::AttemptResult;
use agent_client_protocol::{AcpAgent, AcpAgentConfig};
use coloop_core::reply::ReplyTracker;
use coloop_core::runner::{RunOutcome, RunRequest};
use std::sync::{Arc, Mutex};

/// 构造一次会话尝试共享的状态对象。
pub(crate) fn init_session_state(
    req: &RunRequest,
    cancel: Option<&CancelToken>,
) -> Arc<Mutex<State>> {
    Arc::new(Mutex::new(State {
        agent_id: req.agent.id().to_string(),
        policy: req.policy.clone(),
        mode: req.mode,
        session_id: String::new(),
        reply: ReplyTracker::new(),
        replaying: false,
        perms: vec![],
        updates: 0,
        stop_reason: String::new(),
        audit: req.audit.clone(),
        on_event: req.on_event.clone(),
        elicitation_handler: req.elicitation_handler.clone(),
        sector_scopes: cancel
            .as_ref()
            .map(|t| t.scopes())
            .unwrap_or_else(|| req.sector_scopes.clone()),
        permission_preset: req.permission_preset,
        allow_all: false,
        last_activity: std::time::Instant::now(),
        pending_asks: 0,
        fatal: None,
    }))
}

/// 按 RunRequest 构造 ACP Agent；COLOOP_DEBUG 打开线缆日志。
pub(crate) fn build_acp_agent(req: &RunRequest) -> AcpAgent {
    let mut cfg = AcpAgentConfig::new(req.agent.bin());
    for a in req.agent.args() {
        cfg = cfg.arg(a);
    }
    for (k, v) in &req.env {
        cfg = cfg.env(k, v);
    }

    if std::env::var("COLOOP_DEBUG").is_ok() {
        AcpAgent::new(cfg).with_debug(|line, dir| {
            let s: String = line.chars().take(300).collect();
            eprintln!("[wire {:?}] {}", dir, s);
        })
    } else {
        AcpAgent::new(cfg)
    }
}

/// 回合结束后的结果判定：区分用户取消、连接中断与普通错误，产出重连所需的 AttemptResult。
pub(crate) fn finalize_attempt(
    started_at: String,
    state: &Arc<Mutex<State>>,
    cancel: Option<&CancelToken>,
    mut outcome_error: Option<String>,
    forced_cancel: bool,
    manual_lost: Option<String>,
    transport_err: bool,
) -> AttemptResult {
    let ended_at = chrono::Utc::now().to_rfc3339();
    let mut outcome = {
        let s = state.lock().unwrap();
        RunOutcome {
            session_id: s.session_id.clone(),
            stop_reason: s.stop_reason.clone(),
            assistant_text: s.reply.latest().to_string(),
            perms: s.perms.clone(),
            updates: s.updates,
            started_at,
            ended_at,
            error: None,
        }
    };
    let fatal = state.lock().unwrap().fatal.clone();
    let session_established = !outcome.session_id.trim().is_empty();
    if let Some(f) = &fatal {
        outcome_error = Some(f.clone());
    }
    let user_cancelled = cancel.as_ref().is_some_and(|c| c.is_cancelled());
    let mut connection_lost = false;
    let mut loss_reason = String::new();
    if user_cancelled {
        // 用户主动取消不算失败
        outcome_error = None;
        if !outcome.stop_reason.starts_with("Cancelled") {
            outcome.stop_reason = if forced_cancel {
                "Cancelled（取消超时，已强制终止）".to_string()
            } else {
                "Cancelled（用户取消）".to_string()
            };
        }
    } else if let Some(reason) = manual_lost {
        connection_lost = true;
        loss_reason = reason.clone();
        outcome_error = Some(reason);
    } else if let Some(err) = &outcome_error {
        if fatal.is_some() {
            // 握手 / 恢复会话失败：只有错误文本指向连接中断时才走自动重连
            if is_connection_loss_text(err) {
                connection_lost = true;
                loss_reason = err.clone();
            }
        } else if transport_err && (session_established || is_connection_loss_text(err)) {
            // 会话已建立后的传输中断 / ACP 请求出错，一律按连接中断尝试重连
            connection_lost = true;
            loss_reason = err.clone();
        } else if is_connection_loss_text(err) {
            connection_lost = true;
            loss_reason = err.clone();
        }
    }
    outcome.error = outcome_error;
    AttemptResult {
        outcome,
        connection_lost,
        loss_reason,
    }
}
