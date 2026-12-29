use crate::project::{clean_root, detect_main};
use serde::{Deserialize, Serialize};
use std::path::Path;

use super::base::{DirtyEntry, current_branch, dirty_entries, git_run, norm_path, path_key};
use super::branch::branch_ahead;
use super::precheck::branch_precheck;

/// 合并计划（只读预计算）：分支改动、脏文件、重叠与冲突
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MergePlan {
    pub branch: String,
    pub target: String,
    pub ahead: u64,
    #[serde(default)]
    pub changed: Vec<String>,
    #[serde(default)]
    pub dirty: Vec<DirtyEntry>,
    #[serde(default)]
    pub overlap: Vec<String>,
    #[serde(default)]
    pub conflicts: Vec<String>,
    #[serde(default)]
    pub conflict_message: String,
}

/// 分支改动（merge-base 到分支末端）与当前脏文件里重叠的路径
pub fn merge_overlap(root: &Path, target: &str, branch: &str) -> Vec<String> {
    let root = clean_root(root);
    let changed: Vec<String> = git_run(
        &root,
        &["diff", "--name-only", &format!("{target}...{branch}")],
    )
    .unwrap_or_default()
    .lines()
    .map(norm_path)
    .filter(|p| !p.is_empty())
    .collect();
    let changed_keys: Vec<String> = changed.iter().map(|p| path_key(p)).collect();
    let mut seen: Vec<String> = Vec::new();
    let mut overlap: Vec<String> = Vec::new();
    for e in dirty_entries(&root) {
        let key = path_key(&e.path);
        if changed_keys.contains(&key) && !seen.contains(&key) {
            seen.push(key);
            let disp = changed
                .iter()
                .find(|c| path_key(c) == path_key(&e.path))
                .cloned()
                .unwrap_or(e.path);
            overlap.push(disp);
        }
    }
    overlap
}

pub fn merge_plan(root: &Path, branch: &str) -> MergePlan {
    let root = clean_root(root);
    let target = detect_main(&root, &current_branch(&root));
    let ahead = branch_ahead(&root, branch);
    let changed: Vec<String> = git_run(
        &root,
        &["diff", "--name-only", &format!("{target}...{branch}")],
    )
    .unwrap_or_default()
    .lines()
    .map(norm_path)
    .filter(|p| !p.is_empty())
    .collect();
    let dirty = dirty_entries(&root);
    let overlap = merge_overlap(&root, &target, branch);
    let pre = branch_precheck(&root, branch);
    let conflicts = pre.conflicts.clone();
    let conflict_message = if pre.clean {
        String::new()
    } else {
        pre.message.clone()
    };
    MergePlan {
        branch: branch.to_string(),
        target,
        ahead,
        changed,
        dirty,
        overlap,
        conflicts,
        conflict_message,
    }
}
