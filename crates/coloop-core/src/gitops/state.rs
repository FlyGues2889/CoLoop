use crate::project::clean_root;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use super::base::{git_run, norm_path, path_key};
use super::commit::is_ephemeral;
use super::conflicts::rev_parse;
use super::history::diff_numstat;
use super::merge::merge_head_exists;
use super::refs::RepoChangeInfo;
use super::repo_helpers::ensure_git_repo;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StashInfo {
    #[serde(rename = "ref")]
    pub ref_name: String,
    #[serde(default)]
    pub hash: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub time: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RepoState {
    pub current: String,
    pub detached: bool,
    pub head: String,
    pub merging: bool,
    pub rebasing: bool,
    pub cherry_picking: bool,
    pub changes: Vec<RepoChangeInfo>,
    pub dirty_total: u64,
    pub dirty_capped: bool,
    pub stashes: Vec<StashInfo>,
}

#[derive(Debug, Clone)]
pub(crate) struct StatusEntry {
    pub(crate) x: char,
    pub(crate) y: char,
    pub(crate) path: String,
    pub(crate) old_path: String,
}

pub(crate) fn parse_status_detailed(out: &str) -> Vec<StatusEntry> {
    let records: Vec<&str> = out.split('\0').collect();
    let mut entries = Vec::new();
    let mut i = 0;
    while i < records.len() {
        let rec = records[i];
        i += 1;
        if rec.len() < 4 {
            continue;
        }
        let bytes = rec.as_bytes();
        let x = bytes[0] as char;
        let y = bytes[1] as char;
        let path = norm_path(&rec[3..]);
        let mut old_path = String::new();
        if (matches!(x, 'R' | 'C') || matches!(y, 'R' | 'C')) && i < records.len() {
            old_path = norm_path(records[i]);
            i += 1;
        }
        if path.is_empty() || is_ephemeral(&path) {
            continue;
        }
        entries.push(StatusEntry {
            x,
            y,
            path,
            old_path,
        });
    }
    entries
}

fn stash_list(root: &Path) -> Vec<StashInfo> {
    let out =
        git_run(root, &["stash", "list", "--format=%gd%x1f%H%x1f%at%x1f%gs"]).unwrap_or_default();
    let mut list = Vec::new();
    for line in out.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.splitn(4, '\u{1f}').collect();
        if fields.len() < 2 {
            continue;
        }
        list.push(StashInfo {
            ref_name: fields[0].trim().to_string(),
            hash: fields[1].trim().to_string(),
            time: fields
                .get(2)
                .and_then(|s| s.trim().parse::<i64>().ok())
                .unwrap_or(0),
            message: fields
                .get(3)
                .map(|s| s.trim().to_string())
                .unwrap_or_default(),
        });
    }
    list
}

fn git_path(root: &Path, name: &str) -> Option<PathBuf> {
    let out = git_run(root, &["rev-parse", "--git-path", name]).ok()?;
    let p = PathBuf::from(out.trim());
    Some(if p.is_absolute() { p } else { root.join(p) })
}

pub fn repo_state(root: &Path) -> Result<RepoState, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let status_out = git_run(&root, &["status", "--porcelain=v1", "-z", "-uall"])?;
    let entries = parse_status_detailed(&status_out);
    let staged_stats = diff_numstat(&root, &["--cached"]);
    let unstaged_stats = diff_numstat(&root, &[]);
    let mut changes = Vec::new();
    for e in entries {
        if e.x == '?' && e.y == '?' {
            changes.push(RepoChangeInfo {
                path: e.path,
                old_path: String::new(),
                status: "??".to_string(),
                staged: false,
                untracked: true,
                additions: None,
                deletions: None,
                sector: String::new(),
            });
            continue;
        }
        if e.x != ' ' && e.x != '?' {
            let (additions, deletions) = staged_stats
                .get(&path_key(&e.path))
                .copied()
                .unwrap_or((None, None));
            changes.push(RepoChangeInfo {
                path: e.path.clone(),
                old_path: e.old_path.clone(),
                status: e.x.to_string(),
                staged: true,
                untracked: false,
                additions,
                deletions,
                sector: String::new(),
            });
        }
        if e.y != ' ' && e.y != '?' {
            let (additions, deletions) = unstaged_stats
                .get(&path_key(&e.path))
                .copied()
                .unwrap_or((None, None));
            changes.push(RepoChangeInfo {
                path: e.path,
                old_path: e.old_path,
                status: e.y.to_string(),
                staged: false,
                untracked: false,
                additions,
                deletions,
                sector: String::new(),
            });
        }
    }
    let symbolic = git_run(&root, &["symbolic-ref", "--short", "-q", "HEAD"])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let head = rev_parse(&root, "HEAD").unwrap_or_default();
    let detached = symbolic.is_none() && !head.is_empty();
    let rebasing = git_path(&root, "rebase-merge")
        .map(|p| p.exists())
        .unwrap_or(false)
        || git_path(&root, "rebase-apply")
            .map(|p| p.exists())
            .unwrap_or(false);
    let dirty_total = changes.len() as u64;
    Ok(RepoState {
        current: symbolic.unwrap_or_default(),
        detached,
        head,
        merging: merge_head_exists(&root),
        rebasing,
        cherry_picking: rev_parse(&root, "CHERRY_PICK_HEAD").is_some(),
        changes,
        dirty_total,
        dirty_capped: false,
        stashes: stash_list(&root),
    })
}
