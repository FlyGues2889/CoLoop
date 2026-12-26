//! 服务端共享状态：Host 句柄、绑定信息、设备表、配对状态、连接注册表与事件总线。

use std::net::IpAddr;
use std::sync::{Arc, RwLock};

use tokio::sync::broadcast;

use crate::config::{BindConfig, Identity, ServerConfig};
use crate::devices::DeviceStore;
use crate::pairing::{PairLimiter, PairManager};
use crate::protocol::{HostEvent, RpcHost};
use crate::registry::ConnRegistry;
use crate::service_file::ServiceFile;

/// 服务端共享状态。
pub(crate) struct ServerState {
    /// 业务 Host 抽象。
    pub host: Arc<dyn RpcHost>,
    /// 随机 16 hex 服务 id。
    pub service_id: String,
    /// 本机主令牌（32 hex 随机）。
    pub master_token: String,
    /// 启动配置（不可变部分）。
    pub config: ServerConfig,
    /// 当前绑定方式（运行时可重绑）。
    pub bind: RwLock<BindConfig>,
    /// 当前监听端口（运行时可重绑）。
    pub port: RwLock<u16>,
    /// 设备表。
    pub devices: RwLock<DeviceStore>,
    /// 配对码状态机。
    pub pair: RwLock<PairManager>,
    /// 配对限流。
    pub limiter: RwLock<PairLimiter>,
    /// 活动连接注册表。
    pub registry: Arc<ConnRegistry>,
    /// 对外事件总线（转发 Host 事件，供 `ServerHandle` 订阅）。
    pub events_tx: broadcast::Sender<HostEvent>,
    /// `service.json` 句柄。
    pub service_file: ServiceFile,
}

impl ServerState {
    /// 当前身份信息。
    pub fn identity(&self) -> Identity {
        Identity {
            app: "CoLoop".to_string(),
            protocol: 1,
            service_id: self.service_id.clone(),
            version: self.config.app_version.clone(),
        }
    }

    /// 当前监听 IP。
    pub fn bind_addr(&self) -> IpAddr {
        self.bind.read().unwrap().addr()
    }

    /// 当前是否开启远程访问（非回环绑定）。
    pub fn remote_enabled(&self) -> bool {
        !self.bind.read().unwrap().is_loopback()
    }

    /// 当前 `IP:端口` 字符串。
    pub fn socket_addr(&self) -> String {
        format!("{}:{}", self.bind_addr(), self.port.read().unwrap())
    }
}
