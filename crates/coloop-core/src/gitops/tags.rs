use crate::project::clean_root;
use std::path::Path;

use super::base::git_run;
use super::conflicts::rev_parse;
use super::repo_helpers::{ensure_git_repo, validate_ref_name};

pub fn tag_create(root: &Path, name: &str, target: &str) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let name = name.trim();
    validate_ref_name(&root, "tags", name)?;
    let t = target.trim();
    let t = if t.is_empty() { "HEAD" } else { t };
    if t.starts_with('-') || t.chars().any(|c| c.is_whitespace()) {
        return Err(format!("无效的标签目标：{t}"));
    }
    let oid = rev_parse(&root, &format!("{t}^{{commit}}"))
        .ok_or_else(|| format!("标签目标不存在：{t}"))?;
    git_run(&root, &["tag", name, &oid]).map_err(|e| format!("创建标签失败：{e}"))?;
    Ok(format!("已创建标签 {name}"))
}

pub fn tag_delete(root: &Path, name: &str) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let name = name.trim();
    if name.is_empty() || name.starts_with('-') {
        return Err(format!("无效的标签名：{name}"));
    }
    if rev_parse(&root, &format!("refs/tags/{name}")).is_none() {
        return Err(format!("标签不存在：{name}"));
    }
    git_run(&root, &["tag", "-d", name]).map_err(|e| format!("删除标签失败：{e}"))?;
    Ok(format!("已删除标签 {name}"))
}
