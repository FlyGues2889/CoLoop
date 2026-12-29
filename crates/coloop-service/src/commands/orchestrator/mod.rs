//! 任务编排：派发 / 继续会话 / 重新派发 / 完成 / 提交 / 合并 / 分支操作。

mod commit;
mod contract;
mod dispatch;
mod dispatch_finalize;
mod dispatch_prompt;
mod dispatch_scope;
mod lifecycle;
mod merge;
mod relay;

pub(crate) use commit::*;
pub(crate) use contract::*;
pub(crate) use dispatch::*;
pub(crate) use dispatch_finalize::*;
pub(crate) use dispatch_prompt::*;
pub(crate) use lifecycle::*;
pub(crate) use merge::*;
pub(crate) use relay::*;

#[cfg(test)]
mod tests;
