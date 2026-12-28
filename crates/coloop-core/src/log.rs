//! 滚动日志 + panic 记录。
//!
//! - 日志写入应用数据目录下的 `logs/coloop.log`，单文件上限 2MB，保留 5 个滚动归档
//!   （`coloop.log.1` … `coloop.log.5`）；
//! - [`init_logging`] 幂等：安装 panic hook，把 panic 消息与位置落盘，同时保留默认错误输出；
//! - 未调用 `init_logging` 前，日志回退到 stderr，行为与旧版 `eprintln!` 一致。

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::panic::PanicHookInfo;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// 单文件大小上限（2MB）。
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// 保留的滚动归档份数。
const KEEP_FILES: usize = 5;
/// 诊断包读取的日志行数上限。
pub const TAIL_LINES: usize = 200;

static GLOBAL: Mutex<Option<RollingWriter>> = Mutex::new(None);
static PREV_HOOK: OnceLock<Box<dyn Fn(&PanicHookInfo) + Send + Sync>> = OnceLock::new();

/// 日志级别。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
    Debug,
}

impl Level {
    fn as_str(&self) -> &'static str {
        match self {
            Level::Info => "INFO",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
            Level::Debug => "DEBUG",
        }
    }
}

/// 应用数据目录下的日志目录（`%LOCALAPPDATA%\CoLoop\logs`；其他平台回退 XDG_STATE_HOME / temp_dir）。
pub fn log_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        if !local.is_empty() {
            return PathBuf::from(local).join("CoLoop").join("logs");
        }
    }
    if let Ok(xdg) = std::env::var("XDG_STATE_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("coloop").join("logs");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home)
                .join(".local")
                .join("state")
                .join("coloop")
                .join("logs");
        }
    }
    std::env::temp_dir().join("coloop-logs")
}

struct RollingWriter {
    dir: PathBuf,
    file: Option<File>,
    current_bytes: u64,
}

impl RollingWriter {
    fn open(dir: PathBuf) -> Option<Self> {
        fs::create_dir_all(&dir).ok()?;
        let path = dir.join("coloop.log");
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok()?;
        let current_bytes = file.metadata().map(|m| m.len()).unwrap_or(0);
        Some(Self {
            dir,
            file: Some(file),
            current_bytes,
        })
    }

    fn append(&mut self, line: &str) -> std::io::Result<()> {
        if self.current_bytes + line.len() as u64 > MAX_FILE_BYTES {
            self.rotate()?;
        }
        let Some(file) = self.file.as_mut() else {
            return Err(std::io::Error::other("日志文件未打开"));
        };
        file.write_all(line.as_bytes())?;
        file.flush()?;
        self.current_bytes += line.len() as u64;
        Ok(())
    }

    fn rotate(&mut self) -> std::io::Result<()> {
        // Windows 下打开的文件不能重命名：先关闭句柄再滚动。
        self.file = None;
        let _ = fs::remove_file(self.dir.join(format!("coloop.log.{KEEP_FILES}")));
        for i in (1..KEEP_FILES).rev() {
            let from = self.dir.join(format!("coloop.log.{i}"));
            let to = self.dir.join(format!("coloop.log.{}", i + 1));
            let _ = fs::rename(from, to);
        }
        let _ = fs::rename(self.dir.join("coloop.log"), self.dir.join("coloop.log.1"));
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("coloop.log"))?;
        self.current_bytes = file.metadata().map(|m| m.len()).unwrap_or(0);
        self.file = Some(file);
        Ok(())
    }
}

/// 写入一条日志；全局写锁内完成，格式化失败回退到 stderr。
pub fn write(level: Level, msg: &str) {
    let line = format!(
        "{} [{}] {}\n",
        chrono::Local::now().to_rfc3339(),
        level.as_str(),
        msg
    );
    let mut guard = GLOBAL.lock().unwrap_or_else(|e| e.into_inner());
    match guard.as_mut() {
        Some(w) => {
            if let Err(e) = w.append(&line) {
                // 写日志失败不影响主流程；退回 stderr 并避免静默丢日志。
                eprintln!("[log] 写入日志失败：{e}；原文：{line}");
            }
        }
        None => eprint!("{line}"),
    }
}

pub fn log_info(msg: &str) {
    write(Level::Info, msg);
}
pub fn log_warn(msg: &str) {
    write(Level::Warn, msg);
}
pub fn log_error(msg: &str) {
    write(Level::Error, msg);
}
pub fn log_debug(msg: &str) {
    write(Level::Debug, msg);
}

fn panic_payload_str(info: &PanicHookInfo) -> String {
    if let Some(s) = info.payload().downcast_ref::<&str>() {
        return s.to_string();
    }
    if let Some(s) = info.payload().downcast_ref::<String>() {
        return s.clone();
    }
    "未知 panic 载荷".to_string()
}

/// 初始化滚动日志与 panic hook（幂等）。
///
/// 重复调用不会重复安装 hook；panic 落盘后仍调用上一个 hook（默认输出到 stderr）。
pub fn init_logging() {
    {
        let mut guard = GLOBAL.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            *guard = RollingWriter::open(log_dir());
        }
    }
    if PREV_HOOK.get().is_some() {
        return;
    }
    let prev = std::panic::take_hook();
    let _ = PREV_HOOK.set(Box::new(prev));
    std::panic::set_hook(Box::new(|info| {
        let loc = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "未知位置".to_string());
        write(Level::Error, &format!("PANIC at {loc}: {}", panic_payload_str(info)));
        if let Some(prev) = PREV_HOOK.get() {
            prev(info);
        }
    }));
}

/// 读取最新日志文件的最后 `max_lines` 行（不含空尾行）。
pub fn tail_lines(max_lines: usize) -> Vec<String> {
    let path = log_dir().join("coloop.log");
    let Ok(text) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let mut lines: Vec<String> = text
        .lines()
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let len = lines.len();
    if len > max_lines {
        lines.drain(0..len - max_lines);
    }
    lines
}

#[macro_export]
macro_rules! log_info {
    ($($arg:tt)*) => { $crate::log::write($crate::log::Level::Info, &format!($($arg)*)) };
}

#[macro_export]
macro_rules! log_warn {
    ($($arg:tt)*) => { $crate::log::write($crate::log::Level::Warn, &format!($($arg)*)) };
}

#[macro_export]
macro_rules! log_error {
    ($($arg:tt)*) => { $crate::log::write($crate::log::Level::Error, &format!($($arg)*)) };
}

#[macro_export]
macro_rules! log_debug {
    ($($arg:tt)*) => { $crate::log::write($crate::log::Level::Debug, &format!($($arg)*)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_lines_returns_last_n() {
        // 未初始化时回退 stderr，tail 读文件可能为空；只验证函数不 panic。
        let lines = tail_lines(TAIL_LINES);
        assert!(lines.len() <= TAIL_LINES);
    }
}
