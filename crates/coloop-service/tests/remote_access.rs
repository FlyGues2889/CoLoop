//! 5C 远程接入命令集成测试：偏好读取 / 保存重绑 / 配对码 / 设备列表与撤销。

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{json, Value};
use tokio::sync::broadcast;

use coloop_service::{
    start_server, BindConfig, Host, HostEvent, ServerConfig, ServerHandle,
};

/// 用真实业务 Host 起一个测试服务，并注入服务句柄。
async fn setup_real(bind: BindConfig) -> (ServerHandle, Host, PathBuf) {
    let dir = common::temp_data_dir();
    let (tx, _rx) = broadcast::channel::<HostEvent>(16);
    let host = Host::new(dir.clone(), "test-service".to_string(), tx);
    let mut config = ServerConfig::new(dir.clone(), "0.1.0".to_string(), bind);
    // 测试用随机端口，避免并行抢占 45871。
    config.prefer_port = 0;
    let handle = start_server(Arc::new(host.clone()), config)
        .await
        .expect("启动服务失败");
    host.set_server_handle(handle.clone());
    (handle, host, dir)
}

fn call(host: &Host, method: &str, params: Value) -> Result<Value, String> {
    coloop_service::routes::dispatch(host, method, params).map_err(|e| e.message)
}

#[tokio::test(flavor = "multi_thread")]
async fn remote_get_defaults_to_loopback_and_pair_start_rejected() {
    let (handle, host, _dir) = setup_real(BindConfig::Loopback).await;

    let got = call(&host, "service_remote_get", json!({})).unwrap();
    assert_eq!(got["enabled"], false);
    assert_eq!(got["mode"], "loopback");
    assert_eq!(got["activeMode"], "loopback");
    assert!(
        got["urls"]
            .as_array()
            .unwrap()
            .iter()
            .any(|u| u.as_str().unwrap().contains("127.0.0.1"))
    );

    // 回环模式下配对码生成应被拒绝。
    let pair = call(&host, "service_pair_start", json!({}));
    assert!(pair.is_err(), "回环模式不应生成配对码");
    handle.shutdown();
}

#[tokio::test(flavor = "multi_thread")]
async fn remote_set_lan_then_get_reflects_state() {
    let (handle, host, _dir) = setup_real(BindConfig::Loopback).await;
    let port = handle.port();

    // 非法端口直接拒绝，不触发重绑。
    let bad = call(
        &host,
        "service_remote_set",
        json!({ "enabled": true, "mode": "lan", "ip": "", "port": 0 }),
    );
    assert!(bad.is_err());

    let set = call(
        &host,
        "service_remote_set",
        json!({ "enabled": true, "mode": "lan", "ip": "", "port": port }),
    )
    .unwrap();
    assert_eq!(set["enabled"], true);
    assert_eq!(set["activeMode"], "lan");

    let got = call(&host, "service_remote_get", json!({})).unwrap();
    assert_eq!(got["activeMode"], "lan");
    assert_eq!(got["port"], port);

    // 关掉总开关后回退到回环。
    let off = call(
        &host,
        "service_remote_set",
        json!({ "enabled": false, "mode": "loopback", "ip": "", "port": port }),
    )
    .unwrap();
    assert_eq!(off["activeMode"], "loopback");
    handle.shutdown();
}

#[tokio::test(flavor = "multi_thread")]
async fn pair_start_after_remote_on_returns_code_and_expiry() {
    let (handle, host, _dir) = setup_real(BindConfig::Loopback).await;
    call(
        &host,
        "service_remote_set",
        json!({ "enabled": true, "mode": "lan", "ip": "", "port": handle.port() }),
    )
    .unwrap();

    let pair = call(&host, "service_pair_start", json!({})).unwrap();
    let code = pair["code"].as_str().unwrap();
    assert_eq!(code.len(), 6);
    assert!(code.chars().all(|c| c.is_ascii_digit()));
    let expires = pair["expiresAt"].as_i64().unwrap();
    assert!(expires > chrono::Utc::now().timestamp_millis());
    assert!(pair["urls"].is_array());
    handle.shutdown();
}

#[tokio::test(flavor = "multi_thread")]
async fn devices_list_and_revoke() {
    let (handle, host, _dir) = setup_real(BindConfig::Any).await;

    // 经配对端点接入一台设备。
    let pair = handle.pair_start().unwrap();
    let body = common::body(json!({ "code": pair.code, "deviceName": "测试设备" }));
    let (status, resp) = common::http_request(
        handle.port(),
        "POST",
        "/v1/pair",
        &body,
        None,
    )
    .await;
    assert_eq!(status, 200);
    let _: Value = serde_json::from_slice(&resp).unwrap();

    let devices = call(&host, "service_devices", json!({})).unwrap();
    let arr = devices.as_array().unwrap();
    assert_eq!(arr.len(), 1);
    let dev = &arr[0];
    assert_eq!(dev["name"], "测试设备");
    assert!(dev["createdAt"].as_i64().unwrap() > 0);
    assert!(dev["lastSeenAt"].as_i64().unwrap() > 0);
    assert!(!dev["lastIp"].as_str().unwrap().is_empty());
    let id = dev["id"].as_str().unwrap().to_string();

    let revoked = call(&host, "service_device_revoke", json!({ "id": id })).unwrap();
    assert_eq!(revoked, true);

    let left = call(&host, "service_devices", json!({})).unwrap();
    assert_eq!(left.as_array().unwrap().len(), 0);
    handle.shutdown();
}
