//! CoLoop 本地服务外壳（传输层与本地服务外壳）。
//!
//! 本 crate 只负责方案文档 5.1–5.4 中的传输层部分：
//! - [`RpcHost`] 对接抽象（业务命令由后续 5A 阶段接入）；
//! - HTTP 身份 / 静态资源 / 配对端点；
//! - WebSocket JSON-RPC 协议、认证与角色拦截、事件广播；
//! - 配对码与设备令牌管理、监听地址重绑定、连接受限与 Origin 校验；
//! - `service.json` 写入。
//!
//! # 快速上手
//!
//! ```no_run
//! use std::sync::Arc;
//! use coloop_service::{RpcHost, ServerConfig, BindConfig, start_server};
//!
//! # struct Fake;
//! # impl RpcHost for Fake {
//! #     fn dispatch(&self, _m: &str, _p: serde_json::Value, _r: coloop_service::Role) -> Result<serde_json::Value, coloop_service::RpcError> { Ok(serde_json::Value::Null) }
//! #     fn subscribe(&self) -> tokio::sync::broadcast::Receiver<coloop_service::HostEvent> { todo!() }
//! # }
//! # async fn run() {
//! let host = Arc::new(Fake);
//! let config = ServerConfig::new(
//!     std::env::temp_dir().join("coloop-service-demo"),
//!     "0.1.0".to_string(),
//!     BindConfig::Loopback,
//! );
//! let handle = start_server(host, config).await.expect("启动服务");
//! // handle.port() / handle.token() / handle.service_id() ...
//! handle.shutdown();
//! # }
//! # fn main() { tokio::runtime::Runtime::new().unwrap().block_on(run()); }
//! ```

mod config;
mod crypto;
mod devices;
mod http;
mod pairing;
mod protocol;
mod registry;
mod server;
mod service_file;
mod state;
mod static_files;
mod stream;
mod ws;

pub use config::{
    BindConfig, BoundInfo, DEFAULT_PREFER_PORT, DeviceInfo, Identity, PairStart, ServerConfig,
};
pub use protocol::{HostEvent, Role, RpcError, RpcErrorCode, RpcHost};
pub use server::{start_server, ServerHandle};
