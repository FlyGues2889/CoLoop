//! 共享协议类型：Host 事件、连接角色、RPC 错误与 [`RpcHost`] 对接抽象。
//!
//! 业务事件与旧 Tauri 事件同名同结构；事件通过广播通道推给所有已认证连接，
//! 线上格式为 `{"event":"<name>","payload":<value>}`。

use serde::Serialize;
use serde_json::Value;
use tokio::sync::broadcast;

/// 业务事件：与旧 Tauri `app.emit` 的事件同名同结构。
#[derive(Debug, Clone, Serialize)]
pub struct HostEvent {
    /// 事件名（与旧 Tauri 事件名一致）。
    pub name: String,
    /// 事件载荷（与旧事件 payload 结构一致）。
    pub payload: Value,
}

/// 连接角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// 本机主令牌连接（桌面端 / 壳进程内）。
    Local,
    /// 已配对设备令牌连接（远程浏览器等）。
    Remote,
}

impl Role {
    /// 线上字符串形式。
    pub fn as_str(&self) -> &'static str {
        match self {
            Role::Local => "local",
            Role::Remote => "remote",
        }
    }
}

/// RPC 错误码集合（JSON-RPC 外层约定之外的业务错误分类）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RpcErrorCode {
    /// 请求格式 / 参数错误。
    BadRequest,
    /// 权限不足（角色不允许调用该方法）。
    Forbidden,
    /// 未认证或凭据无效。
    Unauthorized,
    /// 方法不存在。
    NotFound,
    /// 服务端内部错误。
    Internal,
}

impl RpcErrorCode {
    /// 线上错误码字符串（snake_case）。
    pub fn as_str(&self) -> &'static str {
        match self {
            RpcErrorCode::BadRequest => "bad_request",
            RpcErrorCode::Forbidden => "forbidden",
            RpcErrorCode::Unauthorized => "unauthorized",
            RpcErrorCode::NotFound => "not_found",
            RpcErrorCode::Internal => "internal",
        }
    }
}

/// RPC 调用失败：错误码 + 可读中文信息。
#[derive(Debug, Clone)]
pub struct RpcError {
    pub code: RpcErrorCode,
    pub message: String,
}

impl RpcError {
    /// 构造一个 RPC 错误。
    pub fn new(code: RpcErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// 参数 / 请求格式错误。
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(RpcErrorCode::BadRequest, message)
    }

    /// 权限不足。
    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(RpcErrorCode::Forbidden, message)
    }

    /// 未认证。
    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self::new(RpcErrorCode::Unauthorized, message)
    }

    /// 方法不存在。
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(RpcErrorCode::NotFound, message)
    }

    /// 内部错误。
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(RpcErrorCode::Internal, message)
    }
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for RpcError {}

/// Host 对接抽象：5A 阶段把业务命令（会话、编排、任务元数据等）接到这里。
///
/// 传输层只通过本 trait 与业务交互，不直接依赖任何业务模块。
pub trait RpcHost: Send + Sync + 'static {
    /// 分发一次业务调用。
    ///
    /// - `method`：路由名（与旧 Tauri 命令名一致）；
    /// - `params`：参数对象（缺省为 `{}`）；
    /// - `role`：调用方角色，业务层可据此做二次权限判断。
    fn dispatch(&self, method: &str, params: Value, role: Role) -> Result<Value, RpcError>;

    /// 订阅业务事件广播。每次调用返回一个新的接收器。
    fn subscribe(&self) -> broadcast::Receiver<HostEvent>;

    /// 该方法是否仅允许本机（local）角色调用。
    ///
    /// 默认 `false`；返回 `true` 时，remote 角色一律收到 `forbidden`，
    /// 即使业务实现内部没有再拦截。
    fn local_only(&self, _method: &str) -> bool {
        false
    }
}
