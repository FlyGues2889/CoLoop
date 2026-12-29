use crate::project::clean_root;
use std::path::Path;

use super::base::git_run;
use super::branch::branch_exists;
use super::conflicts::rev_parse;
use super::repo_helpers::{ensure_git_repo, validate_ref_name};

pub fn branch_create(
    root: &Path,
    name: &str,
    start: Option<&str>,
    checkout: bool,
) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let name = name.trim();
    validate_ref_name(&root, "heads", name)?;
    if branch_exists(&root, name) {
        return Err(format!("同名本地分支已存在：{name}"));
    }
    let start = start.map(|s| s.trim()).filter(|s| !s.is_empty());
    if let Some(s) = start {
        if s.starts_with('-') || s.chars().any(|c| c.is_whitespace()) {
            return Err(format!("无效的起始引用：{s}"));
        }
        rev_parse(&root, &format!("{s}^{{commit}}"))
            .ok_or_else(|| format!("起始引用不存在：{s}"))?;
    }
    let mut args: Vec<&str> = if checkout {
        vec!["checkout", "-b", name]
    } else {
        vec!["branch", name]
    };
    if let Some(s) = start {
        args.push(s);
    }
    git_run(&root, &args).map_err(|e| format!("创建分支失败：{e}"))?;
    Ok(if checkout {
        format!("已创建并切换到 {name}")
    } else {
        format!("已创建分支 {name}")
    })
}

pub fn branch_switch(root: &Path, name: &str) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let name = name.trim();
    if name.is_empty() || name.starts_with('-') {
        return Err(format!("无效的分支名：{name}"));
    }
    if !branch_exists(&root, name) {
        return Err(format!("分支不存在：{name}"));
    }
    git_run(&root, &["switch", name]).map_err(|e| format!("切换分支失败：{e}"))?;
    Ok(format!("已切换到 {name}"))
}

pub fn branch_rename(root: &Path, old_name: &str, new_name: &str) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let old_name = old_name.trim();
    let new_name = new_name.trim();
    if old_name.is_empty() || old_name.starts_with('-') {
        return Err(format!("无效的分支名：{old_name}"));
    }
    validate_ref_name(&root, "heads", new_name)?;
    if !branch_exists(&root, old_name) {
        return Err(format!("分支不存在：{old_name}"));
    }
    if old_name != new_name && branch_exists(&root, new_name) {
        return Err(format!("同名本地分支已存在：{new_name}"));
    }
    git_run(&root, &["branch", "-m", old_name, new_name])
        .map_err(|e| format!("重命名分支失败：{e}"))?;
    Ok(format!("已重命名：{old_name} → {new_name}"))
}
