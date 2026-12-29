//! 任务存储：`.project-os/coloop.db`（SQLite，WAL）。
//!
//! 旧版 `.project-os/tasks.json` 首次打开时自动单事务导入（标记落库，不删旧文件）；
//! 任务按行 upsert / update / delete，不再全量读写。
//! 状态机：draft → running → review → merged / completed / terminated / failed。

mod model;
mod store;
#[cfg(test)]
mod tests;

pub use model::*;
pub use store::*;
