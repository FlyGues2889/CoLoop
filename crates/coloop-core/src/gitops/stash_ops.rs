use crate::project::clean_root;
use std::path::Path;

use super::base::{dirty_entries, git_run};
use super::conflicts::{has_unmerged_conflicts, rev_parse, unmerged_paths};
use super::repo_helpers::{ensure_git_repo, git_commit_cmd, short_oid};
use super::stash::stash_dirty;
use super::state::parse_status_detailed;

pub fn commit_staged(root: &Path, message: &str) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let msg = message.trim();
    if msg.is_empty() {
        return Err("请填写提交信息".to_string());
    }
    let status_out = git_run(&root, &["status", "--porcelain=v1", "-z", "-uall"])?;
    let staged = parse_status_detailed(&status_out)
        .into_iter()
        .filter(|e| e.x != ' ' && e.x != '?')
        .count();
    if staged == 0 {
        return Err("没有暂存的改动可提交".to_string());
    }
    git_commit_cmd(&root, &["commit", "-m", msg, "--quiet"])
        .map_err(|e| format!("提交失败：{e}"))?;
    let hash = rev_parse(&root, "HEAD")
        .map(|h| short_oid(&h))
        .unwrap_or_default();
    let first = msg.lines().next().unwrap_or("").trim();
    Ok(format!("已提交 {hash}：{first}"))
}

pub fn stash_push(root: &Path, message: Option<&str>) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    if dirty_entries(&root).is_empty() {
        return Err("工作区没有可暂存的改动".to_string());
    }
    let msg = message.map(|s| s.trim()).filter(|s| !s.is_empty());
    let msg = match msg {
        Some(m) => m.to_string(),
        None => format!(
            "coloop: 暂存工作区改动 {}",
            chrono::Local::now().format("%Y-%m-%d %H:%M")
        ),
    };
    let oid = stash_dirty(&root, &msg)?;
    Ok(format!("已暂存到 Stash（{}）", short_oid(&oid)))
}

fn validate_stash_ref(stash_ref: Option<&str>) -> Result<String, String> {
    let s = stash_ref.map(|x| x.trim()).unwrap_or("");
    if s.is_empty() {
        return Ok("stash@{0}".to_string());
    }
    let inner = s
        .strip_prefix("stash@{")
        .and_then(|x| x.strip_suffix('}'))
        .ok_or_else(|| format!("无效的 Stash 引用：{s}"))?;
    if inner.is_empty() || !inner.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("无效的 Stash 引用：{s}"));
    }
    Ok(s.to_string())
}

pub fn stash_pop(root: &Path, stash_ref: Option<&str>) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let r = validate_stash_ref(stash_ref)?;
    match git_run(&root, &["stash", "pop", &r]) {
        Ok(_) => Ok(format!("已恢复 {r}")),
        Err(e) => {
            if has_unmerged_conflicts(&root) {
                let un = unmerged_paths(&root);
                Err(format!(
                    "恢复 {r} 发生冲突，请在工作区解决：{}",
                    if un.is_empty() {
                        "存在未解决冲突".to_string()
                    } else {
                        un.join("、")
                    }
                ))
            } else {
                Err(format!("恢复 Stash 失败：{e}"))
            }
        }
    }
}

pub fn stash_drop(root: &Path, stash_ref: Option<&str>) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let r = validate_stash_ref(stash_ref)?;
    git_run(&root, &["stash", "drop", &r]).map_err(|e| format!("删除 Stash 失败：{e}"))?;
    Ok(format!("已删除 {r}"))
}
