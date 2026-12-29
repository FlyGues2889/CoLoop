//! 评审体验（项 7）：任务详情「审查」页背后的后端命令。
//!
//! - `task_review_diff`：本回合 / 全部改动 / 工作区 三种范围的文件清单与 diff
//! - `task_review_tree` / `task_review_file`：worktree 只读文件树与单文件内容（路径必须在 worktree 内）
//! - `task_terminal_*`：内嵌交互式终端（portable-pty / ConPTY），输出走事件，不经过 Agent 权限策略
//! - `task_pr_prepare` / `task_pr_push_open` / `task_pr_create_gh`：创建 PR / MR 的准备、推送并打开创建页、gh 直接创建
//!
//! 安全边界见 [docs/review-experience.md](../../docs/review-experience.md)。

mod consts;
mod diff;
mod pr;
mod terminal;

pub(crate) use diff::*;
pub(crate) use pr::*;
pub(crate) use terminal::*;

#[cfg(test)]
mod tests;
