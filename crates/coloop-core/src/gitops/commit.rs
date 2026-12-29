use crate::project::clean_root;
use serde::{Deserialize, Serialize};
use std::path::Path;

use super::base::{dirty_entries, git_run, norm_path};

/// 任务执行后：把 worktree 内的改动提交到任务分支，返回领先主分支的提交数
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CommitOutcome {
    pub committed: bool,
    pub changed_files: u32,
    pub ahead: u64,
    pub note: String,
    /// 本次涉及的文件（相对仓库根目录，最多 200 个）
    pub files: Vec<String>,
}

/// CoLoop 自己生成的临时文件：只给 Agent 阅读，不进版本库，也不算改动
pub const EPHEMERAL_PATHS: &[&str] = &[".project-os/knowledge.md", ".project-os/contract.md"];
/// 临时目录前缀：匹配前缀下的所有文件（复制的 Skill）
pub const EPHEMERAL_PREFIXES: &[&str] = &[".project-os/skills/"];

pub fn is_ephemeral(path: &str) -> bool {
    let n = norm_path(path).to_lowercase();
    EPHEMERAL_PATHS.iter().any(|e| n == *e) || EPHEMERAL_PREFIXES.iter().any(|p| n.starts_with(p))
}

/// 把 worktree 里除 CoLoop 临时文件外的改动全部暂存。
/// 不能把临时文件写成 `:(exclude)` pathspec 传给 `git add`：git 2.55 会把命中 .gitignore
/// 的 exclude 路径也当作「显式添加被忽略文件」报错，导致整个提交失败。
/// 因此先 `add -A .`（被忽略的文件本来就不会进暂存区），再把临时文件撤出暂存区。
pub(crate) fn stage_worktree_changes(wt: &Path) -> Result<(), String> {
    let wt = clean_root(wt);
    git_run(&wt, &["add", "-A", "--", "."])?;
    for p in EPHEMERAL_PATHS
        .iter()
        .copied()
        .chain(EPHEMERAL_PREFIXES.iter().copied())
    {
        // 未跟踪且未暂存的路径 reset 是空操作，不会报错
        let _ = git_run(&wt, &["reset", "-q", "--", p]);
    }
    Ok(())
}

/// 工作区未提交改动（相对路径）
pub fn dirty_paths(root: &Path) -> Vec<String> {
    dirty_entries(root).into_iter().map(|e| e.path).collect()
}

/// 只提交指定的相对路径（其余暂存/未暂存改动保持不变）
pub fn commit_paths(root: &Path, paths: &[String], message: &str) -> Result<Vec<String>, String> {
    let root = clean_root(root);
    if paths.is_empty() {
        return Ok(vec![]);
    }
    let mut args: Vec<String> = vec!["add".into(), "-A".into(), "--".into()];
    args.extend(paths.iter().cloned());
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    git_run(&root, &refs)?;

    let mut cargs: Vec<String> = vec![
        "-c".into(),
        "user.name=CoLoop".into(),
        "-c".into(),
        "user.email=coloop@local".into(),
        "commit".into(),
        "-m".into(),
        message.to_string(),
        "--quiet".into(),
        "--".into(),
    ];
    cargs.extend(paths.iter().cloned());
    let crefs: Vec<&str> = cargs.iter().map(|s| s.as_str()).collect();
    git_run(&root, &crefs)?;
    Ok(paths.to_vec())
}

/// 用用户仓库配置的 git 身份提交指定路径（不混入合并提交，也不改动其他暂存内容）
pub fn commit_paths_as_user(
    root: &Path,
    paths: &[String],
    message: &str,
) -> Result<Vec<String>, String> {
    let root = clean_root(root);
    let msg = message.trim();
    if paths.is_empty() {
        return Ok(vec![]);
    }
    if msg.is_empty() {
        return Err("请填写提交说明".to_string());
    }
    let mut args: Vec<String> = vec!["add".into(), "-A".into(), "--".into()];
    args.extend(paths.iter().cloned());
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    git_run(&root, &refs)?;

    let mut cargs: Vec<String> = vec![
        "commit".into(),
        "-m".into(),
        msg.to_string(),
        "--quiet".into(),
        "--".into(),
    ];
    cargs.extend(paths.iter().cloned());
    let crefs: Vec<&str> = cargs.iter().map(|s| s.as_str()).collect();
    git_run(&root, &crefs).map_err(|e| format!("提交失败：{e}"))?;
    Ok(paths.to_vec())
}
