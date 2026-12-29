//! 集成测试公共构件：假 RpcHost、HTTP / WebSocket 客户端助手。
#![allow(dead_code)]

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::sync::broadcast;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

use coloop_core::agent::{AgentId, CustomAcpAgent};
use coloop_core::check::{AgentCheck, save_check_record};
use coloop_service::{BindConfig, Host, ServerConfig, ServerHandle, start_server};
use coloop_service::{HostEvent, Role, RpcError, RpcHost};

/// 假业务 Host：记录调用，按方法名返回固定结果。
pub struct FakeHost {
    pub events: broadcast::Sender<HostEvent>,
    pub calls: Arc<Mutex<Vec<(String, Value, Role)>>>,
    pub local_only: Arc<Mutex<HashSet<String>>>,
}

impl Default for FakeHost {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeHost {
    pub fn new() -> Self {
        let (events, _) = broadcast::channel::<HostEvent>(16);
        Self {
            events,
            calls: Arc::new(Mutex::new(Vec::new())),
            local_only: Arc::new(Mutex::new(HashSet::new())),
        }
    }
}

impl RpcHost for FakeHost {
    fn dispatch(&self, method: &str, params: Value, role: Role) -> Result<Value, RpcError> {
        self.calls
            .lock()
            .unwrap()
            .push((method.to_string(), params.clone(), role));
        match method {
            "echo" => Ok(params),
            "boom" => Err(RpcError::internal("故意抛出的内部错误")),
            "missing_param" => Err(RpcError::bad_request("缺少参数 x")),
            _ => Err(RpcError::not_found(format!("未知方法：{method}"))),
        }
    }

    fn subscribe(&self) -> broadcast::Receiver<HostEvent> {
        self.events.subscribe()
    }

    fn local_only(&self, method: &str) -> bool {
        self.local_only.lock().unwrap().contains(method)
    }
}

/// 把 JSON 值序列化为请求体。
pub fn body(value: Value) -> Vec<u8> {
    serde_json::to_vec(&value).expect("序列化请求体")
}

/// 临时数据目录（每次调用唯一）。
static TEMP_DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn temp_data_dir() -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let seq = TEMP_DIR_COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "coloop-svc-test-{}-{nanos}-{seq}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// 发起 WebSocket 连接（不带 Origin 头，等同非浏览器客户端）。
pub async fn ws_connect(port: u16) -> Ws {
    let (ws, _resp) = connect_async(format!("ws://127.0.0.1:{port}/v1/rpc"))
        .await
        .expect("WebSocket 连接失败");
    ws
}

/// 发送一条 JSON 文本消息。
pub async fn send_msg(ws: &mut Ws, value: Value) {
    let text = serde_json::to_string(&value).expect("序列化消息");
    ws.send(Message::Text(text.into()))
        .await
        .expect("发送消息失败");
}

/// 读取下一条文本消息（跳过 ping/pong/二进制/帧）。
async fn next_msg(ws: &mut Ws) -> Value {
    loop {
        let item = ws.next().await.expect("连接已断开");
        let msg = item.expect("接收消息失败");
        match msg {
            Message::Text(text) => {
                return serde_json::from_str::<Value>(&text).unwrap_or(Value::Null);
            }
            Message::Close(_) => return Value::Null,
            Message::Pong(_) | Message::Ping(_) => continue,
            Message::Binary(_) => return Value::Null,
            Message::Frame(_) => continue,
        }
    }
}

/// 读取一条 JSON 文本消息。
pub async fn recv_json(ws: &mut Ws) -> Value {
    next_msg(ws).await
}

/// 完成认证握手，返回 welcome 消息。
pub async fn auth(ws: &mut Ws, token: &str) -> Value {
    send_msg(ws, json!({ "op": "auth", "token": token })).await;
    recv_json(ws).await
}

/// 发起一次 JSON-RPC 调用并返回响应。
pub async fn rpc_call(ws: &mut Ws, id: Value, method: &str, params: Value) -> Value {
    send_msg(ws, json!({ "id": id, "method": method, "params": params })).await;
    recv_json(ws).await
}

/// 极简 HTTP 请求，返回 (状态码, 响应体)。
pub async fn http_request(
    port: u16,
    method: &str,
    path: &str,
    body: &[u8],
    origin: Option<&str>,
) -> (u16, Vec<u8>) {
    use tokio::io::AsyncWriteExt;
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("连接服务失败");
    let mut req =
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n");
    if let Some(origin) = origin {
        req.push_str(&format!("Origin: {origin}\r\n"));
    }
    if !body.is_empty() {
        req.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).await.unwrap();
    if !body.is_empty() {
        stream.write_all(body).await.unwrap();
    }
    let mut resp = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut stream, &mut resp)
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&resp);
    let status = text
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    let body_start = resp
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|i| i + 4)
        .unwrap_or(resp.len());
    (status, resp[body_start..].to_vec())
}

// ---------- 生命周期集成测试公共构件 ----------

const BIN: &str = env!("CARGO_BIN_EXE_coloop-mock-acp");

static TAG_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn unique_tag() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let n = TAG_COUNTER.fetch_add(1, Ordering::SeqCst);
    format!("{}-{}-{}", std::process::id(), nanos, n)
}

pub fn temp_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("coloop-life-{}", unique_tag()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 整个测试二进制共享的数据目录（审计库 / 自检记录 / 自定义 Agent 登记表）。
/// 登记表来自进程级环境变量，若每个用例各设一个目录会在并发下互相覆盖，
/// 因此进程内只设一次、全用例复用；审计记录按 session_id 过滤，互不串扰。
static SHARED_DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn ensure_shared_env() -> PathBuf {
    SHARED_DIR
        .get_or_init(|| {
            let dir =
                std::env::temp_dir().join(format!("coloop-life-shared-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            unsafe {
                std::env::set_var("COLOOP_AUDIT_DB", dir.join("audit.db"));
            }
            dir
        })
        .clone()
}

pub fn git(root: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("git 启动失败：{e}"));
    if !out.status.success() {
        panic!(
            "git {args:?} 失败：{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// 初始化一个带初始提交的临时 git 仓库（含 .project-os 运行态文件）。
pub fn init_git_repo(root: &Path) {
    std::fs::create_dir_all(root).unwrap();
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["config", "user.name", "tester"]);
    git(root, &["config", "user.email", "tester@local"]);
    std::fs::write(root.join("README.md"), "hello\n").unwrap();
    std::fs::create_dir_all(root.join(".project-os")).unwrap();
    std::fs::write(root.join(".project-os/tasks.json"), "[]\n").unwrap();
    std::fs::write(root.join(".project-os/memory.json"), "{}\n").unwrap();
    std::fs::write(root.join(".project-os/knowledge.json"), "[]\n").unwrap();
    std::fs::write(root.join(".project-os/policy.json"), "{}\n").unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "init"]);
}

/// 登记一个指向 mock 夹件的自定义 ACP Agent，并写入自检记录绕过派发硬门禁。
static REG_LOCK: Mutex<()> = Mutex::new(());

pub fn register_mock(agent_id: &str, scenario: &str, reply: Option<&str>, extra: &[&str]) {
    ensure_shared_env();
    let _guard = REG_LOCK.lock().unwrap();
    let mut args = vec!["--scenario".to_string(), scenario.to_string()];
    if let Some(r) = reply {
        args.push("--reply".to_string());
        args.push(r.to_string());
    }
    for e in extra {
        args.push(e.to_string());
    }
    let entry = CustomAcpAgent {
        id: agent_id.to_string(),
        display: format!("Mock {}", agent_id),
        bin: BIN.to_string(),
        args,
        login_command: None,
        login_hint: None,
    };
    coloop_core::agent::save_custom_agent(entry).expect("登记 mock Agent 失败");
    let aid = AgentId::parse(agent_id).expect("解析 Agent id");
    save_check_record(
        aid,
        &AgentCheck {
            agent: agent_id.to_string(),
            display: "Mock".to_string(),
            ok: true,
            probes: vec![],
        },
    );
}

/// 启动隔离的测试服务（审计库 / Agent 登记表落在临时目录）。
pub async fn setup_service() -> (ServerHandle, Host, PathBuf) {
    ensure_shared_env();
    let dir = temp_dir();
    let (tx, _rx) = tokio::sync::broadcast::channel::<coloop_service::HostEvent>(16);
    let host = Host::new(dir.clone(), "life-test".to_string(), tx);
    let mut config = ServerConfig::new(dir.clone(), "0.1.0".to_string(), BindConfig::Loopback);
    config.prefer_port = 0;
    let handle = start_server(Arc::new(host.clone()), config)
        .await
        .expect("启动测试服务失败");
    (handle, host, dir)
}
