use super::types::{InstallReport, InstallSpec};
use crate::agent::{self, AgentId};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

const INSTALL_TIMEOUT: Duration = Duration::from_secs(300);
const MAX_OUTPUT_CHARS: usize = 2000;

#[derive(Debug, Clone, Copy)]
enum InstallKind {
    Pnpm {
        pkg: &'static str,
        bins: &'static [&'static str],
    },
    Ps1Script {
        url: &'static str,
        supports_dir: bool,
        bins: &'static [&'static str],
    },
    Winget {
        id: &'static str,
        bins: &'static [&'static str],
    },
}

#[derive(Debug, Clone, Copy)]
struct InstallEntry {
    kind: InstallKind,
    command: &'static str,
    hint: &'static str,
}

fn install_entry(agent: &AgentId) -> Option<InstallEntry> {
    match agent.id() {
        "opencode" => Some(InstallEntry {
            kind: InstallKind::Pnpm {
                pkg: "@opencode/cli",
                bins: &["opencode.cmd", "opencode.exe", "opencode"],
            },
            command: "pnpm add -g @opencode/cli",
            hint: "通过 pnpm 全局安装 OpenCode CLI；可指定自定义 PNPM_HOME 目录",
        }),
        "workbuddy" => Some(InstallEntry {
            kind: InstallKind::Pnpm {
                pkg: "@tencent-ai/codebuddy-code",
                bins: &[
                    "codebuddy-acp-server.cmd",
                    "codebuddy-acp-server",
                    "codebuddy.cmd",
                ],
            },
            command: "pnpm add -g @tencent-ai/codebuddy-code",
            hint: "通过 pnpm 全局安装 WorkBuddy Code CLI；可指定自定义 PNPM_HOME 目录",
        }),
        "doubao" => Some(InstallEntry {
            kind: InstallKind::Pnpm {
                pkg: "@bytedance/doubao-cli",
                bins: &["doubao.cmd", "doubao.exe", "doubao"],
            },
            command: "pnpm add -g @bytedance/doubao-cli",
            hint: "通过 pnpm 全局安装豆包 CLI；可指定自定义 PNPM_HOME 目录",
        }),
        "claude-agent" => Some(InstallEntry {
            kind: InstallKind::Pnpm {
                pkg: "@agentclientprotocol/claude-agent-acp",
                bins: &["claude-agent-acp.cmd", "claude-agent-acp"],
            },
            command: "pnpm add -g @agentclientprotocol/claude-agent-acp",
            hint: "通过 pnpm 全局安装 Claude Agent ACP 适配器；可指定自定义 PNPM_HOME 目录",
        }),
        "codex" => Some(InstallEntry {
            kind: InstallKind::Pnpm {
                pkg: "@agentclientprotocol/codex-acp",
                bins: &["codex-acp.cmd", "codex-acp"],
            },
            command: "pnpm add -g @agentclientprotocol/codex-acp",
            hint: "通过 pnpm 全局安装 Codex ACP 适配器；可指定自定义 PNPM_HOME 目录",
        }),
        "copilot" => Some(InstallEntry {
            kind: InstallKind::Pnpm {
                pkg: "@github/copilot",
                bins: &["copilot.cmd", "copilot.exe", "copilot"],
            },
            command: "pnpm add -g @github/copilot",
            hint: "通过 pnpm 全局安装 GitHub Copilot CLI；可指定自定义 PNPM_HOME 目录",
        }),
        "qwen-code" => Some(InstallEntry {
            kind: InstallKind::Pnpm {
                pkg: "@qwen-code/qwen-code",
                bins: &["qwen.cmd", "qwen.exe", "qwen"],
            },
            command: "pnpm add -g @qwen-code/qwen-code",
            hint: "通过 pnpm 全局安装 Qwen Code CLI；可指定自定义 PNPM_HOME 目录",
        }),
        "kimi" => Some(InstallEntry {
            kind: InstallKind::Pnpm {
                pkg: "@moonshot-ai/kimi-code",
                bins: &["kimi.cmd", "kimi.exe", "kimi"],
            },
            command: "pnpm add -g @moonshot-ai/kimi-code",
            hint: "通过 pnpm 全局安装 Kimi Code CLI；可指定自定义 PNPM_HOME 目录",
        }),
        "glm" => Some(InstallEntry {
            kind: InstallKind::Pnpm {
                pkg: "glm-acp-agent",
                bins: &["glm-acp-agent.cmd", "glm-acp-agent.exe", "glm-acp-agent"],
            },
            command: "pnpm add -g glm-acp-agent",
            hint: "通过 pnpm 全局安装 GLM Agent；可指定自定义 PNPM_HOME 目录",
        }),
        "minimax-code" => Some(InstallEntry {
            kind: InstallKind::Pnpm {
                pkg: "@minimax-ai/code",
                bins: &["minimax-code.cmd", "minimax.cmd", "minimax-code", "minimax"],
            },
            command: "pnpm add -g @minimax-ai/code",
            hint: "通过 pnpm 全局安装 MiniMax Code CLI；可指定自定义 PNPM_HOME 目录",
        }),
        "cline" => Some(InstallEntry {
            kind: InstallKind::Pnpm {
                pkg: "cline",
                bins: &["cline.cmd", "cline.exe", "cline"],
            },
            command: "pnpm add -g cline",
            hint: "通过 pnpm 全局安装 Cline CLI；可指定自定义 PNPM_HOME 目录",
        }),
        "kilo" => Some(InstallEntry {
            kind: InstallKind::Pnpm {
                pkg: "@kilocode/cli",
                bins: &["kilo.cmd", "kilo.exe", "kilo"],
            },
            command: "pnpm add -g @kilocode/cli",
            hint: "通过 pnpm 全局安装 Kilo CLI；可指定自定义 PNPM_HOME 目录",
        }),
        "auggie" => Some(InstallEntry {
            kind: InstallKind::Pnpm {
                pkg: "@augmentcode/auggie",
                bins: &["auggie.cmd", "auggie.exe", "auggie"],
            },
            command: "pnpm add -g @augmentcode/auggie",
            hint: "通过 pnpm 全局安装 Auggie CLI；可指定自定义 PNPM_HOME 目录",
        }),
        "junie" => Some(InstallEntry {
            kind: InstallKind::Pnpm {
                pkg: "@jetbrains/junie",
                bins: &["junie.cmd", "junie.exe", "junie"],
            },
            command: "pnpm add -g @jetbrains/junie",
            hint: "通过 pnpm 全局安装 Junie CLI；可指定自定义 PNPM_HOME 目录",
        }),
        "qoder" => Some(InstallEntry {
            kind: InstallKind::Pnpm {
                pkg: "@qoder-ai/qodercli",
                bins: &["qoder.cmd", "qoder.exe", "qoder"],
            },
            command: "pnpm add -g @qoder-ai/qodercli",
            hint: "通过 pnpm 全局安装 Qoder CLI；可指定自定义 PNPM_HOME 目录",
        }),
        "antigravity" => Some(InstallEntry {
            kind: InstallKind::Ps1Script {
                url: "https://antigravity.google/cli/install.ps1",
                supports_dir: true,
                bins: &["agy.exe", "agy.cmd", "agy"],
            },
            command: "https://antigravity.google/cli/install.ps1",
            hint: "通过官方脚本安装 Antigravity CLI（agy.exe）；可指定自定义安装目录（如 D:\\agy\\bin）",
        }),
        "cursor" => Some(InstallEntry {
            kind: InstallKind::Ps1Script {
                url: "https://cursor.com/install?win32=true",
                supports_dir: false,
                bins: &["cursor-agent.exe", "cursor-agent.cmd", "cursor-agent"],
            },
            command: "https://cursor.com/install?win32=true",
            hint: "通过 Cursor 官方脚本安装 cursor-agent（安装至官方默认目录）",
        }),
        "goose" => Some(InstallEntry {
            kind: InstallKind::Winget {
                id: "block.goose",
                bins: &["goose.exe", "goose.cmd", "goose"],
            },
            command: "winget install --id block.goose -e",
            hint: "通过 WinGet 安装 Goose CLI（block.goose）",
        }),
        _ => None,
    }
}

/// 白名单化的内置 CLI 安装元信息；无官方统一可靠安装方式的 Agent 返回 None。
pub fn install_spec(agent: &AgentId) -> Option<InstallSpec> {
    let entry = install_entry(agent)?;
    let (method, supports_dir) = match entry.kind {
        InstallKind::Pnpm { .. } => ("pnpm", true),
        InstallKind::Ps1Script { supports_dir, .. } => ("script", supports_dir),
        InstallKind::Winget { .. } => ("winget", false),
    };
    Some(InstallSpec {
        method,
        command: entry.command,
        hint: entry.hint,
        supports_dir,
    })
}

/// 规范化并校验可选安装目录：必须是绝对路径，禁止空字符串以外的相对路径。
pub(super) fn validate_target_dir(raw: Option<&Path>) -> Result<Option<PathBuf>, String> {
    let Some(p) = raw else {
        return Ok(None);
    };
    let s = p.to_string_lossy().trim().to_string();
    if s.is_empty() {
        return Ok(None);
    }
    let clean = PathBuf::from(&s);
    if !clean.is_absolute() {
        return Err(format!("安装目录必须是绝对路径：{s}"));
    }
    Ok(Some(clean))
}

fn truncate_output(text: &str) -> String {
    let trimmed = text.trim();
    let count = trimmed.chars().count();
    if count <= MAX_OUTPUT_CHARS {
        trimmed.to_string()
    } else {
        let head: String = trimmed.chars().take(MAX_OUTPUT_CHARS).collect();
        format!("{head}\n…（输出已截断，共 {count} 字符）")
    }
}

fn resolve_pnpm_home(target_dir: Option<&Path>) -> PathBuf {
    if let Some(dir) = target_dir {
        return dir.to_path_buf();
    }
    if let Some(home) = std::env::var_os("PNPM_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(home);
    }
    if cfg!(windows)
        && let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())
    {
        return PathBuf::from(local).join("pnpm");
    }
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(".local/share/pnpm")
}

/// 构造 pnpm 全局安装环境变量：设置 PNPM_HOME，并将 `<home>/bin` 与 `<home>` 置于 PATH 前端。
pub(super) fn build_pnpm_env(
    pnpm_home: &Path,
    existing_path: Option<&str>,
) -> Vec<(String, String)> {
    let sep = if cfg!(windows) { ";" } else { ":" };
    let bin_dir = pnpm_home.join("bin");
    let mut parts = vec![
        bin_dir.to_string_lossy().to_string(),
        pnpm_home.to_string_lossy().to_string(),
    ];
    if let Some(cur) = existing_path
        && !cur.is_empty()
    {
        parts.push(cur.to_string());
    }
    vec![
        (
            "PNPM_HOME".to_string(),
            pnpm_home.to_string_lossy().to_string(),
        ),
        ("PATH".to_string(), parts.join(sep)),
    ]
}

/// 在 PNPM_HOME 中查找已安装可执行文件：优先 `<home>/bin`（pnpm 11），其次 `<home>`（pnpm 9/10）。
pub(super) fn pick_bin_in_pnpm_home(pnpm_home: &Path, bins: &[&str]) -> Option<PathBuf> {
    let bin_dir = pnpm_home.join("bin");
    for dir in [bin_dir.as_path(), pnpm_home] {
        for name in bins {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn pick_bin_in_dir(dir: &Path, bins: &[&str]) -> Option<PathBuf> {
    for name in bins {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// 运行长输出命令并避免管道阻塞（stdout/stderr 各自用独立线程排空），支持超时终止。
fn run_install_capture(
    bin: &str,
    args: &[String],
    extra_env: &[(String, String)],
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
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().map_err(|e| format!("启动安装命令失败：{e}"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = stdout {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = stderr {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    return Err("安装超时，请检查网络或手动在终端安装".to_string());
                }
                std::thread::sleep(Duration::from_millis(80));
            }
            Err(e) => {
                let _ = out_handle.join();
                let _ = err_handle.join();
                return Err(format!("等待安装进程失败：{e}"));
            }
        }
    };
    let out_bytes = out_handle.join().unwrap_or_default();
    let err_bytes = err_handle.join().unwrap_or_default();
    let mut text = String::from_utf8_lossy(&out_bytes).to_string();
    let err = String::from_utf8_lossy(&err_bytes).to_string();
    if text.trim().is_empty() {
        text = err;
    } else if !err.trim().is_empty() {
        text.push('\n');
        text.push_str(&err);
    }
    Ok((status.success(), truncate_output(&text)))
}

fn install_pnpm(
    agent: &AgentId,
    pkg: &str,
    bins: &[&str],
    target_dir: Option<&Path>,
) -> Result<InstallReport, String> {
    let display = agent.display();
    let pnpm_bin = if cfg!(windows) { "pnpm.cmd" } else { "pnpm" };
    let pnpm_home = resolve_pnpm_home(target_dir);
    std::fs::create_dir_all(pnpm_home.join("bin"))
        .map_err(|e| format!("创建安装目录失败（{}）：{e}", pnpm_home.display()))?;

    let existing_path = std::env::var("PATH").ok();
    let env = build_pnpm_env(&pnpm_home, existing_path.as_deref());
    let args = vec!["add".to_string(), "-g".to_string(), pkg.to_string()];
    let cmd_summary = if let Some(dir) = target_dir {
        format!("PNPM_HOME=\"{}\" pnpm add -g {pkg}", dir.display())
    } else {
        format!("pnpm add -g {pkg}")
    };

    let (ok, output) = run_install_capture(pnpm_bin, &args, &env, INSTALL_TIMEOUT)?;
    let mut installed_path: Option<String> = None;
    if ok {
        if let Some(p) = pick_bin_in_pnpm_home(&pnpm_home, bins) {
            let ps = p.to_string_lossy().to_string();
            if target_dir.is_some() || agent.discover_bin().is_none() {
                let _ = agent::set_override(agent, Some(ps.clone()), None);
            }
            installed_path = Some(ps);
        } else if let Some(found) = agent.discover_bin() {
            installed_path = Some(found);
        }
    }

    let note = if ok {
        match &installed_path {
            Some(p) => format!("已安装 {display}：{p}"),
            None => {
                "已执行安装命令，但尚未自动定位到可执行文件；请刷新检测或手动指定路径".to_string()
            }
        }
    } else {
        format!("安装 {display} 失败，请查看输出或手动在终端执行：{cmd_summary}")
    };

    Ok(InstallReport {
        agent: agent.id().to_string(),
        display,
        ok,
        installed_path,
        method: "pnpm".to_string(),
        command: cmd_summary,
        output,
        note,
    })
}

#[cfg(windows)]
fn install_ps1_script(
    agent: &AgentId,
    url: &str,
    supports_dir: bool,
    bins: &[&str],
    target_dir: Option<&Path>,
) -> Result<InstallReport, String> {
    let display = agent.display();
    if supports_dir && let Some(dir) = target_dir {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("创建安装目录失败（{}）：{e}", dir.display()))?;
    }
    let tmp_script = std::env::temp_dir().join(format!(
        "coloop-{}-install-{}.ps1",
        agent.id(),
        std::process::id()
    ));
    let dl_cmd = format!(
        "Invoke-WebRequest -Uri '{}' -UseBasicParsing -OutFile '{}'",
        url.replace('\'', "''"),
        tmp_script.to_string_lossy().replace('\'', "''")
    );
    let dl_args = vec![
        "-NoProfile".to_string(),
        "-NonInteractive".to_string(),
        "-Command".to_string(),
        dl_cmd,
    ];
    let (dl_ok, dl_out) =
        run_install_capture("powershell", &dl_args, &[], Duration::from_secs(60))?;
    if !dl_ok {
        let _ = std::fs::remove_file(&tmp_script);
        return Ok(InstallReport {
            agent: agent.id().to_string(),
            display,
            ok: false,
            installed_path: None,
            method: "script".to_string(),
            command: url.to_string(),
            output: dl_out,
            note: "下载官方安装脚本失败，请检查网络或代理设置".to_string(),
        });
    }

    let mut run_args = vec![
        "-NoProfile".to_string(),
        "-NonInteractive".to_string(),
        "-ExecutionPolicy".to_string(),
        "Bypass".to_string(),
        "-File".to_string(),
        tmp_script.to_string_lossy().to_string(),
    ];
    let cmd_summary = if supports_dir && let Some(dir) = target_dir {
        run_args.push("--dir".to_string());
        run_args.push(dir.to_string_lossy().to_string());
        format!("{url} --dir \"{}\"", dir.display())
    } else {
        url.to_string()
    };

    let res = run_install_capture("powershell", &run_args, &[], INSTALL_TIMEOUT);
    let _ = std::fs::remove_file(&tmp_script);
    let (ok, output) = res?;

    let mut installed_path: Option<String> = None;
    if ok {
        if let Some(dir) = target_dir
            && let Some(p) = pick_bin_in_dir(dir, bins)
        {
            let ps = p.to_string_lossy().to_string();
            let _ = agent::set_override(agent, Some(ps.clone()), None);
            installed_path = Some(ps);
        } else if let Some(found) = agent.discover_bin() {
            installed_path = Some(found);
        }
    }

    let note = if ok {
        match &installed_path {
            Some(p) => format!("已安装 {display}：{p}"),
            None => "安装脚本已执行，但尚未定位到可执行文件；请刷新检测或手动指定路径".to_string(),
        }
    } else {
        format!("安装 {display} 失败，请查看输出或手动运行官方脚本")
    };

    Ok(InstallReport {
        agent: agent.id().to_string(),
        display,
        ok,
        installed_path,
        method: "script".to_string(),
        command: cmd_summary,
        output,
        note,
    })
}

#[cfg(not(windows))]
fn install_ps1_script(
    agent: &AgentId,
    url: &str,
    _supports_dir: bool,
    _bins: &[&str],
    _target_dir: Option<&Path>,
) -> Result<InstallReport, String> {
    Ok(InstallReport {
        agent: agent.id().to_string(),
        display: agent.display(),
        ok: false,
        installed_path: None,
        method: "unsupported".to_string(),
        command: url.to_string(),
        output: String::new(),
        note: format!(
            "当前系统暂不支持在向导内自动安装 {}，请按官方文档安装后手动指定路径",
            agent.display()
        ),
    })
}

#[cfg(windows)]
fn install_winget(agent: &AgentId, id: &str, _bins: &[&str]) -> Result<InstallReport, String> {
    let display = agent.display();
    let args = vec![
        "install".to_string(),
        "--id".to_string(),
        id.to_string(),
        "-e".to_string(),
        "--accept-source-agreements".to_string(),
        "--accept-package-agreements".to_string(),
    ];
    let cmd_summary = format!("winget install --id {id} -e");
    let (ok, output) = run_install_capture("winget", &args, &[], INSTALL_TIMEOUT)?;
    let installed_path = if ok { agent.discover_bin() } else { None };
    let note = if ok {
        match &installed_path {
            Some(p) => format!("已安装 {display}：{p}"),
            None => "WinGet 安装命令已执行，但尚未自动定位到可执行文件；请重启终端或刷新检测"
                .to_string(),
        }
    } else {
        format!("安装 {display} 失败，请查看输出或手动执行：{cmd_summary}")
    };
    Ok(InstallReport {
        agent: agent.id().to_string(),
        display,
        ok,
        installed_path,
        method: "winget".to_string(),
        command: cmd_summary,
        output,
        note,
    })
}

#[cfg(not(windows))]
fn install_winget(agent: &AgentId, id: &str, _bins: &[&str]) -> Result<InstallReport, String> {
    Ok(InstallReport {
        agent: agent.id().to_string(),
        display: agent.display(),
        ok: false,
        installed_path: None,
        method: "unsupported".to_string(),
        command: format!("winget install --id {id} -e"),
        output: String::new(),
        note: format!(
            "当前系统不支持 WinGet 安装 {}，请按官方文档安装后手动指定路径",
            agent.display()
        ),
    })
}

/// 在白名单范围内一键安装 CLI，并可选安装到自定义绝对目录（仅对支持的安装方式开放）。
pub fn install(agent: AgentId, target_dir: Option<&Path>) -> Result<InstallReport, String> {
    let dir = validate_target_dir(target_dir)?;
    let Some(entry) = install_entry(&agent) else {
        return Ok(InstallReport {
            agent: agent.id().to_string(),
            display: agent.display(),
            ok: false,
            installed_path: None,
            method: "unsupported".to_string(),
            command: String::new(),
            output: String::new(),
            note: format!(
                "{} 暂不支持在配置向导内自动安装，请手动安装后点击「指定 CLI」",
                agent.display()
            ),
        });
    };
    let supports_dir = match entry.kind {
        InstallKind::Pnpm { .. } => true,
        InstallKind::Ps1Script { supports_dir, .. } => supports_dir,
        InstallKind::Winget { .. } => false,
    };
    if !supports_dir && dir.is_some() {
        return Err(format!(
            "{} 的官方安装方式不支持自定义目录，请留空后重试",
            agent.display()
        ));
    }
    match entry.kind {
        InstallKind::Pnpm { pkg, bins } => install_pnpm(&agent, pkg, bins, dir.as_deref()),
        InstallKind::Ps1Script {
            url,
            supports_dir,
            bins,
        } => install_ps1_script(&agent, url, supports_dir, bins, dir.as_deref()),
        InstallKind::Winget { id, bins } => install_winget(&agent, id, bins),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_spec_covers_supported_agents_without_npm() {
        let supported = [
            "opencode",
            "workbuddy",
            "doubao",
            "claude-agent",
            "codex",
            "copilot",
            "qwen-code",
            "kimi",
            "glm",
            "minimax-code",
            "cline",
            "kilo",
            "auggie",
            "junie",
            "qoder",
            "antigravity",
            "cursor",
            "goose",
        ];
        for id in supported {
            let a = AgentId::parse(id).expect(id);
            let spec = install_spec(&a).unwrap_or_else(|| panic!("{id} should have install_spec"));
            assert_ne!(spec.method, "npm", "{id} must not use npm");
            assert!(
                !spec
                    .command
                    .split_whitespace()
                    .any(|t| t == "npm" || t == "npx"),
                "{id} command must not use npm: {}",
                spec.command
            );
        }
        for a in AgentId::all() {
            if let Some(spec) = install_spec(&a) {
                assert_ne!(spec.method, "npm");
                assert!(
                    !spec
                        .command
                        .split_whitespace()
                        .any(|t| t == "npm" || t == "npx")
                );
            }
        }
        for unsupported in ["dsh", "kiro", "amp"] {
            let a = AgentId::parse(unsupported).expect(unsupported);
            assert!(
                install_spec(&a).is_none(),
                "{unsupported} should stay unsupported"
            );
        }
    }

    #[test]
    fn build_pnpm_env_prepends_bin_and_home_to_path() {
        let home = Path::new(r"D:\pnpm-home");
        let env = build_pnpm_env(home, Some(r"C:\Windows\System32"));
        let map: std::collections::BTreeMap<_, _> = env.into_iter().collect();
        assert_eq!(
            map.get("PNPM_HOME").map(String::as_str),
            Some(r"D:\pnpm-home")
        );
        let sep = if cfg!(windows) { ";" } else { ":" };
        let expected_prefix = format!("{}{sep}{}", home.join("bin").display(), home.display());
        assert!(
            map["PATH"].starts_with(&expected_prefix),
            "PATH={}",
            map["PATH"]
        );
        assert!(map["PATH"].ends_with(r"C:\Windows\System32"));
    }

    #[test]
    fn pick_bin_in_pnpm_home_supports_v11_bin_and_root() {
        let base = std::env::temp_dir().join(format!("coloop-pnpm-pick-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root_bin = base.join("qwen.cmd");
        std::fs::create_dir_all(base.join("bin")).unwrap();
        std::fs::write(&root_bin, "fake").unwrap();
        assert_eq!(
            pick_bin_in_pnpm_home(&base, &["qwen.cmd", "qwen"]),
            Some(root_bin)
        );
        let v11_bin = base.join("bin/qwen.cmd");
        std::fs::write(&v11_bin, "fake").unwrap();
        assert_eq!(
            pick_bin_in_pnpm_home(&base, &["qwen.cmd", "qwen"]),
            Some(v11_bin)
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn reject_custom_dir_when_unsupported() {
        let abs = if cfg!(windows) {
            Path::new(r"D:\custom-dir")
        } else {
            Path::new("/tmp/custom-dir")
        };
        assert!(install(AgentId::Generic("cursor".into()), Some(abs)).is_err());
        assert!(install(AgentId::Generic("goose".into()), Some(abs)).is_err());
    }

    #[test]
    fn validate_target_dir_rejects_relative_paths() {
        assert_eq!(validate_target_dir(None).unwrap(), None);
        assert_eq!(validate_target_dir(Some(Path::new("  "))).unwrap(), None);
        assert!(validate_target_dir(Some(Path::new("relative/dir"))).is_err());
        #[cfg(windows)]
        {
            assert_eq!(
                validate_target_dir(Some(Path::new(r"D:\qwen-cli"))).unwrap(),
                Some(PathBuf::from(r"D:\qwen-cli"))
            );
        }
    }

    #[test]
    fn unsupported_agent_returns_clean_report() {
        let rep = install(AgentId::Dsh, None).unwrap();
        assert!(!rep.ok);
        assert_eq!(rep.method, "unsupported");
        assert!(rep.note.contains("暂不支持"));
    }

    #[test]
    fn truncate_output_limits_length() {
        let long = "a".repeat(MAX_OUTPUT_CHARS + 50);
        let out = truncate_output(&long);
        assert!(out.contains("输出已截断"));
        assert!(out.chars().count() < long.chars().count());
    }
}
