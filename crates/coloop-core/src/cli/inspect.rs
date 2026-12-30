use super::probe::{first_line, process_running, quote_bin, run_capture};
use super::types::CliStatus;
use crate::agent::{self, AgentId};
use crate::check::{self, AgentCheck, CHECK_TTL_DAYS, load_check_record, record_expired};
use crate::models;
use std::path::Path;
use std::time::Duration;
fn sanitize_version_error(out: &str) -> String {
    let lower = out.to_ascii_lowercase();
    if lower.contains("cannot find module")
        || lower.contains("module_not_found")
        || lower.contains("node:internal/")
    {
        return "启动脚本缺失或无法执行".to_string();
    }
    let msg = first_line(out);
    if msg.is_empty() {
        "版本查询失败".to_string()
    } else {
        msg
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
            let msg = sanitize_version_error(&out);
            (None, Some(msg))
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
            match run_capture(
                bin,
                &["auth".into(), "status".into()],
                Duration::from_secs(8),
            ) {
                Ok((success, out)) => {
                    let lower = out.to_lowercase();
                    let bad = [
                        "未登录",
                        "请先登录",
                        "登录已过期",
                        "login required",
                        "not logged",
                        "unauthorized",
                    ]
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
                            (
                                "ok".into(),
                                "已登录，会话验证通过".into(),
                                None,
                                None,
                                warnings,
                            )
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
                (
                    "ok".into(),
                    "已配置 DEEPSEEK_API_KEY".into(),
                    None,
                    None,
                    vec![],
                )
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
    if [
        "-32000",
        "未登录",
        "登录已过期",
        "unauthorized",
        "authentication",
        "login required",
        "401",
    ]
    .iter()
    .any(|m| d.contains(m))
    {
        return "auth";
    }
    if d.contains("timeout") || d.contains("timed out") || d.contains("超时") {
        return "timeout";
    }
    if d.contains("not found") || d.contains("os error 2") || d.contains("不是内部或外部命令")
    {
        return "missing_bin";
    }
    "check_failed"
}

pub(super) fn diagnosis(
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
            match classify_failure(agent, &detail, desktop_running) {
                "desktop_conflict" => (
                    "desktop_conflict".into(),
                    "豆包桌面端正在运行".into(),
                    "桌面端与豆包 CLI 共用本地任务运行时，导致 CLI 会话启动失败".into(),
                    Some(
                        "退出豆包桌面端（托盘退出，确认任务管理器没有 Doubao.exe）后重新自检"
                            .into(),
                    ),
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
                        Some(h) => format!("CLI 返回内部参数错误（-32603）；{}", h),
                        None => {
                            "CLI 返回内部参数错误（-32603），通常与桌面端冲突或本地运行时状态有关"
                                .into()
                        }
                    };
                    let suggestion = storage_hint.unwrap_or_else(|| {
                        "先退出豆包桌面端并重新自检；仍失败则点击「重置 CLI」后重试".into()
                    });
                    (
                        "cli_internal".into(),
                        "豆包 CLI 无法启动任务".into(),
                        detail,
                        Some(suggestion),
                    )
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
                    Some(
                        "先点「刷新状态」重试；仍失败可「重置 CLI」，必要时重新安装或重新登录"
                            .into(),
                    ),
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
    let custom_bin = agent::override_of(agent).and_then(|o| o.bin).is_some();
    let exists = agent.exists_for(&bin, &args);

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
        inspect_auth(agent, &bin, desktop_running)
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

    let (mut problem, mut problem_title, mut problem_detail, mut suggestion) =
        diagnosis(agent, exists, &check_state, check.as_ref(), desktop_running);
    if agent.id() == "workbuddy" && !exists && Path::new(&bin).is_file() {
        problem = "not_installed".into();
        problem_title = "缺少 WorkBuddy ACP 启动脚本".into();
        problem_detail = "已找到内置 Node 运行时，但未找到 codebuddy-acp-server 启动脚本".into();
        suggestion = Some(
            "安装 @tencent-ai/codebuddy-code 后点击「刷新」，或点击「指定 CLI」配置可执行文件与脚本参数"
                .into(),
        );
    }
    if auth_state == "missing" && problem == "ok" {
        warnings.push(auth_detail.clone());
    }
    if expired && check_state == "failed" {
        // 失败优先，过期信息仍在 checked_at 中展示
    }

    let (model, model_note) = match models::load_cached_model(agent.clone()) {
        Some(m) => (
            m.effective
                .clone()
                .or_else(|| if m.ok { m.model.clone() } else { None }),
            if m.ok { None } else { Some(m.note.clone()) },
        ),
        None => (models::effective_model(agent.clone()), None),
    };

    let inst = super::install::install_spec(agent);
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
        can_install: inst.is_some(),
        install_supports_dir: inst.is_some_and(|i| i.supports_dir),
        install_command: inst.map(|i| i.command.to_string()),
        install_hint: inst.map(|i| i.hint.to_string()),
    }
}

/// 有界并发执行，结果顺序与输入严格一致。
pub(super) fn run_bounded_parallel<T, R, F>(items: Vec<T>, max_workers: usize, f: F) -> Vec<R>
where
    T: Send + Sync,
    R: Send,
    F: Fn(&T) -> R + Sync,
{
    if items.len() <= 1 || max_workers <= 1 {
        return items.iter().map(f).collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let slots: Vec<std::sync::Mutex<Option<R>>> = (0..items.len())
        .map(|_| std::sync::Mutex::new(None))
        .collect();
    let workers = items.len().min(max_workers);
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                loop {
                    let idx = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if idx >= items.len() {
                        break;
                    }
                    let res = f(&items[idx]);
                    *slots[idx].lock().unwrap() = Some(res);
                }
            });
        }
    });
    slots
        .into_iter()
        .map(|slot| slot.into_inner().unwrap().expect("slot populated"))
        .collect()
}

pub fn inspect_all() -> Vec<CliStatus> {
    run_bounded_parallel(AgentId::all(), 8, |a| inspect(a.clone()))
}
