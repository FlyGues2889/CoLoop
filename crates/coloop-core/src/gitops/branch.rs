use crate::project::{clean_root, detect_main};
use serde::{Deserialize, Serialize};
use std::path::Path;

use super::base::{current_branch, dirty_entries, git_run};
use super::conflicts::{has_unmerged_conflicts, unmerged_paths};
use super::plan::merge_overlap;
use super::precheck::branch_precheck;
use super::prune::worktree_of;
use super::stash::StashOutcome;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MergeResult {
    pub branch: String,
    pub merged: bool,
    pub commit: String,
    pub message: String,
    /// 分支没有任何领先主分支的提交（已包含在主分支里），合并即清理
    #[serde(default)]
    pub already_merged: bool,
    /// 合并时暂存本地改动的恢复结果
    #[serde(default)]
    pub stash: Option<StashOutcome>,
}

/// 分支领先主分支的提交数（0 表示已包含在主分支中）
pub fn branch_ahead(root: &Path, branch: &str) -> u64 {
    let root = clean_root(root);
    let main = detect_main(&root, &current_branch(&root));
    git_run(
        &root,
        &["rev-list", "--count", &format!("{main}..{branch}")],
    )
    .ok()
    .and_then(|s| s.trim().parse::<u64>().ok())
    .unwrap_or(0)
}

/// 分支是否还存在
pub fn branch_exists(root: &Path, branch: &str) -> bool {
    let root = clean_root(root);
    git_run(
        &root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    )
    .is_ok()
}

/// 把分支合并进主分支：要求当前在主分支；本地脏改动与分支改动重叠时拒绝；
/// 有冲突则拒绝，不产生半合并状态。与分支改动不重叠的本地改动保留不动。
pub fn branch_merge(root: &Path, branch: &str, message: &str) -> Result<MergeResult, String> {
    let root = clean_root(root);
    let cur = current_branch(&root);
    let main = detect_main(&root, &cur);
    if cur != main {
        return Err(format!("当前在 {cur}，请先切回主分支 {main} 再合并"));
    }
    // 分支挂载的 worktree 里还有未提交改动时拒绝合并：后续清理会强制移除 worktree，
    // 不拦下来这些改动就会被静默丢弃（尤其是分支领先 0 个提交时会被当作「已合并」）。
    if let Some(wt) = worktree_of(&root, branch).filter(|p| p.is_dir()) {
        if has_unmerged_conflicts(&wt) {
            let un = unmerged_paths(&wt);
            return Err(format!(
                "分支 {branch} 的 worktree 仍有未解决冲突，未合并：{}",
                if un.is_empty() {
                    "请先解决冲突并提交".to_string()
                } else {
                    un.join("、")
                }
            ));
        }
        let pending = dirty_entries(&wt);
        if !pending.is_empty() {
            let mut names: Vec<String> = pending.iter().take(5).map(|e| e.path.clone()).collect();
            if pending.len() > names.len() {
                names.push(format!("等 {} 个文件", pending.len()));
            }
            return Err(format!(
                "分支 {branch} 的 worktree 仍有未提交改动，未合并：{}；请先提交改动再合并",
                names.join("、")
            ));
        }
    }
    let overlap = merge_overlap(&root, &main, branch);
    if !overlap.is_empty() {
        return Err(format!(
            "主工作区有未提交改动与分支改动重叠，未合并：{}",
            overlap.join("、")
        ));
    }
    let pre = branch_precheck(&root, branch);
    if !pre.clean {
        return Err(format!(
            "存在冲突，未合并：{}",
            if pre.conflicts.is_empty() {
                pre.message.clone()
            } else {
                pre.conflicts.join("、")
            }
        ));
    }
    let ahead = branch_ahead(&root, branch);
    if ahead == 0 {
        let hash = git_run(&root, &["rev-parse", "--short", "HEAD"])
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        return Ok(MergeResult {
            branch: branch.to_string(),
            merged: true,
            commit: hash.clone(),
            message: format!("{branch} 已包含在 {main} 中，没有新提交可合并（{hash}）"),
            already_merged: true,
            stash: None,
        });
    }
    let msg = if message.trim().is_empty() {
        format!("merge {branch}")
    } else {
        message.trim().to_string()
    };
    match git_run(
        &root,
        &[
            "-c",
            "user.name=CoLoop",
            "-c",
            "user.email=coloop@local",
            "merge",
            "--no-ff",
            "--no-edit",
            "-m",
            &msg,
            branch,
        ],
    ) {
        Ok(_) => {
            let hash = git_run(&root, &["rev-parse", "--short", "HEAD"])
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            Ok(MergeResult {
                branch: branch.to_string(),
                merged: true,
                commit: hash.clone(),
                message: format!("已合并 {branch} 到 {main}（{hash}）"),
                already_merged: false,
                stash: None,
            })
        }
        Err(e) => {
            let _ = git_run(&root, &["merge", "--abort"]);
            Err(format!("合并失败，已回滚：{e}"))
        }
    }
}
