//! 集成测试公共构件：假 RpcHost、HTTP / WebSocket 客户端助手。

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio::sync::broadcast;
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};
use tokio_tungstenite::tungstenite::Message;

use coloop_service::{HostEvent, RpcError, RpcHost, Role};

/// 假业务 Host：记录调用，按方法名返回固定结果。
pub struct FakeHost {
    pub events: broadcast::Sender<HostEvent>,
    pub calls: Arc<Mutex<Vec<(String, Value, Role)>>>,
    pub local_only: Arc<Mutex<HashSet<String>>>,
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
pub fn temp_data_dir() -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("coloop-svc-test-{}-{nanos}", std::process::id()));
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
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n"
    );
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
