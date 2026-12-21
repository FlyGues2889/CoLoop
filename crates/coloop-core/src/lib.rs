//! CoLoop 本地核心。

pub mod agent;
pub mod audit;
pub mod check;
pub mod cli;
pub mod gitops;
pub mod integrations;
pub mod knowledge;
pub mod memory;
pub mod models;
pub mod policy;
pub mod project;
pub mod runner;
pub mod task;

pub use agent::AgentId;
