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
type PanicHook = Box<dyn Fn(&PanicHookInfo) + Send + Sync>;
static PREV_HOOK: OnceLock<PanicHook> = OnceLock::new();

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
    if let Ok(local) = std::env::var("LOCALAPPDATA")
        && !local.is_empty()
    {
        return PathBuf::from(local).join("CoLoop").join("logs");
    }
    if let Ok(xdg) = std::env::var("XDG_STATE_HOME")
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg).join("coloop").join("logs");
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
    {
        return PathBuf::from(home)
            .join(".local")
            .join("state")
            .join("coloop")
            .join("logs");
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
    let msg = redact_home_paths(msg);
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
        write(
            Level::Error,
            &format!("PANIC at {loc}: {}", panic_payload_str(info)),
        );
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
        .map(redact_home_paths)
        .filter(|s| !s.is_empty())
        .collect();
    let len = lines.len();
    if len > max_lines {
        lines.drain(0..len - max_lines);
    }
    lines
}

/// 把本机用户目录路径替换为占位符，避免用户名 / 个人目录写进日志与诊断包：
///
/// - Windows 用户目录（盘符 + `Users` + 用户名，分隔符为反斜杠或斜杠，大小写不敏感）→ `%USERPROFILE%`，保留其后路径；
/// - `/home/<name>`、`/Users/<name>` → `~`，保留其后路径。
///
/// 用户名段到下一个路径分隔符为止；`Users` 段后没有用户名时不替换。
pub fn redact_home_paths(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        // Windows：盘符 + 分隔符 + Users + 用户名
        if i + 2 < bytes.len()
            && bytes[i].is_ascii_alphabetic()
            && bytes[i + 1] == b':'
            && (bytes[i + 2] == b'\\' || bytes[i + 2] == b'/')
        {
            let rest = &input[i + 3..];
            if let Some((_, name_len)) = match_prefix_home(rest, "Users") {
                out.push_str("%USERPROFILE%");
                i += 3 + 5 + 1 + name_len;
                continue;
            }
        }
        // Unix：/home/<name>、/Users/<name>
        if bytes[i] == b'/' {
            let rest = &input[i + 1..];
            if let Some((label_len, name_len)) =
                match_prefix_home(rest, "home").or_else(|| match_prefix_home(rest, "Users"))
            {
                out.push('~');
                i += 1 + label_len + 1 + name_len;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// 检查 `rest` 是否以 `<label><sep><name>` 开头；返回 `(label 字节长, name 字节长)`。
fn match_prefix_home(rest: &str, label: &str) -> Option<(usize, usize)> {
    let rb = rest.as_bytes();
    let lb = label.as_bytes();
    if rb.len() < lb.len() + 1 {
        return None;
    }
    if !rb[..lb.len()].eq_ignore_ascii_case(lb) {
        return None;
    }
    let sep = rb[lb.len()];
    if sep != b'\\' && sep != b'/' {
        return None;
    }
    let after = &rest[lb.len() + 1..];
    let name_end = after
        .bytes()
        .position(|c| c == b'\\' || c == b'/')
        .unwrap_or(after.len());
    if name_end == 0 {
        return None;
    }
    Some((lb.len(), name_end))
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

    #[test]
    fn redact_windows_home_paths() {
        let bs = "\\";
        let fwd = "/";
        assert_eq!(
            redact_home_paths(&format!("C:{bs}Users{bs}alice{bs}AppData{bs}Local{bs}x")),
            r"%USERPROFILE%\AppData\Local\x"
        );
        assert_eq!(
            redact_home_paths(&format!("C:{fwd}Users{fwd}alice{fwd}.workbuddy{fwd}bin")),
            "%USERPROFILE%/.workbuddy/bin"
        );
        // 大小写不敏感
        assert_eq!(
            redact_home_paths(&format!("c:{bs}users{bs}l-v{bs}tmp")),
            r"%USERPROFILE%\tmp"
        );
    }

    #[test]
    fn redact_unix_home_paths() {
        assert_eq!(redact_home_paths("/home/fly/project/src"), "~/project/src");
        assert_eq!(redact_home_paths("/Users/fly/Documents"), "~/Documents");
    }

    #[test]
    fn redact_mixed_text_and_keeps_other_paths() {
        let bs = "\\";
        let text = format!("打开 C:{bs}Users{bs}alice{bs}a 与 /home/fly/b，另见 /usr/local/bin");
        let out = redact_home_paths(&text);
        assert_eq!(
            out,
            format!("打开 %USERPROFILE%{bs}a 与 ~/b，另见 /usr/local/bin")
        );
    }

    #[test]
    fn redact_ignores_bare_users_and_empty() {
        let bs = "\\";
        assert_eq!(redact_home_paths(""), "");
        assert_eq!(
            redact_home_paths(&format!("C:{bs}Users")),
            format!("C:{bs}Users")
        );
        assert_eq!(
            redact_home_paths(&format!("C:{bs}Users{bs}")),
            format!("C:{bs}Users{bs}")
        );
        assert_eq!(redact_home_paths("/home"), "/home");
    }

    #[test]
    fn redact_does_not_keep_username() {
        let bs = "\\";
        let out = redact_home_paths(&format!("C:{bs}Users{bs}alice{bs}secret 与 /home/alice/x"));
        assert!(!out.contains("alice"), "{out}");
        assert!(out.contains("%USERPROFILE%"), "{out}");
        assert!(out.contains("~"), "{out}");
    }
}
