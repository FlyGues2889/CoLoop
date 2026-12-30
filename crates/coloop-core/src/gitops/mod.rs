//! Git 操作：任务分支 worktree、冲突预检、合并与清理。
//!
//! 全部走原生 `git`（探针结论：worktrunk 不能作库依赖）。
//! 分支命名 `task/<板块 id>/<任务 id>`，与项目地图的板块 id 对齐。

mod base;
mod branch;
mod branch_mgmt;
mod branch_ops;
mod cleanup;
mod commit;
mod conflicts;
mod diff;
mod dirs;
mod graph;
mod history;
mod index;
mod links;
mod merge;
mod plan;
mod precheck;
mod prune;
mod push;
mod refs;
mod remote;
mod remote_info;
mod repo_helpers;
mod resolve;
mod review;
mod stash;
mod stash_ops;
mod state;
mod tags;
mod task_commit;
#[cfg(test)]
mod tests_1;
#[cfg(test)]
mod tests_2;
#[cfg(test)]
mod tests_3;
#[cfg(test)]
mod tests_common;
mod worktree;

pub use base::{
    DirtyEntry, current_branch, dirty_entries, is_clean, is_git_repo, norm_path, path_key,
};
pub use branch::{MergeResult, branch_ahead, branch_exists, branch_merge};
pub use branch_mgmt::delete_branch;
pub use branch_ops::{branch_create, branch_rename, branch_switch};
pub use cleanup::{cleanup_merged_branch, cleanup_task_worktree};
pub use commit::{
    CommitOutcome, EPHEMERAL_PATHS, EPHEMERAL_PREFIXES, commit_paths, commit_paths_as_user,
    dirty_paths, is_ephemeral,
};
pub use conflicts::{has_unmerged_conflicts, rev_parse, unmerged_paths};
pub use diff::{branch_diff, file_diff};
pub use dirs::{isolation_dir, isolation_root};
pub use graph::{CommitDetail, CommitGraphCommit, commit_detail, commit_graph};
pub use history::{FileChangeInfo, GitRefInfo};
pub use index::{discard_paths, stage_paths, unstage_paths};
pub use links::purge_worktree_artifacts;
pub use merge::{
    WorktreeMergeOutcome, abort_worktree_merge, finalize_worktree_merge, merge_head_exists,
    worktree_merge_main,
};
pub use plan::{MergePlan, merge_overlap, merge_plan};
pub use precheck::{PrecheckResult, branch_precheck};
pub use prune::{prune_stale_worktrees, worktree_of};
pub use push::{cherry_pick, git_push, git_reset, revert};
pub use refs::{RepoChangeInfo, repo_refs};
pub use remote::{git_fetch, git_pull};
pub use remote_info::{
    compare_url, detect_main_pub, git_log_oneline, git_remotes_pub, parse_remote_host, remote_url,
    remote_web_base,
};
pub use resolve::{escape_branch_name, resolve_worktree_path, worktree_add, worktree_remove_force};
pub use review::{ReviewDiff, ReviewFile, WorktreeChanges, branch_diff_range, worktree_changes};
pub use stash::{StashOutcome, locate_stash, restore_stash, stash_dirty};
pub use stash_ops::{commit_staged, stash_drop, stash_pop, stash_push};
pub use state::{RepoState, StashInfo, repo_state};
pub use tags::{tag_create, tag_delete};
pub use task_commit::commit_task_worktree;
pub use worktree::ensure_task_worktree;
