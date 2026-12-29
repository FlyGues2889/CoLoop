//! 可取消、可续聊的 ACP 会话执行器。
//!
//! 与 coloop-core 的 `run_session` 行为一致（握手、权限裁决、审计、事件推送），额外支持：
//! - cancel：向 Agent 发送 `session/cancel`，宽限期（10s）后仍未停止则丢弃连接并终止子进程；
//! - resume：用 `session/load` 载入已有会话，在原上下文里继续对话。

mod cancel;
mod connection;
mod permission;
mod run_once;
mod run_once_helpers;
mod runner;

pub use cancel::*;
pub use connection::*;
pub use runner::*;

#[cfg(test)]
mod tests;
