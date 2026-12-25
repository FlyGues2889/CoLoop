//! CLI 状态中心：检测可执行文件、版本、登录/环境状态与最近自检结果，
//! 给出可执行的诊断建议，并提供「重置 CLI」（退出登录 + 清除应用侧缓存与受管配置，不动项目文件）。

use crate::agent::{self, AgentId};
use crate::check::{self, load_check_record, record_expired, AgentCheck, CHECK_TTL_DAYS};
use crate::models;
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize)]
pub struct CliStatus {
    pub id: String,
    pub display: String,
    pub bin: String,
    pub default_bin: String,
    pub default_args: Vec<String>,
    pub args: Vec<String>,
    /// env | custom | detected | default
    pub source: String,
    pub custom_bin: bool,
    pub exists: bool,
    pub version: Option<String>,
    pub version_error: Option<String>,
    /// ok | missing | unknown | error
    pub auth_state: String,
    pub auth_detail: String,
    /// 可复制的登录命令（存在时）
    pub login_command: Option<String>,
    /// 登录/环境配置提示
    pub login_hint: Option<String>,
    /// ok | failed | expired | unchecked
    pub check_state: String,
    pub check_ok: Option<bool>,
    pub checked_at: Option<String>,
    pub expired: bool,
    pub check: Option<AgentCheck>,
    /// ok | not_installed | unchecked | expired | desktop_conflict | cli_internal | auth | timeout | missing_bin | check_failed
    pub problem: String,
    pub problem_title: String,
    pub problem_detail: String,
    pub suggestion: Option<String>,
    pub warnings: Vec<String>,
    pub model: Option<String>,
    pub model_note: Option<String>,
    /// 豆包桌面端进程是否在后台运行（其他 Agent 恒为 false）
    pub desktop_running: bool,
    /// 是否受管平台（有平台级策略注入与专属自检）；通用 ACP 为 false
    pub managed: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProcessRestartReport {
    pub agent: String,
    pub display: String,
    pub matched: Vec<String>,
    pub killed: Vec<String>,
    pub failed: Vec<String>,
    pub note: String,
}

#[derive(Debug, Clone)]
struct ProcessEntry {
    name: String,
    pid: u32,
    command_line: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ResetReport {
    pub agent: String,
    pub display: String,
    pub removed: Vec<String>,
    /// 是否完成退出登录（含部分凭据退出成功）
    pub logged_out: bool,
    /// done | partial | none | failed | unsupported
    pub logout_state: String,
    /// 退出登录的执行明细（含无需执行或失败原因）
    pub logout: Vec<String>,
    pub note: String,
}

/// 运行一个短命令并等待结果（带超时，隐藏窗口）；返回 (是否成功, 合并后的输出)
fn run_capture(bin: &str, args: &[String], timeout: Duration) -> Result<(bool, String), String> {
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
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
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

fn first_line(text: &str) -> String {
    let line = text.lines().map(|l| l.trim()).find(|l| !l.is_empty()).unwrap_or("");
    let line: String = line.chars().take(120).collect();
    line
}

fn quote_bin(bin: &str) -> String {
    if bin.contains(' ') {
        format!("\"{bin}\"")
    } else {
        bin.to_string()
    }
}

fn parse_tasklist_csv_rows(output: &str) -> Vec<(String, u32)> {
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

fn tasklist_has_process(output: &str, image: &str) -> bool {
    let target = image.trim().trim_matches('"');
    parse_tasklist_csv_rows(output)
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case(target))
}

#[cfg(windows)]
fn process_running(image: &str) -> bool {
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
fn process_running(_image: &str) -> bool {
    false
}

fn parse_process_json(text: &str) -> Result<Vec<ProcessEntry>, String> {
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
        let pid = obj
            .get("ProcessId")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32;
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

fn process_matches_agent(agent: &AgentId, name: &str, cmdline: &str) -> bool {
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
            !stem.is_empty() && (n == format!("{stem}.exe") || n == format!("{stem}.cmd") || n == stem)
        }
    }
}

fn is_coloop_process(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    n == "coloop.exe" || n == "coloop"
}

#[cfg(windows)]
fn list_processes() -> Result<Vec<ProcessEntry>, String> {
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
fn list_processes() -> Result<Vec<ProcessEntry>, String> {
    Ok(vec![])
}

#[cfg(windows)]
fn kill_process_tree(pid: u32) {
    let mut cmd = crate::project::hidden_command("taskkill");
    cmd.args(["/PID", &pid.to_string(), "/T", "/F"]);
    let _ = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output();
}

/// 结束某个 Agent 残留或冲突的后台进程，便于重新自检 / 派发
pub fn restart_processes(agent: AgentId) -> Result<ProcessRestartReport, String> {
    let display = agent.display().to_string();
    #[cfg(not(windows))]
    {
        return Ok(ProcessRestartReport {
            agent: agent.id().to_string(),
            display,
            matched: vec![],
            killed: vec![],
            failed: vec![],
            note: "当前系统不支持自动结束进程".to_string(),
        });
    }
    #[cfg(windows)]
    {
        let self_pid = std::process::id();
        let matched: Vec<ProcessEntry> = list_processes()?
            .into_iter()
            .filter(|p| {
                p.pid != self_pid
                    && !is_coloop_process(&p.name)
                    && process_matches_agent(&agent, &p.name, &p.command_line)
            })
            .collect();
        let label = |p: &ProcessEntry| format!("{} ({})", p.name, p.pid);
        if matched.is_empty() {
            return Ok(ProcessRestartReport {
                agent: agent.id().to_string(),
                display,
                matched: vec![],
                killed: vec![],
                failed: vec![],
                note: "没有发现需要结束的相关进程".to_string(),
            });
        }
        for p in &matched {
            kill_process_tree(p.pid);
        }
        std::thread::sleep(Duration::from_millis(180));
        let survivors: Option<HashSet<u32>> = list_processes()
            .ok()
            .map(|list| list.into_iter().map(|p| p.pid).collect());
        let killed: Vec<String> = matched
            .iter()
            .filter(|p| match &survivors {
                Some(ids) => !ids.contains(&p.pid),
                None => true,
            })
            .map(label)
            .collect();
        let failed: Vec<String> = matched
            .iter()
            .filter(|p| match &survivors {
                Some(ids) => ids.contains(&p.pid),
                None => false,
            })
            .map(label)
            .collect();
        let note = if survivors.is_none() {
            format!(
                "已尝试结束 {} 个相关进程，但未能复核结果，请刷新状态确认",
                matched.len()
            )
        } else if failed.is_empty() {
            format!("已结束 {} 个相关进程", killed.len())
        } else if killed.is_empty() {
            format!("{} 个相关进程未能结束，可能需要管理员权限", failed.len())
        } else {
            format!(
                "已结束 {} 个相关进程，{} 个未能结束（可能需要管理员权限）",
                killed.len(),
                failed.len()
            )
        };
        Ok(ProcessRestartReport {
            agent: agent.id().to_string(),
            display,
            matched: matched.iter().map(label).collect(),
            killed,
            failed,
            note,
        })
    }
}

fn probe_version(agent: &AgentId, bin: &str) -> (Option<String>, Option<String>) {
    let mut argv: Vec<String> = if agent.id() == "workbuddy" {
        agent.args()
    } else {
        vec![]
    };
    argv.push("--version".to_string());
    match run_capture(bin, &argv, Duration::from_secs(6)) {
        Ok((true, out)) if !out.trim().is_empty() => {
            let line = first_line(&out);
            if line.is_empty() {
                (None, Some("没有输出版本号".to_string()))
            } else {
                (Some(line), None)
            }
        }
        Ok((false, out)) => {
            let msg = first_line(&out);
            (
                None,
                Some(if msg.is_empty() {
                    "版本查询失败".to_string()
                } else {
                    msg
                }),
            )
        }
        Ok((true, _)) => (None, Some("没有输出版本号".to_string())),
        Err(e) => (None, Some(e)),
    }
}

fn inspect_auth(
    agent: &AgentId,
    bin: &str,
    desktop_running: bool,
) -> (String, String, Option<String>, Option<String>, Vec<String>) {
    match agent.id() {
        "doubao" => {
            let mut warnings = vec![];
            let desktop = desktop_running;
            if desktop {
                warnings.push(
                    "检测到豆包桌面端正在运行，可能与 CLI 抢占本地任务运行时；使用豆包 Agent 前建议先退出桌面端"
                        .to_string(),
                );
            }
            match run_capture(bin, &["auth".into(), "status".into()], Duration::from_secs(8)) {
                Ok((success, out)) => {
                    let lower = out.to_lowercase();
                    let bad = ["未登录", "请先登录", "登录已过期", "login required", "not logged", "unauthorized"]
                        .iter()
                        .any(|m| lower.contains(m));
                    let good = ["登录成功", "通过验证", "authenticated", "logged in"]
                        .iter()
                        .any(|m| lower.contains(m));
                    if good || (success && !bad && !out.trim().is_empty()) {
                        if desktop {
                            (
                                "ok".into(),
                                "已登录；但桌面端正在运行，可能影响会话启动".into(),
                                Some(format!("{} auth login", quote_bin(bin))),
                                None,
                                warnings,
                            )
                        } else {
                            ("ok".into(), "已登录，会话验证通过".into(), None, None, warnings)
                        }
                    } else if bad {
                        (
                            "missing".into(),
                            "未登录或登录已过期".into(),
                            Some(format!("{} auth login", quote_bin(bin))),
                            Some("在终端执行登录命令并扫码，完成后点击「刷新状态」".into()),
                            warnings,
                        )
                    } else {
                        (
                            "error".into(),
                            format!("登录状态查询失败：{}", first_line(&out)),
                            Some(format!("{} auth login", quote_bin(bin))),
                            Some("可重新登录，或重置 CLI 后再试".into()),
                            warnings,
                        )
                    }
                }
                Err(e) => (
                    "error".into(),
                    if e == "timeout" {
                        "登录状态查询超时".into()
                    } else {
                        format!("无法查询登录状态：{e}")
                    },
                    Some(format!("{} auth login", quote_bin(bin))),
                    Some("先确认 CLI 能独立运行，再点击「刷新状态」".into()),
                    warnings,
                ),
            }
        }
        "dsh" => {
            let has_key = std::env::var("DEEPSEEK_API_KEY")
                .ok()
                .filter(|v| !v.trim().is_empty())
                .is_some()
                || check::read_user_env("DEEPSEEK_API_KEY")
                    .map(|v| !v.trim().is_empty())
                    .unwrap_or(false);
            if has_key {
                ("ok".into(), "已配置 DEEPSEEK_API_KEY".into(), None, None, vec![])
            } else {
                (
                    "missing".into(),
                    "未找到 DEEPSEEK_API_KEY 环境变量".into(),
                    None,
                    Some(
                        "在 Windows 用户环境变量中设置 DEEPSEEK_API_KEY（setx DEEPSEEK_API_KEY <密钥>），重启 CoLoop 后点击「刷新状态」"
                            .into(),
                    ),
                    vec![],
                )
            }
        }
        "opencode" => (
            "unknown".into(),
            "登录由 OpenCode 自身管理；运行安全自检可验证是否可用".into(),
            Some("opencode auth login".into()),
            Some("如果自检提示未登录，请在终端执行 opencode auth login 后重新自检".into()),
            vec![],
        ),
        "workbuddy" => (
            "unknown".into(),
            "登录由 WorkBuddy / CodeBuddy 客户端管理；运行安全自检可验证是否可用".into(),
            None,
            Some("先在对应客户端完成登录；未登录时安全自检会失败".into()),
            vec![],
        ),
        _ => (
            "unknown".into(),
            "登录由该 ACP CLI 自身管理；运行安全自检可验证是否可用".into(),
            agent.login_command(),
            agent.login_hint(),
            vec![],
        ),
    }
}

/// 根据自检失败文本归类原因（可供 UI 与测试复用）
pub fn classify_failure(agent: &AgentId, detail: &str, desktop_running: bool) -> &'static str {
    let d = detail.to_lowercase();
    if agent.id() == "doubao" && desktop_running {
        return "desktop_conflict";
    }
    if agent.id() == "doubao" && d.contains("-32603") {
        return "cli_internal";
    }
    if ["-32000", "未登录", "登录已过期", "unauthorized", "authentication", "login required", "401"]
        .iter()
        .any(|m| d.contains(m))
    {
        return "auth";
    }
    if d.contains("timeout") || d.contains("timed out") || d.contains("超时") {
        return "timeout";
    }
    if d.contains("not found") || d.contains("os error 2") || d.contains("不是内部或外部命令") {
        return "missing_bin";
    }
    "check_failed"
}

fn diagnosis(
    agent: &AgentId,
    exists: bool,
    check_state: &str,
    check: Option<&AgentCheck>,
    desktop_running: bool,
) -> (String, String, String, Option<String>) {
    if !exists {
        return (
            "not_installed".into(),
            "未找到 CLI 可执行文件".into(),
            "无法执行安全自检与任务派发".into(),
            Some("安装对应 CLI 后点击「刷新状态」；或点击「指定 CLI」选择本机可执行文件".into()),
        );
    }
    match check_state {
        "unchecked" => (
            "unchecked".into(),
            "尚未安全自检".into(),
            "需要验证权限回调、防篡改与绕过防护后才能派发任务".into(),
            Some("点击「自检」开始验证（约 1–2 分钟）".into()),
        ),
        "expired" => (
            "expired".into(),
            "安全自检已过期".into(),
            format!("的安全自检已超过 {CHECK_TTL_DAYS} 天有效期"),
            Some("重新自检通过后才能继续派发任务".into()),
        ),
        "failed" => {
            let detail: String = check
                .map(|c| {
                    c.probes
                        .iter()
                        .filter(|p| !p.passed)
                        .map(|p| format!("{} {}", p.name, p.detail))
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default();
            match classify_failure(&agent, &detail, desktop_running) {
                "desktop_conflict" => (
                    "desktop_conflict".into(),
                    "豆包桌面端正在运行".into(),
                    "桌面端与豆包 CLI 共用本地任务运行时，导致 CLI 会话启动失败".into(),
                    Some("退出豆包桌面端（托盘退出，确认任务管理器没有 Doubao.exe）后重新自检".into()),
                ),
                "cli_internal" => {
                    let storage_hint = crate::check::doubao_storage_usage().and_then(
                        |(used, limit, path)| {
                            if used >= crate::check::DOUBAO_STORAGE_TRIGGER {
                                let mib = 1024.0 * 1024.0;
                                Some(format!(
                                    "ACP 会话存储接近上限（{:.2}/{:.0} MiB：{}），点击「自检」会自动裁剪旧记录",
                                    used as f64 / mib,
                                    limit as f64 / mib,
                                    path.display()
                                ))
                            } else {
                                None
                            }
                        },
                    );
                    let detail = match &storage_hint {
                        Some(h) => format!(
                            "CLI 返回内部参数错误（-32603）；{}",
                            h
                        ),
                        None => "CLI 返回内部参数错误（-32603），通常与桌面端冲突或本地运行时状态有关".into(),
                    };
                    let suggestion = storage_hint.unwrap_or_else(|| {
                        "先退出豆包桌面端并重新自检；仍失败则点击「重置 CLI」后重试".into()
                    });
                    ("cli_internal".into(), "豆包 CLI 无法启动任务".into(), detail, Some(suggestion))
                }
                "auth" => (
                    "auth".into(),
                    "CLI 未登录或登录已过期".into(),
                    "Agent 拒绝了会话请求".into(),
                    Some("完成登录后点击「刷新状态」，再重新自检".into()),
                ),
                "timeout" => (
                    "timeout".into(),
                    "CLI 响应超时".into(),
                    "自检在限定时间内没有完成一次握手/探测".into(),
                    Some("确认 CLI 能独立启动后重试；仍失败可点击「重置 CLI」".into()),
                ),
                "missing_bin" => (
                    "missing_bin".into(),
                    "CLI 路径无效或无法执行".into(),
                    "自检无法启动该可执行文件".into(),
                    Some("点击「指定 CLI」重新选择可执行文件，或安装 CLI 后刷新".into()),
                ),
                _ => (
                    "check_failed".into(),
                    "安全自检未通过".into(),
                    "部分探测未通过，可展开查看每项探测详情".into(),
                    Some("先点「刷新状态」重试；仍失败可「重置 CLI」，必要时重新安装或重新登录".into()),
                ),
            }
        }
        _ => (
            "ok".into(),
            "状态正常".into(),
            "CLI 可用于任务派发".into(),
            None,
        ),
    }
}

/// 检测单个 Agent 的 CLI 状态（会短暂运行 `--version` 与必要的登录状态查询）
pub fn inspect(agent: AgentId) -> CliStatus {
    let agent = &agent;
    let bin = agent.bin();
    let args = agent.args();
    let default_bin = agent.default_bin().to_string();
    let default_args = agent.default_args();
    let source = agent.bin_source().to_string();
    let custom_bin = agent::override_of(&agent).and_then(|o| o.bin).is_some();
    let exists = Path::new(&bin).is_file();

    // DSH 的 dsh.cmd 会拉起 Electron 宿主，在无窗口管道下 --version 不会退出；版本交由界面显示「未知」
    let (version, version_error) = if exists && agent.id() != "dsh" {
        probe_version(agent, &bin)
    } else if exists {
        (None, None)
    } else {
        (None, Some("可执行文件不存在".into()))
    };

    let desktop_running = agent.id() == "doubao" && process_running("Doubao.exe");
    let (auth_state, auth_detail, login_command, login_hint, mut warnings) = if exists {
        inspect_auth(&agent, &bin, desktop_running)
    } else {
        ("unknown".into(), "未安装".into(), None, None, vec![])
    };

    let rec = load_check_record(agent.clone());
    let expired = rec.as_ref().is_some_and(record_expired);
    let check_state = match &rec {
        None => "unchecked",
        Some(r) if !r.check.ok => "failed",
        Some(_) if expired => "expired",
        Some(_) => "ok",
    }
    .to_string();
    let check_ok = rec.as_ref().map(|r| r.check.ok);
    let checked_at = rec.as_ref().map(|r| r.ts.clone());
    let check = rec.as_ref().map(|r| r.check.clone());

    let (problem, problem_title, problem_detail, suggestion) = diagnosis(
        agent,
        exists,
        &check_state,
        check.as_ref(),
        desktop_running,
    );
    if auth_state == "missing" && problem == "ok" {
        warnings.push(auth_detail.clone());
    }
    if expired && check_state == "failed" {
        // 失败优先，过期信息仍在 checked_at 中展示
    }

    let (model, model_note) = match models::load_cached_model(agent.clone()) {
        Some(m) => (
            m.effective.clone().or_else(|| if m.ok { m.model.clone() } else { None }),
            if m.ok { None } else { Some(m.note.clone()) },
        ),
        None => (models::effective_model(agent.clone()), None),
    };

    CliStatus {
        id: agent.id().to_string(),
        display: agent.display().to_string(),
        bin,
        default_bin,
        default_args,
        args,
        source,
        custom_bin,
        exists,
        version,
        version_error,
        auth_state,
        auth_detail,
        login_command,
        login_hint,
        check_state,
        check_ok,
        checked_at,
        expired,
        check,
        problem,
        problem_title,
        problem_detail,
        suggestion,
        warnings,
        model,
        model_note,
        desktop_running,
        managed: agent.is_managed(),
    }
}

pub fn inspect_all() -> Vec<CliStatus> {
    AgentId::all().into_iter().map(inspect).collect()
}

fn remove_path(p: &Path, removed: &mut Vec<String>) {
    if !p.exists() {
        return;
    }
    let ok = if p.is_dir() {
        std::fs::remove_dir_all(p).is_ok()
    } else {
        std::fs::remove_file(p).is_ok()
    };
    if ok {
        removed.push(p.to_string_lossy().to_string());
    }
}

/// 删除 Windows 用户级环境变量（注册表 HKCU\Environment）
#[cfg(windows)]
fn delete_user_env(name: &str) -> Result<(), String> {
    let mut cmd = crate::project::hidden_command("reg");
    cmd.args(["delete", r"HKCU\Environment", "/v", name, "/f"]);
    let out = cmd.output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        let text = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        Err(first_line(&text))
    }
}

#[cfg(not(windows))]
fn delete_user_env(_name: &str) -> Result<(), String> {
    Err("仅支持 Windows 用户环境变量".to_string())
}

/// 从 `opencode auth list --format json` 的输出中提取已保存的 (集成 ID, 凭据 ID)
fn parse_opencode_credentials(text: &str) -> Vec<(String, String)> {
    let start = text.find('[').unwrap_or(0);
    let end = text.rfind(']').map(|i| i + 1).unwrap_or(text.len());
    let arr: Vec<serde_json::Value> = match serde_json::from_str(&text[start..end]) {
        Ok(v) => v,
        Err(_) => return vec![],
    };
    let mut out = vec![];
    for item in &arr {
        let Some(integ) = item.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        if let Some(conns) = item.get("connections").and_then(|v| v.as_array()) {
            for c in conns {
                if c.get("type").and_then(|v| v.as_str()) == Some("credential") {
                    if let Some(cid) = c.get("id").and_then(|v| v.as_str()) {
                        out.push((integ.to_string(), cid.to_string()));
                    }
                }
            }
        }
    }
    out
}

fn logout_opencode(bin: &str, exists: bool, details: &mut Vec<String>) -> &'static str {
    if !exists {
        details.push("未找到 OpenCode CLI 可执行文件，无需退出登录".to_string());
        return "none";
    }
    let args: Vec<String> = ["auth", "list", "--format", "json"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let listed = match run_capture(bin, &args, Duration::from_secs(15)) {
        Ok((true, out)) => out,
        Ok((false, out)) => {
            details.push(format!("读取 OpenCode 登录凭据失败：{}", first_line(&out)));
            return "failed";
        }
        Err(e) => {
            details.push(format!("读取 OpenCode 登录凭据失败：{e}"));
            return "failed";
        }
    };
    let targets = parse_opencode_credentials(&listed);
    if targets.is_empty() {
        details.push("OpenCode 没有已保存的登录凭据，无需退出登录".to_string());
        return "none";
    }
    let mut done = 0;
    for (integ, cred) in &targets {
        let argv: Vec<String> = ["auth", "logout", integ.as_str(), cred.as_str()]
            .iter()
            .map(|s| s.to_string())
            .collect();
        match run_capture(bin, &argv, Duration::from_secs(15)) {
            Ok((true, _)) => done += 1,
            Ok((false, out)) => details.push(format!(
                "退出 OpenCode 凭据（{integ}）失败：{}",
                first_line(&out)
            )),
            Err(e) => details.push(format!("退出 OpenCode 凭据（{integ}）失败：{e}")),
        }
    }
    if done > 0 {
        details.push(format!("已退出 OpenCode 保存的 {done} 个登录凭据"));
    }
    if done == targets.len() {
        "done"
    } else if done > 0 {
        "partial"
    } else {
        "failed"
    }
}

fn logout_doubao(bin: &str, exists: bool, details: &mut Vec<String>) -> &'static str {
    if !exists {
        details.push("未找到豆包 CLI 可执行文件，无需退出登录".to_string());
        return "none";
    }
    let argv: Vec<String> = ["auth", "logout"].iter().map(|s| s.to_string()).collect();
    match run_capture(bin, &argv, Duration::from_secs(15)) {
        Ok((true, out)) => {
            let line = first_line(&out);
            details.push(if line.is_empty() {
                "已退出豆包 CLI 登录".to_string()
            } else {
                format!("已退出豆包 CLI 登录（{line}）")
            });
            "done"
        }
        Ok((false, out)) => {
            details.push(format!("退出豆包登录失败：{}", first_line(&out)));
            "failed"
        }
        Err(e) => {
            details.push(format!("退出豆包登录失败：{e}"));
            "failed"
        }
    }
}

fn logout_dsh(details: &mut Vec<String>) -> &'static str {
    let had_user = check::read_user_env("DEEPSEEK_API_KEY").is_some();
    let had_process = std::env::var("DEEPSEEK_API_KEY").is_ok();
    let mut state = "none";
    if had_user {
        match delete_user_env("DEEPSEEK_API_KEY") {
            Ok(()) => {
                details.push("已删除 Windows 用户环境变量 DEEPSEEK_API_KEY".to_string());
                state = "done";
            }
            Err(e) => {
                details.push(format!("删除用户环境变量 DEEPSEEK_API_KEY 失败：{e}"));
                state = "failed";
            }
        }
    }
    if had_process {
        // 运行中的进程仍继承着启动时的旧 Key：清掉，确保重置后本次会话立即失效
        unsafe { std::env::remove_var("DEEPSEEK_API_KEY") };
        if !had_user {
            details.push("已清除当前进程继承的 DEEPSEEK_API_KEY".to_string());
        }
        if state != "failed" {
            state = "done";
        }
    }
    if !had_user && !had_process {
        details.push("未发现 DEEPSEEK_API_KEY，无需退出登录".to_string());
    }
    state
}

/// 退出某个 Agent 的登录 / 清除其登录凭据（不触碰 CoLoop 项目文件、任务与对话历史）
/// 返回状态：done | partial | none | failed | unsupported
pub fn logout(agent: &AgentId) -> (&'static str, Vec<String>) {
    let mut details = vec![];
    let bin = agent.bin();
    let exists = Path::new(&bin).is_file();
    let state = match agent.id() {
        "opencode" => logout_opencode(&bin, exists, &mut details),
        "doubao" => logout_doubao(&bin, exists, &mut details),
        "dsh" => logout_dsh(&mut details),
        "workbuddy" => {
            details.push(
                "WorkBuddy 的登录由 WorkBuddy 客户端管理，CoLoop 不代为退出".to_string(),
            );
            "unsupported"
        }
        _ => {
            details.push("该 ACP CLI 的登录由 CLI 自身管理，CoLoop 不代为退出".to_string());
            "unsupported"
        }
    };
    (state, details)
}

fn reset_note(agent: &AgentId, state: &str) -> &'static str {
    match (agent.id(), state) {
        ("opencode", "done") => {
            "已退出 OpenCode 保存的登录凭据，并清除自检记录、模型缓存与临时工作区；请重新登录后再自检。"
        }
        ("opencode", "none") => {
            "已清除自检记录、模型缓存与临时工作区；OpenCode 当前没有已保存的登录凭据。"
        }
        ("doubao", "done") => {
            "已退出豆包 CLI 登录，并清除自检记录、模型缓存与临时工作区；请重新登录后再自检。"
        }
        ("doubao", "none") => {
            "已清除自检记录、模型缓存与临时工作区；豆包 CLI 当前未处于登录状态。"
        }
        ("dsh", "done") => {
            "已清除 DEEPSEEK_API_KEY（用户环境变量与当前进程），并清除自检记录与模型缓存；请重新填写 API Key 后再自检。"
        }
        ("dsh", "none") => {
            "已清除自检记录与模型缓存；未发现 DEEPSEEK_API_KEY，无需退出登录。"
        }
        ("workbuddy", "unsupported") => {
            "已清除自检记录、模型缓存、临时工作区、自定义 CLI 与受管设置；WorkBuddy 登录由客户端管理，未代为退出。"
        }
        (_, "unsupported") => {
            "已清除自检记录、模型缓存与临时工作区；该 ACP CLI 的登录由 CLI 自身管理，未代为退出。"
        }
        (_, "partial") => {
            "已清除自检记录与缓存；部分登录凭据退出失败，请查看明细。"
        }
        _ => "已清除自检记录、模型缓存、临时工作区与自定义 CLI 路径；退出登录未完成，请查看明细。",
    }
}

/// 彻底重置某个 Agent：先退出登录 / 清除登录凭据，再清理应用侧状态
/// （自检记录、模型缓存、自定义 CLI 配置、应用创建的自检/受管目录）。
/// 不删项目任务、项目文件与对话历史。
pub fn reset(agent: AgentId, root: Option<&Path>) -> ResetReport {
    let (logout_state, logout) = logout(&agent);
    let logged_out = matches!(logout_state, "done" | "partial");
    let mut removed = vec![];
    let data = check::data_dir();

    remove_path(&data.join("checks").join(format!("{}.json", agent.id())), &mut removed);
    remove_path(&data.join("models").join(format!("{}.json", agent.id())), &mut removed);

    if let Err(e) = agent::clear_override(&agent) {
        removed.push(format!("(清除自定义路径失败：{e})"));
    }

    // 自检工作区：应用数据目录与项目 worktrees 下本 Agent 的临时目录
    let prefix = format!("{}-", agent.id());
    let mut check_roots: Vec<PathBuf> = vec![data.join("_check")];
    if let Some(r) = root {
        if !r.as_os_str().is_empty() {
            let repo = crate::gitops::isolation_root(r);
            check_roots.push(repo.join("_check"));
        }
    }
    for croot in check_roots {
        if let Ok(rd) = std::fs::read_dir(&croot) {
            for ent in rd.flatten() {
                let name = ent.file_name().to_string_lossy().to_string();
                if name.starts_with(&prefix) {
                    remove_path(&ent.path(), &mut removed);
                }
            }
        }
    }

    // WorkBuddy 的受管设置（应用写入的 .codebuddy 配置，会在下次派发时自动重建）
    if agent.id() == "workbuddy" {
        remove_path(&data.join("_managed").join(".codebuddy"), &mut removed);
        remove_path(&data.join("managed").join(".codebuddy"), &mut removed);
        if let Some(r) = root {
            if !r.as_os_str().is_empty() {
                remove_path(
                    &crate::gitops::isolation_root(r).join("_managed").join(".codebuddy"),
                    &mut removed,
                );
            }
        }
    }

    ResetReport {
        agent: agent.id().to_string(),
        display: agent.display().to_string(),
        removed,
        logged_out,
        logout_state: logout_state.to_string(),
        logout,
        note: reset_note(&agent, logout_state).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_doubao_desktop_conflict() {
        let d = "error=Some(\"Error { code: -32603: Internal error, message: \\\"\\\\\\\"invalid argument\\\\\\\"\\\" }\")";
        assert_eq!(classify_failure(&AgentId::Doubao, d, true), "desktop_conflict");
        assert_eq!(classify_failure(&AgentId::Doubao, d, false), "cli_internal");
    }

    #[test]
    fn classifies_auth_timeout_missing() {
        assert_eq!(classify_failure(&AgentId::OpenCode, "Error -32000: 未登录", false), "auth");
        assert_eq!(classify_failure(&AgentId::Dsh, "handshake timeout", false), "timeout");
        assert_eq!(classify_failure(&AgentId::OpenCode, "os error 2", false), "missing_bin");
        assert_eq!(classify_failure(&AgentId::WorkBuddy, "some failure", false), "check_failed");
    }

    #[test]
    fn diagnosis_prefers_missing_binary() {
        let (p, _, _, sug) = diagnosis(&AgentId::OpenCode, false, "failed", None, false);
        assert_eq!(p, "not_installed");
        assert!(sug.is_some());
    }

    #[test]
    fn parses_opencode_credential_connections_only() {
        let sample = r#"[
          {"id":"deepseek","name":"DeepSeek","connections":[
            {"type":"credential","id":"cred_1","label":"DeepSeek","method":"key"},
            {"type":"env","name":"DEEPSEEK_API_KEY"}
          ]},
          {"id":"opencode","name":"OpenCode","connections":[
            {"type":"credential","id":"cred_2","label":"Personal","method":"oauth"}
          ]}
        ]"#;
        let creds = parse_opencode_credentials(sample);
        assert_eq!(
            creds,
            vec![
                ("deepseek".to_string(), "cred_1".to_string()),
                ("opencode".to_string(), "cred_2".to_string()),
            ]
        );
        assert!(parse_opencode_credentials("[]").is_empty());
        assert!(parse_opencode_credentials("not json").is_empty());
        assert!(parse_opencode_credentials("[{\"id\":\"x\",\"connections\":[{\"type\":\"env\"}]}]").is_empty());
    }

    #[test]
    fn tasklist_parser_only_matches_real_csv_rows() {
        let none = "信息: 没有运行的任务匹配指定标准。\r\n";
        assert!(!tasklist_has_process(none, "Doubao.exe"));
        let one = "\"Doubao.exe\",\"4321\",\"Console\",\"1\",\"120,000 K\"\r\n";
        assert!(tasklist_has_process(one, "Doubao.exe"));
        assert!(tasklist_has_process(one, "doubao.EXE"));
        assert!(!tasklist_has_process(one, "Doubao.exe.bak"));
        let many = "\"node.exe\",\"10\",\"Console\",\"1\",\"1 K\"\r\n\"DoubaoHelper.exe\",\"20\",\"Console\",\"1\",\"1 K\"\r\n";
        assert!(!tasklist_has_process(many, "Doubao.exe"));
        assert!(tasklist_has_process(many, "node.exe"));
    }

    #[test]
    fn parses_process_json_single_and_array() {
        let single = r#"{"Name":"Doubao.exe","ProcessId":42,"CommandLine":"D:\\Doubao\\Doubao.exe"}"#;
        let list = parse_process_json(single).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].pid, 42);
        assert_eq!(list[0].name, "Doubao.exe");

        let arr = r#"[{"Name":"node.exe","ProcessId":7,"CommandLine":null},{"Name":"x","ProcessId":0,"CommandLine":""}]"#;
        let list = parse_process_json(arr).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].command_line, "");
        assert!(parse_process_json(" ").unwrap().is_empty());
    }

    #[test]
    fn process_matching_covers_all_agents() {
        assert!(process_matches_agent(
            &AgentId::OpenCode,
            "opencode-cli.exe",
            ""
        ));
        assert!(process_matches_agent(
            &AgentId::OpenCode,
            "node.exe",
            "C:/tools/opencode.cmd"
        ));
        assert!(!process_matches_agent(
            &AgentId::OpenCode,
            "node.exe",
            "C:/tools/other.cmd"
        ));

        assert!(process_matches_agent(
            &AgentId::WorkBuddy,
            "node.exe",
            "node D:/workbuddycli/node_modules/@tencent-ai/codebuddy-code/bin/codebuddy-acp-server"
        ));
        assert!(process_matches_agent(&AgentId::WorkBuddy, "WorkBuddy.exe", ""));
        assert!(!process_matches_agent(&AgentId::WorkBuddy, "node.exe", "vite"));

        assert!(process_matches_agent(
            &AgentId::Dsh,
            "cmd.exe",
            "cmd /c D:\\DSH\\resources\\runtime\\cli\\bin\\dsh.cmd --profile acp"
        ));
        assert!(process_matches_agent(&AgentId::Dsh, "dsh.exe", ""));
        assert!(!process_matches_agent(&AgentId::Dsh, "cmd.exe", "npm test"));

        assert!(process_matches_agent(&AgentId::Doubao, "Doubao.exe", ""));
        assert!(process_matches_agent(
            &AgentId::Doubao,
            "node.exe",
            "node D:/doubao-cli/node_modules/.bin/doubao.cmd acp serve"
        ));
        assert!(!process_matches_agent(&AgentId::Doubao, "node.exe", "vite"));
    }

    #[test]
    fn reset_note_covers_each_agent() {
        assert!(reset_note(&AgentId::OpenCode, "done").contains("退出 OpenCode"));
        assert!(reset_note(&AgentId::Doubao, "done").contains("退出豆包"));
        assert!(reset_note(&AgentId::Dsh, "done").contains("DEEPSEEK_API_KEY"));
        assert!(reset_note(&AgentId::WorkBuddy, "unsupported").contains("未代为退出"));
        assert!(reset_note(&AgentId::Doubao, "none").contains("未处于登录状态"));
        assert!(reset_note(&AgentId::OpenCode, "failed").contains("退出登录未完成"));
    }
}
