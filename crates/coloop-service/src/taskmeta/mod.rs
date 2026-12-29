//! 任务扩展元数据：分类、归档、起止时间与测试门禁结果。
//!
//! 这些字段不进 coloop-core 的 `Task` 结构，而是按任务 id 存在
//! `.project-os/task-meta.json`；返回给前端的任务 JSON 在边界处合并这些字段。
//! 同时兼容旧数据：旧任务的 `title` 直接存的是预设分类（如「优化」「修复」），
//! 读出时拆成 `category` + 由任务说明派生的标题。

mod enrich;
mod models;
mod store;
mod titles;

pub use enrich::*;
pub use models::*;
pub use store::*;
pub use titles::*;

#[cfg(test)]
mod tests;
