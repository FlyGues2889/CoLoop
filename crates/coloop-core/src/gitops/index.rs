use crate::project::clean_root;
use std::path::Path;

use super::base::git_run;
use super::conflicts::rev_parse;
use super::repo_helpers::{ensure_git_repo, validate_repo_paths};

pub fn stage_paths(root: &Path, paths: &[String]) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    validate_repo_paths(paths)?;
    let mut args: Vec<&str> = vec!["add", "-A", "--"];
    args.extend(paths.iter().map(|s| s.trim()));
    git_run(&root, &args).map_err(|e| format!("暂存失败：{e}"))?;
    Ok(format!("已暂存 {} 个文件", paths.len()))
}

pub fn unstage_paths(root: &Path, paths: &[String]) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    validate_repo_paths(paths)?;
    let mut args: Vec<&str> = if rev_parse(&root, "HEAD").is_some() {
        vec!["reset", "-q", "HEAD", "--"]
    } else {
        vec!["rm", "--cached", "-r", "-q", "--"]
    };
    args.extend(paths.iter().map(|s| s.trim()));
    git_run(&root, &args).map_err(|e| format!("取消暂存失败：{e}"))?;
    Ok(format!("已取消暂存 {} 个文件", paths.len()))
}

pub fn discard_paths(root: &Path, paths: &[String]) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    validate_repo_paths(paths)?;
    let mut restored = 0usize;
    let mut removed = 0usize;
    for raw in paths {
        let p = raw.trim();
        let tracked = git_run(&root, &["ls-files", "--error-unmatch", "--", p]).is_ok();
        if tracked {
            git_run(&root, &["restore", "--worktree", "--", p])
                .map_err(|e| format!("丢弃 {p} 的改动失败：{e}"))?;
            restored += 1;
        } else {
            let full = root.join(p);
            if full.is_dir() {
                return Err(format!("只能丢弃文件改动：{p}"));
            }
            if full.exists() {
                std::fs::remove_file(&full)
                    .map_err(|e| format!("删除未跟踪文件失败（{p}）：{e}"))?;
                removed += 1;
            }
        }
    }
    if restored > 0 && removed > 0 {
        Ok(format!(
            "已丢弃 {restored} 个文件的改动，删除 {removed} 个未跟踪文件"
        ))
    } else if removed > 0 {
        Ok(format!("已删除 {removed} 个未跟踪文件"))
    } else {
        Ok(format!("已丢弃 {restored} 个文件的改动"))
    }
}
