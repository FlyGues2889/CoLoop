use crate::project::clean_root;
use serde::{Deserialize, Serialize};
use std::path::Path;

use super::base::git_run;
use super::conflicts::rev_parse;
use super::history::{FileChangeInfo, apply_file_stats, commit_file_changes};
use super::repo_helpers::{ensure_git_repo, resolve_commit, validate_repo_paths};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CommitGraphCommit {
    pub hash: String,
    pub parents: Vec<String>,
    pub refs: Vec<String>,
    pub author: String,
    pub email: String,
    pub time: i64,
    pub subject: String,
    pub message: String,
}

fn parse_decorations(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for piece in raw.split(',') {
        let mut item = piece.trim();
        if item.is_empty() {
            continue;
        }
        if let Some((_, right)) = item.split_once(" -> ") {
            item = right.trim();
        }
        if item == "HEAD" {
            continue;
        }
        if let Some(rest) = item.strip_prefix("tag: ") {
            item = rest.trim();
        }
        if let Some(rest) = item.strip_prefix("refs/heads/") {
            item = rest;
        }
        if item.is_empty() || out.iter().any(|x| x == item) {
            continue;
        }
        out.push(item.to_string());
    }
    out
}

pub fn commit_graph(
    root: &Path,
    rev_range: &str,
    limit: usize,
) -> Result<Vec<CommitGraphCommit>, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let rev = rev_range.trim();
    let rev = if rev.is_empty() { "HEAD" } else { rev };
    let limit = limit.clamp(1, 500);
    if rev == "HEAD" && rev_parse(&root, "HEAD").is_none() {
        return Ok(vec![]);
    }
    let count = format!("-n{limit}");
    let format = "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%s%x1f%D%x1f%B%x1e";
    let out = git_run(
        &root,
        &[
            "log",
            "--topo-order",
            "--decorate=short",
            &count,
            format,
            rev,
        ],
    )
    .map_err(|e| format!("读取提交历史失败：{e}"))?;
    let mut commits = Vec::new();
    for chunk in out.split('\u{1e}') {
        let rec = chunk
            .trim_start_matches(['\r', '\n'])
            .trim_end_matches(['\r', '\n']);
        if rec.is_empty() {
            continue;
        }
        let fields: Vec<&str> = rec.splitn(8, '\u{1f}').collect();
        if fields.len() < 8 {
            continue;
        }
        let parents: Vec<String> = fields[1]
            .split_whitespace()
            .map(|s| s.to_string())
            .collect();
        commits.push(CommitGraphCommit {
            hash: fields[0].trim().to_string(),
            parents,
            refs: parse_decorations(fields[6]),
            author: fields[2].to_string(),
            email: fields[3].to_string(),
            time: fields[4].trim().parse::<i64>().unwrap_or(0),
            subject: fields[5].to_string(),
            message: fields[7].trim_end_matches(['\r', '\n']).to_string(),
        });
    }
    Ok(commits)
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CommitDetail {
    pub hash: String,
    pub subject: String,
    pub message: String,
    pub author: String,
    pub email: String,
    pub time: i64,
    pub parents: Vec<String>,
    pub files: Vec<FileChangeInfo>,
    pub file: String,
    pub diff: String,
    pub additions: u64,
    pub deletions: u64,
}

pub fn commit_detail(root: &Path, hash: &str, file: Option<&str>) -> Result<CommitDetail, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let oid = resolve_commit(&root, hash)?;
    let meta = git_run(
        &root,
        &[
            "show",
            "-s",
            "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%s%x1f%B",
            &oid,
        ],
    )?;
    let fields: Vec<&str> = meta.splitn(7, '\u{1f}').collect();
    if fields.len() < 7 {
        return Err(format!("无法读取提交信息：{hash}"));
    }
    let parents: Vec<String> = fields[1]
        .split_whitespace()
        .map(|s| s.to_string())
        .collect();
    let parent = parents.first().map(|s| s.as_str());
    let (mut files, stats) = commit_file_changes(&root, parent, &oid);
    apply_file_stats(&mut files, &stats);
    let additions: u64 = files.iter().map(|f| f.additions.unwrap_or(0)).sum();
    let deletions: u64 = files.iter().map(|f| f.deletions.unwrap_or(0)).sum();
    let selected_file = file.map(|s| s.trim()).filter(|s| !s.is_empty());
    if let Some(f) = selected_file {
        validate_repo_paths(&[f.to_string()])?;
    }
    let mut diff_args: Vec<&str> = if let Some(p) = parent {
        vec!["diff", "--no-color", "--patch", "--find-renames", p, &oid]
    } else {
        vec![
            "diff-tree",
            "--no-commit-id",
            "--root",
            "-r",
            "-p",
            "--no-color",
            "--find-renames",
            &oid,
        ]
    };
    if let Some(f) = selected_file {
        diff_args.push("--");
        diff_args.push(f);
    }
    let diff = git_run(&root, &diff_args).unwrap_or_default();
    Ok(CommitDetail {
        hash: oid,
        subject: fields[5].to_string(),
        message: fields[6].trim_end_matches(['\r', '\n']).to_string(),
        author: fields[2].to_string(),
        email: fields[3].to_string(),
        time: fields[4].trim().parse::<i64>().unwrap_or(0),
        parents,
        files,
        file: selected_file.unwrap_or("").to_string(),
        diff,
        additions,
        deletions,
    })
}
