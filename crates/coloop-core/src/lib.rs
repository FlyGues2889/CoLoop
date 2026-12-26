//! CoLoop 本地核心（含内置 MCP 服务）。

pub mod agent;
pub mod audit;
pub mod check;
pub mod cli;
pub mod contract;
pub mod elicitation;
pub mod gitops;
pub mod integrations;
pub mod knowledge;
pub mod memory;
pub mod models;
pub mod policy;
pub mod project;
pub mod reply;
pub mod runner;
pub mod scope_mcp;
pub mod task;

pub use agent::AgentId;
