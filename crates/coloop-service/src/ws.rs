//! WebSocket JSON-RPC 会话：认证、角色拦截、请求分发与事件推送。
//!
//! 协议约定：
//! - 连上后 5 秒内必须发 `{"op":"auth","token":"…"}`；失败 `close(4001)`；
//! - 成功回 `{"op":"welcome","protocol":1,"role":"local"|"remote"}` 并开始推事件；
//! - 请求 `{"id":…,"method":"…","params":{…}}` →
//!   `{"id":…,"ok":true,"result":…}` / `{"id":…,"ok":false,"error":…,"code":…}`；
//! - 事件 `{"event":"<name>","payload":<value>}`；
//! - 未认证只允许 `auth` / `ping`；其余请求在认证阶段直接拒绝；
//! - `ping` 回 `pong`；单消息上限 32MB。

use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, WebSocketConfig};
use tokio_tungstenite::tungstenite::{Bytes, Message};
use tokio_tungstenite::{accept_async_with_config, WebSocketStream};

use crate::protocol::{Role, RpcErrorCode};
use crate::state::ServerState;
use crate::stream::PrefixedStream;

/// 认证超时时间。
const AUTH_TIMEOUT: Duration = Duration::from_secs(5);
/// 单消息 / 单帧上限（32MB）。
const MAX_MESSAGE: usize = 32 * 1024 * 1024;

type WsStream = WebSocketStream<PrefixedStream<TcpStream>>;
type WsSink = futures_util::stream::SplitSink<WsStream, Message>;

/// 运行一条 WebSocket 会话。
pub(crate) async fn run_session(
    state: Arc<ServerState>,
    stream: PrefixedStream<TcpStream>,
    peer_ip: String,
) -> Result<(), String> {
    let mut config = WebSocketConfig::default();
    config.max_message_size = Some(MAX_MESSAGE);
    config.max_frame_size = Some(MAX_MESSAGE);
    let mut ws = accept_async_with_config(stream, Some(config))
        .await
        .map_err(|e| format!("WebSocket 握手失败：{e}"))?;

    // 认证阶段：首条消息必须是 auth。
    let (role, device_id) = match authenticate(&state, &mut ws, &peer_ip).await {
        Ok(pair) => pair,
        Err(e) => {
            coloop_core::log_warn!("[service] 认证失败：{e}");
            return Ok(());
        }
    };

    crate::commands::diagnostics::record_ws_event("connect", &peer_ip);

    let close = Arc::new(tokio::sync::Notify::new());
    let conn_id = state.registry.register(device_id.clone(), close.clone());

    let inner = session_inner(state.clone(), ws, role, device_id, peer_ip.clone(), close).await;

    state.registry.unregister(conn_id);
    crate::commands::diagnostics::record_ws_event("disconnect", &peer_ip);
    inner
}

/// 认证：校验令牌，返回角色与设备 id；失败关闭连接（4001）。
async fn authenticate(
    state: &ServerState,
    ws: &mut WsStream,
    peer_ip: &str,
) -> Result<(Role, Option<String>), String> {
    let first = match tokio::time::timeout(AUTH_TIMEOUT, read_text(ws)).await {
        Ok(Ok(text)) => text,
        Ok(Err(e)) => {
            close_with_code(ws, 4001).await;
            return Err(e);
        }
        Err(_) => {
            close_with_code(ws, 4001).await;
            return Err("认证超时".to_string());
        }
    };
    let auth_value: Value = match serde_json::from_str(&first) {
        Ok(v) => v,
        Err(_) => {
            close_with_code(ws, 4001).await;
            return Err("认证消息不是合法 JSON".to_string());
        }
    };

    let token = match auth_value.get("token").and_then(|v| v.as_str()) {
        Some(t) => t,
        None => {
            close_with_code(ws, 4001).await;
            return Err("缺少令牌 token".to_string());
        }
    };

    if token == state.master_token {
        return Ok((Role::Local, None));
    }

    let found = state.devices.read().unwrap().find_by_token(token);
    let info = match found {
        Some(info) => info,
        None => {
            close_with_code(ws, 4001).await;
            return Err("令牌无效".to_string());
        }
    };
    let touch_result = state.devices.write().unwrap().touch(&info.id, peer_ip);
    if let Err(e) = touch_result {
        close_with_code(ws, 4001).await;
        return Err(format!("更新设备状态失败：{e}"));
    }
    Ok((Role::Remote, Some(info.id)))
}

/// 会话主体：欢迎消息、事件转发、请求分发。
async fn session_inner(
    state: Arc<ServerState>,
    mut ws: WsStream,
    role: Role,
    device_id: Option<String>,
    peer_ip: String,
    close: Arc<tokio::sync::Notify>,
) -> Result<(), String> {
    let welcome = serde_json::json!({
        "op": "welcome",
        "protocol": 1,
        "role": role.as_str(),
    });
    send_json(&mut ws, welcome).await?;

    let (sink, mut stream) = ws.split();
    let sink = Arc::new(Mutex::new(sink));

    // 事件转发任务。
    let mut events_rx = state.host.subscribe();
    let sink_events = sink.clone();
    let events_task = tokio::spawn(async move {
        while let Ok(event) = events_rx.recv().await {
            let msg = serde_json::json!({
                "event": event.name,
                "payload": event.payload,
            });
            if send_json_locked(&sink_events, msg).await.is_err() {
                break;
            }
        }
    });

    // 请求读取循环：同时监听撤销踢下线信号。
    loop {
        tokio::select! {
            _ = close.notified() => {
                let _ = send_close(&sink, 4001).await;
                events_task.abort();
                return Ok(());
            }
            item = stream.next() => {
                let Some(item) = item else { break };
                let msg = match item {
                    Ok(msg) => msg,
                    Err(e) => {
                        coloop_core::log_warn!("[service] 连接读取错误：{e}");
                        break;
                    }
                };
                match msg {
                    Message::Text(text) => {
                        let value: Value = match serde_json::from_str(&text) {
                            Ok(v) => v,
                            Err(_) => {
                                let _ = send_error_locked(
                                    &sink,
                                    Value::Null,
                                    RpcErrorCode::BadRequest,
                                    "消息不是合法 JSON",
                                )
                                .await;
                                continue;
                            }
                        };
                        let op = value.get("op").and_then(|v| v.as_str());
                        match op {
                            Some("ping") => {
                                let _ = send_pong(&sink).await;
                            }
                            Some("auth") => {
                                // 重复认证忽略（已认证连接）。
                            }
                            _ => {
                                handle_request(&state, &sink, role, &value).await;
                            }
                        }
                    }
                    Message::Binary(_) => {
                        let _ = send_error_locked(
                            &sink,
                            Value::Null,
                            RpcErrorCode::BadRequest,
                            "不支持二进制消息",
                        )
                        .await;
                    }
                    Message::Close(_) => break,
                    Message::Ping(ping) => {
                        let _ = send_pong_bytes(&sink, ping).await;
                    }
                    Message::Pong(_) => continue,
                    Message::Frame(_) => continue,
                }
            }
        }
    }

    events_task.abort();
    let _ = device_id;
    let _ = peer_ip;
    Ok(())
}

/// 处理一条 JSON-RPC 请求。
async fn handle_request(
    state: &Arc<ServerState>,
    sink: &Arc<Mutex<WsSink>>,
    role: Role,
    value: &Value,
) {
    let id = value.get("id").cloned().unwrap_or(Value::Null);
    let Some(method) = value.get("method").and_then(|v| v.as_str()) else {
        let _ = send_error_locked(sink, id, RpcErrorCode::BadRequest, "缺少 method").await;
        return;
    };
    let params = value.get("params").cloned().unwrap_or(Value::Null);

    // local_only 拦截：remote 一律 forbidden，不依赖业务实现。
    if state.host.local_only(method) && role == Role::Remote {
        let _ = send_error_locked(
            sink,
            id,
            RpcErrorCode::Forbidden,
            "该方法仅允许本机调用",
        )
        .await;
        return;
    }

    let result = state.host.dispatch(method, params, role);
    match result {
        Ok(result) => {
            let resp = serde_json::json!({ "id": id, "ok": true, "result": result });
            let _ = send_json_locked(sink, resp).await;
        }
        Err(err) => {
            let _ = send_error_locked(sink, id, err.code, &err.message).await;
        }
    }
}

// ---------- 收发辅助 ----------

async fn read_text(ws: &mut WsStream) -> Result<String, String> {
    loop {
        let Some(item) = ws.next().await else {
            return Err("连接已断开".to_string());
        };
        let msg = item.map_err(|e| format!("读取消息失败：{e}"))?;
        match msg {
            Message::Text(text) => return Ok(text.to_string()),
            Message::Close(_) => {
                close_with_code(ws, 4001).await;
                return Err("对端关闭".to_string());
            }
            Message::Ping(ping) => {
                let _ = ws.send(Message::Pong(ping)).await;
            }
            _ => continue,
        }
    }
}

async fn send_json(ws: &mut WsStream, value: Value) -> Result<(), String> {
    let text = serde_json::to_string(&value).map_err(|e| format!("序列化消息失败：{e}"))?;
    ws.send(Message::Text(text.into()))
        .await
        .map_err(|e| format!("发送消息失败：{e}"))
}

async fn send_json_locked(
    sink: &Arc<Mutex<WsSink>>,
    value: Value,
) -> Result<(), String> {
    let text = serde_json::to_string(&value).map_err(|e| format!("序列化消息失败：{e}"))?;
    let mut guard = sink.lock().await;
    guard
        .send(Message::Text(text.into()))
        .await
        .map_err(|e| format!("发送消息失败：{e}"))
}

async fn send_error_locked(
    sink: &Arc<Mutex<WsSink>>,
    id: Value,
    code: RpcErrorCode,
    message: &str,
) -> Result<(), String> {
    let resp = serde_json::json!({
        "id": id,
        "ok": false,
        "error": message,
        "code": code.as_str(),
    });
    send_json_locked(sink, resp).await
}

/// 通过已拆分的 sink 发送关闭帧并刷新。
async fn send_close(sink: &Arc<Mutex<WsSink>>, code: u16) -> Result<(), String> {
    let frame = CloseFrame {
        code: CloseCode::Library(code),
        reason: "".into(),
    };
    let mut guard = sink.lock().await;
    guard
        .send(Message::Close(Some(frame)))
        .await
        .map_err(|e| format!("发送关闭帧失败：{e}"))?;
    guard.flush().await.map_err(|e| format!("刷新关闭帧失败：{e}"))
}

async fn send_pong(sink: &Arc<Mutex<WsSink>>) -> Result<(), String> {
    let mut guard = sink.lock().await;
    guard
        .send(Message::Pong(Bytes::new()))
        .await
        .map_err(|e| format!("发送 pong 失败：{e}"))
}

async fn send_pong_bytes(
    sink: &Arc<Mutex<WsSink>>,
    ping: Bytes,
) -> Result<(), String> {
    let mut guard = sink.lock().await;
    guard
        .send(Message::Pong(ping))
        .await
        .map_err(|e| format!("发送 pong 失败：{e}"))
}

async fn close_with_code(ws: &mut WsStream, code: u16) {
    let frame = CloseFrame {
        code: CloseCode::Library(code),
        reason: "".into(),
    };
    let _ = ws.send(Message::Close(Some(frame))).await;
    let _ = ws.flush().await;
}
