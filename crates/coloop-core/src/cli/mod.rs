//! CLI 状态中心：检测可执行文件、版本、登录/环境状态与最近自检结果，
//! 给出可执行的诊断建议，并提供「重置 CLI」（退出登录 + 清除应用侧缓存与受管配置，不动项目文件）。

mod inspect;
mod install;
mod probe;
mod reset;
mod restart;
#[cfg(test)]
mod tests;
mod types;

pub use inspect::{classify_failure, inspect, inspect_all};
pub use install::{install, install_spec};
pub use reset::{logout, reset};
pub use restart::restart_processes;
pub use types::{CliStatus, InstallReport, InstallSpec, ProcessRestartReport, ResetReport};
