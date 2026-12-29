use crate::project::{clean_root, detect_main, git_exe, hidden_command};
use serde::{Deserialize, Serialize};
use std::path::Path;

use super::base::current_branch;

/// 合并前冲突预检（`git merge-tree --write-tree --name-only`）
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PrecheckResult {
    pub branch: String,
    pub target: String,
    pub clean: bool,
    pub conflicts: Vec<String>,
    pub message: String,
}

pub fn branch_precheck(root: &Path, branch: &str) -> PrecheckResult {
    let root = clean_root(root);
    let target = detect_main(&root, &current_branch(&root));
    let mut res = PrecheckResult {
        branch: branch.to_string(),
        target: target.clone(),
        clean: false,
        conflicts: vec![],
        message: String::new(),
    };
    let out = hidden_command(&git_exe())
        .current_dir(&root)
        .args([
            "-c",
            "core.quotepath=false",
            "-c",
            "i18n.logOutputEncoding=UTF-8",
            "merge-tree",
            "--write-tree",
            "--name-only",
            &target,
            branch,
        ])
        .output();
    let out = match out {
        Ok(o) => o,
        Err(e) => {
            res.message = format!("无法运行 git：{e}");
            return res;
        }
    };
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if out.status.success() {
        res.clean = true;
        res.message = format!("与 {target} 无冲突，可合并");
        return res;
    }
    // 冲突：stdout 首行是 tree oid，其余为冲突文件名
    let mut conflicts: Vec<String> = stdout
        .lines()
        .skip(1)
        .map(|l| l.trim().to_string())
        .filter(|l| {
            !l.is_empty()
                && !l.starts_with("CONFLICT")
                && !l.starts_with("Auto-merging")
                && !l.contains("Merge conflict")
        })
        .collect();
    if conflicts.is_empty() {
        // 退化：从 stderr 的 "Merge conflict in <file>" 提取
        for line in stderr.lines() {
            if let Some((_, f)) = line.split_once("Merge conflict in ") {
                conflicts.push(f.trim().to_string());
            }
        }
    }
    conflicts.sort();
    conflicts.dedup();
    res.clean = conflicts.is_empty() && stdout.trim().is_empty();
    if conflicts.is_empty() {
        res.message = format!("预检失败：{}", stderr.trim());
    } else {
        res.message = format!("与 {target} 有 {} 个文件冲突", conflicts.len());
    }
    res.conflicts = conflicts;
    res
}
