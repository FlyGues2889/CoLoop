//! 远程接入设置：监听配置、配对码、已配对设备（均 `local_only`，仅本机壳可调用）。

use std::net::Ipv4Addr;

use serde_json::{Value, json};

use crate::config::BindConfig;
use crate::host::Host;
use crate::net_ifaces::list_non_loopback_v4;
use crate::remote_pref::{RemotePref, active_mode_label, urls_for};
use crate::server::ServerHandle;

fn require_handle(host: &Host) -> Result<ServerHandle, String> {
    host.server_handle()
        .ok_or_else(|| "本地服务尚未就绪，请稍后重试".to_string())
}

/// 组装 `service_remote_get` 响应：偏好字段 + 当前实际监听状态。
fn pref_view(host: &Host, handle: &ServerHandle) -> Value {
    let pref = RemotePref::load(host.data_dir());
    let bind = handle.current_bind();
    let port = handle.port();
    let lan_ips = list_non_loopback_v4();
    let urls = urls_for(&bind, port, &lan_ips);
    json!({
        "enabled": pref.enabled,
        "mode": pref.mode,
        "ip": pref.ip,
        "port": pref.port,
        "activeBind": handle.bind_addr_string(),
        "activeMode": active_mode_label(&bind),
        "lanIps": lan_ips,
        "urls": urls,
    })
}

/// `service_remote_get`：读取远程接入偏好与当前监听状态。
pub(crate) fn remote_get(host: &Host) -> Result<Value, String> {
    let handle = require_handle(host)?;
    Ok(pref_view(host, &handle))
}

/// `service_remote_set`：校验并持久化偏好，随后按目标绑定重绑监听。
pub(crate) async fn remote_set(
    host: &Host,
    enabled: bool,
    mode: String,
    ip: String,
    port: u16,
) -> Result<Value, String> {
    if !(1..=65535).contains(&port) {
        return Err("端口需在 1–65535 之间".to_string());
    }
    let mode = match mode.as_str() {
        "loopback" | "lan" | "specific" => mode,
        other => return Err(format!("未知监听方式：{other}")),
    };
    let mut ip = ip.trim().to_string();
    let target = match mode.as_str() {
        "lan" => BindConfig::Any,
        "specific" => {
            let addr: Ipv4Addr = ip.parse().map_err(|_| "指定网卡 IP 格式不正确")?;
            ip = addr.to_string();
            BindConfig::Specific(addr)
        }
        _ => {
            ip = String::new();
            BindConfig::Loopback
        }
    };

    let handle = require_handle(host)?;
    let old_pref = RemotePref::load(host.data_dir());
    let new_pref = RemotePref {
        enabled,
        mode,
        ip: ip.clone(),
        port,
    };
    new_pref.save(host.data_dir())?;

    // 总开关关闭时一律回环；重绑失败回滚偏好并返回错误，不把服务留在半新半旧状态。
    let target_bind = if enabled {
        target
    } else {
        BindConfig::Loopback
    };
    if let Err(e) = handle.reconfigure(target_bind).await {
        let _ = old_pref.save(host.data_dir());
        return Err(format!("应用监听配置失败：{e}"));
    }
    Ok(pref_view(host, &handle))
}

fn expires_at_ms(rfc3339: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(rfc3339)
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(0)
}

/// `service_pair_start`：生成配对码；远程未开启时拒绝。
pub(crate) fn pair_start(host: &Host) -> Result<Value, String> {
    let handle = require_handle(host)?;
    if !handle.remote_enabled() {
        return Err("远程访问未开启，无法生成配对码".to_string());
    }
    let pair = handle.pair_start()?;
    let lan_ips = list_non_loopback_v4();
    let urls = urls_for(&handle.current_bind(), handle.port(), &lan_ips);
    Ok(json!({
        "code": pair.code,
        "expiresAt": expires_at_ms(&pair.expires_at),
        "urls": urls,
    }))
}

/// `service_devices`：列出已配对设备（时间戳为毫秒）。
pub(crate) fn devices(host: &Host) -> Result<Value, String> {
    let handle = require_handle(host)?;
    let list = handle
        .devices()
        .into_iter()
        .map(|d| {
            json!({
                "id": d.id,
                "name": d.name,
                "createdAt": expires_at_ms(&d.created_at),
                "lastSeenAt": expires_at_ms(&d.last_seen_at),
                "lastIp": d.last_ip,
            })
        })
        .collect::<Vec<_>>();
    Ok(json!(list))
}

/// `service_device_revoke`：撤销设备并踢掉活动连接。
pub(crate) fn revoke(host: &Host, id: String) -> Result<bool, String> {
    let handle = require_handle(host)?;
    handle.revoke_device(&id)
}
