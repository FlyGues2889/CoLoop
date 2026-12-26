//! 内置 MCP 服务：把「申请额外修改范围」工具暴露给任务会话里的 Agent。
//!
//! CoLoop 以 `coloop --coloop-mcp` 方式拉起自己作为 stdio MCP 服务进程；
//! 工具调用通过本机 127.0.0.1 控制通道转给桌面端，由桌面端弹出确认弹窗并等待用户决定。

use crate::policy::path_in_scope;
use agent_client_protocol::v1::schema::{EnvVariable, McpServer, McpServerStdio};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 启动内置 MCP stdio 服务的命令行参数
pub const MCP_FLAG: &str = "--coloop-mcp";
/// 注入会话时使用的 MCP 服务名
pub const SERVER_NAME: &str = "coloop";
/// 暴露给 AI 的工具名
pub const TOOL_NAME: &str = "request_extra_scope";
/// 委派子任务工具名
pub const TOOL_NAME_DELEGATE: &str = "delegate_task";

/// 委派入参长度上限
pub const MAX_DELEGATE_TITLE: usize = 60;
pub const MIN_DELEGATE_GOAL: usize = 10;
pub const MAX_DELEGATE_GOAL: usize = 4000;
pub const MAX_DELEGATE_ACCEPTANCE: usize = 8;
pub const MAX_DELEGATE_ACCEPTANCE_ITEM: usize = 200;
pub const MAX_DELEGATE_REASON: usize = 300;
/// 每个父任务名下未归档子任务上限
pub const MAX_DELEGATE_CHILDREN: usize = 5;

pub const ENV_CONTROL_ADDR: &str = "COLOOP_CONTROL_ADDR";
pub const ENV_CONTROL_TOKEN: &str = "COLOOP_CONTROL_TOKEN";
pub const ENV_PROJECT_ROOT: &str = "COLOOP_PROJECT_ROOT";
pub const ENV_TASK_ID: &str = "COLOOP_TASK_ID";
pub const ENV_ASK_TIMEOUT: &str = "COLOOP_ASK_TIMEOUT";

const DEFAULT_TIMEOUT_SECS: u64 = 120;
const MIN_TIMEOUT_SECS: u64 = 5;
/// 宿主（如豆包 CLI）对单次 MCP 工具调用有 60 秒上限，弹窗等待必须短于它，
/// 才能在宿主超时前把“超时已自动拒绝”的明确结果返回给 Agent。
const MAX_TIMEOUT_SECS: u64 = 55;

/// 规范化审批等待秒数：0 使用默认值，并限制在 [5, 55] 秒内
pub fn normalize_timeout_secs(raw: u64) -> u64 {
    let raw = if raw == 0 { DEFAULT_TIMEOUT_SECS } else { raw };
    raw.clamp(MIN_TIMEOUT_SECS, MAX_TIMEOUT_SECS)
}

/// 委派子任务入参（已裁剪、校验通过）
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct DelegateInput {
    pub title: String,
    pub goal: String,
    #[serde(default)]
    pub acceptance: Vec<String>,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub clause_id: Option<String>,
}

/// 范围申请请求（旧格式，缺省 `op` 即 scope）
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScopeRequest {
    pub token: String,
    pub project_root: String,
    pub task_id: String,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub timeout_secs: u64,
}

/// 委派子任务请求
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DelegateControlRequest {
    pub token: String,
    pub project_root: String,
    pub task_id: String,
    #[serde(default)]
    pub delegate: DelegateInput,
}

/// MCP 子进程 → 桌面端控制通道的请求行；按 `op` 区分范围申请与委派。
/// 旧版请求没有 `op` 字段，反序列化时按 scope 处理。
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ScopeControlRequest {
    Scope(ScopeRequest),
    Delegate(DelegateControlRequest),
}

impl<'de> Deserialize<'de> for ScopeControlRequest {
    fn deserialize<D>(d: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let v = Value::deserialize(d)?;
        let op = v.get("op").and_then(|x| x.as_str()).unwrap_or("scope");
        match op {
            "delegate" => Ok(Self::Delegate(
                serde_json::from_value(v).map_err(<D::Error as serde::de::Error>::custom)?,
            )),
            _ => Ok(Self::Scope(
                serde_json::from_value(v).map_err(<D::Error as serde::de::Error>::custom)?,
            )),
        }
    }
}

impl ScopeControlRequest {
    pub fn token(&self) -> &str {
        match self {
            Self::Scope(r) => &r.token,
            Self::Delegate(r) => &r.token,
        }
    }
    pub fn project_root(&self) -> &str {
        match self {
            Self::Scope(r) => &r.project_root,
            Self::Delegate(r) => &r.project_root,
        }
    }
    pub fn task_id(&self) -> &str {
        match self {
            Self::Scope(r) => &r.task_id,
            Self::Delegate(r) => &r.task_id,
        }
    }
    pub fn scope(&self) -> Option<&ScopeRequest> {
        match self {
            Self::Scope(r) => Some(r),
            Self::Delegate(_) => None,
        }
    }
    pub fn delegate(&self) -> Option<&DelegateControlRequest> {
        match self {
            Self::Scope(_) => None,
            Self::Delegate(r) => Some(r),
        }
    }
}

/// 桌面端 → MCP 服务子进程的应答行
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeControlReply {
    pub approved: bool,
    pub message: String,
    #[serde(default)]
    pub scopes: Vec<String>,
}

/// 构造注入到 ACP 会话的 `coloop` MCP 服务定义
pub fn server(
    exe: &Path,
    project_root: &Path,
    task_id: &str,
    control_addr: &str,
    control_token: &str,
    ask_timeout_secs: u64,
) -> McpServer {
    let mut env = vec![
        EnvVariable::new(ENV_CONTROL_ADDR, control_addr),
        EnvVariable::new(ENV_CONTROL_TOKEN, control_token),
        EnvVariable::new(ENV_PROJECT_ROOT, project_root.to_string_lossy().to_string()),
        EnvVariable::new(ENV_TASK_ID, task_id),
        EnvVariable::new(ENV_ASK_TIMEOUT, ask_timeout_secs.to_string()),
    ];
    // 部分 Agent（如豆包 CLI）拉起 MCP 子进程时只传这里列出的环境变量，不继承父进程环境；
    // Windows 缺 SystemRoot 时 Winsock 初始化失败（os error 10106），控制通道连不上、弹窗无法触发
    for key in system_env_keys() {
        if let Ok(v) = std::env::var(key) {
            if !v.trim().is_empty() {
                env.push(EnvVariable::new(*key, v));
            }
        }
    }
    McpServer::Stdio(
        McpServerStdio::new(SERVER_NAME, exe)
            .args(vec![MCP_FLAG.to_string()])
            .env(env),
    )
}

/// 需要透传给 MCP 子进程的系统环境变量
fn system_env_keys() -> &'static [&'static str] {
    if cfg!(windows) {
        &["SystemRoot", "windir", "SystemDrive"]
    } else {
        &[]
    }
}

/// 任务书里的范围说明与申请方式
pub fn prompt_note(scopes: &[String]) -> String {
    let list: Vec<String> = scopes
        .iter()
        .map(|d| {
            if d == "." {
                ".\\（根目录文件）".to_string()
            } else {
                format!("`{d}`")
            }
        })
        .collect();
    format!(
        "注意：当前只允许修改这些范围内的文件：{}；范围外的访问会被拦截。\n\
         如果完成任务确实需要修改范围外的文件，请调用 `{SERVER_NAME}` MCP 服务提供的 `{TOOL_NAME}` 工具申请额外修改范围：paths 传相对工作区根目录的目录或文件路径，reason 说明原因；`.project-os`、`.git`、`.codebuddy` 等受保护路径不能申请。用户批准后这些路径会加入本任务的允许修改范围，再继续修改；审批前不要直接尝试修改范围外的文件。",
        list.join("、")
    )
}

/// 规范化后的范围申请：可提交审批的路径，以及被忽略的路径（含原因）
pub struct ScopeNormalizeResult {
    pub paths: Vec<String>,
    pub rejected: Vec<String>,
}

/// 把 AI 申请的路径规范化为相对工作区的范围项；工作区外路径与受保护目录记入 rejected，不进入申请列表
pub fn normalize_scope_request(workspace: &Path, raw_paths: &[String]) -> ScopeNormalizeResult {
    let mut out: Vec<String> = Vec::new();
    let mut bad: Vec<String> = Vec::new();
    for raw in raw_paths {
        let p = raw.trim();
        if p.is_empty() {
            continue;
        }
        let cleaned = p.replace('\\', "/");
        let rel = if cleaned == "." || cleaned == "./" {
            ".".to_string()
        } else {
            match relative_path(workspace, p) {
                Some(r) => r,
                None => {
                    bad.push(format!("`{p}` 不在工作区内"));
                    continue;
                }
            }
        };
        let rel = rel.trim_start_matches("./").trim_end_matches('/').to_string();
        if rel.is_empty() {
            continue;
        }
        if is_protected_path(&rel) {
            bad.push(format!("`{p}` 属于受保护路径，不能申请修改"));
            continue;
        }
        if !out.iter().any(|x| x.eq_ignore_ascii_case(&rel)) {
            out.push(rel);
        }
    }
    ScopeNormalizeResult {
        paths: out,
        rejected: bad,
    }
}

/// 被忽略的路径说明（受保护路径 / 工作区外路径）
pub fn rejected_note(rejected: &[String]) -> String {
    if rejected.is_empty() {
        String::new()
    } else {
        format!("（以下路径不能申请，已忽略：{}）", rejected.join("；"))
    }
}

/// 弹窗前对一次范围申请的判定
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScopePrecheck {
    /// 没有有效路径（未提供路径，或全部被忽略）
    NothingRequested { message: String, rejected: Vec<String> },
    /// 当前任务没有板块修改范围限制，无需申请
    NoRestriction { message: String, rejected: Vec<String> },
    /// 申请的有效路径都已在允许范围内
    AlreadyInScope { message: String, rejected: Vec<String> },
    /// 存在范围外路径，需要弹窗让用户审批
    NeedsApproval {
        needed: Vec<String>,
        rejected: Vec<String>,
        rejected_note: String,
    },
}

/// 合并规范化、忽略过滤与“已在范围内 / 无限制”判断；只有 `NeedsApproval` 才应弹窗
pub fn precheck_scope_request(
    workspace: &Path,
    current_scopes: &[String],
    raw_paths: &[String],
) -> ScopePrecheck {
    let normalized = normalize_scope_request(workspace, raw_paths);
    let paths = normalized.paths;
    let rejected = normalized.rejected;
    let note = rejected_note(&rejected);
    if paths.is_empty() && rejected.is_empty() {
        return ScopePrecheck::NothingRequested {
            message: "未提供有效的路径（paths 需要相对工作区根目录的目录或文件路径）".to_string(),
            rejected,
        };
    }
    if current_scopes.is_empty() {
        return ScopePrecheck::NoRestriction {
            message: format!(
                "当前任务没有板块修改范围限制，不需要额外申请，可以直接在项目内工作。{note}"
            ),
            rejected,
        };
    }
    if !paths.is_empty() {
        let needed: Vec<String> = paths
            .iter()
            .filter(|p| !already_in_scope(current_scopes, p))
            .cloned()
            .collect();
        if needed.is_empty() {
            return ScopePrecheck::AlreadyInScope {
                message: format!(
                    "申请的路径已在当前允许修改范围内，无需额外申请。当前允许范围：{}。{note}",
                    current_scopes.join("、")
                ),
                rejected,
            };
        }
        return ScopePrecheck::NeedsApproval {
            needed,
            rejected,
            rejected_note: note,
        };
    }
    ScopePrecheck::NothingRequested {
        message: format!("以下路径无法申请，已忽略：{}。", rejected.join("；")),
        rejected,
    }
}

/// 相对工作区路径（保留大小写以便展示）；工作区外返回 None
fn relative_path(workspace: &Path, raw: &str) -> Option<String> {
    let ws = crate::policy::normalize_path(workspace);
    let abs = if Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        ws.join(raw)
    };
    let n = crate::policy::normalize_path(&abs);
    let ws_disp = ws.to_string_lossy().replace('\\', "/");
    let n_disp = n.to_string_lossy().replace('\\', "/");
    let ws_low = ws_disp.to_lowercase();
    let n_low = n_disp.to_lowercase();
    if n_low == ws_low {
        return Some(".".to_string());
    }
    if !n_low.starts_with(&format!("{ws_low}/")) {
        return None;
    }
    let skip = ws_low.chars().count() + 1;
    Some(n_disp.chars().skip(skip).collect())
}

fn is_protected_path(rel: &str) -> bool {
    let n = rel.replace('\\', "/").to_ascii_lowercase();
    let n = n.trim_start_matches("./").trim_end_matches('/');
    [".project-os", ".codebuddy", ".git"]
        .iter()
        .any(|p| n == *p || n.starts_with(&format!("{p}/")))
}

// ---------------- stdio MCP 服务 ----------------

/// 以 stdio MCP 服务运行（由 `coloop --coloop-mcp` 启动）
pub fn run_stdio() {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(resp) = handle_message(&msg) else {
            continue;
        };
        if writeln!(out, "{resp}").is_err() {
            break;
        }
        let _ = out.flush();
    }
}

/// 处理一条 MCP JSON-RPC 消息；通知类消息（无 id）返回 None
pub fn handle_message(msg: &Value) -> Option<Value> {
    handle_message_with(msg, None)
}

/// 可注入测试用控制通道参数的内部入口（生产路径传 None，自行读取环境变量）
fn handle_message_with(
    msg: &Value,
    test_client: Option<(&ScopeControlClient, Option<Duration>)>,
) -> Option<Value> {
    let id = msg.get("id").cloned()?;
    let method = msg.get("method").and_then(|v| v.as_str()).unwrap_or("");
    match method {
        "initialize" => {
            let proto = msg
                .pointer("/params/protocolVersion")
                .and_then(|v| v.as_str())
                .unwrap_or("2024-11-05");
            Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": proto,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": SERVER_NAME, "version": env!("CARGO_PKG_VERSION") },
                },
            }))
        }
        "ping" => Some(json!({ "jsonrpc": "2.0", "id": id, "result": {} })),
        "tools/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "tools": [tool_definition(), delegate_tool_definition()] },
        })),
        "tools/call" => {
            let name = msg
                .pointer("/params/name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let args = msg.pointer("/params/arguments").cloned().unwrap_or(Value::Null);
            let outcome = match test_client {
                Some((client, read_timeout)) => match name {
                    TOOL_NAME => call_scope_tool_with(&args, client, read_timeout),
                    TOOL_NAME_DELEGATE => call_delegate_tool_with(&args, client, read_timeout),
                    _ => return Some(rpc_error(id, -32602, &format!("未知工具：{name}"))),
                },
                None => match name {
                    TOOL_NAME => call_scope_tool(&args),
                    TOOL_NAME_DELEGATE => call_delegate_tool(&args),
                    _ => return Some(rpc_error(id, -32602, &format!("未知工具：{name}"))),
                },
            };
            Some(tool_call_response(id, outcome))
        }
        "resources/list" => Some(json!({ "jsonrpc": "2.0", "id": id, "result": { "resources": [] } })),
        "prompts/list" => Some(json!({ "jsonrpc": "2.0", "id": id, "result": { "prompts": [] } })),
        _ => Some(rpc_error(id, -32601, &format!("不支持的方法：{method}"))),
    }
}

fn tool_call_response(id: Value, outcome: Result<ScopeControlReply, String>) -> Value {
    match outcome {
        Ok(reply) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "content": [{ "type": "text", "text": reply.message }],
                "isError": !reply.approved,
            },
        }),
        Err(e) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "content": [{ "type": "text", "text": e }],
                "isError": true,
            },
        }),
    }
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message },
    })
}

/// 暴露给 AI 的工具定义
pub fn tool_definition() -> Value {
    json!({
        "name": TOOL_NAME,
        "description": "当前任务的允许修改范围之外还需要修改文件时，调用本工具向用户申请额外修改范围。用户批准后，申请的路径会加入本任务（含后续继续会话）的允许修改范围。审批通过前不要直接修改范围外的文件。`.project-os`、`.git`、`.codebuddy` 等受保护路径不能申请（会被忽略）。",
        "inputSchema": {
            "type": "object",
            "properties": {
                "paths": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "需要额外修改的路径，相对工作区根目录；可以是目录（如 docs）或具体文件（如 README.md）；\".\" 表示根目录直属文件"
                },
                "reason": {
                    "type": "string",
                    "description": "申请原因，向用户说明为什么必须修改这些范围外的文件"
                }
            },
            "required": ["paths"]
        }
    })
}

/// 委派子任务工具定义
pub fn delegate_tool_definition() -> Value {
    json!({
        "name": TOOL_NAME_DELEGATE,
        "description": "把一部分工作拆成一个新任务，交给另一个（或同一个）Agent 执行；新任务先进入草稿，等待用户在 CoLoop 中确认并派发，不会立即执行。",
        "inputSchema": {
            "type": "object",
            "properties": {
                "title": {
                    "type": "string",
                    "description": format!("子任务标题，最多 {} 字", MAX_DELEGATE_TITLE)
                },
                "goal": {
                    "type": "string",
                    "description": format!("子任务任务书，{}–{} 字", MIN_DELEGATE_GOAL, MAX_DELEGATE_GOAL)
                },
                "acceptance": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": format!("验收标准，最多 {} 条，每条最多 {} 字", MAX_DELEGATE_ACCEPTANCE, MAX_DELEGATE_ACCEPTANCE_ITEM)
                },
                "agent": {
                    "type": "string",
                    "description": "可选：Agent id，默认沿用当前任务"
                },
                "reason": {
                    "type": "string",
                    "description": format!("可选：为什么拆分、和父任务的关系，最多 {} 字", MAX_DELEGATE_REASON)
                },
                "clause_id": {
                    "type": "string",
                    "description": "可选：协作组条款 id（父任务绑定契约时生效）"
                }
            },
            "required": ["title", "goal"]
        }
    })
}

/// 解析并校验委派入参；裁剪空白、长度超限直接报错
pub fn parse_delegate_args(args: &Value) -> Result<DelegateInput, String> {
    let args = if let Some(s) = args.as_str() {
        serde_json::from_str::<Value>(s).unwrap_or(Value::Null)
    } else {
        args.clone()
    };
    let title = args
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if title.is_empty() {
        return Err("缺少 title：请传入子任务标题".to_string());
    }
    if title.chars().count() > MAX_DELEGATE_TITLE {
        return Err(format!(
            "title 最多 {} 字（当前 {} 字）",
            MAX_DELEGATE_TITLE,
            title.chars().count()
        ));
    }
    let goal = args
        .get("goal")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if goal.chars().count() < MIN_DELEGATE_GOAL {
        return Err(format!(
            "goal 至少 {} 字（当前 {} 字）",
            MIN_DELEGATE_GOAL,
            goal.chars().count()
        ));
    }
    if goal.chars().count() > MAX_DELEGATE_GOAL {
        return Err(format!("goal 最多 {} 字", MAX_DELEGATE_GOAL));
    }
    let acceptance: Vec<String> = match args.get("acceptance") {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|x| x.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .take(MAX_DELEGATE_ACCEPTANCE)
            .collect(),
        _ => Vec::new(),
    };
    for item in &acceptance {
        if item.chars().count() > MAX_DELEGATE_ACCEPTANCE_ITEM {
            return Err(format!(
                "验收标准每条最多 {} 字（当前 {} 字）",
                MAX_DELEGATE_ACCEPTANCE_ITEM,
                item.chars().count()
            ));
        }
    }
    let agent = args
        .get("agent")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let reason = args
        .get("reason")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .chars()
        .take(MAX_DELEGATE_REASON)
        .collect();
    let clause_id = args
        .get("clause_id")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    Ok(DelegateInput {
        title,
        goal,
        acceptance,
        agent,
        reason,
        clause_id,
    })
}

fn parse_paths(args: &Value) -> Vec<String> {
    let val = args.get("paths").or_else(|| args.get("path"));
    match val {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
            .filter(|s| !s.is_empty())
            .collect(),
        Some(Value::String(s)) => s
            .split(['\n', ',', '，', ';', '；'])
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

/// 连接桌面端控制通道所需的配置
struct ScopeControlClient {
    addr: String,
    token: String,
    project_root: String,
    task_id: String,
    timeout_secs: u64,
}

impl ScopeControlClient {
    fn from_env() -> Result<Self, String> {
        let env = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        let addr = env(ENV_CONTROL_ADDR).ok_or("CoLoop 控制通道未配置（不在 CoLoop 任务会话中）")?;
        let token = env(ENV_CONTROL_TOKEN).ok_or("CoLoop 控制通道缺少访问令牌")?;
        let project_root = env(ENV_PROJECT_ROOT).ok_or("CoLoop 控制通道缺少项目路径")?;
        let task_id = env(ENV_TASK_ID).ok_or("CoLoop 控制通道缺少任务标识")?;
        let timeout_secs = normalize_timeout_secs(
            env(ENV_ASK_TIMEOUT)
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0),
        );
        Ok(Self {
            addr,
            token,
            project_root,
            task_id,
            timeout_secs,
        })
    }

    fn send(
        &self,
        req: &ScopeControlRequest,
        read_timeout_override: Option<Duration>,
    ) -> Result<ScopeControlReply, String> {
        let line = serde_json::to_string(&req).map_err(|e| format!("序列化申请失败：{e}"))?;
        let mut stream = TcpStream::connect(&self.addr).map_err(|e| format!("连接 CoLoop 失败：{e}"))?;
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let read_timeout = read_timeout_override
            .unwrap_or_else(|| Duration::from_secs(self.timeout_secs + 15));
        let _ = stream.set_read_timeout(Some(read_timeout));
        stream
            .write_all(line.as_bytes())
            .and_then(|_| stream.write_all(b"\n"))
            .and_then(|_| stream.flush())
            .map_err(|e| format!("发送申请失败：{e}"))?;
        let mut reader = std::io::BufReader::new(stream);
        let mut resp_line = String::new();
        reader
            .read_line(&mut resp_line)
            .map_err(|e| format!("等待用户决定超时或失败：{e}"))?;
        if resp_line.trim().is_empty() {
            return Err("等待用户决定超时或失败：桌面端连接已断开，未收到应答".to_string());
        }
        serde_json::from_str(resp_line.trim()).map_err(|e| format!("解析 CoLoop 应答失败：{e}"))
    }

    fn request_scope(
        &self,
        paths: &[String],
        reason: &str,
        read_timeout_override: Option<Duration>,
    ) -> Result<ScopeControlReply, String> {
        let req = ScopeControlRequest::Scope(ScopeRequest {
            token: self.token.clone(),
            project_root: self.project_root.clone(),
            task_id: self.task_id.clone(),
            paths: paths.to_vec(),
            reason: reason.to_string(),
            timeout_secs: self.timeout_secs,
        });
        self.send(&req, read_timeout_override)
    }

    fn request_delegate(
        &self,
        input: &DelegateInput,
        read_timeout_override: Option<Duration>,
    ) -> Result<ScopeControlReply, String> {
        let req = ScopeControlRequest::Delegate(DelegateControlRequest {
            token: self.token.clone(),
            project_root: self.project_root.clone(),
            task_id: self.task_id.clone(),
            delegate: input.clone(),
        });
        self.send(&req, read_timeout_override)
    }
}

fn parse_tool_args(args: &Value) -> Result<(Vec<String>, String), String> {
    let args = if let Some(s) = args.as_str() {
        serde_json::from_str::<Value>(s).unwrap_or(Value::Null)
    } else {
        args.clone()
    };
    let raw_paths = parse_paths(&args);
    if raw_paths.is_empty() {
        return Err("缺少 paths：请传入需要额外修改的路径数组（相对工作区根目录）".to_string());
    }
    let reason = args
        .get("reason")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .chars()
        .take(300)
        .collect::<String>();
    Ok((raw_paths, reason))
}

fn call_scope_tool(args: &Value) -> Result<ScopeControlReply, String> {
    let (paths, reason) = parse_tool_args(args)?;
    let client = ScopeControlClient::from_env()?;
    client.request_scope(&paths, &reason, None)
}

fn call_scope_tool_with(
    args: &Value,
    client: &ScopeControlClient,
    read_timeout_override: Option<Duration>,
) -> Result<ScopeControlReply, String> {
    let (paths, reason) = parse_tool_args(args)?;
    client.request_scope(&paths, &reason, read_timeout_override)
}

fn call_delegate_tool(args: &Value) -> Result<ScopeControlReply, String> {
    let input = parse_delegate_args(args)?;
    let client = ScopeControlClient::from_env()?;
    client.request_delegate(&input, None)
}

fn call_delegate_tool_with(
    args: &Value,
    client: &ScopeControlClient,
    read_timeout_override: Option<Duration>,
) -> Result<ScopeControlReply, String> {
    let input = parse_delegate_args(args)?;
    client.request_delegate(&input, read_timeout_override)
}

/// 判断一组范围是否已经覆盖某个路径（供桌面端判断是否重复申请）
pub fn already_in_scope(scopes: &[String], path: &str) -> bool {
    scopes.iter().any(|sc| path_in_scope(sc, path))
}

/// 一次范围申请等待到的决定
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeDecision {
    Approved,
    Denied,
    TimedOut,
    Cancelled,
}

/// 等待用户决定（批准 / 拒绝 / 超时 / 通道关闭），供桌面端和测试复用
pub fn await_scope_decision(
    rx: &std::sync::mpsc::Receiver<bool>,
    timeout: Duration,
) -> ScopeDecision {
    match rx.recv_timeout(timeout) {
        Ok(true) => ScopeDecision::Approved,
        Ok(false) => ScopeDecision::Denied,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => ScopeDecision::TimedOut,
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => ScopeDecision::Cancelled,
    }
}

/// 决定生效后的范围结果：只有批准才会追加路径
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeDecisionOutcome {
    pub approved: bool,
    pub scopes: Vec<String>,
    pub added: Vec<String>,
}

pub fn resolve_scope_decision(
    current: &[String],
    needed: &[String],
    decision: ScopeDecision,
) -> ScopeDecisionOutcome {
    if decision != ScopeDecision::Approved {
        return ScopeDecisionOutcome {
            approved: false,
            scopes: current.to_vec(),
            added: Vec::new(),
        };
    }
    let mut scopes = current.to_vec();
    let mut added = Vec::new();
    for p in needed {
        let p = p.trim();
        if p.is_empty() || scopes.iter().any(|x| x.eq_ignore_ascii_case(p)) {
            continue;
        }
        scopes.push(p.to_string());
        added.push(p.to_string());
    }
    ScopeDecisionOutcome {
        approved: true,
        scopes,
        added,
    }
}

/// 把批准的额外范围合并进任务的 `extra_scopes`（去重、忽略大小写）
pub fn merge_extra_scopes(extra: &mut Vec<String>, added: &[String]) {
    for p in added {
        let p = p.trim();
        if !p.is_empty() && !extra.iter().any(|x| x.eq_ignore_ascii_case(p)) {
            extra.push(p.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn strs(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn temp_ws(tag: &str) -> PathBuf {
        let ws = std::env::temp_dir().join(format!("coloop-scope-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ws);
        std::fs::create_dir_all(ws.join("docs")).unwrap();
        std::fs::create_dir_all(ws.join("src")).unwrap();
        ws
    }

    fn mock_control(
        reply: Option<ScopeControlReply>,
        hold: Duration,
    ) -> (String, mpsc::Receiver<ScopeControlRequest>) {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) > 0 {
                    let req: ScopeControlRequest = serde_json::from_str(line.trim()).unwrap();
                    let _ = tx.send(req);
                    std::thread::sleep(hold);
                    if let Some(r) = reply {
                        let mut out = serde_json::to_string(&r).unwrap();
                        out.push('\n');
                        let _ = stream.write_all(out.as_bytes());
                        let _ = stream.flush();
                    }
                }
            }
        });
        (addr, rx)
    }

    fn test_client(addr: String, timeout_secs: u64) -> ScopeControlClient {
        ScopeControlClient {
            addr,
            token: "tok-test".to_string(),
            project_root: std::env::temp_dir()
                .join("coloop-scope-client-root")
                .to_string_lossy()
                .to_string(),
            task_id: "t-scope".to_string(),
            timeout_secs: normalize_timeout_secs(timeout_secs),
        }
    }

    #[test]
    fn normalize_paths_and_protect() {
        let ws = temp_ws("norm");
        let ok = normalize_scope_request(
            &ws,
            &[
                "docs".to_string(),
                "README.md".to_string(),
                "docs".to_string(),
                ws.join("docs").to_string_lossy().to_string(),
            ],
        );
        assert_eq!(ok.paths, vec!["docs".to_string(), "README.md".to_string()]);
        assert!(ok.rejected.is_empty());
        let outside = normalize_scope_request(&ws, &["../outside".to_string()]);
        assert!(outside.paths.is_empty());
        assert_eq!(outside.rejected.len(), 1);
        let protected = normalize_scope_request(&ws, &[".project-os".to_string()]);
        assert!(protected.paths.is_empty());
        assert!(protected.rejected[0].contains("受保护"));
        assert!(normalize_scope_request(&ws, &[".git/config".to_string()]).paths.is_empty());
        assert!(normalize_scope_request(&ws, &[".codebuddy/settings.json".to_string()]).paths.is_empty());
        assert!(normalize_scope_request(&ws, &["  ".to_string()]).paths.is_empty());
        assert_eq!(normalize_scope_request(&ws, &[".".to_string()]).paths, vec![".".to_string()]);
        let mixed = normalize_scope_request(&ws, &[".".to_string(), ".project-os".to_string()]);
        assert_eq!(mixed.paths, vec![".".to_string()]);
        assert_eq!(mixed.rejected.len(), 1);
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn server_passes_system_env_for_mcp_helper() {
        let exe = std::env::current_exe().unwrap();
        let root = std::env::temp_dir();
        let srv = server(&exe, &root, "t-1", "127.0.0.1:1", "tok", 30);
        let McpServer::Stdio(stdio) = srv else {
            panic!("expected stdio server");
        };
        let keys: Vec<String> = stdio.env.iter().map(|e| e.name.clone()).collect();
        assert!(keys.iter().any(|k| k == ENV_CONTROL_ADDR));
        if cfg!(windows) {
            assert!(keys.iter().any(|k| k.eq_ignore_ascii_case("SystemRoot")));
        }
    }

    #[test]
    fn mcp_protocol_lists_and_calls_tool() {
        let init = handle_message(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": "2025-03-26" }
        }))
        .unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(init["result"]["serverInfo"]["name"], SERVER_NAME);

        let list = handle_message(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })).unwrap();
        let tools = list["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0]["name"], TOOL_NAME);
        assert!(tools[0]["inputSchema"]["properties"]["paths"].is_object());
        assert_eq!(tools[1]["name"], TOOL_NAME_DELEGATE);
        let schema = tools[1]["inputSchema"]["properties"].as_object().unwrap();
        assert!(schema["title"].is_object());
        assert!(schema["goal"].is_object());
        assert!(schema["acceptance"].is_object());
        assert!(schema["agent"].is_object());
        assert!(schema["reason"].is_object());
        assert!(schema["clause_id"].is_object());

        assert!(handle_message(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).is_none());
        let unknown = handle_message(&json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "nope" } })).unwrap();
        assert_eq!(unknown["error"]["code"], -32602);
        let missing = handle_message(&json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": TOOL_NAME, "arguments": {} } })).unwrap();
        assert_eq!(missing["result"]["isError"], true);
        assert!(missing["result"]["content"][0]["text"].as_str().unwrap().contains("缺少 paths"));
    }

    #[test]
    fn mcp_tools_call_roundtrip_approved() {
        let (addr, rx) = mock_control(
            Some(ScopeControlReply {
                approved: true,
                message: "用户已批准额外修改范围：docs。".to_string(),
                scopes: vec!["src".to_string(), "docs".to_string()],
            }),
            Duration::from_millis(1),
        );
        let client = test_client(addr, 120);
        assert_eq!(client.timeout_secs, 55);
        let resp = handle_message_with(
            &json!({
                "jsonrpc": "2.0", "id": 9, "method": "tools/call",
                "params": { "name": TOOL_NAME, "arguments": { "paths": ["docs"], "reason": "需要改文档" } }
            }),
            Some((&client, Some(Duration::from_secs(2)))),
        )
        .unwrap();
        assert_eq!(resp["result"]["isError"], false);
        assert!(resp["result"]["content"][0]["text"].as_str().unwrap().contains("已批准"));
        let req = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let scope = req.scope().expect("应为范围申请");
        assert_eq!(scope.token, "tok-test");
        assert_eq!(scope.task_id, "t-scope");
        assert_eq!(scope.paths, vec!["docs".to_string()]);
        assert_eq!(scope.reason, "需要改文档");
        assert_eq!(scope.timeout_secs, 55);
    }

    #[test]
    fn mcp_tools_call_roundtrip_denied() {
        let (addr, rx) = mock_control(
            Some(ScopeControlReply {
                approved: false,
                message: "用户拒绝了额外修改范围申请。".to_string(),
                scopes: vec!["src".to_string()],
            }),
            Duration::from_millis(1),
        );
        let client = test_client(addr, 30);
        let resp = handle_message_with(
            &json!({
                "jsonrpc": "2.0", "id": 10, "method": "tools/call",
                "params": { "name": TOOL_NAME, "arguments": { "paths": ["docs"] } }
            }),
            Some((&client, Some(Duration::from_secs(2)))),
        )
        .unwrap();
        assert_eq!(resp["result"]["isError"], true);
        assert!(resp["result"]["content"][0]["text"].as_str().unwrap().contains("拒绝"));
        assert!(rx.recv_timeout(Duration::from_secs(2)).is_ok());
    }

    #[test]
    fn mcp_tools_call_roundtrip_timeout() {
        let (addr, rx) = mock_control(None, Duration::from_millis(400));
        let client = test_client(addr, 30);
        let resp = handle_message_with(
            &json!({
                "jsonrpc": "2.0", "id": 11, "method": "tools/call",
                "params": { "name": TOOL_NAME, "arguments": { "paths": ["docs"] } }
            }),
            Some((&client, Some(Duration::from_millis(120)))),
        )
        .unwrap();
        assert_eq!(resp["result"]["isError"], true);
        assert!(resp["result"]["content"][0]["text"].as_str().unwrap().contains("等待用户决定超时"));
        let req = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(req.scope().unwrap().timeout_secs <= 55);
    }

    #[test]
    fn precheck_ignores_protected_and_outside_paths() {
        let ws = temp_ws("precheck");
        let current = vec!["src".to_string()];
        let plan = precheck_scope_request(
            &ws,
            &current,
            &strs(&[
                "docs",
                ".project-os",
                ".git/config",
                ".codebuddy/settings.json",
                "../outside",
            ]),
        );
        match plan {
            ScopePrecheck::NeedsApproval { needed, rejected, rejected_note } => {
                assert_eq!(needed, vec!["docs".to_string()]);
                assert_eq!(rejected.len(), 4);
                assert!(rejected_note.contains("已忽略"));
                assert!(rejected.iter().any(|r| r.contains("受保护")));
                assert!(rejected.iter().any(|r| r.contains("不在工作区内")));
            }
            other => panic!("expected NeedsApproval, got {other:?}"),
        }
        let plan = precheck_scope_request(&ws, &current, &strs(&[".project-os", "../outside"]));
        match plan {
            ScopePrecheck::NothingRequested { message, rejected } => {
                assert!(message.contains("已忽略"));
                assert_eq!(rejected.len(), 2);
            }
            other => panic!("expected NothingRequested, got {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn precheck_skips_popup_when_already_in_scope_or_unrestricted() {
        let ws = temp_ws("precheck2");
        let already = precheck_scope_request(&ws, &strs(&["src", "docs"]), &strs(&["docs/guide.md"]));
        match already {
            ScopePrecheck::AlreadyInScope { message, .. } => assert!(message.contains("无需额外申请")),
            other => panic!("expected AlreadyInScope, got {other:?}"),
        }
        let no_scope = precheck_scope_request(&ws, &[], &strs(&["docs"]));
        match no_scope {
            ScopePrecheck::NoRestriction { message, .. } => assert!(message.contains("不需要额外申请")),
            other => panic!("expected NoRestriction, got {other:?}"),
        }
        let no_scope_protected = precheck_scope_request(&ws, &[], &strs(&[".project-os"]));
        match no_scope_protected {
            ScopePrecheck::NoRestriction { message, rejected } => {
                assert!(message.contains("已忽略") && rejected.len() == 1);
            }
            other => panic!("expected NoRestriction with rejected note, got {other:?}"),
        }
        let empty = precheck_scope_request(&ws, &strs(&["src"]), &[]);
        assert!(matches!(empty, ScopePrecheck::NothingRequested { .. }));
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn decision_approve_deny_timeout_update_scopes() {
        let current = strs(&["src"]);
        let needed = strs(&["docs"]);
        let approved = resolve_scope_decision(&current, &needed, ScopeDecision::Approved);
        assert!(approved.approved);
        assert_eq!(approved.scopes, strs(&["src", "docs"]));
        assert_eq!(approved.added, needed);
        assert!(already_in_scope(&approved.scopes, "docs/guide.md"));

        for decision in [ScopeDecision::Denied, ScopeDecision::TimedOut, ScopeDecision::Cancelled] {
            let out = resolve_scope_decision(&current, &needed, decision);
            assert!(!out.approved);
            assert_eq!(out.scopes, current);
            assert!(out.added.is_empty());
            assert!(!already_in_scope(&out.scopes, "docs/guide.md"));
        }
    }

    #[test]
    fn await_decision_handles_approve_deny_disconnect_and_timeout() {
        let (tx, rx) = mpsc::channel();
        tx.send(true).unwrap();
        assert_eq!(await_scope_decision(&rx, Duration::from_millis(500)), ScopeDecision::Approved);

        let (tx, rx) = mpsc::channel();
        tx.send(false).unwrap();
        assert_eq!(await_scope_decision(&rx, Duration::from_millis(500)), ScopeDecision::Denied);

        let (tx, rx) = mpsc::channel::<bool>();
        drop(tx);
        assert_eq!(await_scope_decision(&rx, Duration::from_millis(500)), ScopeDecision::Cancelled);

        let (_tx, rx) = mpsc::channel::<bool>();
        assert_eq!(await_scope_decision(&rx, Duration::from_millis(30)), ScopeDecision::TimedOut);
    }

    #[test]
    fn merge_extra_scopes_dedups_for_resume() {
        let mut extra = vec!["docs".to_string()];
        merge_extra_scopes(&mut extra, &strs(&["Docs", "README.md", " "]));
        assert_eq!(extra, strs(&["docs", "README.md"]));
    }

    #[test]
    fn prompt_note_mentions_tool() {
        let note = prompt_note(&["src".to_string(), ".".to_string()]);
        assert!(note.contains("`src`"));
        assert!(note.contains(TOOL_NAME));
        assert!(note.contains(SERVER_NAME));
    }

    #[test]
    fn parse_delegate_args_validates_and_trims() {
        // 缺少标题
        assert!(parse_delegate_args(&json!({ "goal": "这是一段至少十个字的任务说明" }))
            .unwrap_err()
            .contains("title"));
        // 标题超长
        let long_title: String = "标".repeat(MAX_DELEGATE_TITLE + 1);
        assert!(parse_delegate_args(&json!({ "title": long_title, "goal": "这是一段至少十个字的任务说明" }))
            .unwrap_err()
            .contains("title"));
        // 任务书过短 / 过长
        assert!(parse_delegate_args(&json!({ "title": "子任务", "goal": "太短" }))
            .unwrap_err()
            .contains("goal"));
        let long_goal: String = "目".repeat(MAX_DELEGATE_GOAL + 1);
        assert!(parse_delegate_args(&json!({ "title": "子任务", "goal": long_goal }))
            .unwrap_err()
            .contains("goal"));
        // 验收条目超长
        let long_item: String = "条".repeat(MAX_DELEGATE_ACCEPTANCE_ITEM + 1);
        assert!(parse_delegate_args(&json!({
            "title": "子任务", "goal": "这是一段至少十个字的任务说明", "acceptance": [long_item]
        }))
        .unwrap_err()
        .contains("验收标准"));

        let input = parse_delegate_args(&json!({
            "title": "  修一下登录页  ",
            "goal": "  修复登录页的校验提示，确保错误信息可见。  ",
            "acceptance": ["  ", "校验提示可见", "  密码错误提示", "a", "b", "c", "d", "e", "f", "g"],
            "agent": "  ",
            "reason": "拆分原因：登录校验独立成项。",
            "clause_id": "  ",
        }))
        .unwrap();
        assert_eq!(input.title, "修一下登录页");
        assert_eq!(input.goal, "修复登录页的校验提示，确保错误信息可见。");
        assert_eq!(input.acceptance.len(), MAX_DELEGATE_ACCEPTANCE);
        assert_eq!(input.acceptance[0], "校验提示可见");
        assert!(input.agent.is_none());
        assert!(input.clause_id.is_none());
        assert!(input.reason.starts_with("拆分原因"));

        let with_agent = parse_delegate_args(&json!({
            "title": "子任务", "goal": "这是一段至少十个字的任务说明", "agent": "opencode", "clause_id": "C2"
        }))
        .unwrap();
        assert_eq!(with_agent.agent.as_deref(), Some("opencode"));
        assert_eq!(with_agent.clause_id.as_deref(), Some("C2"));
    }

    #[test]
    fn control_request_compat_old_format_and_delegate() {
        // 旧格式：没有 op 字段，反序列化按 scope 处理
        let old: ScopeControlRequest = serde_json::from_value(json!({
            "token": "t", "projectRoot": "/root", "taskId": "t-1",
            "paths": ["docs"], "reason": "改文档", "timeoutSecs": 30
        }))
        .unwrap();
        let scope = old.scope().expect("旧格式应为 scope");
        assert_eq!(scope.token, "t");
        assert_eq!(scope.task_id, "t-1");
        assert_eq!(scope.paths, vec!["docs".to_string()]);
        assert!(old.delegate().is_none());

        // 显式 op=scope 同样识别为 scope
        let explicit: ScopeControlRequest = serde_json::from_value(json!({
            "op": "scope", "token": "t", "projectRoot": "/root", "taskId": "t-2", "paths": []
        }))
        .unwrap();
        assert!(explicit.scope().is_some());

        // delegate 请求
        let del: ScopeControlRequest = serde_json::from_value(json!({
            "op": "delegate", "token": "t", "projectRoot": "/root", "taskId": "t-3",
            "delegate": { "title": "子任务", "goal": "这是一段至少十个字的任务说明", "acceptance": ["验收一"] }
        }))
        .unwrap();
        let d = del.delegate().expect("应为 delegate 请求");
        assert_eq!(d.task_id, "t-3");
        assert_eq!(d.delegate.title, "子任务");
        assert_eq!(d.delegate.acceptance, vec!["验收一".to_string()]);
        assert!(del.scope().is_none());

        // 序列化往返：带 op 标签
        let text = serde_json::to_string(&del).unwrap();
        assert!(text.contains("\"op\":\"delegate\""));
        let back: ScopeControlRequest = serde_json::from_str(&text).unwrap();
        assert!(back.delegate().is_some());
    }

    #[test]
    fn delegate_tool_call_roundtrip_and_text_passthrough() {
        let (addr, rx) = mock_control(
            Some(ScopeControlReply {
                approved: true,
                message: "已创建草稿子任务「修登录页」（t-abc123），等待用户批准并派发。".to_string(),
                scopes: vec![],
            }),
            Duration::from_millis(1),
        );
        let client = test_client(addr, 30);
        let resp = handle_message_with(
            &json!({
                "jsonrpc": "2.0", "id": 12, "method": "tools/call",
                "params": { "name": TOOL_NAME_DELEGATE, "arguments": {
                    "title": "修登录页", "goal": "修复登录页校验提示，确保错误信息可见。", "reason": "登录校验独立"
                } }
            }),
            Some((&client, Some(Duration::from_secs(2)))),
        )
        .unwrap();
        assert_eq!(resp["result"]["isError"], false);
        let text = resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("草稿子任务") && text.contains("等待用户批准并派发"));
        let req = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let d = req.delegate().expect("应为 delegate 请求");
        assert_eq!(d.delegate.title, "修登录页");
        assert_eq!(d.delegate.reason, "登录校验独立");
    }

    #[test]
    fn delegate_tool_rejects_invalid_args() {
        let resp = handle_message(&json!({
            "jsonrpc": "2.0", "id": 13, "method": "tools/call",
            "params": { "name": TOOL_NAME_DELEGATE, "arguments": { "title": "x" } }
        }))
        .unwrap();
        assert_eq!(resp["result"]["isError"], true);
        assert!(resp["result"]["content"][0]["text"].as_str().unwrap().contains("goal"));
    }
}
