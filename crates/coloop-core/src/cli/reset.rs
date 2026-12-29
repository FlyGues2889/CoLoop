use super::probe::{first_line, run_capture};
use super::types::ResetReport;
use crate::agent::{self, AgentId};
use crate::check;
use std::path::{Path, PathBuf};
use std::time::Duration;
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
pub(super) fn parse_opencode_credentials(text: &str) -> Vec<(String, String)> {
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
                if c.get("type").and_then(|v| v.as_str()) == Some("credential")
                    && let Some(cid) = c.get("id").and_then(|v| v.as_str())
                {
                    out.push((integ.to_string(), cid.to_string()));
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
            details.push("WorkBuddy 的登录由 WorkBuddy 客户端管理，CoLoop 不代为退出".to_string());
            "unsupported"
        }
        _ => {
            details.push("该 ACP CLI 的登录由 CLI 自身管理，CoLoop 不代为退出".to_string());
            "unsupported"
        }
    };
    (state, details)
}

pub(super) fn reset_note(agent: &AgentId, state: &str) -> &'static str {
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
        ("doubao", "none") => "已清除自检记录、模型缓存与临时工作区；豆包 CLI 当前未处于登录状态。",
        ("dsh", "done") => {
            "已清除 DEEPSEEK_API_KEY（用户环境变量与当前进程），并清除自检记录与模型缓存；请重新填写 API Key 后再自检。"
        }
        ("dsh", "none") => "已清除自检记录与模型缓存；未发现 DEEPSEEK_API_KEY，无需退出登录。",
        ("workbuddy", "unsupported") => {
            "已清除自检记录、模型缓存、临时工作区、自定义 CLI 与受管设置；WorkBuddy 登录由客户端管理，未代为退出。"
        }
        (_, "unsupported") => {
            "已清除自检记录、模型缓存与临时工作区；该 ACP CLI 的登录由 CLI 自身管理，未代为退出。"
        }
        (_, "partial") => "已清除自检记录与缓存；部分登录凭据退出失败，请查看明细。",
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

    remove_path(
        &data.join("checks").join(format!("{}.json", agent.id())),
        &mut removed,
    );
    remove_path(
        &data.join("models").join(format!("{}.json", agent.id())),
        &mut removed,
    );

    if let Err(e) = agent::clear_override(&agent) {
        removed.push(format!("(清除自定义路径失败：{e})"));
    }

    // 自检工作区：应用数据目录与项目 worktrees 下本 Agent 的临时目录
    let prefix = format!("{}-", agent.id());
    let mut check_roots: Vec<PathBuf> = vec![data.join("_check")];
    if let Some(r) = root
        && !r.as_os_str().is_empty()
    {
        let repo = crate::gitops::isolation_root(r);
        check_roots.push(repo.join("_check"));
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
        if let Some(r) = root
            && !r.as_os_str().is_empty()
        {
            remove_path(
                &crate::gitops::isolation_root(r)
                    .join("_managed")
                    .join(".codebuddy"),
                &mut removed,
            );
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
