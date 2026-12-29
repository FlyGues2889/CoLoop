//! ACP 结构化提问（elicitation）的解析、校验与响应。
//!
//! 负责：
//! - 解析 `elicitation/create` 请求参数（`message`、`mode`、`scope`、表单 schema / URL）；
//! - 对 message、字段数、字段名 / 标题 / 描述长度、选项数、字符串长度、URL 等设置上限；
//! - 未知字段类型、未知数组 items、未知 mode 不崩溃，保留原始 JSON schema 供回放 / 透传；
//! - 校验用户提交的 content 是否符合表单 schema（必填、类型、范围、长度、枚举合法值）；
//! - 用协议类型构造 `accept` / `decline` / `cancel` 三种响应，保证 JSON 形状与协议一致。

mod parse;
mod response;
#[cfg(test)]
mod tests;
mod types;
mod validate;

pub use parse::validate_url;
pub use response::{
    next_elicitation_id, response_accept, response_cancel, response_decline, summarize_message,
};
pub use types::*;
pub use validate::validate_content;
