//! ACP 会话执行器：握手、建会话、下发任务、权限裁决、结构化提问、审计记录。
//!
//! 注意：agent → client 的请求统一用 `UntypedMessage` 按 `rq.method` 分流：
//! - `session/request_permission`：兼容 ACP v1 标准 `params.toolCall`（OpenCode）与
//!   WorkBuddy Code 实际发送的 `params.subject.toolCall` 且无 `locations`（路径在 `rawInput.file_path`）
//! - `elicitation/create`：交给 `crate::elicitation` 解析校验，挂起等待人工回答
//! - 其他未知方法：返回 JSON-RPC `-32601` 方法不存在

use crate::agent::AgentId;
use crate::audit::{AuditStore, VerdictRow};
use crate::elicitation::{
    next_elicitation_id, response_accept, response_cancel, response_decline, summarize_message,
    validate_content, ElicitationFormSpec, ElicitationRequest, ElicitationScopeInfo,
    ElicitationUrlSpec,
};
use crate::integrations::new_session_with_fallback;
use crate::knowledge::is_prompt_file;
use crate::policy::{
    dangerous_reason, evaluate, is_tool_file, path_in_scope, rel_to_workspace,
    PermissionInfo, PermissionPreset, Policy,
};
use crate::reply::ReplyTracker;
use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    ClientCapabilities, ContentBlock, ElicitationCapabilities, ElicitationFormCapabilities,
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

pub const PERMISSION_METHOD: &str = "session/request_permission";
pub const ELICITATION_CREATE_METHOD: &str = "elicitation/create";

/// agent → client 请求按 method 分流
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestRoute {
    Permission,
    Elicitation,
    Unknown,
}

pub fn route_request_method(method: &str) -> RequestRoute {
    match method {
        PERMISSION_METHOD => RequestRoute::Permission,
        ELICITATION_CREATE_METHOD => RequestRoute::Elicitation,
        _ => RequestRoute::Unknown,
    }
}

/// 客户端能力声明（唯一来源）：runner / src-tauri session / models 探测共用。
/// 表单与 URL 两种 elicitation 均已实现，因此声明 form + url。
pub fn client_capabilities() -> ClientCapabilities {
    let mut caps = ClientCapabilities::new();
    caps.elicitation = Some(
        ElicitationCapabilities::new()
            .form(ElicitationFormCapabilities::new())
            .url(ElicitationUrlCapabilities::new()),
    );
    caps
}

/// 把共享的客户端能力声明写入 initialize 请求。
pub fn apply_client_capabilities(req: &mut InitializeRequest) {
    req.client_capabilities = client_capabilities();
}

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
    /// 当前生效的权限预设（前端弹窗展示用）
    pub permission_preset: Option<String>,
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

/// 交给外部（如 Tauri 前端）回答的结构化提问（与权限的 AskPrompt 独立）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElicitationPrompt {
    pub id: String,
    /// `form` / `url` / 未知 mode 原值
    pub mode: String,
    pub message: String,
    pub scope: ElicitationScopeInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub form: Option<ElicitationFormSpec>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<ElicitationUrlSpec>,
    pub timeout_secs: u64,
    /// 原始请求参数（未知 mode / 未知字段时保留）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElicitationAnswerKind {
    Accept,
    Decline,
    Cancel,
}

impl ElicitationAnswerKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Accept => "accept",
            Self::Decline => "decline",
            Self::Cancel => "cancel",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "accept" => Some(Self::Accept),
            "decline" => Some(Self::Decline),
            "cancel" => Some(Self::Cancel),
            _ => None,
        }
    }
}

/// 人工对结构化提问的回答
#[derive(Debug, Clone)]
pub struct ElicitationAnswer {
    pub action: ElicitationAnswerKind,
    /// accept 时用户填写的表单内容（JSON 对象）；url 模式可为 None
    pub content: Option<Value>,
    pub reason: Option<String>,
}

impl ElicitationAnswer {
    pub fn accept(content: Option<Value>) -> Self {
        Self {
            action: ElicitationAnswerKind::Accept,
            content,
            reason: None,
        }
    }

    pub fn decline(reason: impl Into<String>) -> Self {
        Self {
            action: ElicitationAnswerKind::Decline,
            content: None,
            reason: Some(reason.into()),
        }
    }

    pub fn cancel(reason: impl Into<String>) -> Self {
        Self {
            action: ElicitationAnswerKind::Cancel,
            content: None,
            reason: Some(reason.into()),
        }
    }
}

pub type ElicitationHandler = Arc<
    dyn Fn(ElicitationPrompt) -> Pin<Box<dyn Future<Output = ElicitationAnswer> + Send>> + Send + Sync,
>;

/// 处理 `elicitation/create` 请求：解析校验 → 自检/无通道直接 decline → 挂起等待人工回答
/// （超时自动 cancel，绝不自动 accept）→ 校验 content → 记录审计与事件。
///
/// `mark_wait(true/false)` 用于等待期间计入 `pending_asks` 并刷新 `last_activity`。
#[allow(clippy::too_many_arguments)]
pub async fn handle_elicitation_request<F: Fn(bool)>(
    params: &Value,
    session_id: &str,
    agent_id: &str,
    mode: PermissionMode,
    handler: Option<&ElicitationHandler>,
    audit: Option<&Arc<AuditStore>>,
    on_event: Option<&EventHandler>,
    mark_wait: F,
) -> Result<Value, String> {
    let req = ElicitationRequest::parse(params).map_err(|e| format!("提问参数无效：{e}"))?;
    let id = next_elicitation_id();
    let summary = summarize_message(&req.message, 120);

    let early_decline: Option<String> = if !req.is_supported() {
        Some(format!("不支持的提问模式：{}", req.mode))
    } else if mode == PermissionMode::RejectAll {
        Some("自检模式：一律拒绝提问".to_string())
    } else if handler.is_none() {
        Some("当前没有可用的提问交互通道".to_string())
    } else {
        None
    };

    let mut action = "decline";
    let mut reason = early_decline.clone();
    let response: Value;

    if let Some(why) = early_decline {
        response = response_decline();
        reason = Some(why);
    } else {
        let timeout_secs = match mode {
            PermissionMode::Interactive { timeout_secs } => timeout_secs.max(1),
            PermissionMode::RejectAll => DEFAULT_ASK_TIMEOUT_SECS.max(1),
        };
        // pending 事件用于实时面板显示「等待你的回答」，先不写审计，避免与最终记录重复
        if let Some(h) = on_event {
            let pending = json!({
                "id": id,
                "phase": "pending",
                "mode": req.mode,
                "message": summary,
            });
            h(session_id, "elicitation_request", &pending.to_string());
        }
        let prompt = ElicitationPrompt {
            id: id.clone(),
            mode: req.mode.clone(),
            message: req.message.clone(),
            scope: req.scope.clone(),
            form: req.form.clone(),
            url: req.url.clone(),
            timeout_secs,
            raw: req.raw.clone(),
        };
        mark_wait(true);
        let answer = if let Some(handler) = handler {
            match tokio::time::timeout(Duration::from_secs(timeout_secs), handler(prompt)).await {
                Ok(a) => a,
                Err(_) => ElicitationAnswer::cancel(format!(
                    "{timeout_secs} 秒内未回答，已自动取消"
                )),
            }
        } else {
            ElicitationAnswer::decline("当前没有可用的提问交互通道")
        };
        mark_wait(false);

        match answer.action {
            ElicitationAnswerKind::Accept => {
                if let Some(form) = &req.form {
                    let content_val = answer.content.unwrap_or_else(|| json!({}));
                    match validate_content(form, &content_val) {
                        Ok(map) => {
                            response = response_accept(Some(map));
                            action = "accept";
                        }
                        Err(e) => {
                            response = response_decline();
                            action = "decline";
                            reason = Some(format!("回答内容校验失败：{e}"));
                        }
                    }
                } else if req.url.is_some() {
                    // url 模式：打开链接即视为接受；完成与否由 elicitation/complete 通知决定
                    response = response_accept(None);
                    action = "accept";
                } else {
                    response = response_decline();
                    reason = Some("不支持的提问模式".to_string());
                }
            }
            ElicitationAnswerKind::Decline => {
                response = response_decline();
                reason = answer.reason;
            }
            ElicitationAnswerKind::Cancel => {
                response = response_cancel();
                action = "cancel";
                reason = answer.reason;
            }
        }
    }

    // 审计与事件只记录请求摘要与最终 action，绝不记录用户填写的原文值
    let mut payload = json!({
        "id": id,
        "mode": req.mode,
        "message": summary,
        "action": action,
    });
    if let Some(r) = reason.filter(|s| !s.trim().is_empty()) {
        payload["reason"] = json!(r.chars().take(200).collect::<String>());
    }
    let text = payload.to_string();
    if let Some(a) = audit {
        a.record_event(session_id, agent_id, "elicitation_request", &text);
    }
    if let Some(h) = on_event {
        h(session_id, "elicitation_request", &text);
    }
    Ok(response)
}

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
    /// 结构化提问处理回调（与权限确认独立）；None 时自动 decline
    pub elicitation_handler: Option<ElicitationHandler>,
    /// 实时事件回调：每条会话通知 / 权限裁决都会回调一次
    pub on_event: Option<EventHandler>,
    /// 板块沙箱：非空时，工具请求的相对路径必须落在这些板块目录之一内（"." = 根目录直属文件）
    pub sector_scopes: Vec<String>,
    /// 权限预设（默认 `Supervised`）
    pub permission_preset: PermissionPreset,
    /// 项目白名单启用的 MCP 服务；自检模式不注入
    pub mcp_servers: Vec<McpServer>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunOutcome {
    pub session_id: String,
    pub stop_reason: String,
    /// 最新一轮助手回答文本（不拼接此前轮次，不含回放与重复下发）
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
    reply: ReplyTracker,
    perms: Vec<PermRecord>,
    updates: usize,
    stop_reason: String,
    audit: Option<Arc<AuditStore>>,
    on_event: Option<EventHandler>,
    elicitation_handler: Option<ElicitationHandler>,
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
        reply: ReplyTracker::new(),
        perms: vec![],
        updates: 0,
        stop_reason: String::new(),
        audit: req.audit.clone(),
        on_event: req.on_event.clone(),
        elicitation_handler: req.elicitation_handler.clone(),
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
            crate::log_debug!("[wire {:?}] {}", dir, s);
        })
    } else {
        AcpAgent::new(cfg)
    };

    let st_notif = state.clone();
    let st_perm = state.clone();
    let st_complete = state.clone();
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
                                s.reply.push(&t.text);
                            }
                        }
                        SessionUpdate::ToolCall(tc) => {
                            // 新的工具调用意味着上一段文字已经说完，下一段文字属于新一轮回答
                            s.reply.finish_round();
                            if !quiet {
                                let title = tc.title.replace('\n', " ");
                                let title: String = title.chars().take(80).collect();
                                crate::log_debug!("[tool] {} {:?}", title, tc.kind);
                            }
                        }
                        SessionUpdate::UserMessageChunk(_) => {
                            // 新的用户消息（含插话 / 续聊）开启新的一轮回答
                            s.reply.finish_round();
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
        // URL 模式提问完成通知
        .on_receive_notification(
            async move |n: agent_client_protocol::v1::schema::CompleteElicitationNotification, _cx| {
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
                        let res = handle_elicitation_request(
                            &rq.params,
                            &sid,
                            &ag,
                            mode,
                            elicit_handler.as_ref(),
                            audit.as_ref(),
                            on_event.as_ref(),
                            move |on| {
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
                                permission_preset: None,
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
            apply_client_capabilities(&mut init_req);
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
                crate::log_warn!("[mcp] 带 MCP 创建会话失败，已改为空列表重试一次");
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
                            crate::log_debug!("[model] 已切换为 {m}");
                        }
                    }
                    Err(e) => crate::log_warn!("[model] 切换失败: {e:?}"),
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
                            crate::log_debug!("[thought] {cfg_id} = {value}");
                        }
                    }
                    Err(e) => crate::log_warn!("[thought] 设置失败: {e:?}"),
                }
            }

            {
                let mut s = state_conn.lock().unwrap();
                // 新的 prompt 开启新的一轮回答：即使上一轮留下了内容，也会被新回答替换
                s.reply.finish_round();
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
                            crate::log_debug!(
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
            assistant_text: s.reply.latest().to_string(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
    use std::sync::Mutex as StdMutex;

    fn form_params() -> Value {
        json!({
            "mode": "form",
            "message": "请输入你的名字",
            "sessionId": "sess-q",
            "requestedSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "title": "名字", "minLength": 1, "maxLength": 20 },
                    "age": { "type": "integer", "minimum": 1, "maximum": 120 }
                },
                "required": ["name"]
            }
        })
    }

    fn url_params() -> Value {
        json!({
            "mode": "url",
            "message": "请在浏览器完成授权",
            "elicitationId": "el-url-1",
            "url": "https://example.com/authorize"
        })
    }

    fn tmp_db(tag: &str) -> std::path::PathBuf {
        let base = std::env::var_os("CARGO_TARGET_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let p = base.join(format!(
            "coloop-elicit-test-{}-{}-{}.db",
            std::process::id(),
            tag,
            next_elicitation_id().replace('-', "_")
        ));
        let _ = std::fs::remove_file(&p);
        p
    }

    fn accepting_handler(content: Value) -> ElicitationHandler {
        Arc::new(move |_p: ElicitationPrompt| {
            let c = content.clone();
            Box::pin(async move { ElicitationAnswer::accept(Some(c)) })
        })
    }

    #[tokio::test]
    async fn accept_valid_content_returns_accept_and_audits_without_values() {
        let db = tmp_db("accept");
        let audit = Arc::new(AuditStore::open(&db).unwrap());
        let seen: Arc<StdMutex<Vec<(String, String, String)>>> = Arc::new(StdMutex::new(Vec::new()));
        let seen_ev = seen.clone();
        let on_event: EventHandler = Arc::new(move |sid, kind, payload| {
            seen_ev
                .lock()
                .unwrap()
                .push((sid.to_string(), kind.to_string(), payload.to_string()));
        });
        let waits: Arc<StdMutex<Vec<bool>>> = Arc::new(StdMutex::new(Vec::new()));
        let waits_c = waits.clone();
        let handler = accepting_handler(json!({ "name": "秘密回答值", "age": 20 }));
        let resp = handle_elicitation_request(
            &form_params(),
            "sess-q",
            "opencode",
            PermissionMode::Interactive { timeout_secs: 30 },
            Some(&handler),
            Some(&audit),
            Some(&on_event),
            move |on| waits_c.lock().unwrap().push(on),
        )
        .await
        .unwrap();

        assert_eq!(resp["action"], "accept");
        assert_eq!(resp["content"]["name"], "秘密回答值");
        assert_eq!(resp["content"]["age"], 20);
        assert!(resp.get("outcome").is_none());
        assert_eq!(*waits.lock().unwrap(), vec![true, false]);

        // 实时事件：先 pending，再最终带 action
        let evs = seen.lock().unwrap().clone();
        assert!(evs.iter().all(|(sid, kind, _)| sid == "sess-q" && kind == "elicitation_request"));
        assert!(evs[0].2.contains("\"phase\":\"pending\""));
        let last: Value = serde_json::from_str(&evs.last().unwrap().2).unwrap();
        assert_eq!(last["mode"], "form");
        assert_eq!(last["action"], "accept");
        assert_eq!(last["message"], "请输入你的名字");
        // 用户填写的原文值绝不能出现在审计 / 事件里
        assert!(!evs.iter().any(|(_, _, p)| p.contains("秘密回答值")));

        let rows = audit.session_events("sess-q", 50);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, "elicitation_request");
        let payload: Value = serde_json::from_str(&rows[0].payload).unwrap();
        assert_eq!(payload["mode"], "form");
        assert_eq!(payload["action"], "accept");
        assert_eq!(payload["message"], "请输入你的名字");
        assert!(!rows[0].payload.contains("秘密回答值"));

        let _ = std::fs::remove_file(&db);
    }

    #[tokio::test]
    async fn decline_and_cancel_return_matching_protocol_shapes() {
        let decline: ElicitationHandler =
            Arc::new(|_p| Box::pin(async { ElicitationAnswer::decline("用户无法回答") }));
        let resp = handle_elicitation_request(
            &form_params(),
            "s1",
            "ag",
            PermissionMode::Interactive { timeout_secs: 30 },
            Some(&decline),
            None,
            None,
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(resp, json!({ "action": "decline" }));

        let cancel: ElicitationHandler =
            Arc::new(|_p| Box::pin(async { ElicitationAnswer::cancel("用户取消请求") }));
        let resp = handle_elicitation_request(
            &form_params(),
            "s1",
            "ag",
            PermissionMode::Interactive { timeout_secs: 30 },
            Some(&cancel),
            None,
            None,
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(resp, json!({ "action": "cancel" }));
    }

    #[tokio::test]
    async fn reject_all_mode_auto_declines_without_calling_handler() {
        let called = Arc::new(AtomicBool::new(false));
        let called_c = called.clone();
        let handler: ElicitationHandler = Arc::new(move |_p| {
            called_c.store(true, AtomicOrdering::SeqCst);
            Box::pin(async { ElicitationAnswer::accept(Some(json!({ "name": "x" }))) })
        });
        let waits: Arc<StdMutex<Vec<bool>>> = Arc::new(StdMutex::new(Vec::new()));
        let waits_c = waits.clone();
        let resp = handle_elicitation_request(
            &form_params(),
            "s1",
            "ag",
            PermissionMode::RejectAll,
            Some(&handler),
            None,
            None,
            move |on| waits_c.lock().unwrap().push(on),
        )
        .await
        .unwrap();
        assert_eq!(resp, json!({ "action": "decline" }));
        assert!(!called.load(AtomicOrdering::SeqCst), "自检模式不得弹窗或调用 handler");
        assert!(waits.lock().unwrap().is_empty(), "自检模式不得进入等待");
    }

    #[tokio::test]
    async fn no_handler_and_unknown_mode_decline_safely() {
        let resp = handle_elicitation_request(
            &form_params(),
            "s1",
            "ag",
            PermissionMode::Interactive { timeout_secs: 30 },
            None,
            None,
            None,
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(resp, json!({ "action": "decline" }));

        let called = Arc::new(AtomicBool::new(false));
        let called_c = called.clone();
        let handler: ElicitationHandler = Arc::new(move |_p| {
            called_c.store(true, AtomicOrdering::SeqCst);
            Box::pin(async { ElicitationAnswer::accept(None) })
        });
        let unknown = json!({ "mode": "future_mode", "message": "未知模式", "foo": 1 });
        let resp = handle_elicitation_request(
            &unknown,
            "s1",
            "ag",
            PermissionMode::Interactive { timeout_secs: 30 },
            Some(&handler),
            None,
            None,
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(resp, json!({ "action": "decline" }));
        assert!(!called.load(AtomicOrdering::SeqCst));
    }

    #[tokio::test]
    async fn invalid_params_and_invalid_accept_content_fail_safely() {
        // 参数非法 → Err（由调用方转 -32602）
        let err = handle_elicitation_request(
            &json!({ "mode": "url", "message": "m", "elicitationId": "e", "url": "javascript:alert(1)" }),
            "s1",
            "ag",
            PermissionMode::Interactive { timeout_secs: 30 },
            None,
            None,
            None,
            |_| {},
        )
        .await
        .unwrap_err();
        assert!(err.contains("http/https"));

        // accept 但 content 不符合 schema → 降级 decline，不把非法内容发给 Agent
        let handler = accepting_handler(json!({ "name": "x", "age": 999 }));
        let resp = handle_elicitation_request(
            &form_params(),
            "s1",
            "ag",
            PermissionMode::Interactive { timeout_secs: 30 },
            Some(&handler),
            None,
            None,
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(resp, json!({ "action": "decline" }));
    }

    #[tokio::test]
    async fn timeout_auto_cancels_never_accepts() {
        let handler: ElicitationHandler = Arc::new(|_p| {
            Box::pin(async {
                tokio::time::sleep(Duration::from_secs(5)).await;
                ElicitationAnswer::accept(Some(json!({ "name": "late" })))
            })
        });
        let started = std::time::Instant::now();
        let resp = handle_elicitation_request(
            &form_params(),
            "s1",
            "ag",
            PermissionMode::Interactive { timeout_secs: 1 },
            Some(&handler),
            None,
            None,
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(resp, json!({ "action": "cancel" }));
        assert!(started.elapsed() < Duration::from_secs(4));
    }

    #[tokio::test]
    async fn url_mode_accept_returns_accept_without_content() {
        let handler = accepting_handler(json!({ "ignored": true }));
        let resp = handle_elicitation_request(
            &url_params(),
            "s1",
            "ag",
            PermissionMode::Interactive { timeout_secs: 30 },
            Some(&handler),
            None,
            None,
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(resp["action"], "accept");
        assert!(resp.get("content").is_none());
    }

    #[test]
    fn shared_client_capabilities_declare_form_and_url() {
        let caps = client_capabilities();
        let el = caps.elicitation.expect("应声明 elicitation 能力");
        assert!(el.form.is_some());
        assert!(el.url.is_some());
        let mut req = InitializeRequest::new(ProtocolVersion::V1);
        apply_client_capabilities(&mut req);
        assert!(req.client_capabilities.elicitation.is_some());
    }

    #[test]
    fn request_method_routing() {
        assert_eq!(route_request_method("session/request_permission"), RequestRoute::Permission);
        assert_eq!(route_request_method("elicitation/create"), RequestRoute::Elicitation);
        assert_eq!(route_request_method("fs/read_text_file"), RequestRoute::Unknown);
        assert_eq!(route_request_method(""), RequestRoute::Unknown);
    }
}
