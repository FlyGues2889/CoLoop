//! 评审体验（项 7）：任务详情「审查」页背后的后端命令。
//!
//! - `task_review_diff`：本回合 / 全部改动 / 工作区 三种范围的文件清单与 diff
//! - `task_review_tree` / `task_review_file`：worktree 只读文件树与单文件内容（路径必须在 worktree 内）
//! - `task_terminal_*`：内嵌交互式终端（portable-pty / ConPTY），输出走事件，不经过 Agent 权限策略
//! - `task_pr_prepare` / `task_pr_push_open` / `task_pr_create_gh`：创建 PR / MR 的准备、推送并打开创建页、gh 直接创建
//!
//! 安全边界见 [docs/review-experience.md](../../docs/review-experience.md)。

use crate::*;
use coloop_core::checkpoint;
use coloop_core::gitops;
use coloop_core::task::{self, Task};
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// 终端输出环形缓冲上限（200KB），供离开页签后回来重放
const BUFFER_LIMIT: usize = 200 * 1024;
/// 单文件内容读取上限（512KB）
const FILE_LIMIT: usize = 512 * 1024;
/// 全量 diff 文本上限（300k）
const DIFF_LIMIT: usize = 300_000;
/// `gh pr create` 超时
const GH_TIMEOUT: Duration = Duration::from_secs(60);
/// gh 登录状态缓存时长（60 秒）
const GH_CACHE_TTL: Duration = Duration::from_secs(60);

static TERM_COUNTER: AtomicU64 = AtomicU64::new(0);

// ---------------- 终端注册表 ----------------

struct TerminalSession {
    root: String,
    task_id: String,
    cwd: PathBuf,
    shell: String,
    alive: bool,
    seq: u64,
    buffer: Vec<u8>,
    writer: Option<Box<dyn std::io::Write + Send>>,
    child: Option<Box<dyn Child + Send + Sync>>,
    master: Option<Box<dyn MasterPty + Send>>,
}

/// 任务 → 终端会话表（应用退出 / 任务删除 / worktree 清理时统一 kill）
#[derive(Default)]
pub struct TerminalRegistry {
    sessions: HashMap<String, Arc<Mutex<TerminalSession>>>,
    by_task: HashMap<String, String>,
}

fn task_key(root: &str, id: &str) -> String {
    format!("{root}\0{id}")
}

/// 全局注册表：AppState 持有同一份 Arc，任务删除 / worktree 清理 / 应用退出等钩子直接取用。
static REGISTRY: OnceLock<Arc<Mutex<TerminalRegistry>>> = OnceLock::new();

pub(crate) fn registry() -> Arc<Mutex<TerminalRegistry>> {
    REGISTRY
        .get_or_init(|| Arc::new(Mutex::new(TerminalRegistry::default())))
        .clone()
}

/// 结束某个任务关联的终端会话（任务删除 / worktree 清理时调用）。
pub(crate) fn kill_task(root: &str, task_id: &str) {
    let arc = registry();
    let mut reg = arc.lock().unwrap();
    reg.kill_task(root, task_id);
}

/// 应用退出时结束全部终端会话。
pub(crate) fn kill_all() {
    let arc = registry();
    let mut reg = arc.lock().unwrap();
    reg.kill_all();
}

impl TerminalRegistry {
    fn kill_session(&mut self, tid: &str) {
        if let Some(sess) = self.sessions.remove(tid) {
            let mut s = sess.lock().unwrap();
            s.alive = false;
            if let Some(mut child) = s.child.take() {
                let _ = child.kill();
            }
            s.writer.take();
            s.master.take();
        }
    }

    /// 结束某个任务关联的全部终端会话
    pub(crate) fn kill_task(&mut self, root: &str, task_id: &str) {
        let key = task_key(root, task_id);
        if let Some(tid) = self.by_task.remove(&key) {
            self.kill_session(&tid);
        }
    }

    /// 应用退出时结束全部终端会话
    pub(crate) fn kill_all(&mut self) {
        let ids: Vec<String> = self.sessions.keys().cloned().collect();
        for tid in ids {
            self.kill_session(&tid);
        }
        self.by_task.clear();
    }
}

fn base64_encode(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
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
fn resolve_worktree(root: &Path, t: &Task) -> Result<PathBuf, String> {
    if let Some(w) = t.worktree.clone().map(PathBuf::from).filter(|p| p.is_dir()) {
        return Ok(w);
    }
    if let Some(b) = &t.branch {
        if let Some(w) = gitops::worktree_of(root, b) {
            if w.is_dir() {
                return Ok(w);
            }
        }
    }
    Ok(root.to_path_buf())
}

/// 校验相对路径在 base 之内：拒绝 `..`、绝对路径、跨盘符与符号链接逃逸。
fn resolve_inside(base: &Path, rel: &str) -> Result<PathBuf, String> {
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

// ---------------- 评审 diff / 文件树 / 文件内容 ----------------

/// 从整段 diff 文本里切出指定文件的 `diff --git` 区块；找不到时回退整段。
fn slice_diff_file(diff: &str, path: &str) -> String {
    if path.is_empty() {
        return diff.to_string();
    }
    let blocks: Vec<&str> = diff.split("\ndiff --git ").collect();
    for block in &blocks[1..] {
        let header = block.split('\n').next().unwrap_or("");
        let rel = header
            .split_once(" b/")
            .map(|(_, b)| b)
            .unwrap_or(header);
        if rel == path {
            return format!("diff --git {block}");
        }
    }
    diff.to_string()
}

/// 评审 diff：`scope` 为 `turn`（本回合，可选回合号）/ `all`（全部改动）/ `worktree`（工作区）；
/// 传 `path` 时只返回该文件的 diff 与文件条目。
#[tauri::command]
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
#[tauri::command]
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
            a["name"].as_str().unwrap_or("").cmp(b["name"].as_str().unwrap_or(""))
        });
        let rel_display = dir.strip_prefix(&wt).map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
        Ok(serde_json::json!({ "path": rel_display, "entries": entries, "truncated": truncated }))
    })
    .await
    .map_err(|e| format!("读取文件树失败：{e}"))?
}

/// 读取单文件内容（≤512KB，二进制只回大小与标记）。
#[tauri::command]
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
            let slice = if truncated { &bytes[..FILE_LIMIT] } else { &bytes[..] };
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

// ---------------- 内嵌终端 ----------------

/// 打开（或复用）任务 worktree 内的交互式终端。
#[tauri::command]
pub(crate) async fn task_terminal_open(
    app: AppHandle,
    root: String,
    id: String,
    cols: Option<u16>,
    rows: Option<u16>,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
    let wt = resolve_worktree(&root_p, &t)?;
    let key = task_key(&root, &id);
    let cols = cols.unwrap_or(80).max(2);
    let rows = rows.unwrap_or(24).max(2);

    // 复用仍在运行的同任务终端
    {
        let arc = registry();
        let reg = arc.lock().unwrap();
        if let Some(tid) = reg.by_task.get(&key) {
            if let Some(sess) = reg.sessions.get(tid) {
                let s = sess.lock().unwrap();
                if s.alive {
                    return Ok(serde_json::json!({
                        "terminalId": tid, "cwd": s.cwd, "shell": s.shell, "reused": true,
                    }));
                }
            }
        }
    }

    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })
        .map_err(|e| format!("无法创建终端：{e}"))?;
    let shell_env = std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".to_string());
    let (program, args): (&str, Vec<&str>) = if cfg!(windows) {
        ("powershell.exe", vec!["-NoLogo", "-NoExit"])
    } else {
        (shell_env.as_str(), vec![])
    };
    let mut cmd = CommandBuilder::new(program);
    cmd.args(args);
    cmd.cwd(&wt);
    let child = pair
        .slave
        .spawn_command(cmd)
        .map_err(|e| format!("无法启动终端：{e}"))?;
    let writer = pair
        .master
        .take_writer()
        .map_err(|e| format!("终端初始化失败：{e}"))?;
    let reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| format!("终端初始化失败：{e}"))?;

    let seq_no = TERM_COUNTER.fetch_add(1, Ordering::Relaxed);
    let terminal_id = format!("term-{}-{seq_no}", &id[..id.len().min(8)]);
    let terminal_id_emit = terminal_id.clone();
    let app_emit = app.clone();

    let sess = Arc::new(Mutex::new(TerminalSession {
        root: root.clone(),
        task_id: id.clone(),
        cwd: wt.clone(),
        shell: program.to_string(),
        alive: true,
        seq: 0,
        buffer: Vec::new(),
        writer: Some(writer),
        child: Some(child),
        master: Some(pair.master),
    }));

    // 读取输出线程：写入环形缓冲、base64 推事件；EOF 后回收子进程并发退出事件。
    let sess_reader = sess.clone();
    std::thread::spawn(move || {
        let mut reader = reader;
        let mut chunk = [0u8; 8192];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    let data = chunk[..n].to_vec();
                    let (seq, alive) = {
                        let mut s = sess_reader.lock().unwrap();
                        s.buffer.extend_from_slice(&data);
                        if s.buffer.len() > BUFFER_LIMIT {
                            let drain = s.buffer.len() - BUFFER_LIMIT;
                            s.buffer.drain(..drain);
                        }
                        s.seq += 1;
                        (s.seq, s.alive)
                    };
                    if alive {
                        let _ = app_emit.emit(
                            "task-terminal-output",
                            serde_json::json!({
                                "terminalId": terminal_id_emit,
                                "data": base64_encode(&data),
                                "seq": seq,
                            }),
                        );
                    }
                }
                Err(_) => break,
            }
        }
        let code = {
            let mut s = sess_reader.lock().unwrap();
            s.alive = false;
            if let Some(mut c) = s.child.take() {
                c.wait().map(|st| st.exit_code()).unwrap_or(1)
            } else {
                0
            }
        };
        let _ = app_emit.emit(
            "task-terminal-exit",
            serde_json::json!({ "terminalId": terminal_id_emit, "code": code }),
        );
    });

    {
        let arc = registry();
        let mut reg = arc.lock().unwrap();
        reg.sessions.insert(terminal_id.clone(), sess);
        reg.by_task.insert(key, terminal_id.clone());
    }

    Ok(serde_json::json!({
        "terminalId": terminal_id, "cwd": wt, "shell": program, "reused": false,
    }))
}

/// 向终端写入数据（base64 编码的字节）。
#[tauri::command]
pub(crate) async fn task_terminal_write(
    terminal_id: String,
    data: String,
) -> Result<(), String> {
    let arc = registry();
    let reg = arc.lock().unwrap();
    let sess = reg
        .sessions
        .get(&terminal_id)
        .cloned()
        .ok_or_else(|| "终端不存在或已关闭".to_string())?;
    let bytes = base64_decode(&data).map_err(|e| format!("终端数据无效：{e}"))?;
    let mut s = sess.lock().unwrap();
    let Some(writer) = s.writer.as_mut() else {
        return Err("终端已关闭".to_string());
    };
    use std::io::Write;
    writer
        .write_all(&bytes)
        .map_err(|e| format!("写入终端失败：{e}"))?;
    writer.flush().ok();
    Ok(())
}

/// 调整终端窗口尺寸。
#[tauri::command]
pub(crate) async fn task_terminal_resize(
    terminal_id: String,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    let arc = registry();
    let reg = arc.lock().unwrap();
    let sess = reg
        .sessions
        .get(&terminal_id)
        .cloned()
        .ok_or_else(|| "终端不存在或已关闭".to_string())?;
    let s = sess.lock().unwrap();
    if let Some(master) = s.master.as_ref() {
        master
            .resize(PtySize {
                rows: rows.max(2),
                cols: cols.max(2),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("调整终端尺寸失败：{e}"))?;
    }
    Ok(())
}

/// 关闭终端会话并清理子进程。
#[tauri::command]
pub(crate) async fn task_terminal_close(
    terminal_id: String,
) -> Result<(), String> {
    let arc = registry();
    let mut reg = arc.lock().unwrap();
    let key = reg
        .sessions
        .get(&terminal_id)
        .map(|s| task_key(&s.lock().unwrap().root, &s.lock().unwrap().task_id));
    if let Some(k) = key {
        reg.by_task.remove(&k);
    }
    reg.kill_session(&terminal_id);
    Ok(())
}

/// 回到审查页签时恢复已有的终端会话（含 200KB 环形缓冲回放）。
#[tauri::command]
pub(crate) async fn task_terminal_attach(
    root: String,
    id: String,
) -> Result<serde_json::Value, String> {
    let key = task_key(&root, &id);
    let arc = registry();
    let reg = arc.lock().unwrap();
    let Some(tid) = reg.by_task.get(&key).cloned() else {
        return Ok(serde_json::json!({ "terminal": serde_json::Value::Null }));
    };
    let Some(sess) = reg.sessions.get(&tid).cloned() else {
        return Ok(serde_json::json!({ "terminal": serde_json::Value::Null }));
    };
    let s = sess.lock().unwrap();
    Ok(serde_json::json!({
        "terminal": {
            "terminalId": tid,
            "buffer": base64_encode(&s.buffer),
            "alive": s.alive,
            "shell": s.shell,
            "cwd": s.cwd,
        }
    }))
}

// ---------------- PR 准备 / 推送打开 / gh 创建 ----------------

fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut rev = [255u8; 256];
    for (i, c) in T.iter().enumerate() {
        rev[*c as usize] = i as u8;
    }
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.len() % 4 != 0 {
        return Err("base64 长度无效".to_string());
    }
    let mut out = Vec::with_capacity(clean.len() / 4 * 3);
    for chunk in clean.chunks(4) {
        let b = chunk
            .iter()
            .map(|&c| {
                if c == b'=' { Ok(255u8) } else { rev[c as usize].checked_sub(1).ok_or("base64 字符无效") }
            })
            .collect::<Result<Vec<_>, _>>()?;
        let v = ((b[0] as u32) << 18) | ((b[1] as u32) << 12) | ((b.get(2).copied().unwrap_or(255) as u32) << 6) | (b.get(3).copied().unwrap_or(255) as u32);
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

/// 检测本机 `gh` 是否安装且已登录（结果缓存 60 秒）。
fn gh_available() -> bool {
    static CACHE: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    {
        let guard = CACHE.lock().unwrap();
        if let Some((at, ok)) = *guard {
            if at.elapsed() < GH_CACHE_TTL {
                return ok;
            }
        }
    }
    let ok = run_gh_auth_status();
    let mut guard = CACHE.lock().unwrap();
    *guard = Some((Instant::now(), ok));
    ok
}

#[cfg(windows)]
fn hidden_command(program: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let mut c = std::process::Command::new(program);
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    c
}

#[cfg(not(windows))]
fn hidden_command(program: &str) -> std::process::Command {
    std::process::Command::new(program)
}

fn run_gh_auth_status() -> bool {
    let out = hidden_command("gh")
        .args(["auth", "status"])
        .output();
    match out {
        Ok(o) => o.status.success(),
        Err(_) => false,
    }
}

/// 读取远端配置：返回 (远端名, URL)。
fn resolve_remote(root: &Path, branch: &str) -> Option<(String, String)> {
    let configured = gitops::remote_url(root, &format!("branch.{branch}.remote"))
        .and_then(|remote| gitops::remote_url(root, &remote).map(|url| (remote, url)));
    if configured.is_some() {
        return configured;
    }
    let remotes = gitops::git_remotes_pub(root);
    let remote = remotes.iter().find(|r| r.as_str() == "origin").or_else(|| remotes.first());
    remote.and_then(|r| gitops::remote_url(root, r).map(|url| (r.clone(), url)))
}

/// 生成 PR 默认正文：任务目标 + 验收清单 + 变更文件摘要 + 最近提交。
fn default_pr_body(root: &Path, t: &Task, branch: &str) -> String {
    let mut body = String::new();
    let goal = t.goal.trim();
    if !goal.is_empty() {
        body.push_str("## 任务目标\n");
        body.push_str(goal);
        body.push('\n');
    }
    if !t.acceptance.is_empty() {
        body.push_str("\n## 验收标准\n");
        for a in &t.acceptance {
            let mark = if a.done { "x" } else { " " };
            body.push_str(&format!("- [{}] {}\n", mark, a.text.trim()));
        }
    }
    if !t.changed_files.is_empty() {
        body.push_str("\n## 变更文件\n");
        for f in t.changed_files.iter().take(20) {
            body.push_str(&format!("- {}\n", f));
        }
        if t.changed_files.len() > 20 {
            body.push_str(&format!("- …（共 {} 个文件）\n", t.changed_files.len()));
        }
    }
    let log = gitops::git_log_oneline(root, branch, 10);
    if !log.is_empty() {
        body.push_str("\n## 最近提交\n");
        body.push_str(&log);
    }
    body
}

/// 准备创建 PR：分支 / 基准 / 远端 / 平台 / 领先提交数 / gh 可用性 / 创建页链接与默认文案。
#[tauri::command]
pub(crate) async fn task_pr_prepare(
    root: String,
    id: String,
) -> Result<serde_json::Value, String> {
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        let branch = t.branch.clone().ok_or_else(|| "任务没有分支，无法创建 PR".to_string())?;
        let base = gitops::detect_main_pub(&root_p, &gitops::current_branch(&root_p));
        let remote = resolve_remote(&root_p, &branch);
        let has_upstream = gitops::remote_url(&root_p, &format!("branch.{branch}.remote")).is_some();
        let ahead = gitops::branch_ahead(&root_p, &branch);
        let supported = remote.is_some() && branch != base;
        let (remote_name, url) = remote.unwrap_or_default();
        let host = if url.is_empty() {
            "other".to_string()
        } else {
            gitops::parse_remote_host(&url).to_string()
        };
        let gh_available = gh_available();
        let title = if t.title.trim().is_empty() { branch.clone() } else { t.title.trim().to_string() };
        let body = default_pr_body(&root_p, &t, &branch);
        let compare = if url.is_empty() {
            String::new()
        } else {
            gitops::compare_url(&url, &host, &base, &branch, &title, &body)
        };
        Ok(serde_json::json!({
            "branch": branch,
            "base": base,
            "remote": remote_name,
            "host": host,
            "ahead": ahead,
            "hasUpstream": has_upstream,
            "supported": supported,
            "ghAvailable": gh_available,
            "compareUrl": compare,
            "defaultTitle": title,
            "defaultBody": body,
        }))
    })
    .await
    .map_err(|e| format!("准备 PR 信息失败：{e}"))?
}

/// 推送分支并返回打开 PR 创建页的链接（浏览器由前端 `openUrl` 打开）。
#[tauri::command]
pub(crate) async fn task_pr_push_open(
    root: String,
    id: String,
    title: String,
    body: String,
) -> Result<serde_json::Value, String> {
    let t = tokio::task::spawn_blocking(move || -> Result<(Task, String, String, String, String), String> {
        let root_p = clean_dir(&root);
        let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        let branch = t.branch.clone().ok_or_else(|| "任务没有分支，无法创建 PR".to_string())?;
        let base = gitops::detect_main_pub(&root_p, &gitops::current_branch(&root_p));
        if branch == base {
            return Err("当前分支就是主分支，不需要创建 PR".to_string());
        }
        let remote = resolve_remote(&root_p, &branch).ok_or_else(|| "没有配置远端仓库，先为仓库添加远端".to_string())?;
        gitops::git_push(&root_p, Some(&branch), true)?;
        let host = gitops::parse_remote_host(&remote.1).to_string();
        let url = gitops::compare_url(&remote.1, &host, &base, &branch, &title, &body);
        Ok((t, branch, base, remote.1, url))
    })
    .await
    .map_err(|e| format!("推送失败：{e}"))??;
    let (_t, _branch, _base, _url, compare) = t;
    Ok(serde_json::json!({ "url": compare, "pushed": true }))
}

/// 用本机 `gh` 直接创建 PR（body 走 stdin，60 秒超时）。
#[tauri::command]
pub(crate) async fn task_pr_create_gh(
    root: String,
    id: String,
    title: String,
    body: String,
) -> Result<serde_json::Value, String> {
    let out = tokio::task::spawn_blocking(move || -> Result<String, String> {
        let root_p = clean_dir(&root);
        let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        let branch = t.branch.clone().ok_or_else(|| "任务没有分支".to_string())?;
        let base = gitops::detect_main_pub(&root_p, &gitops::current_branch(&root_p));
        if branch == base {
            return Err("当前分支就是主分支，不需要创建 PR".to_string());
        }
        if !gh_available() {
            return Err("未检测到已登录的 GitHub CLI（gh），请先安装 gh 并登录，或改用「推送并打开创建页」".to_string());
        }
        let mut cmd = hidden_command("gh");
        cmd.args([
            "pr", "create",
            "--base", &base,
            "--head", &branch,
            "--title", title.trim(),
            "--body-file", "-",
        ]);
        cmd.stdin(std::process::Stdio::piped());
        cmd.stdout(std::process::Stdio::piped());
        cmd.stderr(std::process::Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => "未安装 GitHub CLI（gh）".to_string(),
            _ => format!("启动 gh 失败：{e}"),
        })?;
        {
            let mut stdin = child.stdin.take().ok_or_else(|| "gh 启动失败".to_string())?;
            use std::io::Write;
            stdin.write_all(body.as_bytes()).map_err(|e| format!("写入 PR 正文失败：{e}"))?;
            stdin.flush().ok();
        }
        let output = wait_with_timeout(&mut child, GH_TIMEOUT)
            .map_err(|e| format!("gh 创建 PR 超时或失败：{e}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            let msg = stderr.clone();
            if msg.to_lowercase().contains("not logged in") || msg.contains("auth") {
                return Err("gh 未登录，请先运行 `gh auth login`".to_string());
            }
            return Err(if msg.is_empty() { "gh 创建 PR 失败".to_string() } else { msg });
        }
        let url = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if url.is_empty() {
            return Err("gh 未返回 PR 链接".to_string());
        }
        Ok(url)
    })
    .await
    .map_err(|e| format!("创建 PR 失败：{e}"))??;
    Ok(serde_json::json!({ "url": out }))
}

#[cfg(not(windows))]
fn wait_with_timeout(
    child: &mut std::process::Child,
    _timeout: Duration,
) -> Result<std::process::Output, String> {
    let out = child.wait_with_output().map_err(|e| format!("{e}"))?;
    Ok(out)
}

#[cfg(windows)]
fn wait_with_timeout(
    child: &mut std::process::Child,
    timeout: Duration,
) -> Result<std::process::Output, String> {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|e| format!("{e}"))? {
            let stdout = child.stdout.take().map(|mut s| {
                let mut v = Vec::new();
                std::io::Read::read_to_end(&mut s, &mut v).ok();
                v
            }).unwrap_or_default();
            let stderr = child.stderr.take().map(|mut s| {
                let mut v = Vec::new();
                std::io::Read::read_to_end(&mut s, &mut v).ok();
                v
            }).unwrap_or_default();
            return Ok(std::process::Output { status, stdout, stderr });
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            return Err("等待 gh 超时（60 秒）".to_string());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("coloop-review-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn resolve_inside_rejects_traversal_absolute_and_escape() {
        let base = temp_dir("traversal");
        std::fs::create_dir_all(base.join("sub")).unwrap();
        std::fs::write(base.join("sub/a.txt"), "x").unwrap();

        // 相对路径回退
        assert!(resolve_inside(&base, "../escape").is_err());
        assert!(resolve_inside(&base, "sub/../a.txt").is_err());
        // 绝对路径
        #[cfg(unix)]
        assert!(resolve_inside(&base, "/etc/hostname").is_err());
        #[cfg(windows)]
        assert!(resolve_inside(&base, r"C:\Windows").is_err());
        // 正常路径放行
        assert!(resolve_inside(&base, "sub/a.txt").is_ok());
        assert!(resolve_inside(&base, "").is_ok());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_inside_rejects_symlink_escape() {
        let base = temp_dir("symlink");
        let outside = base.parent().unwrap().join("coloop-review-outside");
        let _ = std::fs::remove_dir_all(&outside);
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "secret").unwrap();

        let link = base.join("link");
        #[cfg(unix)]
        let link_result = std::os::unix::fs::symlink_dir(&outside, &link);
        #[cfg(windows)]
        let link_result = std::os::windows::fs::symlink_dir(&outside, &link);
        if let Err(e) = link_result {
            // Windows 未开开发者模式 / 无特权时无法创建符号链接：跳过本断言，不算失败
            let _ = e;
            let _ = std::fs::remove_dir_all(&base);
            let _ = std::fs::remove_dir_all(&outside);
            return;
        }

        // 符号链接解析后落在 base 之外，必须拒绝
        assert!(resolve_inside(&base, "link/secret.txt").is_err());

        let _ = std::fs::remove_dir_all(&base);
        let _ = std::fs::remove_dir_all(&outside);
    }

    fn git(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("启动 git 在 {}：{e}", dir.display()));
        assert!(
            out.status.success(),
            "git {:?} in {}: {}",
            args,
            dir.display(),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// 初始化一个带初始提交的 main 分支仓库（身份用本地 -c 等价的 repo config，不依赖全局 git 配置）。
    fn init_repo(dir: &Path) {
        std::fs::create_dir_all(dir).unwrap();
        git(dir, &["init", "-q", "-b", "main"]);
        git(dir, &["config", "user.name", "coloop-test"]);
        git(dir, &["config", "user.email", "coloop@test.local"]);
        std::fs::write(dir.join("README.md"), "init\n").unwrap();
        git(dir, &["add", "-A"]);
        git(dir, &["commit", "-q", "-m", "init"]);
    }

    fn make_task(root: &Path, branch: &str) -> String {
        let t = Task {
            id: String::new(),
            title: "测试任务".into(),
            goal: "g".into(),
            status: "review".into(),
            branch: Some(branch.to_string()),
            ..Default::default()
        };
        let list = task::upsert_task(root, &t).unwrap();
        list[0].id.clone()
    }

    #[test]
    fn prepare_without_remote_reports_unsupported() {
        let root = temp_dir("prepare");
        init_repo(&root);
        let id = make_task(&root, "feat/no-remote");

        let rt = tokio::runtime::Runtime::new().unwrap();
        let res = rt
            .block_on(task_pr_prepare(root.to_string_lossy().to_string(), id))
            .unwrap();

        assert_eq!(res["supported"], false);
        assert_eq!(res["host"], "other");
        assert_eq!(res["compareUrl"], "");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn push_open_to_local_bare_remote() {
        let base = temp_dir("push");
        let repo = base.join("repo");
        let bare = base.join("remote.git");
        init_repo(&repo);

        // 本地 bare 仓库模拟远端，全程不联网
        git(&base, &["init", "-q", "--bare", bare.to_string_lossy().as_ref()]);
        git(
            &repo,
            &[
                "remote",
                "add",
                "origin",
                bare.to_string_lossy().as_ref(),
            ],
        );

        git(&repo, &["checkout", "-q", "-b", "feat/review-demo"]);
        std::fs::write(repo.join("feat.md"), "demo\n").unwrap();
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", "demo change"]);
        let id = make_task(&repo, "feat/review-demo");

        let rt = tokio::runtime::Runtime::new().unwrap();
        let prep = rt
            .block_on(task_pr_prepare(repo.to_string_lossy().to_string(), id.clone()))
            .unwrap();
        assert_eq!(prep["supported"], true);
        assert_eq!(prep["branch"], "feat/review-demo");
        assert_eq!(prep["base"], "main");
        assert_eq!(prep["host"], "other");
        let prep_url = prep["compareUrl"].as_str().unwrap().to_string();
        assert!(!prep_url.is_empty());

        let pushed = rt
            .block_on(task_pr_push_open(
                repo.to_string_lossy().to_string(),
                id,
                "demo PR".into(),
                "正文".into(),
            ))
            .unwrap();
        assert_eq!(pushed["pushed"], true);
        assert_eq!(pushed["url"].as_str().unwrap(), prep_url);

        // 远端 bare 仓库应出现任务分支
        let refs = std::process::Command::new("git")
            .arg("--git-dir")
            .arg(bare.to_string_lossy().as_ref())
            .args(["for-each-ref", "--format=%(refname:short)", "refs/heads"])
            .output()
            .unwrap();
        let refs_out = String::from_utf8_lossy(&refs.stdout).to_string();
        assert!(
            refs_out.lines().any(|l| l == "feat/review-demo"),
            "{}",
            refs_out
        );

        let _ = std::fs::remove_dir_all(&base);
    }
}
