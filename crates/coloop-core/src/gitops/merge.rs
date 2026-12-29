use crate::project::clean_root;
use serde::{Deserialize, Serialize};
use std::path::Path;

use super::base::{git_raw, git_run};
use super::commit::stage_worktree_changes;
use super::conflicts::{rev_parse, unmerged_paths};

/// worktree 里是否处于合并中（存在 MERGE_HEAD）
pub fn merge_head_exists(wt: &Path) -> bool {
    rev_parse(wt, "MERGE_HEAD").is_some()
}

/// 在 worktree 里合并 target，保留冲突标记供解决
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WorktreeMergeOutcome {
    pub merged: bool,
    pub conflicts: Vec<String>,
    pub error: String,
}

pub fn worktree_merge_main(wt: &Path, target: &str) -> WorktreeMergeOutcome {
    let wt = clean_root(wt);
    match git_raw(&wt, &["merge", target, "--no-edit"]) {
        Ok(_) => WorktreeMergeOutcome {
            merged: true,
            ..Default::default()
        },
        Err(error) => WorktreeMergeOutcome {
            merged: false,
            conflicts: unmerged_paths(&wt),
            error,
        },
    }
}

/// 放弃 worktree 里进行中的合并（没有 MERGE_HEAD 时什么也不做）
pub fn abort_worktree_merge(wt: &Path) -> Result<(), String> {
    let wt = clean_root(wt);
    if merge_head_exists(&wt) {
        git_run(&wt, &["merge", "--abort"])?;
    }
    Ok(())
}

/// Agent 解决冲突后没有提交：补一个合并提交（`MERGE_HEAD` 仍在时）
pub fn finalize_worktree_merge(wt: &Path) -> Result<(), String> {
    let wt = clean_root(wt);
    stage_worktree_changes(&wt)?;
    git_run(
        &wt,
        &[
            "-c",
            "user.name=CoLoop",
            "-c",
            "user.email=coloop@local",
            "commit",
            "--no-edit",
            "--quiet",
        ],
    )?;
    Ok(())
}
