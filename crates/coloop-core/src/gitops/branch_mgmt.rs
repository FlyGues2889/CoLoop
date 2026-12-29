use crate::project::{clean_root, path_string};
use std::path::Path;

use super::base::{current_branch, git_run};
use super::links::{purge_worktree_artifacts, remove_dir_link};
use super::prune::worktree_of;

/// 删除分支：先移除它挂载的 worktree，再删分支。
/// `force=false` 时只删已合并分支（git 拒绝未合并分支），`force=true` 强制删除。
pub fn delete_branch(root: &Path, branch: &str, force: bool) -> Result<String, String> {
    let root = clean_root(root);
    if current_branch(&root) == branch {
        return Err(format!("{branch} 是当前所在分支，不能删除"));
    }
    let mut notes: Vec<String> = vec![];
    if let Some(wt) = worktree_of(&root, branch) {
        let _ = remove_dir_link(&wt.join("node_modules"));
        let wt_s = path_string(&wt);
        let _ = git_run(&root, &["worktree", "unlock", &wt_s]);
        let _ = git_run(&root, &["worktree", "remove", "--force", "--force", &wt_s]);
        let _ = git_run(&root, &["worktree", "prune"]);
        if worktree_of(&root, branch).is_some() && wt.exists() {
            // 目录被占用删不掉：清掉构建产物并把 HEAD 摘离分支，让分支至少可以删除
            let _ = purge_worktree_artifacts(&wt);
            let _ = git_run(&wt, &["checkout", "--quiet", "--detach", "HEAD"]);
            let _ = git_run(&root, &["worktree", "prune"]);
            notes.push(format!(
                "worktree 目录暂被占用，已摘离分支 {}",
                wt.display()
            ));
        } else {
            notes.push(format!("已移除 worktree {}", wt.display()));
        }
    }
    let flag = if force { "-D" } else { "-d" };
    git_run(&root, &["branch", flag, branch]).map_err(|e| {
        if force {
            e
        } else {
            format!("分支尚未合并，git 拒绝安全删除（可改用强制删除）：{e}")
        }
    })?;
    notes.push(format!("已删除分支 {branch}"));
    Ok(notes.join("；"))
}
