//! ACP 会话执行器：握手、建会话、下发任务、权限裁决、结构化提问、审计记录。
//!
//! 注意：agent → client 的请求统一用 `UntypedMessage` 按 `rq.method` 分流：
//! - `session/request_permission`：兼容 ACP v1 标准 `params.toolCall`（OpenCode）与
//!   WorkBuddy Code 实际发送的 `params.subject.toolCall` 且无 `locations`（路径在 `rawInput.file_path`）
//! - `elicitation/create`：交给 `crate::elicitation` 解析校验，挂起等待人工回答
//! - 其他未知方法：返回 JSON-RPC `-32601` 方法不存在

mod elicitation;
mod perm;
mod session;
#[cfg(test)]
mod tests;
mod types;

pub use elicitation::handle_elicitation_request;
pub use session::run_session;
pub use types::*;
