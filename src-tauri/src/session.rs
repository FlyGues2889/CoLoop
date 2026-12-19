//! 可取消、可续聊的 ACP 会话执行器。
//!
//! 与 coloop-core 的 `run_session` 行为一致（握手、权限裁决、审计、事件推送），额外支持：
//! - cancel：向 Agent 发送 `session/cancel`，宽限期（10s）后仍未停止则丢弃连接并终止子进程；
//! - resume：用 `session/load` 载入已有会话，在原上下文里继续对话。

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    CancelNotification, ContentBlock, ElicitationCapabilities, ElicitationFormCapabilities,
    ElicitationUrlCapabilities, InitializeRequest, LoadSessionRequest, NewSessionRequest,
    PromptRequest, SessionId, SessionNotification, SessionUpdate, TextContent,
};
use agent_client_protocol::{AcpAgent, AcpAgentConfig, Agent, UntypedMessage};
use coloop_core::audit::VerdictRow;
use coloop_core::knowledge::is_prompt_file;
use coloop_core::policy::{
    dangerous_reason, evaluate, path_in_scope, rel_to_workspace, PermissionInfo, Policy,
};
use coloop_core::runner::{
    AskAnswer, AskPrompt, EventHandler, PermRecord, PermissionMode, RunOutcome, RunRequest,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// 发出 `session/cancel` 后等待 Agent 自行收尾的宽限期（秒），超时则强制终止
pub const CANCEL_GRACE_SECS: u64 = 10;

#[derive(Default)]
struct CancelInner {
    flag: AtomicBool,
    notify: tokio::sync::Notify,
}

/// 取消令牌：同一任务在运行期间持有，`cancel()` 可重复调用
#[derive(Clone, Default)]
pub struct CancelToken {
    inner: Arc<CancelInner>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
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
}

async fn wait_cancelled(tok: Option<&CancelToken>) {
    match tok {
        Some(t) => t.cancelled().await,
        None => std::future::pending::<()>().await,
    }
}

struct State {
    agent_id: String,
    policy: Policy,
    mode: PermissionMode,
    session_id: String,
    assistant_text: String,
    perms: Vec<PermRecord>,
    updates: usize,
    stop_reason: String,
    audit: Option<Arc<coloop_core::audit::AuditStore>>,
    on_event: Option<EventHandler>,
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

/// 执行一次会话：`resume` 为 None 时新建会话，为 Some(session_id) 时用 `session/load` 续聊。
pub async fn run_session_ext(
    req: RunRequest,
    resume: Option<String>,
    cancel: Option<CancelToken>,
) -> RunOutcome {
    let started_at = chrono::Utc::now().to_rfc3339();
    let state = Arc::new(Mutex::new(State {
        agent_id: req.agent.id().to_string(),
        policy: req.policy.clone(),
        mode: req.mode,
        session_id: String::new(),
        assistant_text: String::new(),
        perms: vec![],
        updates: 0,
        stop_reason: String::new(),
        audit: req.audit.clone(),
        on_event: req.on_event.clone(),
        sector_scopes: req.sector_scopes.clone(),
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
    let prompt = req.prompt.clone();
    let model = req.model.clone();
    let thought = req.thought.clone();
    let quiet = req.quiet;
    let ask_handler = req.ask_handler.clone();
    let agent_label = req.agent.display().to_string();
    let cancel_conn = cancel.clone();

    let fut = agent_client_protocol::Client
        .v1()
        .on_receive_notification(
            async move |n: SessionNotification, _cx| {
                let (sid, ag, kind, payload, audit, handler) = {
                    let mut s = st_notif.lock().unwrap();
                    s.updates += 1;
                    s.last_activity = std::time::Instant::now();
                    let upd = &n.update;
                    if s.session_id.is_empty() {
                        s.session_id = n.session_id.0.to_string();
                    }
                    match upd {
                        SessionUpdate::AgentMessageChunk(chunk) => {
                            if let ContentBlock::Text(t) = &chunk.content {
                                s.assistant_text.push_str(&t.text);
                            }
                        }
                        SessionUpdate::ToolCall(tc) => {
                            if !quiet {
                                let title = tc.title.replace('\n', " ");
                                let title: String = title.chars().take(80).collect();
                                eprintln!("[tool] {} {:?}", title, tc.kind);
                            }
                        }
                        _ => {}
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
                    )
                };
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
        .on_receive_request(
            async move |rq: UntypedMessage, responder, _cx| {
                let info = parse_perm(&rq.params, &ws_perm);
                let danger = dangerous_reason(&info);

                // 1) 取裁决（锁内）
                let (mut decision, mut reason, mode, audit, sid, ag) = {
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
                    if !s.sector_scopes.is_empty() && !info.rel_paths.is_empty() {
                        let outside = info.rel_paths.iter().any(|rp| {
                            !is_prompt_file(rp)
                                && !s.sector_scopes.iter().any(|sc| path_in_scope(sc, rp))
                        });
                        if outside {
                            decision = "deny".to_string();
                            reason = format!(
                                "超出板块范围（沙箱收窄到 {}）",
                                s.sector_scopes.join("、")
                            );
                        }
                    }
                    (
                        decision,
                        reason,
                        mode,
                        s.audit.clone(),
                        s.session_id.clone(),
                        s.agent_id.clone(),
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
                        let ans = if let Some(handler) = &ask_handler {
                            let p = AskPrompt {
                                tool: rec.tool.clone(),
                                kind: rec.kind.clone(),
                                title: rec.title.clone(),
                                paths: rec.paths.clone(),
                                command: rec.command.clone(),
                                timeout_secs,
                                dangerous: danger.is_some(),
                                danger_reason: danger.clone(),
                            };
                            handler(p).await
                        } else {
                            AskAnswer::deny("没有可用的权限确认通道")
                        };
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
                        reason = ans.reason;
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
            init_req.client_capabilities.elicitation = Some(
                ElicitationCapabilities::new()
                    .form(ElicitationFormCapabilities::new())
                    .url(ElicitationUrlCapabilities::new()),
            );
            let init_resp = cx.send_request(init_req).block_task().await?;

            let session_id: SessionId = if let Some(prev) = &resume {
                if !init_resp.agent_capabilities.load_session {
                    state_conn.lock().unwrap().fatal = Some(format!(
                        "{agent_label} 不支持恢复历史会话（未声明 session/load 能力），请改用「重新派发」"
                    ));
                    return Ok(());
                }
                match cx
                    .send_request(LoadSessionRequest::new(
                        SessionId::new(prev.clone()),
                        ws_conn.clone(),
                    ))
                    .block_task()
                    .await
                {
                    Ok(_) => {}
                    Err(e) => {
                        state_conn.lock().unwrap().fatal =
                            Some(format!("{agent_label} 载入历史会话失败：{e:?}"));
                        return Ok(());
                    }
                }
                SessionId::new(prev.clone())
            } else {
                match cx
                    .send_request(NewSessionRequest::new(ws_conn.clone()))
                    .block_task()
                    .await
                {
                    Ok(sess) => sess.session_id,
                    Err(e) => {
                        state_conn.lock().unwrap().fatal =
                            Some(format!("{agent_label} 创建会话失败：{e:?}"));
                        return Ok(());
                    }
                }
            };
            {
                let mut s = state_conn.lock().unwrap();
                s.session_id = session_id.0.to_string();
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

            // 取消监听：收到取消令牌后向 Agent 发送 session/cancel，prompt 结束后自动退出
            let mut cancel_guard: Option<tokio::sync::oneshot::Sender<()>> = None;
            if let Some(tok) = cancel_conn.clone() {
                let cx_cancel = cx.clone();
                let sid_cancel = session_id.clone();
                let (tx, rx) = tokio::sync::oneshot::channel::<()>();
                cancel_guard = Some(tx);
                tokio::spawn(async move {
                    tokio::select! {
                        _ = tok.cancelled() => {
                            let _ = cx_cancel.send_notification(CancelNotification::new(sid_cancel));
                        }
                        _ = rx => {}
                    }
                });
            }

            let resp = cx
                .send_request(PromptRequest::new(
                    session_id.clone(),
                    vec![ContentBlock::Text(TextContent::new(prompt.clone()))],
                ))
                .block_task()
                .await;
            if let Some(tx) = cancel_guard.take() {
                let _ = tx.send(());
            }
            let resp = resp?;
            {
                let mut s = state_conn.lock().unwrap();
                s.stop_reason = format!("{:?}", resp.stop_reason);
            }
            Ok(())
        });

    // 会话存活监控：timeout_secs = 0 时不限制总时长；取消时留出宽限期再强制终止
    let started_mono = std::time::Instant::now();
    let mut outcome_error: Option<String> = None;
    let mut forced_cancel = false;
    let deadline = if req.timeout_secs > 0 {
        Some(std::time::Instant::now() + Duration::from_secs(req.timeout_secs))
    } else {
        None
    };
    let mut cancel_deadline: Option<std::time::Instant> = None;
    let mut next_report = std::time::Instant::now() + Duration::from_secs(60);
    {
        let mut fut = Box::pin(fut);
        loop {
            tokio::select! {
                r = &mut fut => {
                    match r {
                        Ok(()) => {}
                        Err(e) => outcome_error = Some(format!("{e:?}")),
                    }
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
            assistant_text: s.assistant_text.clone(),
            perms: s.perms.clone(),
            updates: s.updates,
            started_at,
            ended_at,
            error: None,
        }
    };
    let fatal = state.lock().unwrap().fatal.clone();
    if let Some(f) = fatal {
        outcome_error = Some(f);
    }
    let user_cancelled = cancel.as_ref().is_some_and(|c| c.is_cancelled());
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
    }
    outcome.error = outcome_error;
    outcome
}