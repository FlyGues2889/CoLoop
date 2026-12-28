//! Tauri 命令层：按领域拆分的命令入口（原 lib.rs 中 100+ 个命令）。
//! 命令与命令之间不直接互相调用；共享逻辑放在各模块或 crate 根。

pub mod agents;
pub mod audit;
pub mod branches;
pub mod diagnostics;
pub mod gates;
pub mod knowledge;
pub mod orchestrator;
pub mod projects;
pub mod remote;
pub mod review;
pub mod settings;
pub mod tasks;
pub mod turns;
