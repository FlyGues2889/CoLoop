use crate::project::{git_exe, hidden_command};
use serde::{Deserialize, Serialize};
use std::path::Path;

use super::commit::is_ephemeral;

pub(crate) fn git_raw(root: &Path, args: &[&str]) -> Result<(String, String), String> {
    let out = hidden_command(&git_exe())
        .current_dir(root)
        .args([
            "-c",
            "core.quotepath=false",
            "-c",
            "i18n.logOutputEncoding=UTF-8",
        ])
        .args(args)
        .output()
        .map_err(|e| format!("无法运行 git：{e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if out.status.success() {
        Ok((stdout, stderr))
    } else {
        let msg = if stderr.trim().is_empty() {
            format!("git {} 失败：{}", args.join(" "), stdout.trim())
        } else {
            stderr.trim().to_string()
        };
        Err(msg)
    }
}

pub(crate) fn git_run(root: &Path, args: &[&str]) -> Result<String, String> {
    git_raw(root, args).map(|(o, _)| o)
}

pub fn is_git_repo(root: &Path) -> bool {
    git_run(root, &["rev-parse", "--is-inside-work-tree"])
        .map(|s| s.trim() == "true")
        .unwrap_or(false)
}

pub fn current_branch(root: &Path) -> String {
    git_run(root, &["rev-parse", "--abbrev-ref", "HEAD"])
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// 统一成 `/` 分隔、去掉开头的 `./`
pub fn norm_path(p: &str) -> String {
    p.trim().trim_start_matches("./").replace('\\', "/")
}

/// 路径比较用的 key：Windows 不区分大小写
pub fn path_key(p: &str) -> String {
    let n = norm_path(p);
    if cfg!(windows) { n.to_lowercase() } else { n }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct DirtyEntry {
    /// porcelain v1 的两位状态码，例如 `" M"`、`"??"`、`"R "`
    pub status: String,
    pub path: String,
}

/// 解析 `git status --porcelain=v1 -z -uall` 的 NUL 分隔输出
fn parse_status_z(out: &str) -> Vec<DirtyEntry> {
    let mut entries: Vec<DirtyEntry> = Vec::new();
    let records: Vec<&str> = out.split('\0').collect();
    let mut i = 0;
    while i < records.len() {
        let rec = records[i];
        i += 1;
        if rec.len() < 4 {
            continue;
        }
        let status = rec[..2].to_string();
        let path = norm_path(&rec[3..]);
        // 改名 / 复制：下一条记录是没有状态前缀的旧路径
        if status.contains('R') || status.contains('C') {
            i += 1;
        }
        if path.is_empty() || is_ephemeral(&path) {
            continue;
        }
        if entries.iter().any(|e| e.path == path) {
            continue;
        }
        entries.push(DirtyEntry { status, path });
    }
    entries
}

/// 工作区未提交改动（统一的脏文件清单，排除 CoLoop 临时文件）
pub fn dirty_entries(root: &Path) -> Vec<DirtyEntry> {
    git_run(root, &["status", "--porcelain=v1", "-z", "-uall"])
        .map(|s| parse_status_z(&s))
        .unwrap_or_default()
}

pub fn is_clean(root: &Path) -> bool {
    git_run(root, &["status", "--porcelain=v1", "-z", "-uall"])
        .map(|s| parse_status_z(&s).is_empty())
        .unwrap_or(false)
}
