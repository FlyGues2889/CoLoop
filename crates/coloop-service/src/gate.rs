//! 合并门禁：项目级 `test_command` / `lint_command` 配置、执行与结果。
//!
//! 配置存放在 `.project-os/gates.json`；结果按任务 id 存在 `.project-os/task-meta.json`，
//! 合并前校验「最近一次运行通过，且运行时的提交就是当前任务分支 HEAD」。

use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// 单条门禁命令的超时（秒）：共享 target 冷编译可能较慢，留足时间
pub const COMMAND_TIMEOUT_SECS: u64 = 900;
/// 保存的输出上限（字符）
const OUTPUT_TAIL_CHARS: usize = 3000;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GateConfig {
    #[serde(default)]
    pub test_command: String,
    #[serde(default)]
    pub lint_command: String,
}

impl GateConfig {
    pub fn is_configured(&self) -> bool {
        !self.test_command.trim().is_empty() || !self.lint_command.trim().is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct CommandResult {
    pub command: String,
    pub passed: bool,
    #[serde(default)]
    pub exit_code: Option<i32>,
    /// stdout + stderr 的尾部输出（最长 OUTPUT_TAIL_CHARS 字符）
    #[serde(default)]
    pub output: String,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub timed_out: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct GateResult {
    pub passed: bool,
    /// 运行门禁时任务分支的 HEAD（用于判断结果是否仍对应当前代码）
    #[serde(default)]
    pub head: String,
    pub ran_at: i64,
    #[serde(default)]
    pub test: Option<CommandResult>,
    #[serde(default)]
    pub lint: Option<CommandResult>,
    #[serde(default)]
    pub note: String,
}

/// 创建不弹控制台窗口的子进程命令（Windows 下 GUI 程序启动 cmd/git 必须带 CREATE_NO_WINDOW）
fn hidden_command(program: &str) -> Command {
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

pub fn config_path(root: &Path) -> PathBuf {
    root.join(".project-os").join("gates.json")
}

pub fn load_config(root: &Path) -> GateConfig {
    std::fs::read_to_string(config_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<GateConfig>(&t).ok())
        .unwrap_or_default()
}

pub fn save_config(root: &Path, cfg: &GateConfig) -> Result<GateConfig, String> {
    let clean = GateConfig {
        test_command: cfg.test_command.trim().to_string(),
        lint_command: cfg.lint_command.trim().to_string(),
    };
    let p = config_path(root);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建 .project-os 失败：{e}"))?;
    }
    let text =
        serde_json::to_string_pretty(&clean).map_err(|e| format!("序列化门禁配置失败：{e}"))?;
    std::fs::write(&p, text).map_err(|e| format!("写入门禁配置失败：{e}"))?;
    Ok(clean)
}

/// 解析仓库里某个 ref 的完整提交哈希（不存在返回 None）
pub fn rev_parse(root: &Path, rev: &str) -> Option<String> {
    let out = hidden_command("git")
        .current_dir(root)
        .args(["rev-parse", "--verify", "--quiet", rev])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

fn tail_chars(s: &str, max: usize) -> String {
    let count = s.chars().count();
    if count <= max {
        return s.to_string();
    }
    let skip = count - max;
    format!("…{}", s.chars().skip(skip).collect::<String>())
}

fn describe_command(prefix: &str, r: &CommandResult) -> String {
    let secs = r.duration_ms as f64 / 1000.0;
    if r.timed_out {
        format!("{prefix} 超时（{secs:.1}s）")
    } else if r.passed {
        format!("{prefix} 通过（{secs:.1}s）")
    } else if let Some(code) = r.exit_code {
        format!("{prefix} 失败（exit {code}，{secs:.1}s）")
    } else {
        format!("{prefix} 失败（{secs:.1}s）")
    }
}

/// 在 `cwd` 下执行一条 shell 命令（Windows 走 cmd /C，其它走 sh -c），带超时与输出截断
pub fn run_shell(cwd: &Path, command: &str, timeout: Duration) -> CommandResult {
    let started = Instant::now();
    let command = command.trim().to_string();
    let mut res = CommandResult {
        command: command.clone(),
        ..Default::default()
    };
    if command.is_empty() {
        res.passed = true;
        res.output = "未配置".to_string();
        return res;
    }
    let mut cmd = if cfg!(windows) {
        let mut c = hidden_command("cmd");
        c.args(["/D", "/S", "/C", command.as_str()]);
        c
    } else {
        let mut c = hidden_command("sh");
        c.args(["-c", command.as_str()]);
        c
    };
    cmd.current_dir(cwd)
        .env("CARGO_INCREMENTAL", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            res.output = format!("无法启动命令：{e}");
            res.duration_ms = started.elapsed().as_millis() as u64;
            return res;
        }
    };
    let out_pipe = child.stdout.take();
    let err_pipe = child.stderr.take();
    // 单独线程读管道，避免子进程输出较多时把管道写满导致卡死
    let t_out = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = out_pipe {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });
    let t_err = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = err_pipe {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) => {
                if started.elapsed() >= timeout {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(60));
            }
            Err(_) => break None,
        }
    };
    let out = String::from_utf8_lossy(&t_out.join().unwrap_or_default()).to_string();
    let err = String::from_utf8_lossy(&t_err.join().unwrap_or_default()).to_string();
    let mut text = out.trim_end().to_string();
    let err = err.trim_end();
    if !err.is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(err);
    }
    res.timed_out = timed_out;
    res.exit_code = status.and_then(|s| s.code());
    res.passed = !timed_out && status.is_some_and(|s| s.success());
    res.duration_ms = started.elapsed().as_millis() as u64;
    res.output = tail_chars(&text, OUTPUT_TAIL_CHARS);
    res
}

/// 依次执行已配置的 lint / test 命令，汇总成一条门禁结果（未配置任何命令时 passed = false）
pub fn run_gates(cwd: &Path, cfg: &GateConfig, head: &str) -> GateResult {
    let timeout = Duration::from_secs(COMMAND_TIMEOUT_SECS);
    let lint = if cfg.lint_command.trim().is_empty() {
        None
    } else {
        Some(run_shell(cwd, &cfg.lint_command, timeout))
    };
    let test = if cfg.test_command.trim().is_empty() {
        None
    } else {
        Some(run_shell(cwd, &cfg.test_command, timeout))
    };
    let mut passed = lint.is_some() || test.is_some();
    let mut parts: Vec<String> = Vec::new();
    if let Some(l) = &lint {
        passed &= l.passed;
        parts.push(describe_command("lint", l));
    }
    if let Some(t) = &test {
        passed &= t.passed;
        parts.push(describe_command("test", t));
    }
    if parts.is_empty() {
        parts.push("未配置测试命令".to_string());
    }
    GateResult {
        passed,
        head: head.to_string(),
        ran_at: chrono::Utc::now().timestamp(),
        test,
        lint,
        note: parts.join("；"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip_and_trim() {
        let root = std::env::temp_dir().join(format!("coloop-gate-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let cfg = GateConfig {
            test_command: "  cargo test  ".into(),
            lint_command: "".into(),
        };
        let saved = save_config(&root, &cfg).unwrap();
        assert_eq!(saved.test_command, "cargo test");
        assert!(saved.is_configured());
        let loaded = load_config(&root);
        assert_eq!(loaded.test_command, "cargo test");
        assert_eq!(loaded.lint_command, "");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn run_shell_reports_output_and_status() {
        let root = std::env::temp_dir();
        let ok = run_shell(&root, "echo coloop-gate-ok", Duration::from_secs(10));
        assert!(ok.passed, "output: {}", ok.output);
        assert!(ok.output.contains("coloop-gate-ok"));
        let res = run_gates(&root, &GateConfig::default(), "abc");
        assert!(!res.passed);
        assert!(res.note.contains("未配置"));
    }

    #[test]
    fn tail_chars_keeps_tail() {
        assert_eq!(tail_chars("abcdef", 3), "…def");
        assert_eq!(tail_chars("abc", 5), "abc");
    }
}
