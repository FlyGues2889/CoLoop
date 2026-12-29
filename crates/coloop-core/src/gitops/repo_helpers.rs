use std::collections::HashMap;
use std::path::Path;

use super::base::{git_run, is_git_repo};
use super::conflicts::rev_parse;

pub(crate) fn ensure_git_repo(root: &Path) -> Result<(), String> {
    if is_git_repo(root) {
        Ok(())
    } else {
        Err("当前项目不是 Git 仓库".to_string())
    }
}

pub(crate) fn validate_repo_paths(paths: &[String]) -> Result<(), String> {
    if paths.is_empty() {
        return Err("未指定文件路径".to_string());
    }
    for raw in paths {
        let p = raw.trim();
        if p.is_empty() {
            return Err("文件路径为空".to_string());
        }
        let path = Path::new(p);
        let bad = path.is_absolute()
            || path.components().any(|c| {
                matches!(
                    c,
                    std::path::Component::ParentDir
                        | std::path::Component::RootDir
                        | std::path::Component::Prefix(_)
                )
            });
        if bad {
            return Err(format!("非法文件路径：{p}"));
        }
    }
    Ok(())
}

pub(crate) fn validate_ref_name(root: &Path, category: &str, name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("名称不能为空".to_string());
    }
    if name.starts_with('-') || name.chars().any(|c| c.is_whitespace()) {
        return Err(format!("无效的名称：{name}"));
    }
    let full = format!("refs/{category}/{name}");
    if git_run(root, &["check-ref-format", &full]).is_err() {
        return Err(format!("无效的名称：{name}"));
    }
    Ok(())
}

pub(crate) fn short_oid(oid: &str) -> String {
    oid.chars().take(8).collect()
}

pub(crate) fn git_commit_cmd(root: &Path, args: &[&str]) -> Result<String, String> {
    let has_name = git_run(root, &["config", "--get", "user.name"])
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let has_email = git_run(root, &["config", "--get", "user.email"])
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if has_name && has_email {
        return git_run(root, args);
    }
    let mut full: Vec<&str> = vec!["-c", "user.name=CoLoop", "-c", "user.email=coloop@local"];
    full.extend_from_slice(args);
    git_run(root, &full)
}

pub(crate) fn resolve_commit(root: &Path, hash: &str) -> Result<String, String> {
    let h = hash.trim();
    if h.is_empty() {
        return Err("请指定提交".to_string());
    }
    if h.starts_with('-') || h.chars().any(|c| c.is_whitespace()) {
        return Err(format!("无效的提交：{h}"));
    }
    rev_parse(root, &format!("{h}^{{commit}}")).ok_or_else(|| format!("提交不存在：{h}"))
}

pub(crate) fn rev_list_count(root: &Path, range: &str) -> Option<u64> {
    git_run(root, &["rev-list", "--count", range])
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
}

pub(crate) fn worktree_map(root: &Path) -> HashMap<String, String> {
    let out = git_run(root, &["worktree", "list", "--porcelain"]).unwrap_or_default();
    let mut map = HashMap::new();
    let mut cur = String::new();
    for line in out.lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            cur = p.trim().to_string();
        } else if let Some(b) = line.strip_prefix("branch ") {
            let name = b.trim().trim_start_matches("refs/heads/").to_string();
            if !name.is_empty() && !cur.is_empty() {
                map.insert(name, cur.clone());
            }
        } else if line.trim().is_empty() {
            cur.clear();
        }
    }
    map
}
