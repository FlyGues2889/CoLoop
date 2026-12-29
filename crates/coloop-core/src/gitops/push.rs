use crate::project::clean_root;
use std::path::Path;

use super::base::{current_branch, git_run};
use super::branch::branch_exists;
use super::conflicts::{has_unmerged_conflicts, unmerged_paths};
use super::remote::git_remotes;
use super::repo_helpers::{ensure_git_repo, git_commit_cmd, resolve_commit, short_oid};

pub fn git_push(root: &Path, branch: Option<&str>, set_upstream: bool) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let cur = current_branch(&root);
    let branch = branch
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| cur.clone());
    if branch.is_empty() || (branch == "HEAD" && cur == "HEAD") {
        return Err("当前不在任何分支上，无法推送".to_string());
    }
    if branch.starts_with('-') {
        return Err(format!("无效的分支名：{branch}"));
    }
    if !branch_exists(&root, &branch) {
        return Err(format!("分支不存在：{branch}"));
    }
    let remotes = git_remotes(&root);
    if remotes.is_empty() {
        return Err("没有配置远端仓库".to_string());
    }
    let configured = git_run(
        &root,
        &["config", "--get", &format!("branch.{branch}.remote")],
    )
    .ok()
    .map(|s| s.trim().to_string())
    .filter(|s| !s.is_empty() && s != ".");
    let remote = configured.unwrap_or_else(|| {
        if remotes.iter().any(|r| r == "origin") {
            "origin".to_string()
        } else {
            remotes[0].clone()
        }
    });
    if set_upstream {
        git_run(&root, &["push", "-u", &remote, &branch]).map_err(|e| format!("推送失败：{e}"))?;
        Ok(format!("已推送 {branch} 并设置上游 {remote}/{branch}"))
    } else {
        let merge = git_run(
            &root,
            &["config", "--get", &format!("branch.{branch}.merge")],
        )
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("refs/heads/{branch}"));
        let refspec = format!("refs/heads/{branch}:{merge}");
        git_run(&root, &["push", &remote, &refspec]).map_err(|e| format!("推送失败：{e}"))?;
        Ok(format!("已推送 {branch} 到 {remote}"))
    }
}

pub fn cherry_pick(root: &Path, hash: &str) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let oid = resolve_commit(&root, hash)?;
    match git_commit_cmd(&root, &["cherry-pick", &oid]) {
        Ok(_) => {
            let subject = git_run(&root, &["show", "-s", "--format=%s", &oid])
                .unwrap_or_default()
                .trim()
                .to_string();
            Ok(format!("已 cherry-pick {}：{}", short_oid(&oid), subject))
        }
        Err(e) => {
            if has_unmerged_conflicts(&root) {
                let un = unmerged_paths(&root);
                Err(format!(
                    "Cherry-pick 存在冲突，请在当前分支解决：{}",
                    if un.is_empty() {
                        e.clone()
                    } else {
                        un.join("、")
                    }
                ))
            } else {
                Err(format!("Cherry-pick 失败：{e}"))
            }
        }
    }
}

pub fn revert(root: &Path, hash: &str) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let oid = resolve_commit(&root, hash)?;
    match git_commit_cmd(&root, &["revert", "--no-edit", &oid]) {
        Ok(_) => {
            let subject = git_run(&root, &["show", "-s", "--format=%s", &oid])
                .unwrap_or_default()
                .trim()
                .to_string();
            Ok(format!("已 revert {}：{}", short_oid(&oid), subject))
        }
        Err(e) => {
            if has_unmerged_conflicts(&root) {
                let un = unmerged_paths(&root);
                Err(format!(
                    "Revert 存在冲突，请在工作区解决：{}",
                    if un.is_empty() {
                        e.clone()
                    } else {
                        un.join("、")
                    }
                ))
            } else {
                Err(format!("Revert 失败：{e}"))
            }
        }
    }
}

pub fn git_reset(root: &Path, hash: &str, mode: &str) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let mode = mode.trim().to_lowercase();
    if !matches!(mode.as_str(), "soft" | "mixed" | "hard") {
        return Err(format!("不支持的 reset 模式：{mode}"));
    }
    let oid = resolve_commit(&root, hash)?;
    let flag = format!("--{mode}");
    git_run(&root, &["reset", &flag, &oid]).map_err(|e| format!("Reset 失败：{e}"))?;
    Ok(format!("已 {mode} 重置到 {}", short_oid(&oid)))
}
