//! coloop-service 集成测试：身份、认证、RPC、事件广播、配对、撤销、Origin、重绑、静态资源。

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

use coloop_service::{
    start_server, BindConfig, Role, ServerConfig, ServerHandle,
};
use common::{FakeHost, Ws};

/// 启动一个测试服务，返回句柄、Host 句柄与数据目录。
async fn setup(bind: BindConfig) -> (ServerHandle, Arc<FakeHost>, PathBuf) {
    let host = Arc::new(FakeHost::new());
    let dir = common::temp_data_dir();
    let mut config = ServerConfig::new(dir.clone(), "0.1.0".to_string(), bind);
    // 测试用随机端口，避免并行运行时多个测试服务在 45871 上抢占同一监听套接字。
    config.prefer_port = 0;
    let handle = start_server(host.clone(), config)
        .await
        .expect("启动服务失败");
    (handle, host, dir)
}

/// 读取 WebSocket 关闭帧并断言关闭码。
async fn expect_close(ws: &mut Ws, expected: u16) {
    use futures_util::StreamExt;
    loop {
        let item = ws.next().await.expect("连接已断开");
        let msg = item.expect("读取关闭帧失败");
        match msg {
            Message::Close(frame) => {
                let code = frame
                    .map(|f| u16::from(f.code))
                    .unwrap_or(0);
                assert_eq!(code, expected, "关闭码不符");
                return;
            }
            Message::Text(_) => continue,
            _ => continue,
        }
    }
}

#[tokio::test]
async fn identity_endpoint_returns_expected_fields() {
    let (handle, _host, _dir) = setup(BindConfig::Loopback).await;
    let (status, body) = common::http_request(
        handle.port(),
        "GET",
        "/v1/identity",
        &[],
        None,
    )
    .await;
    assert_eq!(status, 200);
    let value: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(value["app"], "CoLoop");
    assert_eq!(value["protocol"], 1);
    assert_eq!(value["version"], "0.1.0");
    assert_eq!(value["service_id"].as_str().unwrap().len(), 16);
    assert_eq!(value["service_id"], handle.service_id());
    handle.shutdown();
}

#[tokio::test]
async fn unauthenticated_request_is_rejected() {
    let (handle, _host, _dir) = setup(BindConfig::Loopback).await;
    let mut ws = common::ws_connect(handle.port()).await;
    common::send_msg(
        &mut ws,
        json!({ "id": 1, "method": "echo", "params": {} }),
    )
    .await;
    expect_close(&mut ws, 4001).await;
    handle.shutdown();
}

#[tokio::test]
async fn wrong_token_closes_4001() {
    let (handle, _host, _dir) = setup(BindConfig::Loopback).await;
    let mut ws = common::ws_connect(handle.port()).await;
    common::send_msg(
        &mut ws,
        json!({ "op": "auth", "token": "not-a-valid-token" }),
    )
    .await;
    expect_close(&mut ws, 4001).await;
    handle.shutdown();
}

#[tokio::test]
async fn local_auth_welcome_and_dispatch() {
    let (handle, host, _dir) = setup(BindConfig::Loopback).await;
    let mut ws = common::ws_connect(handle.port()).await;
    let welcome = common::auth(&mut ws, handle.token()).await;
    assert_eq!(welcome["op"], "welcome");
    assert_eq!(welcome["role"], "local");

    let resp = common::rpc_call(
        &mut ws,
        json!(1),
        "echo",
        json!({ "text": "你好", "n": 3 }),
    )
    .await;
    assert_eq!(resp["ok"], true);
    assert_eq!(resp["result"]["text"], "你好");
    assert_eq!(resp["result"]["n"], 3);

    let resp = common::rpc_call(&mut ws, json!(2), "no_such_method", json!({})).await;
    assert_eq!(resp["ok"], false);
    assert_eq!(resp["code"], "not_found");

    let calls = host.calls.lock().unwrap();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].2, Role::Local);
    handle.shutdown();
}

#[tokio::test]
async fn event_broadcast_received_by_local_connection() {
    let (handle, host, _dir) = setup(BindConfig::Loopback).await;
    let mut ws = common::ws_connect(handle.port()).await;
    common::auth(&mut ws, handle.token()).await;

    let _ = host.events.send(coloop_service::HostEvent {
        name: "task-changed".to_string(),
        payload: json!({ "id": "t1", "reason": "task_updated" }),
    });

    let event = common::recv_json(&mut ws).await;
    assert_eq!(event["event"], "task-changed");
    assert_eq!(event["payload"]["id"], "t1");
    assert_eq!(event["payload"]["reason"], "task_updated");
    handle.shutdown();
}

#[tokio::test]
async fn pair_flow_issues_token_and_stores_hash_only() {
    let (handle, _host, dir) = setup(BindConfig::Any).await;
    let pair = handle.pair_start().unwrap();
    assert_eq!(pair.code.len(), 6);
    assert!(pair.urls.iter().any(|u| u.starts_with("http://localhost:")));

    let body = common::body(json!({
        "code": pair.code,
        "deviceName": "测试设备"
    }));
    let (status, resp) = common::http_request(
        handle.port(),
        "POST",
        "/v1/pair",
        &body,
        None,
    )
    .await;
    assert_eq!(status, 200);
    let value: Value = serde_json::from_slice(&resp).unwrap();
    let token = value["token"].as_str().unwrap().to_string();
    assert_eq!(token.len(), 32);

    // 磁盘上只存哈希，不落明文令牌。
    let devices = std::fs::read_to_string(dir.join("devices.json")).unwrap();
    assert!(!devices.contains(&token));
    assert!(devices.chars().count() >= 64);

    let devices = handle.devices();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].name, "测试设备");
    handle.shutdown();
}

#[tokio::test]
async fn repeated_wrong_code_invalidates_pair() {
    let (handle, _host, _dir) = setup(BindConfig::Any).await;
    let pair = handle.pair_start().unwrap();

    for _ in 0..4 {
        let body = common::body(json!({
            "code": "000000",
            "deviceName": "x"
        }));
        let (status, _) = common::http_request(
            handle.port(),
            "POST",
            "/v1/pair",
            &body,
            None,
        )
        .await;
        assert!(status == 400 || status == 401);
    }

    // 第 5 次失败：配对码作废。
    let body = common::body(json!({
        "code": "000000",
        "deviceName": "x"
    }));
    let (status, resp) = common::http_request(
        handle.port(),
        "POST",
        "/v1/pair",
        &body,
        None,
    )
    .await;
    assert_eq!(status, 403);
    let value: Value = serde_json::from_slice(&resp).unwrap();
    assert!(value["error"].as_str().unwrap().contains("作废"));

    // 原配对码已作废，正确码也换不到令牌（可能同时触发全局锁定，返回 403 或 429）。
    let body = common::body(json!({
        "code": pair.code,
        "deviceName": "y"
    }));
    let (status, _) = common::http_request(
        handle.port(),
        "POST",
        "/v1/pair",
        &body,
        None,
    )
    .await;
    assert!(status != 200, "作废/锁定后正确码不应换令牌，收到 {status}");
    handle.shutdown();
}

#[tokio::test]
async fn pair_is_rejected_in_loopback_mode() {
    let (handle, _host, _dir) = setup(BindConfig::Loopback).await;
    let body = common::body(json!({
        "code": "123456",
        "deviceName": "x"
    }));
    let (status, _) = common::http_request(
        handle.port(),
        "POST",
        "/v1/pair",
        &body,
        None,
    )
    .await;
    assert_eq!(status, 403);
    handle.shutdown();
}

#[tokio::test]
async fn remote_call_to_local_method_is_forbidden() {
    let (handle, host, _dir) = setup(BindConfig::Any).await;
    host.local_only
        .lock()
        .unwrap()
        .insert("pair_start".to_string());

    let pair = handle.pair_start().unwrap();
    let body = common::body(json!({
        "code": pair.code,
        "deviceName": "远程设备"
    }));
    let (status, resp) = common::http_request(
        handle.port(),
        "POST",
        "/v1/pair",
        &body,
        None,
    )
    .await;
    assert_eq!(status, 200);
    let token = serde_json::from_slice::<Value>(&resp)
        .unwrap()
        ["token"]
        .as_str()
        .unwrap()
        .to_string();

    let mut ws = common::ws_connect(handle.port()).await;
    let welcome = common::auth(&mut ws, &token).await;
    assert_eq!(welcome["role"], "remote");

    let resp = common::rpc_call(&mut ws, json!(1), "pair_start", json!({})).await;
    assert_eq!(resp["ok"], false);
    assert_eq!(resp["code"], "forbidden");
    handle.shutdown();
}

#[tokio::test]
async fn revoke_device_kicks_online_connection_and_rejects_token() {
    let (handle, _host, _dir) = setup(BindConfig::Any).await;
    let pair = handle.pair_start().unwrap();
    let body = common::body(json!({
        "code": pair.code,
        "deviceName": "待撤销设备"
    }));
    let (status, resp) = common::http_request(
        handle.port(),
        "POST",
        "/v1/pair",
        &body,
        None,
    )
    .await;
    assert_eq!(status, 200);
    let token = serde_json::from_slice::<Value>(&resp)
        .unwrap()
        ["token"]
        .as_str()
        .unwrap()
        .to_string();

    let mut ws = common::ws_connect(handle.port()).await;
    common::auth(&mut ws, &token).await;

    let devices = handle.devices();
    let device_id = devices[0].id.clone();
    let removed = handle.revoke_device(&device_id).unwrap();
    assert!(removed);

    // 在线连接被踢下线。
    expect_close(&mut ws, 4001).await;

    // 撤销后旧令牌再连被拒绝。
    let mut ws2 = common::ws_connect(handle.port()).await;
    common::send_msg(&mut ws2, json!({ "op": "auth", "token": token })).await;
    expect_close(&mut ws2, 4001).await;
    handle.shutdown();
}

#[tokio::test]
async fn mismatched_origin_is_rejected() {
    let (handle, _host, _dir) = setup(BindConfig::Loopback).await;
    let (status, _) = common::http_request(
        handle.port(),
        "GET",
        "/v1/rpc",
        &[],
        Some("http://evil.example.com"),
    )
    .await;
    assert_eq!(status, 403);
    handle.shutdown();
}

#[tokio::test]
async fn reconfigure_switches_bind_and_keeps_service_alive() {
    let (handle, _host, _dir) = setup(BindConfig::Loopback).await;
    assert!(!handle.remote_enabled());

    let info = handle.reconfigure(BindConfig::Any).await.unwrap();
    assert!(handle.remote_enabled());
    assert_eq!(info.bind, "any");
    assert!(info.remote_enabled);

    // 重绑后身份端点仍然可用。
    let (status, _) = common::http_request(
        handle.port(),
        "GET",
        "/v1/identity",
        &[],
        None,
    )
    .await;
    assert_eq!(status, 200);

    let info = handle.reconfigure(BindConfig::Loopback).await.unwrap();
    assert!(!handle.remote_enabled());
    assert_eq!(info.bind, "loopback");
    handle.shutdown();
}

#[tokio::test]
async fn static_fallback_page_when_no_dist() {
    let (handle, _host, _dir) = setup(BindConfig::Loopback).await;
    let (status, body) = common::http_request(handle.port(), "GET", "/", &[], None).await;
    assert_eq!(status, 200);
    let text = String::from_utf8_lossy(&body);
    assert!(text.contains("前端未构建"));
    handle.shutdown();
}

#[tokio::test]
async fn static_dist_serves_files_and_blocks_traversal() {
    let dist = common::temp_data_dir();
    std::fs::write(dist.join("index.html"), "<h1>CoLoop</h1>").unwrap();
    std::fs::write(dist.join("app.js"), "console.log(1);").unwrap();

    let host = Arc::new(FakeHost::new());
    let dir = common::temp_data_dir();
    let mut config = ServerConfig::new(dir.clone(), "0.1.0".to_string(), BindConfig::Loopback);
    config.prefer_port = 0;
    config.dist_dir = Some(dist);
    let handle = start_server(host, config).await.unwrap();

    let (status, body) = common::http_request(handle.port(), "GET", "/", &[], None).await;
    assert_eq!(status, 200);
    assert!(String::from_utf8_lossy(&body).contains("<h1>CoLoop</h1>"));

    let (status, body) = common::http_request(handle.port(), "GET", "/app.js", &[], None).await;
    assert_eq!(status, 200);
    assert_eq!(body, b"console.log(1);");

    // 路径穿越被拒。
    let (status, _) = common::http_request(handle.port(), "GET", "/../src-tauri/Cargo.toml", &[], None).await;
    assert_eq!(status, 403);
    handle.shutdown();
}

#[tokio::test]
async fn service_json_is_written_with_required_fields() {
    let (handle, _host, dir) = setup(BindConfig::Loopback).await;
    let text = std::fs::read_to_string(dir.join("service.json")).unwrap();
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["port"].as_u64().unwrap(), handle.port() as u64);
    assert_eq!(value["token"].as_str().unwrap().len(), 32);
    assert_eq!(value["protocol"], 1);
    assert_eq!(value["pid"].as_u64().unwrap(), std::process::id() as u64);
    assert!(!value["startedAt"].as_str().unwrap().is_empty());
    handle.shutdown();
}



