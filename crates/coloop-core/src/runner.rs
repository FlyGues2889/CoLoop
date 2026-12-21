//! ACP 会话执行器：握手、建会话、下发任务、权限裁决、审计记录。
//!
//! 注意：`session/request_permission` 用 `UntypedMessage` 手动解析，兼容两种形状：
//! - ACP v1 标准：`params.toolCall`（OpenCode）
//! - WorkBuddy Code 实际发送：`params.subject.toolCall` 且无 `locations`（路径在 `rawInput.file_path`）

use crate::agent::AgentId;
use crate::audit::{AuditStore, VerdictRow};
use crate::integrations::new_session_with_fallback;
use crate::knowledge::is_prompt_file;
use crate::policy::{
    dangerous_reason, evaluate, is_tool_file, path_in_scope, rel_to_workspace, PermissionInfo,
    Policy,
};
use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    ContentBlock, ElicitationCapabilities, ElicitationFormCapabilities,
    ElicitationUrlCapabilities, InitializeRequest, McpServer, PromptRequest, SessionNotification,
    SessionUpdate, TextContent,
};
use agent_client_protocol::{AcpAgent, AcpAgentConfig, Agent, UntypedMessage};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionMode {
    /// 自检模式：所有权限请求一律拒绝（不执行任何工具）
    RejectAll,
    /// 正常模式：命中策略自动裁决，未命中挂起等人工输入，超时自动拒绝
    Interactive { timeout_secs: u64 },
}

/// 权限确认的默认超时（秒）
pub use crate::memory::DEFAULT_ASK_TIMEOUT_SECS;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PermRecord {
    pub tool: Option<String>,
    pub kind: String,
    pub title: String,
    pub paths: Vec<String>,
    pub command: Option<String>,
    pub decision: String,
    pub reason: String,
}

/// 交给外部（如 Tauri 前端）确认的权限提示
#[derive(Debug, Clone)]
pub struct AskPrompt {
    pub tool: Option<String>,
    pub kind: String,
    pub title: String,
    pub paths: Vec<String>,
    pub command: Option<String>,
    pub timeout_secs: u64,
    /// 高危操作：批量放行不覆盖，必须逐次确认
    pub dangerous: bool,
    pub danger_reason: Option<String>,
}
/// 人工对权限请求的回答
#[derive(Debug, Clone, Default)]
pub struct AskAnswer {
    pub allow: bool,
    /// 批量放行：本会话内后续请求全部放行（高危操作仍会询问）
    pub remember: bool,
    pub reason: String,
}
impl AskAnswer {
    pub fn allow_once() -> Self {
        Self {
            allow: true,
            remember: false,
            reason: "人工确认放行".to_string(),
        }
    }
    pub fn allow_always() -> Self {
        Self {
            allow: true,
            remember: true,
            reason: "人工批量放行（本会话内全部允许，高危操作仍需审批）".to_string(),
        }
    }
    pub fn deny(reason: impl Into<String>) -> Self {
        Self {
            allow: false,
            remember: false,
            reason: reason.into(),
        }
    }
}

pub type AskHandler = Arc<
    dyn Fn(AskPrompt) -> Pin<Box<dyn Future<Output = AskAnswer> + Send>> + Send + Sync,
>;

/// 会话事件回调：`(session_id, kind, payload_json)`，用于把执行过程实时推给外部（前端）
pub type EventHandler = Arc<dyn Fn(&str, &str, &str) + Send + Sync>;

#[derive(Clone)]
pub struct RunRequest {
    pub agent: AgentId,
    pub workspace: PathBuf,
    pub prompt: String,
    pub policy: Policy,
    pub mode: PermissionMode,
    /// 任务整体超时（秒）；0 = 不限制总时长，只持续监控会话是否仍在运行
    pub timeout_secs: u64,
    pub model: Option<String>,
    /// 思考强度：(配置项 id, 取值)
    pub thought: Option<(String, String)>,
    pub env: Vec<(String, String)>,
    pub audit: Option<Arc<AuditStore>>,
    pub quiet: bool,
    pub ask_handler: Option<AskHandler>,
    /// 实时事件回调：每条会话通知 / 权限裁决都会回调一次
    pub on_event: Option<EventHandler>,
    /// 板块沙箱：非空时，工具请求的相对路径必须落在这些板块目录之一内（"." = 根目录直属文件）
    pub sector_scopes: Vec<String>,
    /// 项目白名单启用的 MCP 服务；自检模式不注入
    pub mcp_servers: Vec<McpServer>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunOutcome {
    pub session_id: String,
    pub stop_reason: String,
    pub assistant_text: String,
    pub perms: Vec<PermRecord>,
    pub updates: usize,
    pub started_at: String,
    pub ended_at: String,
    pub error: Option<String>,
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
    audit: Option<Arc<AuditStore>>,
    on_event: Option<EventHandler>,
    sector_scopes: Vec<String>,
    /// 会话内已批量放行：后续请求全部放行，高危操作除外
    allow_all: bool,
    /// 最近一次会话活动（通知 / 权限请求 / 权限应答）
    last_activity: std::time::Instant,
    /// 正在等待人工确认的权限请求数
    pending_asks: usize,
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
    // 兜底：按 optionId 文本匹配（如 allow-once / reject-once）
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

fn ask_human_interactive(rec: &PermRecord, timeout_secs: u64) -> (bool, String) {
    use std::io::Write;
    eprintln!("\n[CoLoop] 权限请求待确认：");
    eprintln!(
        "  工具: {} / 类别: {}",
        rec.tool.clone().unwrap_or_else(|| "-".into()),
        rec.kind
    );
    if !rec.title.is_empty() {
        eprintln!("  标题: {}", rec.title);
    }
    if !rec.paths.is_empty() {
        eprintln!("  路径: {}", rec.paths.join(", "));
    }
    if let Some(c) = &rec.command {
        eprintln!("  命令: {c}");
    }
    eprint!("  允许本次执行? [y/N] ({timeout_secs}s 超时自动拒绝): ");
    let _ = std::io::stderr().flush();

    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line).is_ok() {
            let _ = tx.send(line);
        }
    });
    match rx.recv_timeout(Duration::from_secs(timeout_secs)) {
        Ok(line) => {
            let a = line.trim().to_ascii_lowercase();
            if a == "y" || a == "yes" {
                (true, "人工确认放行".to_string())
            } else {
                (false, "人工拒绝".to_string())
            }
        }
        Err(_) => (false, format!("{timeout_secs} 秒无响应，自动拒绝")),
    }
}

pub async fn run_session(req: RunRequest) -> RunOutcome {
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
    let mcp_servers = if req.mode == PermissionMode::RejectAll {
        Vec::new()
    } else {
        req.mcp_servers.clone()
    };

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
                    // 会话内批量放行：全部放行，高危操作仍要人工确认
                    if decision == "ask" && s.allow_all && danger.is_none() {
                        decision = "allow".to_string();
                        reason = "批量放行（本会话内全部允许）".to_string();
                    }
                    // 板块沙箱：路径超出所选板块范围 → 直接拒绝（策略不能放开板块外）；
                    // 任务书引用的知识库文件例外，否则 Agent 读不到规范
                    if !s.sector_scopes.is_empty() && !info.rel_paths.is_empty() {
                        let outside = info.rel_paths.iter().any(|rp| {
                            !is_prompt_file(rp)
                                && !is_tool_file(rp)
                                && !s.sector_scopes.iter().any(|sc| path_in_scope(sc, rp))
                        });
                        if outside {
                            decision = "deny".to_string();
                            reason = format!("超出板块范围（沙箱收窄到 {}）", s.sector_scopes.join("、"));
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
                            let (ok, why) = ask_human_interactive(&rec, timeout_secs);
                            if ok {
                                AskAnswer {
                                    allow: true,
                                    remember: false,
                                    reason: why,
                                }
                            } else {
                                AskAnswer::deny(why)
                            }
                        };
                        {
                            let mut s = st_perm.lock().unwrap();
                            s.pending_asks = s.pending_asks.saturating_sub(1);
                            s.last_activity = std::time::Instant::now();
                        }
                        decision = if ans.allow { "allow".to_string() } else { "deny".to_string() };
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
            init_req.client_info = Some(agent_client_protocol::v1::schema::Implementation::new("CoLoop", "0.1.0"));
            init_req.client_capabilities.elicitation = Some(
                ElicitationCapabilities::new()
                    .form(ElicitationFormCapabilities::new())
                    .url(ElicitationUrlCapabilities::new()),
            );
            cx.send_request(init_req).block_task().await?;

            let (sess, mcp_fallback) = new_session_with_fallback(
                ws_conn.clone(),
                mcp_servers,
                |r| {
                    let cx = cx.clone();
                    async move { cx.send_request(r).block_task().await }
                },
            )
            .await?;
            if mcp_fallback && !quiet {
                eprintln!("[mcp] 带 MCP 创建会话失败，已改为空列表重试一次");
            }
            {
                let mut s = state_conn.lock().unwrap();
                s.session_id = sess.session_id.0.to_string();
            }

            if let Some(m) = &model {
                let raw = UntypedMessage::new(
                    "session/set_config_option",
                    json!({
                        "sessionId": sess.session_id.0,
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

            // 思考强度：按任务的配置项 id 回传（不同 Agent 的 id 不同，如 thought_level）
            if let Some((cfg_id, value)) = &thought {
                let raw = UntypedMessage::new(
                    "session/set_config_option",
                    json!({
                        "sessionId": sess.session_id.0,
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

            let resp = cx
                .send_request(PromptRequest::new(
                    sess.session_id.clone(),
                    vec![ContentBlock::Text(TextContent::new(prompt.clone()))],
                ))
                .block_task()
                .await?;
            {
                let mut s = state_conn.lock().unwrap();
                s.stop_reason = format!("{:?}", resp.stop_reason);
            }
            Ok(())
        });

    // 会话存活监控：timeout_secs = 0 时不限制总时长，只要连接尚未结束就认为会话仍在运行
    // （任务耗时长不应被粗暴判失败；进程异常退出时 fut 会立即返回错误）。
    let started_mono = std::time::Instant::now();
    let mut outcome_error: Option<String> = None;
    if req.timeout_secs == 0 {
        let mut fut = Box::pin(fut);
        let mut next_report = std::time::Instant::now() + Duration::from_secs(60);
        loop {
            tokio::select! {
                r = &mut fut => {
                    match r {
                        Ok(()) => {}
                        Err(e) => outcome_error = Some(format!("{e:?}")),
                    }
                    break;
                }
                _ = tokio::time::sleep(Duration::from_secs(5)) => {
                    let (updates, last_activity, pending) = {
                        let s = state.lock().unwrap();
                        (s.updates, s.last_activity, s.pending_asks)
                    };
                    if std::time::Instant::now() >= next_report {
                        next_report = std::time::Instant::now() + Duration::from_secs(60);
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
    } else {
        let res = tokio::time::timeout(Duration::from_secs(req.timeout_secs), fut).await;
        match res {
            Ok(Ok(())) => {}
            Ok(Err(e)) => outcome_error = Some(format!("{e:?}")),
            Err(_) => outcome_error = Some(format!("任务超时（{}s）", req.timeout_secs)),
        }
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
    outcome.error = outcome_error;
    outcome
}
