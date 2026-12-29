use crate::project::{clean_root, detect_main};
use serde::{Deserialize, Serialize};
use std::path::Path;

use super::base::{current_branch, git_run};
use super::commit::is_ephemeral;
use super::conflicts::rev_parse;
use super::history::{GitRefInfo, apply_file_stats, diff_name_status, diff_numstat};
use super::repo_helpers::{ensure_git_repo, rev_list_count, worktree_map};

pub fn repo_refs(root: &Path) -> Result<Vec<GitRefInfo>, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let cur = current_branch(&root);
    let main = detect_main(&root, &cur);
    let worktrees = worktree_map(&root);
    let format = "%(refname)%1f%(objectname)%1f%(*objectname)%1f%(subject)%1f%(*subject)%1f%(authorname)%1f%(authordate:unix)%1f%(upstream:short)";
    let out = git_run(
        &root,
        &[
            "for-each-ref",
            &format!("--format={format}"),
            "refs/heads",
            "refs/remotes",
            "refs/tags",
        ],
    )?;
    let mut refs = Vec::new();
    for line in out.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('\u{1f}').collect();
        if fields.len() < 8 {
            continue;
        }
        let full = fields[0].trim();
        let kind = if full.starts_with("refs/heads/") {
            "branch"
        } else if full.starts_with("refs/remotes/") {
            "remote"
        } else if full.starts_with("refs/tags/") {
            "tag"
        } else {
            continue;
        };
        let name = match kind {
            "branch" => full.trim_start_matches("refs/heads/").to_string(),
            "remote" => full.trim_start_matches("refs/remotes/").to_string(),
            _ => full.trim_start_matches("refs/tags/").to_string(),
        };
        if kind == "remote" && name.ends_with("/HEAD") {
            continue;
        }
        let object = fields[1].trim();
        let peeled = fields[2].trim();
        let hash = if !peeled.is_empty() && kind == "tag" {
            peeled.to_string()
        } else {
            object.to_string()
        };
        let subject = if !fields[4].trim().is_empty() && kind == "tag" {
            fields[4].trim().to_string()
        } else {
            fields[3].trim().to_string()
        };
        let author = fields[5].trim().to_string();
        let time = fields[6].trim().parse::<i64>().unwrap_or(0);
        let upstream = if kind == "branch" {
            fields[7].trim().to_string()
        } else {
            String::new()
        };
        let mut info = GitRefInfo {
            kind: kind.to_string(),
            name: name.clone(),
            full_name: full.to_string(),
            hash,
            current: kind == "branch" && name == cur,
            ahead: None,
            behind: None,
            ahead_base: main.clone(),
            upstream: upstream.clone(),
            subject,
            time,
            author,
            worktree: String::new(),
            changed: None,
            files: vec![],
        };
        if kind == "branch" {
            let ahead = if name == main {
                0
            } else {
                rev_list_count(&root, &format!("{main}..{name}")).unwrap_or(0)
            };
            info.ahead = Some(ahead);
            info.behind = if upstream.is_empty() {
                None
            } else if rev_parse(&root, &format!("{upstream}^{{commit}}")).is_some() {
                rev_list_count(&root, &format!("refs/heads/{name}..{upstream}"))
            } else {
                None
            };
            info.worktree = worktrees.get(&name).cloned().unwrap_or_default();
            let mut files = if name == main {
                vec![]
            } else {
                let range = format!("{main}...{name}");
                let mut f = diff_name_status(&root, &[&range]);
                let stats = diff_numstat(&root, &[&range]);
                apply_file_stats(&mut f, &stats);
                f
            };
            files.retain(|f| !is_ephemeral(&f.path));
            info.changed = Some(files.len() as u32);
            info.files = files;
        }
        refs.push(info);
    }
    Ok(refs)
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RepoChangeInfo {
    pub path: String,
    #[serde(default)]
    pub old_path: String,
    pub status: String,
    pub staged: bool,
    pub untracked: bool,
    #[serde(default)]
    pub additions: Option<u64>,
    #[serde(default)]
    pub deletions: Option<u64>,
    #[serde(default)]
    pub sector: String,
}
