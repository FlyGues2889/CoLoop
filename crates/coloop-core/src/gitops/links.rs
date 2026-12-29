use crate::project::{hidden_command, path_string};
use std::path::{Path, PathBuf};

use super::commit::{EPHEMERAL_PATHS, EPHEMERAL_PREFIXES};

/// Windows 下目录联接 / 符号链接带 REPARSE_POINT 属性；Unix 下看 is_symlink
pub(crate) fn path_is_link(p: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(p) else {
        return false;
    };
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// 只删目录联接 / 符号链接本身，不进入目标目录（避免误删主仓库 node_modules）
pub(crate) fn remove_dir_link(path: &Path) -> bool {
    if !path_is_link(path) {
        return false;
    }
    #[cfg(windows)]
    {
        let target = path_string(path);
        let ok = hidden_command("cmd")
            .args(["/D", "/S", "/C", "rmdir", &target])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if ok {
            return true;
        }
    }
    std::fs::remove_dir(path).is_ok()
}

/// 建目录联接：Windows 用 mklink /J（不需要管理员），其它平台用 symlink
pub(crate) fn dir_link(target: &Path, link: &Path) -> bool {
    #[cfg(windows)]
    {
        let target_s = path_string(target);
        let link_s = path_string(link);
        hidden_command("cmd")
            .args(["/D", "/S", "/C", "mklink", "/J", &link_s, &target_s])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        std::os::unix::fs::symlink(target, link).is_ok()
    }
}

/// 文本内容比较：忽略换行差异（Windows 检出时 LF 可能被转成 CRLF）
fn same_text(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        std::fs::read_to_string(p)
            .map(|s| s.replace("\r\n", "\n"))
            .ok()
    };
    match (norm(a), norm(b)) {
        (Some(x), Some(y)) => x == y,
        _ => std::fs::read(a).ok() == std::fs::read(b).ok(),
    }
}

/// worktree 里没有 node_modules 时，如果依赖清单（package.json / pnpm-lock.yaml）与主工作区一致，
/// 建一个指向主仓库 node_modules 的目录联接，前端依赖不复制、不占额外磁盘
pub(crate) fn link_shared_node_modules(root: &Path, wt: &Path) -> bool {
    let src = root.join("node_modules");
    let dst = wt.join("node_modules");
    if !src.is_dir() || std::fs::symlink_metadata(&dst).is_ok() {
        return false;
    }
    for f in ["package.json", "pnpm-lock.yaml"] {
        let main_f = root.join(f);
        if !main_f.is_file() {
            continue;
        }
        let wt_f = wt.join(f);
        if !wt_f.is_file() || !same_text(&wt_f, &main_f) {
            return false;
        }
    }
    dir_link(&src, &dst)
}

fn collect_target_dirs(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if depth > 3 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if !p.is_dir() || path_is_link(&p) {
            continue;
        }
        let name = e.file_name().to_string_lossy().to_string();
        if matches!(
            name.as_str(),
            ".git" | "node_modules" | "dist" | ".project-os"
        ) {
            continue;
        }
        if name == "target" {
            out.push(p);
            continue;
        }
        collect_target_dirs(&p, depth + 1, out);
    }
}

/// 清掉 worktree 里可再生的构建产物（本地 target 目录与 node_modules 联接）和任务临时文件，目录本身保留
pub fn purge_worktree_artifacts(wt: &Path) -> bool {
    let mut changed = false;
    let nm = wt.join("node_modules");
    if path_is_link(&nm) {
        changed |= remove_dir_link(&nm);
    } else if nm.is_dir() {
        changed |= std::fs::remove_dir_all(&nm).is_ok();
    }
    let mut targets = Vec::new();
    collect_target_dirs(wt, 1, &mut targets);
    for t in targets {
        changed |= std::fs::remove_dir_all(&t).is_ok();
    }
    for rel in EPHEMERAL_PATHS {
        let p = wt.join(rel);
        if p.is_file() {
            changed |= std::fs::remove_file(&p).is_ok();
        }
    }
    for rel in EPHEMERAL_PREFIXES {
        let p = wt.join(rel.trim_end_matches('/'));
        if p.is_dir() {
            changed |= std::fs::remove_dir_all(&p).is_ok();
        }
    }
    changed
}
