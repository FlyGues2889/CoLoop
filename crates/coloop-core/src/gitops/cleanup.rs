use crate::project::{clean_root, path_string};
use std::path::{Path, PathBuf};

use super::base::{current_branch, dirty_entries, git_run};
use super::branch::branch_exists;
use super::conflicts::has_unmerged_conflicts;
use super::links::{purge_worktree_artifacts, remove_dir_link};
use super::prune::worktree_of;

/// 合并后清理任务 worktree 与分支。
///
/// Windows 上 worktree 目录可能被仍在运行的进程占用而删不掉：这时让 git 清掉 worktree 登记、
/// 必要时把残留 worktree 的 HEAD 摘离分支（detached），保证已合并的分支一定能删掉，
/// 清理结果如实写进返回值（有失败项会带「未能」）。
pub fn cleanup_task_worktree(root: &Path, branch: &str, worktree: &Path) -> String {
    let root = clean_root(root);
    let mut notes: Vec<String> = vec![];
    let target = worktree_of(&root, branch)
        .filter(|p| p.exists())
        .or_else(|| {
            let p = PathBuf::from(worktree);
            if p.exists() { Some(p) } else { None }
        })
        .or_else(|| worktree_of(&root, branch));

    if let Some(wt) = &target {
        // 兜底：worktree 里还有未提交改动或未解决冲突时绝不强制移除，也不删分支
        if wt.is_dir() {
            if has_unmerged_conflicts(wt) {
                return format!(
                    "未能清理 worktree {}：仍有未解决冲突，已保留 worktree 与分支 {branch}",
                    wt.display()
                );
            }
            let pending = dirty_entries(wt);
            if !pending.is_empty() {
                let mut names: Vec<String> =
                    pending.iter().take(5).map(|e| e.path.clone()).collect();
                if pending.len() > names.len() {
                    names.push(format!("等 {} 个文件", pending.len()));
                }
                return format!(
                    "未能清理 worktree {}：仍有未提交改动（{}），已保留 worktree 与分支 {branch}",
                    wt.display(),
                    names.join("、")
                );
            }
        }
        // 先摘掉 node_modules 联接，git 递归删除 worktree 时不会进入主仓库的依赖目录
        let _ = remove_dir_link(&wt.join("node_modules"));
        let wt_s = path_string(wt);
        let _ = git_run(&root, &["worktree", "unlock", &wt_s]);
        let removed = git_run(&root, &["worktree", "remove", "--force", "--force", &wt_s]).is_ok();
        let _ = git_run(&root, &["worktree", "prune"]);
        if removed && !wt.exists() {
            notes.push(format!("已移除 worktree {}", wt.display()));
        } else if worktree_of(&root, branch).is_some() && wt.exists() {
            // 目录被占用删不掉时，清掉里面的构建产物，再把 worktree 从分支摘离
            let purged = purge_worktree_artifacts(wt);
            if git_run(wt, &["checkout", "--quiet", "--detach", "HEAD"]).is_ok() {
                let _ = git_run(&root, &["worktree", "prune"]);
                notes.push(if purged {
                    "worktree 目录暂被占用，已清掉构建产物并摘离分支".to_string()
                } else {
                    "worktree 目录暂被占用，已摘离分支".to_string()
                });
            }
        }
    } else {
        let _ = git_run(&root, &["worktree", "prune"]);
    }

    if branch_exists(&root, branch) {
        let del = git_run(&root, &["branch", "-d", branch])
            .or_else(|_| git_run(&root, &["branch", "-D", branch]));
        match del {
            Ok(_) => notes.push(format!("已删除分支 {branch}")),
            Err(e) => notes.push(format!("分支 {branch} 未能删除：{}", e.trim())),
        }
    }
    if notes.is_empty() {
        "已清理任务 worktree 与分支".to_string()
    } else {
        notes.join("；")
    }
}

/// 清理已合并且不再领先主分支的分支：挂有 worktree 时一并移除，再安全删除分支
pub fn cleanup_merged_branch(root: &Path, branch: &str) -> String {
    let root = clean_root(root);
    if !branch_exists(&root, branch) {
        return String::new();
    }
    if current_branch(&root) == branch {
        return format!("{branch} 是当前所在分支，未删除");
    }
    if let Some(wt) = worktree_of(&root, branch) {
        return cleanup_task_worktree(&root, branch, &wt);
    }
    match git_run(&root, &["branch", "-d", branch])
        .or_else(|_| git_run(&root, &["branch", "-D", branch]))
    {
        Ok(_) => format!("已删除分支 {branch}"),
        Err(e) => format!("分支 {branch} 未能删除：{}", e.trim()),
    }
}
