//! coloop-mock-acp：测试用 Mock ACP Agent 夹件。
//!
//! 与真实 Agent 走完全相同的 stdio JSON-RPC（ACP v1，换行分隔帧）链路：
//! 由 coloop-service 的 runner / session / dispatch_to_agent 以子进程方式拉起，
//! 本程序在 stdin/stdout 上响应 `initialize` / `session/new` / `session/load` /
//! `session/set_config_option` / `session/prompt` / `session/cancel`，并可按需
//! 主动发起 `session/request_permission` 与 `elicitation/create` 请求。
//!
//! 场景由命令行参数（优先级高于环境变量）驱动，便于并行测试各自携带不同场景：
//!
//! - `--scenario <name>`：`normal`（默认）| `permission` | `elicitation` |
//!   `crash` | `slow` | `write_file` | `relay`
//! - `--reply <text>`：本回合/默认回复文本（默认 `Mock Agent：任务已完成。`）
//! - `--file <relpath>`：在工作区相对路径写入回复内容（`write_file` 场景或显式传入时生效）
//! - `--delay-ms <n>`：`slow` 场景响应前延迟毫秒数
//! - `--turn-replies <json 数组>`：按回合顺序给出不同回复（`relay` / 多回合场景）
//! - `--session-id <id>`：固定会话 id（默认自动生成）
//!
//! 环境变量对应：`MOCK_ACP_SCENARIO` / `MOCK_ACP_REPLY` / `MOCK_ACP_FILE` /
//! `MOCK_ACP_DELAY_MS` / `MOCK_ACP_TURN_REPLIES` / `MOCK_ACP_SESSION_ID`。

use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::time::Duration;

#[derive(Default, Clone)]
struct Config {
    scenario: String,
    reply: String,
    file: Option<String>,
    delay_ms: u64,
    turn_replies: Vec<String>,
    session_id: Option<String>,
}

fn env_or_arg(args: &[String], arg: &str, env: &str) -> Option<String> {
    let mut it = args.iter().peekable();
    while let Some(a) = it.next() {
        if a == arg {
            return it.next().cloned();
        }
    }
    std::env::var(env).ok().filter(|v| !v.is_empty())
}

fn parse_config() -> Config {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let scenario = env_or_arg(&args, "--scenario", "MOCK_ACP_SCENARIO")
        .unwrap_or_else(|| "normal".to_string());
    let reply = env_or_arg(&args, "--reply", "MOCK_ACP_REPLY")
        .unwrap_or_else(|| "Mock Agent：任务已完成。".to_string());
    let file = env_or_arg(&args, "--file", "MOCK_ACP_FILE");
    let delay_ms = env_or_arg(&args, "--delay-ms", "MOCK_ACP_DELAY_MS")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(300);
    let turn_replies = env_or_arg(&args, "--turn-replies", "MOCK_ACP_TURN_REPLIES")
        .and_then(|v| serde_json::from_str::<Vec<String>>(&v).ok())
        .unwrap_or_default();
    let session_id = env_or_arg(&args, "--session-id", "MOCK_ACP_SESSION_ID");
    Config {
        scenario,
        reply,
        file,
        delay_ms,
        turn_replies,
        session_id,
    }
}

struct MockAgent {
    cfg: Config,
    turn: u32,
    sid: String,
    pending: HashMap<Value, Value>,
    next_req_id: u64,
}

impl MockAgent {
    fn new(cfg: Config) -> Self {
        let sid = cfg
            .session_id
            .clone()
            .unwrap_or_else(|| format!("mock-session-{}", std::process::id()));
        Self {
            cfg,
            turn: 0,
            sid,
            pending: HashMap::new(),
            next_req_id: 9000,
        }
    }

    fn reply_text(&self) -> String {
        self.cfg
            .turn_replies
            .get((self.turn - 1) as usize)
            .cloned()
            .unwrap_or_else(|| self.cfg.reply.clone())
    }

    fn send_line(&self, out: &mut impl Write, value: &Value) {
        let line = serde_json::to_string(value).unwrap();
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }

    fn respond(&self, out: &mut impl Write, id: &Value, result: Value) {
        self.send_line(
            out,
            &json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        );
    }

    fn respond_error(&self, out: &mut impl Write, id: &Value, message: &str) {
        self.send_line(
            out,
            &json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32603, "message": message }
            }),
        );
    }

    /// 主动向客户端发起一个请求，等待并返回对应响应结果。
    fn request(
        &mut self,
        out: &mut impl Write,
        input: &mut impl BufRead,
        method: &str,
        params: Value,
    ) -> Value {
        let id = Value::from(self.next_req_id);
        self.next_req_id += 1;
        self.send_line(
            out,
            &json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }),
        );
        loop {
            let mut line = String::new();
            if input.read_line(&mut line).is_err() {
                return Value::Null;
            }
            let trimmed = line.trim().to_string();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(msg) = serde_json::from_str::<Value>(&trimmed) else {
                continue;
            };
            if msg.get("method").is_some() {
                // 客户端→Agent 的通知（本夹件忽略），继续等待响应。
                continue;
            }
            if msg.get("id") == Some(&id) {
                return msg.get("result").cloned().unwrap_or(Value::Null);
            }
            // 其它请求响应：缓存备查。
            if let Some(rid) = msg.get("id").cloned() {
                self.pending.insert(rid, msg);
            }
        }
    }

    fn handle_prompt(&mut self, out: &mut impl Write, input: &mut impl BufRead) {
        self.turn += 1;
        match self.cfg.scenario.as_str() {
            "crash" => {
                // 模拟 Agent 崩溃退出：不回 prompt，直接退出。
                std::process::exit(1);
            }
            "slow" => std::thread::sleep(Duration::from_millis(self.cfg.delay_ms)),
            _ => {}
        }

        if self.cfg.scenario == "permission" {
            self.request(
                out,
                input,
                "session/request_permission",
                json!({
                    "sessionId": self.sid,
                    "toolCall": {
                        "id": format!("mock-write-{}", self.turn),
                        "kind": "write",
                        "name": "fs.write_text_file",
                        "title": "写入 mock-out.txt",
                        "locations": [{ "path": self.cfg.file.clone().unwrap_or_else(|| "mock-out.txt".into()) }],
                        "rawInput": { "path": self.cfg.file.clone().unwrap_or_else(|| "mock-out.txt".into()) }
                    },
                    "options": [
                        { "optionId": "allow", "name": "允许本次", "kind": "allow_once" },
                        { "optionId": "deny", "name": "拒绝", "kind": "reject_once" }
                    ]
                }),
            );
        }

        if self.cfg.scenario == "elicitation" {
            self.request(
                out,
                input,
                "elicitation/create",
                json!({
                    "sessionId": self.sid,
                    "elicitation": {
                        "id": format!("mock-eli-{}", self.turn),
                        "message": "Mock 需要补充一条信息",
                        "schema": {
                            "type": "object",
                            "properties": { "note": { "type": "string" } }
                        }
                    }
                }),
            );
        }

        if let Some(rel) = &self.cfg.file
            && let Ok(cwd) = std::env::current_dir()
        {
            let p = cwd.join(rel);
            if let Some(parent) = p.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&p, self.reply_text());
        }

        // 流式回复通知：AgentMessageChunk 文本块。
        self.send_line(
            out,
            &json!({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": self.sid,
                    "update": {
                        "sessionUpdate": "agent_message_chunk",
                        "messageId": format!("mock-msg-{}", self.turn),
                        "content": { "type": "text", "text": self.reply_text() }
                    }
                }
            }),
        );
    }

    fn dispatch(&mut self, out: &mut impl Write, input: &mut impl BufRead, msg: Value) {
        let method = msg
            .get("method")
            .and_then(|m| m.as_str())
            .unwrap_or_default();
        let id = msg.get("id").cloned();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);

        match method {
            "initialize" => self.respond(
                out,
                &id.unwrap_or(Value::Null),
                json!({
                    "protocolVersion": 1,
                    "agentCapabilities": {
                        "loadSession": true,
                        "promptCapabilities": {},
                        "mcpCapabilities": {}
                    },
                    "authMethods": [],
                    "agentInfo": { "name": "coloop-mock-acp", "version": "0.1.0" }
                }),
            ),
            "session/new" => {
                // 新会话：每次生成一个不同的 sid，便于测试区分 previous（load）与 fresh（new）。
                self.sid = format!(
                    "mock-session-{}-{}",
                    std::process::id(),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_nanos())
                        .unwrap_or(0)
                );
                self.respond(
                    out,
                    &id.unwrap_or(Value::Null),
                    json!({ "sessionId": self.sid }),
                )
            }
            "session/load" => {
                let sid = params
                    .get("sessionId")
                    .and_then(|s| s.as_str())
                    .unwrap_or(&self.sid)
                    .to_string();
                self.sid = sid.clone();
                self.respond(out, &id.unwrap_or(Value::Null), json!({ "sessionId": sid }))
            }
            "session/set_config_option" => {
                self.respond(out, &id.unwrap_or(Value::Null), Value::Null)
            }
            "session/prompt" => {
                let id = id.unwrap_or(Value::Null);
                self.handle_prompt(out, input);
                self.respond(out, &id, json!({ "stopReason": "end_turn" }));
            }
            "session/cancel" => self.respond(
                out,
                &id.unwrap_or(Value::Null),
                json!({ "stopReason": "cancelled" }),
            ),
            "session/close" => self.respond(out, &id.unwrap_or(Value::Null), Value::Null),
            other => self.respond_error(
                out,
                &id.unwrap_or(Value::Null),
                &format!("未知方法：{other}"),
            ),
        }
    }
}

fn main() {
    let cfg = parse_config();
    let mut agent = MockAgent::new(cfg);

    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut input = BufReader::new(stdin.lock());
    let mut out = stdout.lock();

    let mut line = String::new();
    loop {
        line.clear();
        match input.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => break,
        }
        let trimmed = line.trim().to_string();
        if trimmed.is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(&trimmed) {
            Ok(v) => v,
            Err(_) => continue,
        };
        agent.dispatch(&mut out, &mut input, msg);
    }
}
