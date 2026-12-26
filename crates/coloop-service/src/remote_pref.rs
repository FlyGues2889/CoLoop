//! 远程接入偏好（`remote.json`）：总开关 / 监听方式 / 网卡 IP / 端口持久化。

use std::net::Ipv4Addr;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::config::BindConfig;
use crate::net_ifaces::IfaceIp;

/// 默认优先端口（被占用时由服务改用系统分配端口）。
pub const DEFAULT_PORT: u16 = 45871;

/// 远程接入偏好（与前端 `service_remote_get/set` 字段对齐）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RemotePref {
    /// 总开关：允许其他设备访问。
    pub enabled: bool,
    /// 监听方式：`loopback` | `lan` | `specific`。
    pub mode: String,
    /// 指定网卡 IP（`mode = specific` 时有效）。
    pub ip: String,
    /// 监听端口（1–65535）。
    pub port: u16,
}

impl Default for RemotePref {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: "loopback".to_string(),
            ip: String::new(),
            port: DEFAULT_PORT,
        }
    }
}

impl RemotePref {
    /// 从数据目录加载偏好；文件缺失 / 损坏时按默认（关闭、仅本机）处理。
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join("remote.json");
        match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    /// 落盘到 `data_dir/remote.json`。
    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(data_dir).map_err(|e| format!("创建数据目录失败：{e}"))?;
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| format!("序列化远程偏好失败：{e}"))?;
        std::fs::write(data_dir.join("remote.json"), text)
            .map_err(|e| format!("写入 remote.json 失败：{e}"))
    }
}

/// 偏好 → 初始绑定；总开关关闭时一律回环。
pub fn bind_from_pref(pref: &RemotePref) -> BindConfig {
    if !pref.enabled {
        return BindConfig::Loopback;
    }
    match pref.mode.as_str() {
        "lan" => BindConfig::Any,
        "specific" => pref
            .ip
            .parse::<Ipv4Addr>()
            .map(BindConfig::Specific)
            .unwrap_or(BindConfig::Loopback),
        _ => BindConfig::Loopback,
    }
}

/// 绑定方式 → 前端契约枚举（`loopback` | `lan` | `specific`）。
pub fn active_mode_label(bind: &BindConfig) -> &'static str {
    match bind {
        BindConfig::Loopback => "loopback",
        BindConfig::Any => "lan",
        BindConfig::Specific(_) => "specific",
    }
}

/// 按当前绑定方式生成可访问地址列表。
pub fn urls_for(bind: &BindConfig, port: u16, lan_ips: &[IfaceIp]) -> Vec<String> {
    match bind {
        BindConfig::Loopback => vec![format!("http://127.0.0.1:{port}")],
        BindConfig::Any => lan_ips
            .iter()
            .map(|i| format!("http://{}:{port}", i.ip))
            .collect(),
        BindConfig::Specific(ip) => vec![format!("http://{ip}:{port}")],
    }
}
