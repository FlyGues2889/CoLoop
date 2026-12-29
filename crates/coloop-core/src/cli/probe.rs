use super::types::ProcessEntry;
use crate::agent::AgentId;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};
/// 运行一个短命令并等待结果（带超时，隐藏窗口）；返回 (是否成功, 合并后的输出)
pub(super) fn run_capture(
    bin: &str,
    args: &[String],
    timeout: Duration,
) -> Result<(bool, String), String> {
    let lower = bin.to_ascii_lowercase();
    let mut cmd = if cfg!(windows) && (lower.ends_with(".cmd") || lower.ends_with(".bat")) {
        let mut c = crate::project::hidden_command("cmd");
        c.arg("/C").arg(bin).args(args);
        c
    } else {
        let mut c = crate::project::hidden_command(bin);
        c.args(args);
        c
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("{e}"))?;
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("timeout".to_string());
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            Err(e) => return Err(e.to_string()),
        }
    };
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    if text.trim().is_empty() {
        text = err;
    } else if !err.trim().is_empty() {
        text.push('\n');
        text.push_str(&err);
    }
    Ok((status.success(), text.trim().to_string()))
}

pub(super) fn first_line(text: &str) -> String {
    let line = text
        .lines()
        .map(|l| l.trim())
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let line: String = line.chars().take(120).collect();
    line
}

pub(super) fn quote_bin(bin: &str) -> String {
    if bin.contains(' ') {
        format!("\"{bin}\"")
    } else {
        bin.to_string()
    }
}

pub(super) fn parse_tasklist_csv_rows(output: &str) -> Vec<(String, u32)> {
    let mut rows = vec![];
    for line in output.lines() {
        let l = line.trim().trim_start_matches('\u{feff}');
        let Some(rest) = l.strip_prefix('"') else {
            continue;
        };
        let Some(name_end) = rest.find('"') else {
            continue;
        };
        let name = rest[..name_end].to_string();
        let Some(pid_rest) = rest[name_end + 1..].strip_prefix(",\"") else {
            continue;
        };
        let Some(pid_end) = pid_rest.find('"') else {
            continue;
        };
        if let Ok(pid) = pid_rest[..pid_end].parse::<u32>() {
            rows.push((name, pid));
        }
    }
    rows
}

pub(super) fn tasklist_has_process(output: &str, image: &str) -> bool {
    let target = image.trim().trim_matches('"');
    parse_tasklist_csv_rows(output)
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case(target))
}

#[cfg(windows)]
pub(super) fn process_running(image: &str) -> bool {
    let mut cmd = crate::project::hidden_command("tasklist");
    cmd.args(["/FI", &format!("IMAGENAME eq {image}"), "/NH", "/FO", "CSV"]);
    match cmd.output() {
        Ok(o) => {
            let s = String::from_utf8_lossy(&o.stdout);
            tasklist_has_process(&s, image)
        }
        Err(_) => false,
    }
}

#[cfg(not(windows))]
pub(super) fn process_running(_image: &str) -> bool {
    false
}

pub(super) fn parse_process_json(text: &str) -> Result<Vec<ProcessEntry>, String> {
    let trimmed = text.trim().trim_start_matches('\u{feff}');
    if trimmed.is_empty() {
        return Ok(vec![]);
    }
    let value: serde_json::Value =
        serde_json::from_str(trimmed).map_err(|e| format!("解析进程列表失败：{e}"))?;
    let items = match value {
        serde_json::Value::Array(a) => a,
        serde_json::Value::Object(_) => vec![value],
        _ => vec![],
    };
    let mut out = vec![];
    for item in items {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let name = obj
            .get("Name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let pid = obj.get("ProcessId").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        if pid == 0 || name.is_empty() {
            continue;
        }
        let command_line = obj
            .get("CommandLine")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        out.push(ProcessEntry {
            name,
            pid,
            command_line,
        });
    }
    Ok(out)
}

pub(super) fn process_matches_agent(agent: &AgentId, name: &str, cmdline: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    let c = cmdline.trim().to_ascii_lowercase();
    let cmd_has = |s: &str| !c.is_empty() && c.contains(s);
    match agent.id() {
        "opencode" => {
            n == "opencode.exe"
                || n == "opencode-cli.exe"
                || n == "opencode-desktop.exe"
                || cmd_has("opencode-cli")
                || cmd_has("opencode.exe")
                || cmd_has("opencode.cmd")
                || cmd_has("ai.opencode.desktop")
                || cmd_has("\\opencode\\")
                || cmd_has("/opencode/")
        }
        "workbuddy" => {
            n == "workbuddy.exe"
                || n == "codebuddy.exe"
                || n == "codebuddy-acp-server.exe"
                || cmd_has("codebuddy-acp-server")
                || cmd_has("@tencent-ai/codebuddy-code")
                || cmd_has("codebuddy-code")
                || cmd_has("workbuddycli")
                || cmd_has("workbuddy\\binaries")
                || cmd_has("/workbuddy/")
        }
        "dsh" => {
            n == "dsh.exe"
                || cmd_has("dsh.cmd")
                || cmd_has("dsh.exe")
                || cmd_has("\\dsh\\")
                || cmd_has("/dsh/")
                || cmd_has("dsh --profile")
        }
        "doubao" => {
            n == "doubao.exe"
                || n == "doubao-cli.exe"
                || n == "doubaohelper.exe"
                || n.starts_with("doubao")
                || cmd_has("doubao-cli")
                || cmd_has("doubao.cmd")
                || cmd_has("\\doubao\\")
                || cmd_has("/doubao/")
        }
        _ => {
            // 通用 ACP：按可执行文件名与包标识匹配，避免误杀无关进程
            let stem = Path::new(&agent.bin())
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(agent.id())
                .to_ascii_lowercase();
            !stem.is_empty()
                && (n == format!("{stem}.exe") || n == format!("{stem}.cmd") || n == stem)
        }
    }
}

pub(super) fn is_coloop_process(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    n == "coloop.exe" || n == "coloop"
}

#[cfg(windows)]
pub(super) fn list_processes() -> Result<Vec<ProcessEntry>, String> {
    let script = "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8; Get-CimInstance Win32_Process | Select-Object Name,ProcessId,CommandLine | ConvertTo-Json -Compress";
    let args: Vec<String> = ["-NoProfile", "-NonInteractive", "-Command", script]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let (_, out) = run_capture("powershell", &args, Duration::from_secs(20))?;
    if out.trim().is_empty() {
        return Err("读取进程列表失败".to_string());
    }
    parse_process_json(&out)
}

#[cfg(not(windows))]
pub(super) fn list_processes() -> Result<Vec<ProcessEntry>, String> {
    Ok(vec![])
}

#[cfg(windows)]
pub(super) fn kill_process_tree(pid: u32) {
    let mut cmd = crate::project::hidden_command("taskkill");
    cmd.args(["/PID", &pid.to_string(), "/T", "/F"]);
    let _ = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output();
}
