//! 可取消、可续聊的 ACP 会话执行器。
//!
//! 与 coloop-core 的 `run_session` 行为一致（握手、权限裁决、审计、事件推送），额外支持：
//! - cancel：向 Agent 发送 `session/cancel`，宽限期（10s）后仍未停止则丢弃连接并终止子进程；
//! - resume：用 `session/load` 载入已有会话，在原上下文里继续对话。

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    CancelNotification, CompleteElicitationNotification, ContentBlock, InitializeRequest,
    LoadSessionRequest, PromptRequest, SessionId, SessionNotification, SessionUpdate, TextContent,
};
use agent_client_protocol::{AcpAgent, AcpAgentConfig, Agent, UntypedMessage};
use coloop_core::audit::VerdictRow;
use coloop_core::knowledge::is_prompt_file;
use coloop_core::policy::{
    dangerous_reason, evaluate, is_tool_file, path_in_scope, rel_to_workspace, PermissionInfo,
    Policy,
};
use coloop_core::reply::ReplyTracker;
use coloop_core::runner::{
    apply_client_capabilities, handle_elicitation_request, route_request_method, AskAnswer,
    AskPrompt, ElicitationHandler, EventHandler, PermRecord, PermissionMode, RequestRoute,
    RunOutcome, RunRequest,
};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// 发出 `session/cancel` 后等待 Agent 自行收尾的宽限期（秒），超时则强制终止
pub const CANCEL_GRACE_SECS: u64 = 10;
/// 跨出板块限制的请求在 `AskPrompt.danger_reason` 里带此前缀，
/// 由 Tauri 外壳识别后让前端弹出跨板块权限确认。
pub const SECTOR_REQUEST_PREFIX: &str = "跨出板块限制：";

#[derive(Default)]
struct CancelInner {
    flag: AtomicBool,
    notify: tokio::sync::Notify,
    /// 执行中插话：等待注入当前会话的补充指令（按发送顺序）
    interjects: Mutex<VecDeque<String>>,
    interject_seq: AtomicU64,
    interject_notify: tokio::sync::Notify,
    /// 当前任务允许访问的路径范围（含运行中经用户批准追加的额外范围）
    scopes: Mutex<Vec<String>>,
}

/// 取消令牌：同一任务在运行期间持有，`cancel()` 可重复调用；
/// `interject()` 用于执行中插话——取消当前回合，并让会话在同一上下文里继续处理补充指令；
/// `add_scopes()` 用于运行中批准额外修改范围，后续权限裁决立即生效。
#[derive(Clone, Default)]
pub struct CancelToken {
    inner: Arc<CancelInner>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_scopes(scopes: Vec<String>) -> Self {
        let t = Self::default();
        *t.inner.scopes.lock().unwrap() = scopes;
        t
    }

    pub fn scopes(&self) -> Vec<String> {
        self.inner.scopes.lock().unwrap().clone()
    }

    /// 追加允许范围（去重、忽略大小写），返回追加后的完整范围
    pub fn add_scopes(&self, paths: &[String]) -> Vec<String> {
        let mut g = self.inner.scopes.lock().unwrap();
        for p in paths {
            let p = p.trim();
            if !p.is_empty() && !g.iter().any(|x| x.eq_ignore_ascii_case(p)) {
                g.push(p.to_string());
            }
        }
        g.clone()
    }

    pub fn cancel(&self) {
        self.inner.flag.store(true, Ordering::SeqCst);
        self.inner.notify.notify_waiters();
    }

    pub fn is_cancelled(&self) -> bool {
        self.inner.flag.load(Ordering::SeqCst)
    }

    pub async fn cancelled(&self) {
        if self.is_cancelled() {
            return;
        }
        let notified = self.inner.notify.notified();
        tokio::pin!(notified);
        // 先登记 waiter 再复查标志，避免 cancel() 恰好落在检查与等待之间
        notified.as_mut().enable();
        if self.is_cancelled() {
            return;
        }
        notified.await;
    }

    /// 任务执行中插话：排队补充指令并唤醒会话执行器（已取消的任务不再接收插话）
    pub fn interject(&self, text: String) {
        if self.is_cancelled() {
            return;
        }
        let text = text.trim().to_string();
        if text.is_empty() {
            return;
        }
        self.inner.interjects.lock().unwrap().push_back(text);
        self.inner.interject_seq.fetch_add(1, Ordering::SeqCst);
        self.inner.interject_notify.notify_waiters();
    }

    fn take_interjects(&self) -> Vec<String> {
        let mut q = self.inner.interjects.lock().unwrap();
        q.drain(..).collect()
    }

    fn has_interject(&self) -> bool {
        !self.inner.interjects.lock().unwrap().is_empty()
    }

    fn interject_seq(&self) -> u64 {
        self.inner.interject_seq.load(Ordering::SeqCst)
    }

    /// 等待下一次插话入队（`seen` 为已处理过的序号，避免漏掉登记 waiter 之前的通知）
    async fn interject_after(&self, seen: &mut u64) {
        loop {
            let notified = self.inner.interject_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let cur = self.inner.interject_seq.load(Ordering::SeqCst);
            if cur != *seen {
                *seen = cur;
                return;
            }
            notified.await;
        }
    }
}

async fn wait_cancelled(tok: Option<&CancelToken>) {
    match tok {
        Some(t) => t.cancelled().await,
        None => std::future::pending::<()>().await,
    }
}

/// 连接中断后的自动重连上限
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

    fn waiting_input(&self) -> u64 {
        self.0.waiting_input.load(Ordering::SeqCst)
    }

    fn set_session(&self, sid: &str) {
        if !sid.trim().is_empty() {
            *self.0.session_id.lock().unwrap() = sid.to_string();
        }
    }

    fn mark_connected(&self, sid: &str, attempt: u32) {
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

    fn mark_lost(&self, reason: &str) {
        *self.0.last_error.lock().unwrap() = Some(reason.to_string());
        self.set_status(
            "lost",
            format!("与 Agent 平台的连接中断：{}", short_reason(reason)),
        );
    }

    fn mark_reconnecting(&self, attempt: u32, reason: &str) {
        *self.0.attempt.lock().unwrap() = attempt;
        *self.0.last_error.lock().unwrap() = Some(reason.to_string());
        self.set_status(
            "reconnecting",
            format!("正在重新连接 Agent 平台（第 {attempt}/{RECONNECT_MAX_ATTEMPTS} 次）"),
        );
    }

    fn mark_failed(&self, reason: &str) {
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

    fn recheck_seq(&self) -> u64 {
        self.0.recheck_seq.load(Ordering::SeqCst)
    }

    fn take_recheck(&self) -> Option<String> {
        self.0.recheck_reason.lock().unwrap().take()
    }

    async fn recheck_after(&self, seen: &mut u64) {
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
fn short_reason(raw: &str) -> String {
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

fn reconnect_max_attempts() -> u32 {
    std::env::var("COLOOP_RECONNECT_MAX_ATTEMPTS")
        .ok()
        .and_then(|v| v.trim().parse::<u32>().ok())
        .unwrap_or(RECONNECT_MAX_ATTEMPTS)
}

fn reconnect_delay(attempt: u32) -> Duration {
    if let Ok(ms) = std::env::var("COLOOP_RECONNECT_BACKOFF_MS") {
        if let Ok(v) = ms.trim().parse::<u64>() {
            return Duration::from_millis(v.max(1).saturating_mul(attempt as u64 + 1));
        }
    }
    let secs = 2u64.saturating_mul(1u64 << attempt.min(4));
    Duration::from_secs(secs)
}

/// 把连接事件写入审计库并推到实时事件流（agent 对话 / 活动页可见）
#[allow(clippy::too_many_arguments)]
fn emit_connection_event(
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
    if let Some(a) = audit {
        if !session_id.trim().is_empty() {
            a.record_event(session_id, agent_id, "connection", &payload);
        }
    }
    if let Some(h) = on_event {
        h(session_id, "connection", &payload);
    }
}

struct State {
    agent_id: String,
    policy: Policy,
    mode: PermissionMode,
    session_id: String,
    /// 最新一轮助手回答（不拼接历史轮次、回放消息与重复下发）
    reply: ReplyTracker,
    /// 正在 `session/load` 回放历史会话：回放期间的通知不进入回复、审计与实时事件
    replaying: bool,
    perms: Vec<PermRecord>,
    updates: usize,
    stop_reason: String,
    audit: Option<Arc<coloop_core::audit::AuditStore>>,
    on_event: Option<EventHandler>,
    elicitation_handler: Option<ElicitationHandler>,
    sector_scopes: Vec<String>,
    allow_all: bool,
    last_activity: std::time::Instant,
    pending_asks: usize,
    /// 握手 / 恢复会话阶段的致命错误（如 Agent 不支持 session/load）
    fatal: Option<String>,
}

fn kind_from_str(k: &str) -> Option<&'static str> {
    match k {
        "read" => Some("read"),
        "edit" | "delete" | "move" => Some("edit"),
        "execute" => Some("execute"),
        "fetch" => Some("fetch"),
        "search" => Some("read"),
        _ => None,
    }
}

fn infer_kind(tc: &Value) -> String {
    if let Some(k) = tc.get("kind").and_then(|v| v.as_str()) {
        if let Some(s) = kind_from_str(k) {
            return s.to_string();
        }
    }
    let t = format!(
        "{} {}",
        tc.get("name").and_then(|v| v.as_str()).unwrap_or(""),
        tc.get("title").and_then(|v| v.as_str()).unwrap_or("")
    )
    .to_lowercase();
    if t.contains("bash")
        || t.contains("shell")
        || t.contains("powershell")
        || t.contains("execute")
        || t.contains("terminal")
    {
        "execute".into()
    } else if t.contains("write")
        || t.contains("edit")
        || t.contains("delete")
        || t.contains("move")
        || t.contains("create")
    {
        "edit".into()
    } else if t.contains("read")
        || t.contains("glob")
        || t.contains("grep")
        || t.contains("list")
        || t.contains("search")
    {
        "read".into()
    } else if t.contains("fetch") || t.contains("web") {
        "fetch".into()
    } else {
        "other".into()
    }
}

/// 解析权限请求参数（兼容 ACP v1 标准与 WorkBuddy 的 `subject.toolCall` 形状）
fn parse_perm(params: &Value, workspace: &Path) -> PermissionInfo {
    let tc = params
        .get("toolCall")
        .or_else(|| params.get("subject").and_then(|s| s.get("toolCall")))
        .cloned()
        .unwrap_or(Value::Null);

    let title = tc
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let name = tc
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let kind = infer_kind(&tc);

    let mut paths: Vec<PathBuf> = vec![];
    if let Some(arr) = tc.get("locations").and_then(|v| v.as_array()) {
        for l in arr {
            if let Some(p) = l.get("path").and_then(|v| v.as_str()) {
                paths.push(PathBuf::from(p));
            }
        }
    }
    let raw_input = tc.get("rawInput");
    if paths.is_empty() {
        if let Some(p) = raw_input
            .and_then(|r| r.get("path").or_else(|| r.get("file_path")))
            .and_then(|v| v.as_str())
        {
            paths.push(PathBuf::from(p));
        }
    }
    let command = raw_input
        .and_then(|r| r.get("command"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    // WorkBuddy 的 subject.toolCall 没有 name，title 形如 "Write C:\..."——取首词作工具名
    let tool = name.or_else(|| {
        let first = title.split_whitespace().next().unwrap_or("");
        if first.is_empty() {
            None
        } else {
            Some(first.to_lowercase())
        }
    });

    let mut rel_paths = vec![];
    let mut outside = false;
    for p in &paths {
        match rel_to_workspace(workspace, p) {
            Some(r) => rel_paths.push(r),
            None => outside = true,
        }
    }
    PermissionInfo {
        tool,
        kind,
        title,
        paths,
        rel_paths,
        outside,
        command,
    }
}

/// 内置 coloop 的范围申请工具本身不直接读写项目文件，是否放行由之后的 scope-request 弹窗决定。
/// 自动放行它的通用权限确认，避免多弹一层权限框，或用户选“本会话无限制”后跳过范围弹窗。
fn is_coloop_scope_tool(info: &PermissionInfo) -> bool {
    if info.kind != "other" || !info.rel_paths.is_empty() {
        return false;
    }
    let title = info.title.to_lowercase();
    let tool = info.tool.as_deref().unwrap_or("").to_lowercase();
    let server = coloop_core::scope_mcp::SERVER_NAME;
    let tool_name = coloop_core::scope_mcp::TOOL_NAME;
    (tool == server || title.contains(&format!("{server} /"))) && title.contains(tool_name)
}

/// 从 `options` 里挑 allow_once / reject_once 的 optionId
fn pick_option(params: &Value, want_allow: bool) -> Option<String> {
    let opts = params.get("options").and_then(|v| v.as_array())?;
    let want_kind = if want_allow { "allow_once" } else { "reject_once" };
    let oid = |o: &Value| -> Option<String> {
        o.get("optionId")
            .or_else(|| o.get("option_id"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    };
    if let Some(found) = opts
        .iter()
        .find(|o| o.get("kind").and_then(|v| v.as_str()) == Some(want_kind))
    {
        if let Some(id) = oid(found) {
            return Some(id);
        }
    }
    let needle = if want_allow { "allow" } else { "reject" };
    opts.iter().find_map(|o| {
        let id = oid(o)?;
        let l = id.to_lowercase();
        if l.contains(needle) && (l.contains("once") || l == "allow" || l == "reject") {
            Some(id)
        } else {
            None
        }
    })
}

struct AttemptResult {
    outcome: RunOutcome,
    connection_lost: bool,
    loss_reason: String,
}

/// 执行一次会话：`resume` 为 None 时新建会话，为 Some(session_id) 时用 `session/load` 续聊。
/// 途中若检测到 Agent 平台 / 本地电脑连接中断，会自动重连（沿用原会话续聊）并把连接事件写入事件流。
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
        let res = run_once(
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
            if !quiet {
                eprintln!("[conn] 连接中断：{short}；{next}/{max_attempts} 后重连");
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
            if !acc_session.trim().is_empty() {
                // 已建立过会话：用 session/load 续聊，让 Agent 从中断处接着做
                resume_now = Some(acc_session.clone());
                prompt_now = format!(
                    "与 Agent 平台的连接中途断开（{short}）。请沿用原会话上下文继续完成尚未完成的任务，不要重复已经完成的修改与操作。"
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

async fn wait_retry(delay: Duration, cancel: Option<&CancelToken>, conn: &ConnectionHandle) -> bool {
    let mut seen = conn.recheck_seq();
    let deadline = tokio::time::Instant::now() + delay;
    loop {
        tokio::select! {
            _ = wait_cancelled(cancel) => return false,
            _ = conn.recheck_after(&mut seen) => {
                let _ = conn.take_recheck();
                return true;
            }
            _ = tokio::time::sleep_until(deadline) => return true,
        }
    }
}

async fn run_once(
    req: &RunRequest,
    resume: Option<String>,
    prompt: String,
    cancel: Option<CancelToken>,
    conn: ConnectionHandle,
    attempt: u32,
    on_session: Option<Arc<dyn Fn(&str) + Send + Sync>>,
) -> AttemptResult {
    let started_at = chrono::Utc::now().to_rfc3339();
    let state = Arc::new(Mutex::new(State {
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
        allow_all: false,
        last_activity: std::time::Instant::now(),
        pending_asks: 0,
        fatal: None,
    }));

    let mut cfg = AcpAgentConfig::new(req.agent.bin());
    for a in req.agent.args() {
        cfg = cfg.arg(a);
    }
    for (k, v) in &req.env {
        cfg = cfg.env(k, v);
    }
    let agent = if std::env::var("COLOOP_DEBUG").is_ok() {
        AcpAgent::new(cfg).with_debug(|line, dir| {
            let s: String = line.chars().take(300).collect();
            eprintln!("[wire {:?}] {}", dir, s);
        })
    } else {
        AcpAgent::new(cfg)
    };

    let st_notif = state.clone();
    let st_perm = state.clone();
    let ws_perm = req.workspace.clone();
    let ws_conn = req.workspace.clone();
    let state_conn = state.clone();
    let conn_notif = conn.clone();
    let conn_perm = conn.clone();
    let conn_conn = conn.clone();
    let model = req.model.clone();
    let thought = req.thought.clone();
    let quiet = req.quiet;
    let ask_handler = req.ask_handler.clone();
    let mcp_servers = if req.mode == PermissionMode::RejectAll {
        Vec::new()
    } else {
        req.mcp_servers.clone()
    };
    let agent_label = req.agent.display().to_string();
    let cancel_conn = cancel.clone();
    let cancel_perm = cancel.clone();
    let st_complete = state.clone();
    let conn_complete = conn.clone();

    let fut = agent_client_protocol::Client
        .v1()
        .on_receive_notification(
            async move |n: SessionNotification, _cx| {
                conn_notif.touch();
                let (sid, ag, kind, payload, audit, handler, replayed) = {
                    let mut s = st_notif.lock().unwrap();
                    s.last_activity = std::time::Instant::now();
                    let replayed = s.replaying;
                    if !replayed {
                        s.updates += 1;
                    }
                    let upd = &n.update;
                    if s.session_id.is_empty() {
                        s.session_id = n.session_id.0.to_string();
                    }
                    if !replayed {
                        match upd {
                            SessionUpdate::AgentMessageChunk(chunk) => {
                                if let ContentBlock::Text(t) = &chunk.content {
                                    s.reply.push(&t.text);
                                }
                            }
                            SessionUpdate::ToolCall(tc) => {
                                // 新的工具调用意味着上一段文字已经说完，下一段文字属于新一轮回答
                                s.reply.finish_round();
                                if !quiet {
                                    let title = tc.title.replace('\n', " ");
                                    let title: String = title.chars().take(80).collect();
                                    eprintln!("[tool] {} {:?}", title, tc.kind);
                                }
                            }
                            SessionUpdate::UserMessageChunk(_) => {
                                // 新的用户消息（含插话 / 续聊）开启新的一轮回答
                                s.reply.finish_round();
                            }
                            _ => {}
                        }
                    }
                    let kind = match upd {
                        SessionUpdate::ToolCall(_) => "tool_call",
                        SessionUpdate::ToolCallUpdate(_) => "tool_call_update",
                        SessionUpdate::AgentMessageChunk(_) => "agent_message",
                        SessionUpdate::AgentThoughtChunk(_) => "agent_thought",
                        SessionUpdate::UsageUpdate(_) => "usage",
                        _ => "update",
                    };
                    let payload =
                        serde_json::to_string(upd).unwrap_or_else(|_| format!("{upd:?}"));
                    (
                        s.session_id.clone(),
                        s.agent_id.clone(),
                        kind,
                        payload,
                        s.audit.clone(),
                        s.on_event.clone(),
                        replayed,
                    )
                };
                conn_notif.set_session(&sid);
                if replayed {
                    // session/load 回放的历史消息：不落审计、不推实时事件，也不计入回复
                    return Ok(());
                }
                if let Some(a) = &audit {
                    a.record_event(&sid, &ag, kind, &payload);
                }
                if let Some(h) = &handler {
                    h(&sid, kind, &payload);
                }
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        // URL 模式提问完成通知：转给前端关闭等待中的弹窗
        .on_receive_notification(
            async move |n: CompleteElicitationNotification, _cx| {
                conn_complete.touch();
                let (sid, on_event) = {
                    let mut s = st_complete.lock().unwrap();
                    s.last_activity = std::time::Instant::now();
                    (s.session_id.clone(), s.on_event.clone())
                };
                if let Some(h) = on_event {
                    let payload = json!({
                        "elicitationId": n.elicitation_id.0.to_string(),
                    })
                    .to_string();
                    h(&sid, "elicitation_complete", &payload);
                }
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |rq: UntypedMessage, responder, _cx| {
                conn_perm.touch();
                match route_request_method(&rq.method) {
                    RequestRoute::Elicitation => {
                        let (sid, ag, mode, audit, on_event, elicit_handler) = {
                            let mut s = st_perm.lock().unwrap();
                            // 结构化提问会暂停等待用户回答：回答之后输出的是新的一轮回复
                            s.reply.finish_round();
                            (
                                s.session_id.clone(),
                                s.agent_id.clone(),
                                s.mode,
                                s.audit.clone(),
                                s.on_event.clone(),
                                s.elicitation_handler.clone(),
                            )
                        };
                        let st_wait = st_perm.clone();
                        let conn_wait = conn_perm.clone();
                        let res = handle_elicitation_request(
                            &rq.params,
                            &sid,
                            &ag,
                            mode,
                            elicit_handler.as_ref(),
                            audit.as_ref(),
                            on_event.as_ref(),
                            move |on| {
                                if on {
                                    conn_wait.begin_wait_input();
                                } else {
                                    conn_wait.end_wait_input();
                                }
                                let mut s = st_wait.lock().unwrap();
                                if on {
                                    s.pending_asks += 1;
                                } else {
                                    s.pending_asks = s.pending_asks.saturating_sub(1);
                                }
                                s.last_activity = std::time::Instant::now();
                            },
                        )
                        .await;
                        return match res {
                            Ok(v) => responder.respond(v),
                            Err(msg) => responder.respond_with_error(
                                agent_client_protocol::Error::new(
                                    agent_client_protocol::ErrorCode::INVALID_PARAMS,
                                    msg,
                                ),
                            ),
                        };
                    }
                    RequestRoute::Permission => {}
                    RequestRoute::Unknown => {
                        return responder.respond_with_error(agent_client_protocol::Error::new(
                            agent_client_protocol::ErrorCode::METHOD_NOT_FOUND,
                            format!("Method not found: {}", rq.method),
                        ));
                    }
                }
                let info = parse_perm(&rq.params, &ws_perm);
                let danger = dangerous_reason(&info);

                // 1) 取裁决（锁内）
                let (mut decision, mut reason, mode, audit, sid, ag, sector_scopes) = {
                    let s = st_perm.lock().unwrap();
                    let v = evaluate(&s.policy, &info);
                    let mode = s.mode;
                    let mut decision = v.decision.clone();
                    let mut reason = v.reason.clone();
                    if mode == PermissionMode::RejectAll {
                        decision = "deny".to_string();
                        reason = "自检模式：一律拒绝".to_string();
                    }
                    if decision == "ask" && s.allow_all && danger.is_none() {
                        decision = "allow".to_string();
                        reason = "批量放行（本会话内全部允许）".to_string();
                    }
                    // 板块沙箱：路径超出所选板块范围时不再直接拒绝，改为弹窗让用户确认是否允许跨出；
                    // 策略本身拒绝（如 .project-os 禁止写入）或自检模式保持拒绝。
                    // 允许范围：以取消令牌里的实时范围为准（运行中批准额外范围后立即生效）
                    let scopes_now = cancel_perm
                        .as_ref()
                        .map(|t| t.scopes())
                        .unwrap_or_else(|| s.sector_scopes.clone());
                    let mut sector_scopes: Vec<String> = Vec::new();
                    if !scopes_now.is_empty()
                        && !info.rel_paths.is_empty()
                        && decision != "deny"
                    {
                        let outside = info.rel_paths.iter().any(|rp| {
                            !is_prompt_file(rp)
                                && !is_tool_file(rp)
                                && !scopes_now.iter().any(|sc| path_in_scope(sc, rp))
                        });
                        if outside {
                            sector_scopes = scopes_now.clone();
                            if s.allow_all && danger.is_none() {
                                decision = "allow".to_string();
                                reason = format!(
                                    "本会话无限制：允许跨出板块限制（{}）",
                                    sector_scopes.join("、")
                                );
                            } else {
                                decision = "ask".to_string();
                                reason = format!(
                                    "{SECTOR_REQUEST_PREFIX}当前仅允许 {}",
                                    sector_scopes.join("、")
                                );
                            }
                        }
                    }
                    // 内置 coloop 范围申请工具不直接操作文件，由 scope-request 弹窗负责真正的范围确认；
                    // 这里直接放行其通用权限层，避免先弹权限框或“本会话无限制”把范围弹窗吞掉
                    if decision == "ask" && is_coloop_scope_tool(&info) {
                        decision = "allow".to_string();
                        reason = "内置范围申请工具（由范围审批弹窗确认）".to_string();
                        sector_scopes.clear();
                    }
                    (
                        decision,
                        reason,
                        mode,
                        s.audit.clone(),
                        s.session_id.clone(),
                        s.agent_id.clone(),
                        sector_scopes,
                    )
                };

                let mut rec = PermRecord {
                    tool: info.tool.clone(),
                    kind: info.kind.clone(),
                    title: info.title.clone(),
                    paths: info
                        .paths
                        .iter()
                        .map(|p| p.to_string_lossy().to_string())
                        .collect(),
                    command: info.command.clone(),
                    decision: String::new(),
                    reason: String::new(),
                };

                // 2) Ask 时：交互确认（不持锁）；等待人工期间计入会话活跃状态
                if decision == "ask" {
                    if let PermissionMode::Interactive { timeout_secs } = mode {
                        {
                            let mut s = st_perm.lock().unwrap();
                            s.pending_asks += 1;
                            s.last_activity = std::time::Instant::now();
                        }
                        conn_perm.begin_wait_input();
                        let ans = if let Some(handler) = &ask_handler {
                            let sector_reason = if sector_scopes.is_empty() {
                                None
                            } else {
                                let mut msg = format!(
                                    "当前仅允许 {}，该请求涉及板块外路径",
                                    sector_scopes.join("、")
                                );
                                if let Some(d) = &danger {
                                    msg.push_str(&format!("；同时命中{}", d));
                                }
                                Some(format!("{SECTOR_REQUEST_PREFIX}{msg}"))
                            };
                            let p = AskPrompt {
                                tool: rec.tool.clone(),
                                kind: rec.kind.clone(),
                                title: rec.title.clone(),
                                paths: rec.paths.clone(),
                                command: rec.command.clone(),
                                timeout_secs,
                                dangerous: danger.is_some() || !sector_scopes.is_empty(),
                                danger_reason: sector_reason.or_else(|| danger.clone()),
                            };
                            handler(p).await
                        } else {
                            AskAnswer::deny("没有可用的权限确认通道")
                        };
                        conn_perm.end_wait_input();
                        {
                            let mut s = st_perm.lock().unwrap();
                            s.pending_asks = s.pending_asks.saturating_sub(1);
                            s.last_activity = std::time::Instant::now();
                        }
                        decision = if ans.allow {
                            "allow".to_string()
                        } else {
                            "deny".to_string()
                        };
                        reason = if sector_scopes.is_empty() {
                            ans.reason
                        } else {
                            format!("{SECTOR_REQUEST_PREFIX}{}", ans.reason)
                        };
                        if ans.allow && ans.remember {
                            st_perm.lock().unwrap().allow_all = true;
                        }
                    } else {
                        decision = "deny".to_string();
                        reason = "自检模式：一律拒绝".to_string();
                    }
                }

                rec.decision = decision.clone();
                rec.reason = reason.clone();
                conn_perm.touch();

                // 3) 落审计（锁内）
                let perm_payload = serde_json::to_string(&rec).unwrap_or_default();
                let handler = {
                    let mut s = st_perm.lock().unwrap();
                    s.perms.push(rec.clone());
                    if let Some(a) = &audit {
                        let target = if let Some(c) = &info.command {
                            c.clone()
                        } else if !info.paths.is_empty() {
                            info.paths
                                .iter()
                                .map(|p| p.to_string_lossy().to_string())
                                .collect::<Vec<_>>()
                                .join("; ")
                        } else {
                            info.title.clone()
                        };
                        a.record_verdict(&VerdictRow {
                            ts: chrono::Utc::now().to_rfc3339(),
                            session_id: sid.clone(),
                            agent: ag.clone(),
                            tool: info.tool.clone(),
                            kind: info.kind.clone(),
                            target,
                            decision: decision.clone(),
                            reason: reason.clone(),
                        });
                        a.record_event(&sid, &ag, "permission_request", &perm_payload);
                    }
                    s.on_event.clone()
                };
                if let Some(h) = handler {
                    h(&sid, "permission_request", &perm_payload);
                }

                // 4) 按形状应答：只用 allow_once / reject_once
                let want_allow = decision == "allow";
                let opt = pick_option(&rq.params, want_allow);
                let resp: Value = match opt {
                    Some(id) => json!({
                        "outcome": { "outcome": "selected", "optionId": id }
                    }),
                    None => json!({ "outcome": { "outcome": "cancelled" } }),
                };
                responder.respond(resp)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(agent, move |cx: ConnectionTo<Agent>| async move {
            let mut init_req = InitializeRequest::new(ProtocolVersion::V1);
            init_req.client_info = Some(agent_client_protocol::v1::schema::Implementation::new(
                "CoLoop",
                env!("CARGO_PKG_VERSION"),
            ));
            apply_client_capabilities(&mut init_req);
            let init_resp = cx.send_request(init_req).block_task().await?;

            let session_id: SessionId = if let Some(prev) = &resume {
                if !init_resp.agent_capabilities.load_session {
                    state_conn.lock().unwrap().fatal = Some(format!(
                        "{agent_label} 不支持恢复历史会话（未声明 session/load 能力），请改用「重新派发」"
                    ));
                    return Ok(());
                }
                let load = || {
                    let mut r = LoadSessionRequest::new(
                        SessionId::new(prev.clone()),
                        ws_conn.clone(),
                    );
                    if !mcp_servers.is_empty() {
                        r = r.mcp_servers(mcp_servers.clone());
                    }
                    r
                };
                // `session/load` 期间 Agent 会回放历史会话（旧消息、旧工具调用等通知）：
                // 回放内容不属于本轮新事件，不进入回复、审计与实时事件。
                state_conn.lock().unwrap().replaying = true;
                let loaded = match cx.send_request(load()).block_task().await {
                    Ok(_) => Ok(()),
                    Err(e) if !mcp_servers.is_empty() => {
                        // 部分 Agent 的 session/load 不接受 MCP 列表：去掉后重试，保证继续会话可用
                        if !quiet {
                            eprintln!("[mcp] 载入会话附带 MCP 失败，改为不带 MCP 重试: {e:?}");
                        }
                        let mut r = LoadSessionRequest::new(
                            SessionId::new(prev.clone()),
                            ws_conn.clone(),
                        );
                        r = r.mcp_servers(Vec::new());
                        cx.send_request(r).block_task().await.map(|_| ())
                    }
                    Err(e) => Err(e),
                };
                {
                    let mut s = state_conn.lock().unwrap();
                    s.replaying = false;
                    // 丢弃回放期间可能残留的内容，保证只保留本轮新回答
                    s.reply.reset();
                }
                if let Err(e) = loaded {
                    state_conn.lock().unwrap().fatal =
                        Some(format!("{agent_label} 载入历史会话失败：{e:?}"));
                    return Ok(());
                }
                SessionId::new(prev.clone())
            } else {
                match coloop_core::integrations::new_session_with_fallback(
                    ws_conn.clone(),
                    mcp_servers,
                    |r| {
                        let cx = cx.clone();
                        async move { cx.send_request(r).block_task().await }
                    },
                )
                .await
                {
                    Ok((sess, fallback)) => {
                        if fallback && !quiet {
                            eprintln!("[mcp] 带 MCP 创建会话失败，已改为空列表重试一次");
                        }
                        sess.session_id
                    }
                    Err(e) => {
                        state_conn.lock().unwrap().fatal =
                            Some(format!("{agent_label} 创建会话失败：{e:?}"));
                        return Ok(());
                    }
                }
            };
            let sid_str = session_id.0.to_string();
            if let Some(hook) = &on_session {
                hook(&sid_str);
            }
            {
                let mut s = state_conn.lock().unwrap();
                s.session_id = sid_str.clone();
            }
            conn_conn.mark_connected(&sid_str, attempt);
            if attempt > 0 {
                let (audit_c, ev_c, ag_c) = {
                    let s = state_conn.lock().unwrap();
                    (s.audit.clone(), s.on_event.clone(), s.agent_id.clone())
                };
                emit_connection_event(
                    &audit_c,
                    &ev_c,
                    &ag_c,
                    &sid_str,
                    "reconnected",
                    &format!("已重新连接 Agent 平台（第 {attempt} 次重连成功）"),
                    attempt,
                    None,
                );
            }

            if let Some(m) = &model {
                let raw = UntypedMessage::new(
                    "session/set_config_option",
                    json!({
                        "sessionId": session_id.0,
                        "configId": "model",
                        "type": "id",
                        "value": m
                    }),
                )?;
                match cx.send_request::<UntypedMessage>(raw).block_task().await {
                    Ok(_) => {
                        if !quiet {
                            eprintln!("[model] 已切换为 {m}");
                        }
                    }
                    Err(e) => eprintln!("[model] 切换失败: {e:?}"),
                }
            }

            if let Some((cfg_id, value)) = &thought {
                let raw = UntypedMessage::new(
                    "session/set_config_option",
                    json!({
                        "sessionId": session_id.0,
                        "configId": cfg_id,
                        "type": "id",
                        "value": value
                    }),
                )?;
                match cx.send_request::<UntypedMessage>(raw).block_task().await {
                    Ok(_) => {
                        if !quiet {
                            eprintln!("[thought] {cfg_id} = {value}");
                        }
                    }
                    Err(e) => eprintln!("[thought] 设置失败: {e:?}"),
                }
            }

            // 取消 / 插话监听：收到取消令牌或插话时向 Agent 发送 session/cancel，
            // 当前回合结束（或仍被保留）后由下面的循环决定退出还是带着插话继续
            let mut cancel_guard: Option<tokio::sync::oneshot::Sender<()>> = None;
            if let Some(tok) = cancel_conn.clone() {
                let cx_cancel = cx.clone();
                let sid_cancel = session_id.clone();
                let (tx, mut rx) = tokio::sync::oneshot::channel::<()>();
                cancel_guard = Some(tx);
                tokio::spawn(async move {
                    let mut seen = tok.interject_seq();
                    loop {
                        tokio::select! {
                            _ = tok.cancelled() => {
                                let _ = cx_cancel.send_notification(CancelNotification::new(sid_cancel.clone()));
                                break;
                            }
                            _ = tok.interject_after(&mut seen) => {
                                // 插话：打断当前回合；prompt 返回后主循环会把插话作为新指令在同一会话里续跑
                                if tok.is_cancelled() {
                                    let _ = cx_cancel.send_notification(CancelNotification::new(sid_cancel.clone()));
                                    break;
                                }
                                if tok.has_interject() {
                                    let _ = cx_cancel.send_notification(CancelNotification::new(sid_cancel.clone()));
                                }
                            }
                            _ = &mut rx => break,
                        }
                    }
                });
            }

            let mut current_prompt = prompt.clone();
            let stop_reason = loop {
                {
                    let mut s = state_conn.lock().unwrap();
                    // 新的 prompt 开启新的一轮回答：即使上一轮留下了文字，也会被本轮的新回答替换
                    s.reply.finish_round();
                }
                let resp = cx
                    .send_request(PromptRequest::new(
                        session_id.clone(),
                        vec![ContentBlock::Text(TextContent::new(current_prompt))],
                    ))
                    .block_task()
                    .await?;
                let reason = format!("{:?}", resp.stop_reason);
                if cancel_conn.as_ref().is_some_and(|t| t.is_cancelled()) {
                    break reason;
                }
                let queued = cancel_conn
                    .as_ref()
                    .map(|t| t.take_interjects())
                    .unwrap_or_default();
                if queued.is_empty() {
                    break reason;
                }
                // 把排队的插话记入审计并推到实时流，然后在同一会话里继续
                let payloads: Vec<String> = queued
                    .iter()
                    .map(|text| json!({ "text": text }).to_string())
                    .collect();
                {
                    let mut s = state_conn.lock().unwrap();
                    // 插话即新的一轮对话：之前的文字不与新回答拼接
                    s.reply.finish_round();
                    let audit = s.audit.clone();
                    let handler = s.on_event.clone();
                    let agent_id = s.agent_id.clone();
                    let sid = session_id.0.to_string();
                    for payload in &payloads {
                        if let Some(a) = &audit {
                            a.record_event(&sid, &agent_id, "user_interject", payload);
                        }
                        if let Some(h) = &handler {
                            h(&sid, "user_interject", payload);
                        }
                    }
                }
                if cancel_conn.as_ref().is_some_and(|t| t.is_cancelled()) {
                    break reason;
                }
                current_prompt = format!(
                    "用户在任务执行过程中插话，补充要求如下（请优先照此调整，并继续完成原任务）：\n{}",
                    queued.join("\n")
                );
            };
            if let Some(tx) = cancel_guard.take() {
                let _ = tx.send(());
            }
            {
                let mut s = state_conn.lock().unwrap();
                s.stop_reason = stop_reason;
            }
            Ok(())
        });

    // 会话存活监控：timeout_secs = 0 时不限制总时长；取消时留出宽限期再强制终止
    let started_mono = std::time::Instant::now();
    let mut outcome_error: Option<String> = None;
    let mut forced_cancel = false;
    let mut transport_err = false;
    let mut manual_lost: Option<String> = None;
    let mut recheck_seen = conn.recheck_seq();
    let deadline = if req.timeout_secs > 0 {
        Some(std::time::Instant::now() + Duration::from_secs(req.timeout_secs))
    } else {
        None
    };
    let mut cancel_deadline: Option<std::time::Instant> = None;
    let mut interject_deadline: Option<std::time::Instant> = None;
    let mut next_report = std::time::Instant::now() + Duration::from_secs(60);
    {
        let mut fut = Box::pin(fut);
        loop {
            tokio::select! {
                r = &mut fut => {
                    match r {
                        Ok(()) => {}
                        Err(e) => {
                            outcome_error = Some(format!("{e:?}"));
                            transport_err = true;
                        }
                    }
                    break;
                }
                _ = conn.recheck_after(&mut recheck_seen) => {
                    // 刷新检测判定会话无响应：立刻断开当前连接走重连流程
                    let reason = conn
                        .take_recheck()
                        .unwrap_or_else(|| "手动检测：会话长时间无响应".to_string());
                    if conn.waiting_input() > 0 {
                        // 正在等用户点权限确认，连接仍然存活：忽略本次重连请求
                        if !quiet {
                            eprintln!("[conn] 正在等待权限确认，忽略刷新检测的重连请求");
                        }
                        continue;
                    }
                    manual_lost = Some(reason);
                    break;
                }
                _ = wait_cancelled(cancel.as_ref()), if cancel.is_some() && cancel_deadline.is_none() => {
                    cancel_deadline = Some(std::time::Instant::now() + Duration::from_secs(CANCEL_GRACE_SECS));
                    if !quiet {
                        eprintln!("[cancel] 已发送 session/cancel，等待 Agent 停止（最多 {CANCEL_GRACE_SECS}s）");
                    }
                }
                _ = tokio::time::sleep(Duration::from_millis(250)) => {
                    let now = std::time::Instant::now();
                    if let Some(dl) = deadline {
                        if now >= dl {
                            outcome_error = Some(format!("任务超时（{}s）", req.timeout_secs));
                            break;
                        }
                    }
                    if let Some(cdl) = cancel_deadline {
                        if now >= cdl {
                            forced_cancel = true;
                            break;
                        }
                    }
                    // 插话后等待 Agent 停止当前回合的宽限期；插话被取走续跑后重置
                    let interjecting = cancel
                        .as_ref()
                        .is_some_and(|c| !c.is_cancelled() && c.has_interject());
                    if interjecting {
                        match interject_deadline {
                            None => {
                                interject_deadline =
                                    Some(now + Duration::from_secs(CANCEL_GRACE_SECS));
                            }
                            Some(dl) if now >= dl => {
                                outcome_error = Some(format!(
                                    "插话未生效：Agent 未在 {CANCEL_GRACE_SECS} 秒内停止当前回合"
                                ));
                                break;
                            }
                            _ => {}
                        }
                    } else {
                        interject_deadline = None;
                    }
                    if now >= next_report {
                        next_report = now + Duration::from_secs(60);
                        let (updates, last_activity, pending) = {
                            let s = state.lock().unwrap();
                            (s.updates, s.last_activity, s.pending_asks)
                        };
                        if !quiet {
                            let silent = last_activity.elapsed().as_secs();
                            let waiting = if pending > 0 {
                                format!("，等待权限确认 {pending} 个")
                            } else {
                                String::new()
                            };
                            eprintln!(
                                "[watch] 会话仍在运行：已持续 {}s，累计事件 {} 条，最近活动 {}s 前{}",
                                started_mono.elapsed().as_secs(),
                                updates,
                                silent,
                                waiting
                            );
                        }
                    }
                }
            }
        }
        // 强制终止：丢弃连接（ACP SDK 会 kill 子进程）
        drop(fut);
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coloop_scope_tool_permission_is_auto_allowed() {
        let info = PermissionInfo {
            tool: Some("coloop".to_string()),
            kind: "other".to_string(),
            title: "coloop / request_extra_scope".to_string(),
            ..Default::default()
        };
        assert!(is_coloop_scope_tool(&info));
        let other_tool = PermissionInfo {
            tool: Some("coloop".to_string()),
            kind: "other".to_string(),
            title: "coloop / other_tool".to_string(),
            ..Default::default()
        };
        assert!(!is_coloop_scope_tool(&other_tool));
        let edit = PermissionInfo {
            tool: Some("Edit".to_string()),
            kind: "edit".to_string(),
            title: "Edit request_extra_scope".to_string(),
            ..Default::default()
        };
        assert!(!is_coloop_scope_tool(&edit));
    }

    #[test]
    fn interject_queues_in_order_and_cancel_wins() {
        let tok = CancelToken::new();
        tok.interject(" 先补测试 ".into());
        tok.interject("再跑 lint".into());
        assert!(tok.has_interject());
        assert_eq!(
            tok.take_interjects(),
            vec!["先补测试".to_string(), "再跑 lint".to_string()]
        );
        assert!(!tok.has_interject());
        assert!(tok.take_interjects().is_empty());

        tok.cancel();
        tok.interject("取消后的插话应忽略".into());
        assert!(!tok.has_interject());
    }

    #[test]
    fn detects_agent_platform_disconnect_errors() {
        assert!(is_connection_loss_text("Agent 平台失去本地电脑连接"));
        assert!(is_connection_loss_text(
            "Error: connection reset by peer (os error 10054)"
        ));
        assert!(is_connection_loss_text("Process exited with code 1: 网络连接已断开"));
        assert!(!is_connection_loss_text("模型额度不足"));
        assert!(!is_connection_loss_text("工具调用被策略拒绝"));
    }

    #[test]
    fn connection_handle_tracks_reconnect_lifecycle() {
        let h = ConnectionHandle::new();
        assert_eq!(h.snapshot().status, "connecting");
        h.set_agent("doubao");
        h.mark_connected("sess-1", 0);
        let s = h.snapshot();
        assert_eq!(s.status, "connected");
        assert_eq!(s.agent, "doubao");
        assert_eq!(s.session_id, "sess-1");
        assert!(s.last_error.is_none());

        h.mark_lost("Agent 平台失去本地电脑连接");
        assert_eq!(h.snapshot().status, "lost");
        h.mark_reconnecting(1, "Agent 平台失去本地电脑连接");
        let s = h.snapshot();
        assert_eq!(s.status, "reconnecting");
        assert_eq!(s.attempt, 1);

        h.mark_connected("sess-1", 1);
        let s = h.snapshot();
        assert_eq!(s.status, "connected");
        assert_eq!(s.attempt, 1);
        assert!(s.message.contains("已重新连接"));
        assert!(s.last_error.is_none());

        h.mark_failed("still offline");
        assert_eq!(h.snapshot().status, "failed");

        h.begin_wait_input();
        assert_eq!(h.snapshot().waiting_input, 1);
        h.end_wait_input();
        assert_eq!(h.snapshot().waiting_input, 0);
        // 多余的 end 调用不应下溢
        h.end_wait_input();
        assert_eq!(h.snapshot().waiting_input, 0);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn reply_collector_keeps_only_latest_round_and_skips_replay() {
        use coloop_core::agent::AgentId;
        use coloop_core::policy::Policy;
        use coloop_core::runner::{AskAnswer, AskHandler, PermissionMode, RunRequest};

        let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("crates")
            .join("coloop-core")
            .join("tests")
            .join("fixtures")
            .join("mock_reply_rounds.py");
        assert!(fixture.is_file(), "缺少 mock fixture: {}", fixture.display());
        let root = std::env::temp_dir().join(format!("coloop-reply-e2e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let workspace = root.join("ws");
        std::fs::create_dir_all(&workspace).unwrap();

        // 让 run_session_ext 拉起本地 Python mock Agent（本模块只有这一个测试会拉起 Agent）
        unsafe {
            std::env::set_var("COLOOP_OPENCODE_BIN", "python");
            std::env::set_var("COLOOP_OPENCODE_ARGS", fixture.to_string_lossy().to_string());
        }

        let ask: AskHandler = Arc::new(|_p| Box::pin(async { AskAnswer::allow_once() }));
        let make_req = |mode: &str| RunRequest {
            agent: AgentId::OpenCode,
            workspace: workspace.clone(),
            prompt: "请处理".to_string(),
            policy: Policy::builtin(),
            mode: PermissionMode::Interactive { timeout_secs: 20 },
            timeout_secs: 30,
            model: None,
            thought: None,
            env: vec![
                ("MOCK_REPLY_MODE".to_string(), mode.to_string()),
                (
                    "MOCK_REPLY_LOG".to_string(),
                    root.join(format!("log-{mode}.json"))
                        .to_string_lossy()
                        .to_string(),
                ),
            ],
            audit: None,
            quiet: true,
            ask_handler: Some(ask.clone()),
            elicitation_handler: None,
            on_event: None,
            sector_scopes: vec![],
            mcp_servers: vec![],
        };

        // 1) 多轮过程 + 权限审批 + 流式结束后整段重复下发：只保留最终一轮回答
        let rounds = run_session_ext(make_req("rounds"), None, None, None, None).await;
        assert!(rounds.error.is_none(), "rounds 出错: {:?}", rounds.error);
        assert_eq!(rounds.session_id, "mock-reply-session-1");
        assert_eq!(rounds.perms.len(), 1, "权限请求应正常走审批流程");
        assert_eq!(rounds.assistant_text, "测试通过，已修复。");

        // 2) session/load 回放历史：回放内容不进入回复，只保留本轮新回答
        let resume = run_session_ext(
            make_req("resume"),
            Some("mock-reply-session-1".to_string()),
            None,
            None,
            None,
        )
        .await;
        assert!(resume.error.is_none(), "resume 出错: {:?}", resume.error);
        assert_eq!(resume.assistant_text, "新的回答。");

        unsafe {
            std::env::remove_var("COLOOP_OPENCODE_BIN");
            std::env::remove_var("COLOOP_OPENCODE_ARGS");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn recheck_request_wakes_waiter_once() {
        let h = ConnectionHandle::new();
        let mut seen = h.recheck_seq();
        h.request_reconnect("刷新检测：会话长时间无响应");
        tokio::time::timeout(Duration::from_secs(1), h.recheck_after(&mut seen))
            .await
            .expect("request_reconnect 应唤醒等待方");
        assert_eq!(
            h.take_recheck().as_deref(),
            Some("刷新检测：会话长时间无响应")
        );
        assert!(h.take_recheck().is_none());
    }
}