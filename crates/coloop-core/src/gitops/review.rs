use crate::project::{clean_root, detect_main};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

use super::base::{current_branch, dirty_entries, git_run, norm_path};
use super::branch::branch_exists;
use super::conflicts::rev_parse;
use super::repo_helpers::ensure_git_repo;

/// 评审文件条目：单文件的状态、增删行数与（工作区范围）暂存标记
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct ReviewFile {
    pub path: String,
    pub status: String,
    pub added: u64,
    pub deleted: u64,
    /// 仅工作区范围使用：是否已暂存；分支 diff 范围为 None
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staged: Option<bool>,
}

/// 一次评审 diff 的结果：基准 / 头指针、文件清单与 unified diff（超长截断）
#[derive(Debug, Clone, Serialize, Default)]
pub struct ReviewDiff {
    pub base: String,
    pub head: String,
    pub files: Vec<ReviewFile>,
    pub diff: String,
    pub note: String,
}

/// 工作区未提交改动，按暂存 / 未暂存分组
#[derive(Debug, Clone, Serialize, Default)]
pub struct WorktreeChanges {
    pub staged: Vec<ReviewFile>,
    pub unstaged: Vec<ReviewFile>,
}

/// 单文件 numstat（暂存区 / 工作区 / 未跟踪分别取行数）
fn review_file_stat(root: &Path, path: &str, staged: bool, untracked: bool) -> (u64, u64) {
    if untracked {
        if let Ok(bytes) = std::fs::read(root.join(path))
            && !bytes.contains(&0)
        {
            let lines = String::from_utf8_lossy(&bytes)
                .lines()
                .filter(|l| !l.is_empty())
                .count();
            return (lines as u64, 0);
        }
        return (0, 0);
    }
    let mut args = vec!["diff", "--numstat"];
    if staged {
        args.push("--cached");
    }
    args.push("--");
    args.push(path);
    let out = git_run(root, &args).unwrap_or_default();
    let first = out.lines().next().unwrap_or("");
    let parts: Vec<&str> = first.split('\t').collect();
    if parts.len() >= 2 {
        (
            parts[0].parse::<u64>().unwrap_or(0),
            parts[1].parse::<u64>().unwrap_or(0),
        )
    } else {
        (0, 0)
    }
}

/// 解析 `git diff --name-status` / `--numstat`，合成文件清单（跳过 CoLoop 临时文件）
fn diff_files(root: &Path, range: &str) -> Vec<ReviewFile> {
    let mut stats: HashMap<String, (u64, u64)> = HashMap::new();
    let numstat = git_run(root, &["diff", "--numstat", "-M", range]).unwrap_or_default();
    for line in numstat.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() >= 3 {
            let added = parts[0].parse::<u64>().unwrap_or(0);
            let deleted = parts[1].parse::<u64>().unwrap_or(0);
            stats.insert(norm_path(parts[2]), (added, deleted));
        }
    }
    let status_out = git_run(root, &["diff", "--name-status", "-M", range]).unwrap_or_default();
    let mut files = Vec::new();
    for line in status_out.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.is_empty() {
            continue;
        }
        let code = parts[0].chars().next().unwrap_or('M').to_string();
        let path = match parts.len() {
            2 => norm_path(parts[1]),
            3 => norm_path(parts[2]), // R/C：旧路径 → 新路径
            _ => continue,
        };
        if path.starts_with(".project-os/") || path.starts_with(".git/") {
            continue;
        }
        let (added, deleted) = stats.get(&path).copied().unwrap_or((0, 0));
        files.push(ReviewFile {
            path,
            status: code,
            added,
            deleted,
            staged: None,
        });
    }
    files
}

/// 截断 diff 文本到指定字符上限（按行切，避免半句截断）
fn truncate_diff(diff: String, max_chars: usize) -> String {
    if diff.chars().count() <= max_chars {
        return diff;
    }
    let mut kept = String::new();
    for line in diff.lines() {
        if kept.chars().count() + line.chars().count() + 1 > max_chars {
            break;
        }
        kept.push_str(line);
        kept.push('\n');
    }
    format!("{kept}…（diff 已截断）")
}

/// 分支相对主分支 merge-base 的整体改动：文件清单（状态 + 增删行数）+ unified diff。
/// `branch` 不存在时返回错误；主分支取 `detect_main`（origin/HEAD → main → master）。
pub fn branch_diff_range(
    root: &Path,
    branch: &str,
    max_chars: usize,
) -> Result<ReviewDiff, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let main = detect_main(&root, &current_branch(&root));
    if !branch_exists(&root, branch) {
        return Err(format!("分支不存在：{branch}"));
    }
    let head = rev_parse(&root, branch).unwrap_or_default();
    let base = git_run(&root, &["merge-base", &main, branch])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| main.clone());
    let range = format!("{main}...{branch}");
    let files = diff_files(&root, &range);
    let diff = git_run(
        &root,
        &["diff", "--no-color", "--no-ext-diff", "--unified=2", &range],
    )
    .unwrap_or_default();
    Ok(ReviewDiff {
        base,
        head,
        files,
        diff: truncate_diff(diff, max_chars),
        note: String::new(),
    })
}

/// 工作区未提交改动（暂存 / 未暂存分组，排除 CoLoop 临时文件）
pub fn worktree_changes(root: &Path) -> WorktreeChanges {
    let root = clean_root(root);
    let mut staged = Vec::new();
    let mut unstaged = Vec::new();
    for e in dirty_entries(&root) {
        let x = e.status.chars().next().unwrap_or(' ');
        let is_staged = x != ' ' && x != '?';
        let untracked = x == '?';
        let status = if untracked { "?" } else { e.status.trim() };
        let (added, deleted) = review_file_stat(&root, &e.path, is_staged, untracked);
        let f = ReviewFile {
            path: e.path,
            status: status.to_string(),
            added,
            deleted,
            staged: Some(is_staged),
        };
        if is_staged {
            staged.push(f);
        } else {
            unstaged.push(f);
        }
    }
    WorktreeChanges { staged, unstaged }
}
