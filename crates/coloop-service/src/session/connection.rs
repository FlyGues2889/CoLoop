use coloop_core::runner::EventHandler;
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
pub const RECONNECT_MAX_ATTEMPTS: u32 = 3;
/// 刷新检测时判定会话「无响应」的静默阈值（秒）
pub const STALE_ACTIVITY_SECS: u64 = 120;

/// 连接状态快照（供任务页 / 刷新检测 / 活动页展示）
#[derive(Clone, serde::Serialize)]
pub struct ConnectionSnapshot {
    pub agent: String,
    /// connecting | connected | reconnecting | lost | failed
    pub status: String,
    pub message: String,
    /// 已成功重连的次数
    pub attempt: u32,
    pub session_id: String,
    pub last_error: Option<String>,
    pub last_activity_secs: u64,
    /// 正在等待用户确认权限的请求数（此时无事件属正常，不应判定为掉线）
    pub waiting_input: u64,
    pub updated_at: String,
}

#[derive(Default)]
struct ConnInner {
    agent: Mutex<String>,
    status: Mutex<String>,
    message: Mutex<String>,
    attempt: Mutex<u32>,
    last_error: Mutex<Option<String>>,
    session_id: Mutex<String>,
    last_activity: Mutex<Option<std::time::Instant>>,
    waiting_input: AtomicU64,
    updated_at: Mutex<String>,
    recheck_seq: AtomicU64,
    recheck_reason: Mutex<Option<String>>,
    recheck_notify: tokio::sync::Notify,
}

/// 连接状态句柄：每个任务一份，由会话执行器更新；刷新检测时读取快照并可按需触发立即重连
#[derive(Clone)]
pub struct ConnectionHandle(Arc<ConnInner>);

impl Default for ConnectionHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl ConnectionHandle {
    pub fn new() -> Self {
        let inner = ConnInner::default();
        *inner.status.lock().unwrap() = "connecting".to_string();
        *inner.message.lock().unwrap() = "正在连接 Agent 平台".to_string();
        *inner.updated_at.lock().unwrap() = chrono::Utc::now().to_rfc3339();
        Self(Arc::new(inner))
    }

    pub fn set_agent(&self, agent: &str) {
        if !agent.trim().is_empty() {
            *self.0.agent.lock().unwrap() = agent.to_string();
        }
    }

    fn set_status(&self, status: &str, message: String) {
        *self.0.status.lock().unwrap() = status.to_string();
        *self.0.message.lock().unwrap() = message;
        *self.0.updated_at.lock().unwrap() = chrono::Utc::now().to_rfc3339();
    }

    /// 收到任意 Agent 事件 / 权限请求时刷新「最近活动」时间
    pub fn touch(&self) {
        *self.0.last_activity.lock().unwrap() = Some(std::time::Instant::now());
    }

    pub(crate) fn begin_wait_input(&self) {
        self.0.waiting_input.fetch_add(1, Ordering::SeqCst);
        self.touch();
    }

    pub(crate) fn end_wait_input(&self) {
        let _ = self
            .0
            .waiting_input
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |v| {
                Some(v.saturating_sub(1))
            });
        self.touch();
    }

    pub(crate) fn waiting_input(&self) -> u64 {
        self.0.waiting_input.load(Ordering::SeqCst)
    }

    pub(crate) fn set_session(&self, sid: &str) {
        if !sid.trim().is_empty() {
            *self.0.session_id.lock().unwrap() = sid.to_string();
        }
    }

    pub(crate) fn mark_connected(&self, sid: &str, attempt: u32) {
        self.set_session(sid);
        self.touch();
        *self.0.attempt.lock().unwrap() = attempt;
        *self.0.last_error.lock().unwrap() = None;
        if attempt > 0 {
            self.set_status(
                "connected",
                format!("已重新连接 Agent 平台（第 {attempt} 次重连成功）"),
            );
        } else {
            self.set_status("connected", "已连接 Agent 平台".to_string());
        }
    }

    pub(crate) fn mark_lost(&self, reason: &str) {
        *self.0.last_error.lock().unwrap() = Some(reason.to_string());
        self.set_status(
            "lost",
            format!("与 Agent 平台的连接中断：{}", short_reason(reason)),
        );
    }

    pub(crate) fn mark_reconnecting(&self, attempt: u32, reason: &str) {
        *self.0.attempt.lock().unwrap() = attempt;
        *self.0.last_error.lock().unwrap() = Some(reason.to_string());
        self.set_status(
            "reconnecting",
            format!("正在重新连接 Agent 平台（第 {attempt}/{RECONNECT_MAX_ATTEMPTS} 次）"),
        );
    }

    pub(crate) fn mark_failed(&self, reason: &str) {
        *self.0.last_error.lock().unwrap() = Some(reason.to_string());
        self.set_status(
            "failed",
            format!("Agent 平台连接不可用：{}", short_reason(reason)),
        );
    }

    pub fn snapshot(&self) -> ConnectionSnapshot {
        let last_secs = self
            .0
            .last_activity
            .lock()
            .unwrap()
            .map(|t| t.elapsed().as_secs())
            .unwrap_or(0);
        ConnectionSnapshot {
            agent: self.0.agent.lock().unwrap().clone(),
            status: self.0.status.lock().unwrap().clone(),
            message: self.0.message.lock().unwrap().clone(),
            attempt: *self.0.attempt.lock().unwrap(),
            session_id: self.0.session_id.lock().unwrap().clone(),
            last_error: self.0.last_error.lock().unwrap().clone(),
            last_activity_secs: last_secs,
            waiting_input: self.0.waiting_input.load(Ordering::SeqCst),
            updated_at: self.0.updated_at.lock().unwrap().clone(),
        }
    }

    /// 手动检测要求立即重连：记录原因并唤醒主循环 / 重连退避等待
    pub fn request_reconnect(&self, reason: &str) {
        *self.0.recheck_reason.lock().unwrap() = Some(reason.to_string());
        self.0.recheck_seq.fetch_add(1, Ordering::SeqCst);
        self.0.recheck_notify.notify_waiters();
    }

    pub(crate) fn recheck_seq(&self) -> u64 {
        self.0.recheck_seq.load(Ordering::SeqCst)
    }

    pub(crate) fn take_recheck(&self) -> Option<String> {
        self.0.recheck_reason.lock().unwrap().take()
    }

    pub(crate) async fn recheck_after(&self, seen: &mut u64) {
        loop {
            let notified = self.0.recheck_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let cur = self.0.recheck_seq.load(Ordering::SeqCst);
            if cur != *seen {
                *seen = cur;
                return;
            }
            notified.await;
        }
    }
}

/// 截断成单行短原因，用于事件文案与任务错误
pub(crate) fn short_reason(raw: &str) -> String {
    let cleaned = raw.replace(['\r', '\n', '\t'], " ");
    let one = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = one.chars().take(160).collect();
    if short.is_empty() {
        "原因未知".to_string()
    } else {
        short
    }
}

/// 判断错误文本是否属于「Agent 平台 / 本地电脑连接」类中断
pub fn is_connection_loss_text(raw: &str) -> bool {
    let s = raw.to_lowercase();
    const NEEDLES: &[&str] = &[
        "本地电脑",
        "失去连接",
        "连接断开",
        "连接已断开",
        "连接中断",
        "断开连接",
        "重新连接",
        "重连",
        "断线",
        "离线",
        "网络错误",
        "网络异常",
        "网络连接",
        "disconnected",
        "connection lost",
        "connection closed",
        "connection reset",
        "connection refused",
        "connection aborted",
        "broken pipe",
        "unexpected eof",
        "stream closed",
        "channel closed",
        "transport closed",
        "peer closed",
        "offline",
        "network error",
        "network is unreachable",
        "timed out",
        "timeout",
        "os error 10053",
        "os error 10054",
        "os error 10060",
    ];
    NEEDLES.iter().any(|n| s.contains(n))
}

pub(crate) fn reconnect_max_attempts() -> u32 {
    std::env::var("COLOOP_RECONNECT_MAX_ATTEMPTS")
        .ok()
        .and_then(|v| v.trim().parse::<u32>().ok())
        .unwrap_or(RECONNECT_MAX_ATTEMPTS)
}

pub(crate) fn reconnect_delay(attempt: u32) -> Duration {
    if let Ok(ms) = std::env::var("COLOOP_RECONNECT_BACKOFF_MS")
        && let Ok(v) = ms.trim().parse::<u64>()
    {
        return Duration::from_millis(v.max(1).saturating_mul(attempt as u64 + 1));
    }
    let secs = 2u64.saturating_mul(1u64 << attempt.min(4));
    Duration::from_secs(secs)
}

/// 把连接事件写入审计库并推到实时事件流（agent 对话 / 活动页可见）
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_connection_event(
    audit: &Option<Arc<coloop_core::audit::AuditStore>>,
    on_event: &Option<EventHandler>,
    agent_id: &str,
    session_id: &str,
    phase: &str,
    message: &str,
    attempt: u32,
    reason: Option<&str>,
) {
    let payload = json!({
        "kind": "connection",
        "phase": phase,
        "message": message,
        "attempt": attempt,
        "maxAttempts": RECONNECT_MAX_ATTEMPTS,
        "reason": reason,
        "sessionId": session_id,
    })
    .to_string();
    if let Some(a) = audit
        && !session_id.trim().is_empty()
    {
        a.record_event(session_id, agent_id, "connection", &payload);
    }
    if let Some(h) = on_event {
        h(session_id, "connection", &payload);
    }
}
