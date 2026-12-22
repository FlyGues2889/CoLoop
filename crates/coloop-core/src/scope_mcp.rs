//! 内置 MCP 服务：把「申请额外修改范围」工具暴露给任务会话里的 Agent。
//!
//! CoLoop 以 `coloop --coloop-mcp` 方式拉起自己作为 stdio MCP 服务进程；
//! 工具调用通过本机 127.0.0.1 控制通道转给桌面端，由桌面端弹出确认弹窗并等待用户决定。

use crate::policy::path_in_scope;
use agent_client_protocol::v1::schema::{EnvVariable, McpServer, McpServerStdio};
use serde::{Deserialize, Serialize};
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

pub const ENV_CONTROL_ADDR: &str = "COLOOP_CONTROL_ADDR";
pub const ENV_CONTROL_TOKEN: &str = "COLOOP_CONTROL_TOKEN";
pub const ENV_PROJECT_ROOT: &str = "COLOOP_PROJECT_ROOT";
pub const ENV_TASK_ID: &str = "COLOOP_TASK_ID";
pub const ENV_ASK_TIMEOUT: &str = "COLOOP_ASK_TIMEOUT";

const DEFAULT_TIMEOUT_SECS: u64 = 120;
const MIN_TIMEOUT_SECS: u64 = 5;
const MAX_TIMEOUT_SECS: u64 = 600;

/// MCP 服务子进程 → 桌面端控制通道的请求行
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeControlRequest {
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
            "result": { "tools": [tool_definition()] },
        })),
        "tools/call" => {
            let name = msg
                .pointer("/params/name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if name != TOOL_NAME {
                return Some(rpc_error(id, -32602, &format!("未知工具：{name}")));
            }
            let args = msg.pointer("/params/arguments").cloned().unwrap_or(Value::Null);
            Some(match call_tool(&args) {
                Ok(text) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": { "content": [{ "type": "text", "text": text }], "isError": false },
                }),
                Err(e) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": { "content": [{ "type": "text", "text": e }], "isError": true },
                }),
            })
        }
        "resources/list" => Some(json!({ "jsonrpc": "2.0", "id": id, "result": { "resources": [] } })),
        "prompts/list" => Some(json!({ "jsonrpc": "2.0", "id": id, "result": { "prompts": [] } })),
        _ => Some(rpc_error(id, -32601, &format!("不支持的方法：{method}"))),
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

fn call_tool(args: &Value) -> Result<String, String> {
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
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
    let addr = env(ENV_CONTROL_ADDR).ok_or("CoLoop 控制通道未配置（不在 CoLoop 任务会话中）")?;
    let token = env(ENV_CONTROL_TOKEN).ok_or("CoLoop 控制通道缺少访问令牌")?;
    let root = env(ENV_PROJECT_ROOT).ok_or("CoLoop 控制通道缺少项目路径")?;
    let task_id = env(ENV_TASK_ID).ok_or("CoLoop 控制通道缺少任务标识")?;
    let timeout_secs = env(ENV_ASK_TIMEOUT)
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(DEFAULT_TIMEOUT_SECS)
        .clamp(MIN_TIMEOUT_SECS, MAX_TIMEOUT_SECS);

    let req = ScopeControlRequest {
        token,
        project_root: root,
        task_id,
        paths: raw_paths,
        reason,
        timeout_secs,
    };
    let line = serde_json::to_string(&req).map_err(|e| format!("序列化申请失败：{e}"))?;
    let mut stream = TcpStream::connect(&addr).map_err(|e| format!("连接 CoLoop 失败：{e}"))?;
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_read_timeout(Some(Duration::from_secs(timeout_secs + 15)));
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
    let reply: ScopeControlReply = serde_json::from_str(resp_line.trim())
        .map_err(|e| format!("解析 CoLoop 应答失败：{e}"))?;
    Ok(reply.message)
}

/// 判断一组范围是否已经覆盖某个路径（供桌面端判断是否重复申请）
pub fn already_in_scope(scopes: &[String], path: &str) -> bool {
    scopes.iter().any(|sc| path_in_scope(sc, path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_paths_and_protect() {
        let ws = std::env::temp_dir().join(format!("coloop-scope-norm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ws);
        std::fs::create_dir_all(ws.join("docs")).unwrap();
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
        assert!(normalize_scope_request(&ws, &["  ".to_string()]).paths.is_empty());
        assert_eq!(normalize_scope_request(&ws, &[".".to_string()]).paths, vec![".".to_string()]);
        // 混合申请：有效路径继续走审批，受保护路径只记入忽略列表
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
            // MCP 运行时可能不继承父进程环境；缺 SystemRoot 时 Winsock 初始化失败（os error 10106）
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
        assert_eq!(list["result"]["tools"][0]["name"], TOOL_NAME);
        assert!(list["result"]["tools"][0]["inputSchema"]["properties"]["paths"].is_object());

        assert!(handle_message(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).is_none());
        let unknown = handle_message(&json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "nope" } })).unwrap();
        assert_eq!(unknown["error"]["code"], -32602);
    }

    #[test]
    fn prompt_note_mentions_tool() {
        let note = prompt_note(&["src".to_string(), ".".to_string()]);
        assert!(note.contains("`src`"));
        assert!(note.contains(TOOL_NAME));
        assert!(note.contains(SERVER_NAME));
    }
}