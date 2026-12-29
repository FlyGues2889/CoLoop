use super::constants::{
    ENV_ASK_TIMEOUT, ENV_CONTROL_ADDR, ENV_CONTROL_TOKEN, ENV_PROJECT_ROOT, ENV_TASK_ID,
    MAX_DELEGATE_ACCEPTANCE, MAX_DELEGATE_ACCEPTANCE_ITEM, MAX_DELEGATE_GOAL, MAX_DELEGATE_REASON,
    MAX_DELEGATE_TITLE, MIN_DELEGATE_GOAL, SERVER_NAME, TOOL_NAME, TOOL_NAME_DELEGATE,
};
use super::types::{
    DelegateControlRequest, DelegateInput, ScopeControlReply, ScopeControlRequest, ScopeRequest,
    normalize_timeout_secs,
};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::net::TcpStream;
use std::time::Duration;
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
pub(super) fn handle_message_with(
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
            let args = msg
                .pointer("/params/arguments")
                .cloned()
                .unwrap_or(Value::Null);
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
        "resources/list" => {
            Some(json!({ "jsonrpc": "2.0", "id": id, "result": { "resources": [] } }))
        }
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

pub(super) struct ScopeControlClient {
    pub(super) addr: String,
    pub(super) token: String,
    pub(super) project_root: String,
    pub(super) task_id: String,
    pub(super) timeout_secs: u64,
}

impl ScopeControlClient {
    fn from_env() -> Result<Self, String> {
        let env = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        let addr =
            env(ENV_CONTROL_ADDR).ok_or("CoLoop 控制通道未配置（不在 CoLoop 任务会话中）")?;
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
        let mut stream =
            TcpStream::connect(&self.addr).map_err(|e| format!("连接 CoLoop 失败：{e}"))?;
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let read_timeout =
            read_timeout_override.unwrap_or_else(|| Duration::from_secs(self.timeout_secs + 15));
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
