use crate::project::clean_root;
use std::path::Path;

use super::base::{current_branch, git_run};
use super::conflicts::{has_unmerged_conflicts, rev_parse, unmerged_paths};
use super::repo_helpers::{ensure_git_repo, git_commit_cmd};

pub(crate) fn git_remotes(root: &Path) -> Vec<String> {
    git_run(root, &["remote"])
        .unwrap_or_default()
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

pub fn git_fetch(root: &Path, remote: Option<&str>) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let remotes = git_remotes(&root);
    if let Some(r) = remote.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        if r.starts_with('-') {
            return Err(format!("无效的远端名：{r}"));
        }
        git_run(&root, &["fetch", r]).map_err(|e| format!("获取远端更新失败：{e}"))?;
        Ok(format!("已获取远端更新（{r}）"))
    } else {
        if remotes.is_empty() {
            return Err("没有配置远端仓库".to_string());
        }
        git_run(&root, &["fetch", "--all"]).map_err(|e| format!("获取远端更新失败：{e}"))?;
        Ok("已获取远端更新".to_string())
    }
}

pub fn git_pull(root: &Path) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    if current_branch(&root).is_empty() || rev_parse(&root, "HEAD").is_none() {
        return Err("当前不在任何分支上，无法拉取".to_string());
    }
    match git_commit_cmd(&root, &["pull", "--no-edit"]) {
        Ok(_) => Ok("已拉取远端更新".to_string()),
        Err(e) => {
            if has_unmerged_conflicts(&root) {
                let un = unmerged_paths(&root);
                Err(format!(
                    "拉取发生冲突，请在工作区解决：{}",
                    if un.is_empty() {
                        e.clone()
                    } else {
                        un.join("、")
                    }
                ))
            } else {
                Err(format!("拉取失败：{e}"))
            }
        }
    }
}
