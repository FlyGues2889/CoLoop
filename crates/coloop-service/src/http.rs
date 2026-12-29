//! HTTP 层：极简 HTTP/1.1 解析，身份 / 配对 / 静态资源端点分发。
//!
//! 与 WebSocket 共用同一个 tokio `TcpListener`；非 WS 请求读完即关闭连接。

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::pairing::{LimitReason, PairFailReason};
use crate::state::ServerState;
use crate::static_files::{self, StaticResult};
use crate::stream::PrefixedStream;

/// 读请求头的超时时间。
const HEAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
/// 请求体上限（64KB）。
const MAX_BODY: usize = 64 * 1024;

/// 解析后的请求头。
struct RequestHead {
    method: String,
    path: String,
    headers: HashMap<String, String>,
}

/// 处理一条入站连接。
pub(crate) async fn handle_connection(
    state: Arc<ServerState>,
    mut stream: TcpStream,
    peer: SocketAddr,
) -> Result<(), String> {
    let (head, leftover) = read_head(&mut stream).await?;
    let req = parse_head(&head)?;
    let peer_ip = peer.ip().to_string();

    match req.path.as_str() {
        "/v1/identity" => identity(&state, &mut stream).await,
        "/v1/rpc" => {
            let origin = req.headers.get("origin").map(|s| s.as_str());
            if !origin_allowed(&state, origin) {
                send_simple(&mut stream, 403, "forbidden", "Origin 不被允许").await?;
                return Ok(());
            }
            let prefixed = PrefixedStream::new(stream, head);
            crate::ws::run_session(state, prefixed, peer_ip).await
        }
        "/v1/pair" => pair(&state, &mut stream, &req, peer_ip, leftover).await,
        _ => {
            if req.method == "GET" {
                serve_static(&state, &mut stream, &req.path).await
            } else {
                send_simple(&mut stream, 404, "not_found", "路径不存在").await
            }
        }
    }
}

/// 读取请求头（直到 `\r\n\r\n`），返回 `(请求头字节, 头之后的残留字节)`。
///
/// 读套接字可能一次多读了请求体，残留字节必须保留，否则按 Content-Length
/// 续读请求体会一直等不到已经到达的数据。
async fn read_head(stream: &mut TcpStream) -> Result<(Vec<u8>, Vec<u8>), String> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    let result = tokio::time::timeout(HEAD_TIMEOUT, async {
        loop {
            let n = stream
                .read(&mut chunk)
                .await
                .map_err(|e| format!("读取请求头失败：{e}"))?;
            if n == 0 {
                return Err::<(), String>("连接已断开".to_string());
            }
            buf.extend_from_slice(&chunk[..n]);
            if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
            if buf.len() > MAX_BODY {
                return Err("请求头过长".to_string());
            }
        }
        Ok(())
    })
    .await;
    match result {
        Ok(Ok(())) => {
            let idx = buf
                .windows(4)
                .position(|w| w == b"\r\n\r\n")
                .ok_or("请求头缺少结束标记")?;
            let head = buf[..idx + 4].to_vec();
            let leftover = buf[idx + 4..].to_vec();
            Ok((head, leftover))
        }
        Ok(Err(e)) => Err(e),
        Err(_) => Err("读取请求头超时".to_string()),
    }
}

fn parse_head(buf: &[u8]) -> Result<RequestHead, String> {
    let text = std::str::from_utf8(buf).map_err(|_| "请求头非 UTF-8")?;
    let mut lines = text.split("\r\n");
    let request_line = lines.next().ok_or("缺少请求行")?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().ok_or("缺少方法")?.to_string();
    let path = parts.next().ok_or("缺少路径")?.to_string();

    let mut headers = HashMap::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        headers.insert(key.trim().to_ascii_lowercase(), value.trim().to_string());
    }
    Ok(RequestHead {
        method,
        path,
        headers,
    })
}

/// `GET /v1/identity`：免认证返回身份信息。
async fn identity(state: &ServerState, stream: &mut TcpStream) -> Result<(), String> {
    let body =
        serde_json::to_vec(&state.identity()).map_err(|e| format!("序列化身份信息失败：{e}"))?;
    send_json(stream, 200, "ok", &body).await
}

/// `POST /v1/pair`：凭配对码换取设备令牌。
async fn pair(
    state: &ServerState,
    stream: &mut TcpStream,
    req: &RequestHead,
    peer_ip: String,
    leftover: Vec<u8>,
) -> Result<(), String> {
    if req.method != "POST" {
        return send_simple(stream, 405, "bad_request", "仅支持 POST").await;
    }

    // 回环模式下远程接入关闭，配对端点拒绝服务。
    if !state.remote_enabled() {
        return send_simple(stream, 403, "forbidden", "远程访问未开启，配对不可用").await;
    }

    // 限流检查（不跨 await 持有写锁）。
    let peer_ip_addr: std::net::IpAddr = peer_ip
        .parse()
        .unwrap_or_else(|_| std::net::Ipv4Addr::UNSPECIFIED.into());
    let limit_err: Option<LimitReason> = {
        let mut limiter = state.limiter.write().unwrap();
        limiter.check(peer_ip_addr).err()
    };
    if let Some(reason) = limit_err {
        return send_simple(stream, 429, "too_many_requests", &reason.message()).await;
    }

    // 读取请求体。
    let content_length = req
        .headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    let body = if content_length > 0 {
        let mut body = vec![0u8; content_length];
        let take = std::cmp::min(leftover.len(), content_length);
        body[..take].copy_from_slice(&leftover[..take]);
        if take < content_length {
            stream
                .read_exact(&mut body[take..])
                .await
                .map_err(|e| format!("读取配对请求体失败：{e}"))?;
        }
        body
    } else {
        Vec::new()
    };

    let body_value: Value =
        serde_json::from_slice(&body).map_err(|_| "配对请求体不是合法 JSON".to_string())?;
    let code = body_value
        .get("code")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "缺少配对码 code".to_string())?;
    let device_name = body_value
        .get("deviceName")
        .and_then(|v| v.as_str())
        .unwrap_or("未命名设备")
        .trim()
        .to_string();
    if device_name.is_empty() || device_name.len() > 64 {
        return send_simple(
            stream,
            400,
            "bad_request",
            "设备名不能为空且不能超过 64 字符",
        )
        .await;
    }

    let attempt = state.pair.write().unwrap().attempt(code);
    match attempt {
        Ok(()) => {
            state.limiter.write().unwrap().record_success();
            let token = crate::crypto::random_token();
            let info = state
                .devices
                .write()
                .unwrap()
                .add(&device_name, &token, &peer_ip)?;
            coloop_core::log_info!("[service] 设备配对成功：{} ({})", info.name, info.id);
            let resp = serde_json::json!({ "token": token });
            send_json(
                stream,
                200,
                "ok",
                &serde_json::to_vec(&resp).unwrap_or_default(),
            )
            .await
        }
        Err(reason) => {
            state.limiter.write().unwrap().record_failure(peer_ip_addr);
            let status = match reason {
                PairFailReason::NoActiveCode | PairFailReason::Expired | PairFailReason::Used => {
                    400
                }
                PairFailReason::WrongCode(_) => 401,
                PairFailReason::Invalidated => 403,
            };
            send_simple(stream, status, reason_code(&reason), &reason.message()).await
        }
    }
}

fn reason_code(reason: &PairFailReason) -> &'static str {
    match reason {
        PairFailReason::NoActiveCode => "bad_request",
        PairFailReason::Expired => "bad_request",
        PairFailReason::Used => "bad_request",
        PairFailReason::WrongCode(_) => "unauthorized",
        PairFailReason::Invalidated => "forbidden",
    }
}

/// 静态资源托管。
async fn serve_static(
    state: &ServerState,
    stream: &mut TcpStream,
    url_path: &str,
) -> Result<(), String> {
    let dist = static_files::resolve_dist(&state.config);
    match static_files::serve(dist.as_deref(), url_path) {
        StaticResult::File { body, content_type } => {
            send_with_type(stream, 200, "ok", &content_type, &body).await
        }
        StaticResult::Fallback { body, content_type } => {
            send_with_type(stream, 200, "ok", &content_type, &body).await
        }
        StaticResult::Notice { body } => {
            send_with_type(stream, 200, "ok", "text/html; charset=utf-8", &body).await
        }
        StaticResult::Rejected => send_simple(stream, 403, "forbidden", "路径非法").await,
    }
}

/// Origin 校验：缺失 Origin 放行（非浏览器客户端）；浏览器 Origin 必须同源或白名单内。
fn origin_allowed(state: &ServerState, origin: Option<&str>) -> bool {
    let Some(origin) = origin else { return true };
    let lower = origin.to_ascii_lowercase();

    // Tauri webview 与开发服务器白名单。
    const WHITELIST: [&str; 4] = [
        "tauri://localhost",
        "http://tauri.localhost",
        "https://tauri.localhost",
        "http://localhost:1420",
    ];
    if WHITELIST.contains(&lower.as_str()) {
        return true;
    }

    let Some(rest) = lower.split("://").nth(1) else {
        return false;
    };
    let host_port = rest.split('/').next().unwrap_or("");
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().ok()),
        None => (host_port, None),
    };
    let port_ok = port == Some(*state.port.read().unwrap());
    let bound_ip = state.bind_addr().to_string();
    let host_ok = matches!(host, "localhost" | "127.0.0.1") || host == bound_ip;
    port_ok && host_ok
}

// ---------- 响应写入 ----------

async fn send_json(
    stream: &mut TcpStream,
    status: u16,
    code: &str,
    body: &[u8],
) -> Result<(), String> {
    send_with_type(
        stream,
        status,
        code,
        "application/json; charset=utf-8",
        body,
    )
    .await
}

async fn send_simple(
    stream: &mut TcpStream,
    status: u16,
    code: &str,
    message: &str,
) -> Result<(), String> {
    let body = serde_json::json!({ "error": message, "code": code });
    let body = serde_json::to_vec(&body).map_err(|e| format!("序列化响应失败：{e}"))?;
    send_json(stream, status, code, &body).await
}

async fn send_with_type(
    stream: &mut TcpStream,
    status: u16,
    _code: &str,
    content_type: &str,
    body: &[u8],
) -> Result<(), String> {
    let reason = reason_phrase(status);
    let mut head = String::new();
    head.push_str(&format!("HTTP/1.1 {status} {reason}\r\n"));
    head.push_str(&format!("Content-Type: {content_type}\r\n"));
    head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    head.push_str("Connection: close\r\n\r\n");
    stream
        .write_all(head.as_bytes())
        .await
        .map_err(|e| format!("写入响应头失败：{e}"))?;
    stream
        .write_all(body)
        .await
        .map_err(|e| format!("写入响应体失败：{e}"))?;
    stream
        .shutdown()
        .await
        .map_err(|e| format!("关闭连接失败：{e}"))?;
    Ok(())
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        _ => "Error",
    }
}
