use super::consts::{DIFF_LIMIT, FILE_LIMIT};
use crate::*;
use coloop_core::checkpoint;
use coloop_core::gitops;
use coloop_core::task::{self, Task};
use std::path::{Path, PathBuf};
pub(crate) fn base64_encode(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        let n = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(T[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(T[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// 定位任务可用的工作目录：优先登记的 worktree，其次按分支反查；都没有时回退主仓库根。
pub(crate) fn resolve_worktree(root: &Path, t: &Task) -> Result<PathBuf, String> {
    if let Some(w) = t.worktree.clone().map(PathBuf::from).filter(|p| p.is_dir()) {
        return Ok(w);
    }
    if let Some(b) = &t.branch
        && let Some(w) = gitops::worktree_of(root, b)
        && w.is_dir()
    {
        return Ok(w);
    }
    Ok(root.to_path_buf())
}

/// 校验相对路径在 base 之内：拒绝 `..`、绝对路径、跨盘符与符号链接逃逸。
pub(crate) fn resolve_inside(base: &Path, rel: &str) -> Result<PathBuf, String> {
    let rel = rel.trim();
    if rel.is_empty() {
        return Ok(base.to_path_buf());
    }
    if rel.contains("..") || PathBuf::from(rel).is_absolute() {
        return Err("无效的路径：不允许使用 .. 或绝对路径".to_string());
    }
    let full = base.join(rel);
    let canon = std::fs::canonicalize(&full).map_err(|_| "路径不存在".to_string())?;
    let base_canon = std::fs::canonicalize(base).map_err(|_| "工作目录不存在".to_string())?;
    if !canon.starts_with(&base_canon) {
        return Err("路径越出任务工作目录".to_string());
    }
    Ok(canon)
}
fn slice_diff_file(diff: &str, path: &str) -> String {
    if path.is_empty() {
        return diff.to_string();
    }
    let blocks: Vec<&str> = diff.split("\ndiff --git ").collect();
    for block in &blocks[1..] {
        let header = block.split('\n').next().unwrap_or("");
        let rel = header.split_once(" b/").map(|(_, b)| b).unwrap_or(header);
        if rel == path {
            return format!("diff --git {block}");
        }
    }
    diff.to_string()
}

/// 评审 diff：`scope` 为 `turn`（本回合，可选回合号）/ `all`（全部改动）/ `worktree`（工作区）；
/// 传 `path` 时只返回该文件的 diff 与文件条目。
pub(crate) async fn task_review_diff(
    root: String,
    id: String,
    scope: String,
    turn: Option<u32>,
    path: Option<String>,
) -> Result<serde_json::Value, String> {
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        let wt = resolve_worktree(&root_p, &t)?;
        let path = path.unwrap_or_default();
        let path = path.trim().to_string();

        match scope.as_str() {
            "turn" => {
                let checkpoints = checkpoint::list(&root_p, &id);
                let turns = checkpoints.turns;
                let turn_no = turn.unwrap_or_else(|| turns.last().map(|c| c.turn).unwrap_or(0));
                let cp = turns
                    .iter()
                    .find(|c| c.turn == turn_no)
                    .ok_or_else(|| "该任务还没有回合检查点".to_string())?;
                let files: Vec<serde_json::Value> = cp
                    .files
                    .iter()
                    .filter(|f| path.is_empty() || f.path == path)
                    .map(|f| {
                        serde_json::json!({
                            "path": f.path, "status": f.status,
                            "added": f.added, "deleted": f.deleted, "staged": serde_json::Value::Null,
                        })
                    })
                    .collect();
                let diff = checkpoint::diff_turn(&root_p, &id, turn_no)?;
                let diff = if path.is_empty() { diff } else { slice_diff_file(&diff, &path) };
                Ok(serde_json::json!({
                    "scope": "turn", "base": cp.base_tree, "head": cp.head,
                    "files": files, "diff": diff, "note": String::new(),
                }))
            }
            "all" => {
                let branch = t.branch.clone().ok_or_else(|| "任务没有分支，无法查看全部改动".to_string())?;
                let mut review = gitops::branch_diff_range(&root_p, &branch, DIFF_LIMIT)?;
                if !path.is_empty() {
                    review.files.retain(|f| f.path == path);
                    review.diff = slice_diff_file(&review.diff, &path);
                }
                Ok(serde_json::to_value(review).map_err(|e| format!("序列化失败：{e}"))?)
            }
            "worktree" => {
                let changes = gitops::worktree_changes(&wt);
                let mut files: Vec<gitops::ReviewFile> = changes
                    .staged
                    .into_iter()
                    .chain(changes.unstaged)
                    .filter(|f| path.is_empty() || f.path == path)
                    .collect();
                files.sort_by(|a, b| a.path.cmp(&b.path));
                // 组合 diff：暂存区 + 工作区未暂存（未跟踪文件合成简单 diff）
                let mut diff = String::new();
                if path.is_empty() {
                    let staged = gitops::file_diff(&wt, "", true).unwrap_or_default();
                    let unstaged = gitops::file_diff(&wt, "", false).unwrap_or_default();
                    diff.push_str(&staged);
                    if !unstaged.is_empty() {
                        diff.push_str(&unstaged);
                    }
                } else {
                    let staged = gitops::file_diff(&wt, &path, true).unwrap_or_default();
                    let unstaged = gitops::file_diff(&wt, &path, false).unwrap_or_default();
                    diff = if staged.is_empty() { unstaged } else { staged };
                }
                if diff.chars().count() > DIFF_LIMIT {
                    let kept: String = diff.chars().take(DIFF_LIMIT).collect();
                    diff = format!("{kept}…（diff 已截断）");
                }
                Ok(serde_json::json!({
                    "scope": "worktree", "base": "", "head": "",
                    "files": files, "diff": diff, "note": String::new(),
                }))
            }
            other => Err(format!("未知的评审范围：{other}")),
        }
    })
    .await
    .map_err(|e| format!("读取评审差异失败：{e}"))?
}

/// 只读列目录：返回 `{ path, entries: [{ name, kind, size }], truncated }`。
pub(crate) async fn task_review_tree(
    root: String,
    id: String,
    path: Option<String>,
) -> Result<serde_json::Value, String> {
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        let wt = resolve_worktree(&root_p, &t)?;
        let rel = path.unwrap_or_default();
        let dir = resolve_inside(&wt, &rel)?;
        if !dir.is_dir() {
            return Err("路径不是目录".to_string());
        }
        let skip = [".git", ".project-os", "node_modules", "target", "dist"];
        let mut entries: Vec<serde_json::Value> = Vec::new();
        let mut truncated = false;
        for entry in std::fs::read_dir(&dir).map_err(|e| format!("读取目录失败：{e}"))? {
            let entry = entry.map_err(|e| format!("读取目录项失败：{e}"))?;
            let name = entry.file_name().to_string_lossy().to_string();
            if skip.contains(&name.as_str()) {
                continue;
            }
            if entries.len() >= 500 {
                truncated = true;
                break;
            }
            let meta = entry.metadata().ok();
            let kind = if meta.as_ref().map(|m| m.is_dir()).unwrap_or(false) {
                "dir"
            } else {
                "file"
            };
            let size = meta.map(|m| m.len()).unwrap_or(0);
            entries.push(serde_json::json!({ "name": name, "kind": kind, "size": size }));
        }
        entries.sort_by(|a, b| {
            let ka = a["kind"].as_str().unwrap_or("");
            let kb = b["kind"].as_str().unwrap_or("");
            if ka != kb {
                return ka.cmp(kb);
            }
            a["name"]
                .as_str()
                .unwrap_or("")
                .cmp(b["name"].as_str().unwrap_or(""))
        });
        let rel_display = dir
            .strip_prefix(&wt)
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        Ok(serde_json::json!({ "path": rel_display, "entries": entries, "truncated": truncated }))
    })
    .await
    .map_err(|e| format!("读取文件树失败：{e}"))?
}

/// 读取单文件内容（≤512KB，二进制只回大小与标记）。
pub(crate) async fn task_review_file(
    root: String,
    id: String,
    path: String,
) -> Result<serde_json::Value, String> {
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        let wt = resolve_worktree(&root_p, &t)?;
        let full = resolve_inside(&wt, &path)?;
        if !full.is_file() {
            return Err("路径不是文件".to_string());
        }
        let bytes = std::fs::read(&full).map_err(|e| format!("读取文件失败：{e}"))?;
        let size = bytes.len() as u64;
        let binary = bytes.contains(&0);
        let truncated = bytes.len() > FILE_LIMIT;
        let content = if binary {
            String::new()
        } else {
            let slice = if truncated {
                &bytes[..FILE_LIMIT]
            } else {
                &bytes[..]
            };
            String::from_utf8_lossy(slice).to_string()
        };
        Ok(serde_json::json!({
            "path": path, "size": size, "binary": binary,
            "truncated": truncated, "content": content,
        }))
    })
    .await
    .map_err(|e| format!("读取文件失败：{e}"))?
}
pub(crate) fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut rev = [255u8; 256];
    for (i, c) in T.iter().enumerate() {
        rev[*c as usize] = i as u8;
    }
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !clean.len().is_multiple_of(4) {
        return Err("base64 长度无效".to_string());
    }
    let mut out = Vec::with_capacity(clean.len() / 4 * 3);
    for chunk in clean.chunks(4) {
        let b = chunk
            .iter()
            .map(|&c| {
                if c == b'=' {
                    Ok(255u8)
                } else {
                    rev[c as usize].checked_sub(1).ok_or("base64 字符无效")
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        let v = ((b[0] as u32) << 18)
            | ((b[1] as u32) << 12)
            | ((b.get(2).copied().unwrap_or(255) as u32) << 6)
            | (b.get(3).copied().unwrap_or(255) as u32);
        out.push((v >> 16) as u8);
        if b[2] != 255 {
            out.push((v >> 8) as u8);
        }
        if b[3] != 255 {
            out.push(v as u8);
        }
    }
    Ok(out)
}
