use crate::project::clean_root;
use serde::{Deserialize, Serialize};
use std::path::Path;

use super::base::git_run;
use super::conflicts::{has_unmerged_conflicts, rev_parse};

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct StashOutcome {
    pub oid: String,
    pub restored: bool,
    pub conflict: bool,
}

/// 暂存主工作区的全部脏改动（含未跟踪文件，不含 ignored），返回 `refs/stash` 的 oid
pub fn stash_dirty(root: &Path, message: &str) -> Result<String, String> {
    let root = clean_root(root);
    let before = rev_parse(&root, "refs/stash");
    let _ = git_run(&root, &["stash", "push", "-u", "-m", message])?;
    // 用 stash 引用的变化判断是否真的生成了新条目（不依赖本地化的提示文案）
    let after = rev_parse(&root, "refs/stash");
    match after {
        Some(oid) if Some(&oid) != before.as_ref() => Ok(oid),
        _ => Err("主工作区没有可暂存的改动".to_string()),
    }
}

/// 在 `git stash list` 中按 oid 定位序号（stash@{n} 的 n）
pub fn locate_stash(root: &Path, oid: &str) -> Option<usize> {
    let root = clean_root(root);
    let out = git_run(&root, &["stash", "list", "--format=%gd%x1f%H"]).ok()?;
    for line in out.lines() {
        let (gd, hash) = line.split_once('\u{1f}')?;
        if hash.trim() != oid {
            continue;
        }
        let n = gd
            .trim()
            .strip_prefix("stash@{")
            .and_then(|s| s.strip_suffix('}'))
            .and_then(|s| s.parse::<usize>().ok());
        if n.is_some() {
            return n;
        }
    }
    None
}

/// 按 oid 恢复 stash：冲突时 stash 条目保留，返回 `conflict: true`
pub fn restore_stash(root: &Path, oid: &str) -> Result<StashOutcome, String> {
    let root = clean_root(root);
    let n = locate_stash(&root, oid).ok_or_else(|| format!("找不到暂存记录（oid {oid}）"))?;
    let spec = format!("stash@{{{n}}}");
    match git_run(&root, &["stash", "pop", &spec]) {
        Ok(_) => Ok(StashOutcome {
            oid: oid.to_string(),
            restored: true,
            conflict: false,
        }),
        Err(e) => {
            if has_unmerged_conflicts(&root) {
                Ok(StashOutcome {
                    oid: oid.to_string(),
                    restored: false,
                    conflict: true,
                })
            } else {
                Err(format!("恢复暂存改动失败（{spec}，oid {oid}）：{e}"))
            }
        }
    }
}
