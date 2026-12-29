//! 内置 MCP 服务：把「申请额外修改范围」工具暴露给任务会话里的 Agent。
//!
//! CoLoop 以 `coloop --coloop-mcp` 方式拉起自己作为 stdio MCP 服务进程；
//! 工具调用通过本机 127.0.0.1 控制通道转给桌面端，由桌面端弹出确认弹窗并等待用户决定。

mod constants;
mod runtime;
mod scope;
mod server;
#[cfg(test)]
mod tests;
mod types;

pub use constants::*;
pub use runtime::{
    delegate_tool_definition, handle_message, parse_delegate_args, run_stdio, tool_definition,
};
pub use scope::{
    ScopeDecision, ScopeDecisionOutcome, ScopeNormalizeResult, ScopePrecheck, already_in_scope,
    await_scope_decision, merge_extra_scopes, normalize_scope_request, precheck_scope_request,
    rejected_note, resolve_scope_decision,
};
pub use server::{prompt_note, server};
pub use types::{
    DelegateControlRequest, DelegateInput, ScopeControlReply, ScopeControlRequest, ScopeRequest,
    normalize_timeout_secs,
};
