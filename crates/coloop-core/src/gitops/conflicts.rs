use std::path::Path;

use super::base::{git_run, norm_path};

/// 仓库里仍有未解决的冲突条目（`git ls-files -u`）
pub fn has_unmerged_conflicts(root: &Path) -> bool {
    git_run(root, &["ls-files", "-u"])
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false)
}

/// 当前未解决的冲突文件（`git diff --name-only --diff-filter=U`）
pub fn unmerged_paths(root: &Path) -> Vec<String> {
    let out = git_run(root, &["diff", "--name-only", "--diff-filter=U"]).unwrap_or_default();
    let mut v: Vec<String> = out
        .lines()
        .map(norm_path)
        .filter(|p| !p.is_empty())
        .collect();
    v.sort();
    v.dedup();
    v
}

pub fn rev_parse(root: &Path, rev: &str) -> Option<String> {
    git_run(root, &["rev-parse", "--verify", "--quiet", rev])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}
