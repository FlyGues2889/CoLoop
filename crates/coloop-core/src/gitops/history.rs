use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

use super::base::{git_run, norm_path, path_key};

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct FileChangeInfo {
    pub path: String,
    #[serde(default)]
    pub old_path: String,
    pub status: String,
    #[serde(default)]
    pub additions: Option<u64>,
    #[serde(default)]
    pub deletions: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GitRefInfo {
    pub kind: String,
    pub name: String,
    pub full_name: String,
    pub hash: String,
    pub current: bool,
    #[serde(default)]
    pub ahead: Option<u64>,
    #[serde(default)]
    pub behind: Option<u64>,
    pub ahead_base: String,
    pub upstream: String,
    pub subject: String,
    pub time: i64,
    pub author: String,
    pub worktree: String,
    #[serde(default)]
    pub changed: Option<u32>,
    #[serde(default)]
    pub files: Vec<FileChangeInfo>,
}

fn parse_name_status_z(out: &str) -> Vec<FileChangeInfo> {
    let records: Vec<&str> = out.split('\0').collect();
    let mut files = Vec::new();
    let mut i = 0;
    while i < records.len() {
        let status = records[i].trim();
        i += 1;
        if status.is_empty() {
            continue;
        }
        let letter = status.chars().next().unwrap_or('M').to_string();
        let (path, old_path) = if status.starts_with('R') || status.starts_with('C') {
            if i + 1 >= records.len() {
                break;
            }
            let old = norm_path(records[i]);
            let new = norm_path(records[i + 1]);
            i += 2;
            (new, old)
        } else {
            if i >= records.len() {
                break;
            }
            let p = norm_path(records[i]);
            i += 1;
            (p, String::new())
        };
        if path.is_empty() {
            continue;
        }
        files.push(FileChangeInfo {
            path,
            old_path,
            status: letter,
            additions: None,
            deletions: None,
        });
    }
    files
}

fn parse_numstat_z(out: &str) -> HashMap<String, (Option<u64>, Option<u64>)> {
    let records: Vec<&str> = out.split('\0').collect();
    let mut map = HashMap::new();
    let mut i = 0;
    while i < records.len() {
        let rec = records[i];
        i += 1;
        if rec.is_empty() {
            continue;
        }
        let mut parts = rec.splitn(3, '\t');
        let (Some(adds), Some(dels)) = (parts.next(), parts.next()) else {
            continue;
        };
        let raw_path = parts.next().unwrap_or("");
        let path = if raw_path.is_empty() {
            if i + 1 >= records.len() {
                break;
            }
            let new_path = records[i + 1];
            i += 2;
            norm_path(new_path)
        } else {
            norm_path(raw_path)
        };
        if path.is_empty() {
            continue;
        }
        let additions = if adds == "-" {
            None
        } else {
            adds.parse::<u64>().ok()
        };
        let deletions = if dels == "-" {
            None
        } else {
            dels.parse::<u64>().ok()
        };
        map.insert(path_key(&path), (additions, deletions));
    }
    map
}

pub(crate) fn apply_file_stats(
    files: &mut [FileChangeInfo],
    stats: &HashMap<String, (Option<u64>, Option<u64>)>,
) {
    for f in files.iter_mut() {
        if let Some((a, d)) = stats.get(&path_key(&f.path)) {
            f.additions = *a;
            f.deletions = *d;
        }
    }
}

pub(crate) fn diff_name_status(root: &Path, spec: &[&str]) -> Vec<FileChangeInfo> {
    let mut args = vec!["diff", "--name-status", "-z", "--find-renames"];
    args.extend_from_slice(spec);
    parse_name_status_z(&git_run(root, &args).unwrap_or_default())
}

pub(crate) fn diff_numstat(
    root: &Path,
    spec: &[&str],
) -> HashMap<String, (Option<u64>, Option<u64>)> {
    let mut args = vec!["diff", "--numstat", "-z", "--find-renames"];
    args.extend_from_slice(spec);
    parse_numstat_z(&git_run(root, &args).unwrap_or_default())
}

type FileStatMap = HashMap<String, (Option<u64>, Option<u64>)>;
type CommitFileChanges = (Vec<FileChangeInfo>, FileStatMap);

pub(crate) fn commit_file_changes(
    root: &Path,
    parent: Option<&str>,
    oid: &str,
) -> CommitFileChanges {
    if let Some(p) = parent {
        let files = diff_name_status(root, &[p, oid]);
        let stats = diff_numstat(root, &[p, oid]);
        (files, stats)
    } else {
        let ns_args = [
            "diff-tree",
            "--no-commit-id",
            "--root",
            "-r",
            "--name-status",
            "-z",
            oid,
        ];
        let files = parse_name_status_z(&git_run(root, &ns_args).unwrap_or_default());
        let num_args = [
            "diff-tree",
            "--no-commit-id",
            "--root",
            "-r",
            "--numstat",
            "-z",
            oid,
        ];
        let stats = parse_numstat_z(&git_run(root, &num_args).unwrap_or_default());
        (files, stats)
    }
}
