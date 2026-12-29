use crate::project::{clean_root, path_string};
use std::path::{Path, PathBuf};

use super::base::git_run;
use super::dirs::isolation_root;
use super::links::{link_shared_node_modules, purge_worktree_artifacts, remove_dir_link};

/// 普通分支的临时解决 worktree 路径：`<仓库名>.worktrees/_resolve/<分支名转义>`
pub fn resolve_worktree_path(root: &Path, branch: &str) -> PathBuf {
    isolation_root(root)
        .join("_resolve")
        .join(escape_branch_name(branch))
}

pub fn escape_branch_name(branch: &str) -> String {
    branch
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>| ".contains(c) {
                '-'
            } else {
                c
            }
        })
        .collect()
}

/// 为已有分支新建一个 worktree
pub fn worktree_add(root: &Path, wt: &Path, branch: &str) -> Result<(), String> {
    let root = clean_root(root);
    let wt_s = path_string(wt);
    git_run(&root, &["worktree", "add", &wt_s, branch])?;
    let _ = link_shared_node_modules(&root, wt);
    Ok(())
}

/// 强制移除 worktree（先解锁并摘掉 node_modules 联接，避免误删主仓库依赖）并清理登记
pub fn worktree_remove_force(root: &Path, wt: &Path) -> Result<(), String> {
    let root = clean_root(root);
    let wt_s = path_string(wt);
    let _ = remove_dir_link(&wt.join("node_modules"));
    let _ = git_run(&root, &["worktree", "unlock", &wt_s]);
    git_run(&root, &["worktree", "remove", "--force", &wt_s])?;
    if wt.exists() {
        let _ = purge_worktree_artifacts(wt);
    }
    let _ = git_run(&root, &["worktree", "prune"]);
    Ok(())
}
