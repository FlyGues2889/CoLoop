use crate::project::{clean_root, detect_main, path_string};
use std::path::{Path, PathBuf};

use super::base::{current_branch, git_run, is_git_repo};
use super::conflicts::rev_parse;
use super::links::{link_shared_node_modules, purge_worktree_artifacts, remove_dir_link};
use super::prune::worktree_of;

/// 为任务准备独立分支与 worktree：分支 `task/<sector|general>/<task_id>`，从主分支切出。
/// 已有且仍挂在目标任务分支上则复用；worktree 已清理或分支已删除时自动重建。
pub fn ensure_task_worktree(
    root: &Path,
    sector: Option<&str>,
    task_id: &str,
    worktree_root: &Path,
) -> Result<(String, PathBuf), String> {
    let root = clean_root(root);
    if !is_git_repo(&root) {
        return Err("当前项目不是 Git 仓库".to_string());
    }
    let main = detect_main(&root, &current_branch(&root));
    let sec = sector
        .map(|s| s.trim().trim_matches('/').replace('/', "-"))
        .filter(|s| !s.is_empty() && s != "root")
        .unwrap_or_else(|| "general".to_string());
    let branch = format!("task/{sec}/{task_id}");
    let wt = worktree_root.join(task_id);
    let wt_s = path_string(&wt);
    if let Some(p) = wt.parent() {
        std::fs::create_dir_all(p).map_err(|e| format!("创建 worktree 目录失败：{e}"))?;
    }
    let branch_exists = rev_parse(&root, &format!("refs/heads/{branch}")).is_some();
    if wt.join(".git").exists() {
        // 只有目录确实挂在目标任务分支上才复用；分支被清理或 worktree 已摘离（终态清理残留）时重建
        let on_branch = git_run(&wt, &["rev-parse", "--abbrev-ref", "HEAD"])
            .map(|s| s.trim() == branch)
            .unwrap_or(false);
        if branch_exists && on_branch {
            let _ = link_shared_node_modules(&root, &wt);
            return Ok((branch, wt));
        }
        let _ = remove_dir_link(&wt.join("node_modules"));
        let _ = git_run(&root, &["worktree", "unlock", &wt_s]);
        let _ = git_run(&root, &["worktree", "remove", "--force", "--force", &wt_s]);
        let _ = git_run(&root, &["worktree", "prune"]);
        if wt.exists() {
            let _ = purge_worktree_artifacts(&wt);
            let _ = std::fs::remove_dir_all(&wt);
        }
    } else if wt.exists() {
        // 非 worktree 的残留目录（如只剩构建产物）：清掉后重建
        let _ = remove_dir_link(&wt.join("node_modules"));
        let _ = purge_worktree_artifacts(&wt);
        let _ = std::fs::remove_dir_all(&wt);
        let _ = git_run(&root, &["worktree", "prune"]);
    } else {
        let _ = git_run(&root, &["worktree", "prune"]);
    }
    if wt.exists() {
        return Err(format!(
            "重建任务 worktree 失败：目录未能清理（{}）",
            wt.display()
        ));
    }
    // 目标分支若还挂在其它残留 worktree 上，先移除旧 worktree，避免 worktree add 失败
    if branch_exists {
        if let Some(old) = worktree_of(&root, &branch)
            && clean_root(&old) != clean_root(&wt)
        {
            let old_s = path_string(&old);
            let _ = remove_dir_link(&old.join("node_modules"));
            let _ = git_run(&root, &["worktree", "unlock", &old_s]);
            let _ = git_run(&root, &["worktree", "remove", "--force", "--force", &old_s]);
            let _ = git_run(&root, &["worktree", "prune"]);
            if old.exists() {
                let _ = purge_worktree_artifacts(&old);
                let _ = std::fs::remove_dir_all(&old);
            }
        }
        git_run(&root, &["worktree", "add", &wt_s, &branch])?;
    } else {
        git_run(&root, &["worktree", "add", "-b", &branch, &wt_s, &main])?;
    }
    let _ = link_shared_node_modules(&root, &wt);
    Ok((branch, wt))
}
