use super::consts::*;
use super::diff::{base64_decode, base64_encode, resolve_worktree};
use crate::*;
use coloop_core::task::{self};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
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
pub(crate) async fn task_terminal_open(
    host: &Host,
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
        if let Some(tid) = reg.by_task.get(&key)
            && let Some(sess) = reg.sessions.get(tid)
        {
            let s = sess.lock().unwrap();
            if s.alive {
                return Ok(serde_json::json!({
                    "terminalId": tid, "cwd": s.cwd, "shell": s.shell, "reused": true,
                }));
            }
        }
    }

    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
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
    let app_emit = host.clone();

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
                        app_emit.emit(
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
        app_emit.emit(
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
pub(crate) async fn task_terminal_write(terminal_id: String, data: String) -> Result<(), String> {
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
pub(crate) async fn task_terminal_close(terminal_id: String) -> Result<(), String> {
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
