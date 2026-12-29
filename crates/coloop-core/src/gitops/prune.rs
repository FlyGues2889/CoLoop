use crate::project::clean_root;
use std::path::{Path, PathBuf};

use super::base::{git_run, path_key};
use super::dirs::isolation_root;
use super::links::{purge_worktree_artifacts, remove_dir_link};

/// 找到某个分支挂载的 worktree 路径（没有则 None）
pub fn worktree_of(root: &Path, branch: &str) -> Option<PathBuf> {
    let root = clean_root(root);
    let out = git_run(&root, &["worktree", "list", "--porcelain"]).ok()?;
    let mut cur: Option<PathBuf> = None;
    for line in out.lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            cur = Some(PathBuf::from(p.trim()));
        } else if let Some(b) = line.strip_prefix("branch ") {
            let name = b.trim().trim_start_matches("refs/heads/");
            if name == branch {
                return cur.clone();
            }
        } else if line.trim().is_empty() {
            cur = None;
        }
    }
    None
}

/// 已登记在 `git worktree list` 的路径（规范化后用于比较）
fn registered_worktrees(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(text) = git_run(root, &["worktree", "list", "--porcelain"]) else {
        return out;
    };
    for line in text.lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            let p = clean_root(Path::new(p.trim()));
            out.push(path_key(&p.to_string_lossy()));
        }
    }
    out
}

fn prune_worktree_dir(
    p: &Path,
    registered: &[String],
    keep_ids: &[String],
    notes: &mut Vec<String>,
) {
    let meta = std::fs::symlink_metadata(p);
    let Ok(meta) = meta else { return };
    if !meta.is_dir() {
        return;
    }
    let key = path_key(&clean_root(p).to_string_lossy());
    if registered.contains(&key) {
        return;
    }
    let name = p
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    if keep_ids.iter().any(|k| k == &name) {
        return;
    }
    let _ = remove_dir_link(&p.join("node_modules"));
    if std::fs::remove_dir_all(p).is_err() {
        let _ = purge_worktree_artifacts(p);
        if std::fs::remove_dir_all(p).is_err() {
            notes.push(format!("残留目录 {} 未能删除", p.display()));
            return;
        }
    }
    notes.push(format!("已清理残留 worktree {}", p.display()));
}

/// 清理 `<仓库>.worktrees` 下未登记在 `git worktree list` 的残留目录（含只剩 node_modules 联接的空壳）。
/// `_managed` / `_probe` / `_check` 不动；`keep_ids` 里的任务 id（仍在执行）一律跳过。
pub fn prune_stale_worktrees(root: &Path, keep_ids: &[String]) -> Vec<String> {
    let root = clean_root(root);
    let iso = clean_root(&isolation_root(&root));
    if !iso.is_dir() {
        return vec![];
    }
    let registered = registered_worktrees(&root);
    let mut notes = Vec::new();
    let Ok(entries) = std::fs::read_dir(&iso) else {
        return notes;
    };
    for e in entries.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if matches!(name.as_str(), "_managed" | "_probe" | "_check") {
            continue;
        }
        if name == "_resolve" {
            if let Ok(subs) = std::fs::read_dir(&p) {
                for sub in subs.flatten() {
                    prune_worktree_dir(&sub.path(), &registered, keep_ids, &mut notes);
                }
            }
            let _ = std::fs::remove_dir(&p);
            continue;
        }
        prune_worktree_dir(&p, &registered, keep_ids, &mut notes);
    }
    notes
}
