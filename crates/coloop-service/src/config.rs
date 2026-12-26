//! 服务配置、绑定方式与对外描述结构。

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;

use serde::Serialize;

/// 默认优先端口（被占用时改用 `0` 让系统分配）。
pub const DEFAULT_PREFER_PORT: u16 = 45871;

/// 监听地址绑定方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindConfig {
    /// 仅本机回环（默认，远程接入关闭）。
    Loopback,
    /// 监听所有网卡 `0.0.0.0`（局域网开放）。
    Any,
    /// 指定某块网卡的 IPv4 地址。
    Specific(Ipv4Addr),
}

impl BindConfig {
    /// 解析为实际监听 IP 地址。
    pub fn addr(&self) -> IpAddr {
        match self {
            BindConfig::Loopback => IpAddr::V4(Ipv4Addr::LOCALHOST),
            BindConfig::Any => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            BindConfig::Specific(ip) => IpAddr::V4(*ip),
        }
    }

    /// 是否为回环绑定（回环模式下远程接入关闭，配对端点拒绝服务）。
    pub fn is_loopback(&self) -> bool {
        matches!(self, BindConfig::Loopback)
    }

    /// 线上可读名称。
    pub fn label(&self) -> &'static str {
        match self {
            BindConfig::Loopback => "loopback",
            BindConfig::Any => "any",
            BindConfig::Specific(_) => "specific",
        }
    }
}

/// 启动服务所需配置。
#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// 本机数据目录（存放 `service.json` / `devices.json` 等），由调用方传入；
    /// 测试使用临时目录。不放在 `.project-os` 之内。
    pub data_dir: PathBuf,
    /// 应用版本号（写入 identity 响应）。
    pub app_version: String,
    /// 初始绑定方式。
    pub bind: BindConfig,
    /// 优先端口；被占用时改用 `0` 由系统分配。
    pub prefer_port: u16,
    /// 前端静态资源目录（可选）。缺省时按环境变量 / 可执行文件同级 `dist` 探测。
    pub dist_dir: Option<PathBuf>,
}

impl ServerConfig {
    /// 用最小必填项构造配置，其余取默认值。
    pub fn new(data_dir: PathBuf, app_version: String, bind: BindConfig) -> Self {
        Self {
            data_dir,
            app_version,
            bind,
            prefer_port: DEFAULT_PREFER_PORT,
            dist_dir: None,
        }
    }
}

/// 一次绑定 / 重绑后的实际监听信息。
#[derive(Debug, Clone, Serialize)]
pub struct BoundInfo {
    /// 监听地址（IP:端口）。
    pub addr: String,
    /// 绑定方式名称。
    pub bind: String,
    /// 当前是否开启远程访问（非回环绑定）。
    pub remote_enabled: bool,
}

/// 已配对设备的对外信息（不含令牌哈希）。
#[derive(Debug, Clone, Serialize)]
pub struct DeviceInfo {
    /// 设备内部 id（随机 16 hex）。
    pub id: String,
    /// 设备名（配对时由客户端提供）。
    pub name: String,
    /// 首次配对时间（ISO 8601）。
    pub created_at: String,
    /// 最近连接时间（ISO 8601）。
    pub last_seen_at: String,
    /// 最近来源 IP。
    pub last_ip: String,
}

/// 发起配对后返回的信息。
#[derive(Debug, Clone, Serialize)]
pub struct PairStart {
    /// 6 位数字配对码。
    pub code: String,
    /// 过期时间（ISO 8601）。
    pub expires_at: String,
    /// 可访问的本机 / 局域网地址列表（浏览器打开用）。
    pub urls: Vec<String>,
}

/// 身份信息（`GET /v1/identity` 响应内容）。
#[derive(Debug, Clone, Serialize)]
pub struct Identity {
    pub app: String,
    pub protocol: u32,
    pub service_id: String,
    pub version: String,
}
