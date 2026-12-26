//! Agent 相关命令：列表、ACP 目录/自定义登记、模型探测、自检与 CLI 配置。

use crate::*;
#[tauri::command]
pub(crate) fn list_agents() -> Vec<AgentInfo> {
    AgentId::all()
        .iter()
        .map(|a| {
            let rec = load_check_record(a.clone());
            let expired = rec
                .as_ref()
                .is_some_and(|r| r.check.ok && check_record_expired(r));
            AgentInfo {
                id: a.id().to_string(),
                display: a.display().to_string(),
                bin: a.bin(),
                args: a.args(),
                model: models::effective_model(a.clone()).or_else(|| a.default_model()),
                exists: a.exists(),
                ok: rec
                    .as_ref()
                    .map(|r| r.check.ok && !check_record_expired(r)),
                checked_at: rec.map(|r| r.ts),
                expired,
                managed: a.is_managed(),
            }
        })
        .collect()
}

#[tauri::command]
pub(crate) fn acp_catalog_list() -> Vec<coloop_core::agent::AcpAgentSummary> {
    coloop_core::agent::acp_catalog()
}

#[tauri::command]
pub(crate) fn acp_custom_save(agent: coloop_core::agent::CustomAcpAgent) -> Result<coloop_core::agent::CustomAcpAgent, String> {
    coloop_core::agent::save_custom_agent(agent)
}

#[tauri::command]
pub(crate) fn acp_custom_delete(id: String) -> Result<bool, String> {
    coloop_core::agent::delete_custom_agent(&id)
}

#[tauri::command]
pub(crate) async fn agent_models(
    agent: String,
    refresh: Option<bool>,
    root: Option<String>,
) -> Result<AgentModelInfo, String> {
    // 探测工作区固定放在应用数据目录（不传项目根），不落进项目 worktrees，避免污染项目与 Agent 历史
    let _ = root;
    let id = AgentId::parse(&agent).ok_or_else(|| format!("未知 Agent：{agent}"))?;
    Ok(models::probe_agent_model(id, refresh.unwrap_or(false), None).await)
}

#[tauri::command]
pub(crate) fn last_check(agent: String) -> Option<CheckRecord> {
    AgentId::parse(&agent).and_then(load_check_record)
}

#[tauri::command]
pub(crate) async fn run_check(agent: String, root: Option<String>) -> Result<AgentCheck, String> {
    // 自检工作区固定放在应用数据目录（不传项目根），不落进项目 worktrees，避免污染项目与 Agent 历史
    let _ = root;
    let id = AgentId::parse(&agent).ok_or_else(|| format!("未知 Agent：{agent}"))?;
    let audit = AuditStore::open_default().ok().map(Arc::new);
    let result = check_agent(id.clone(), audit, None).await;
    let _ = save_check_record(id.clone(), &result);
    Ok(result)
}

/// CLI 状态中心：可执行文件 / 版本 / 登录或环境 / 最近自检 / 诊断建议
#[tauri::command]
pub(crate) async fn cli_status(agent: Option<String>) -> Result<Vec<CliStatus>, String> {
    let only = match agent {
        Some(a) => Some(AgentId::parse(&a).ok_or_else(|| format!("未知 Agent：{a}"))?),
        None => None,
    };
    tokio::task::spawn_blocking(move || match only {
        Some(a) => vec![cli::inspect(a)],
        None => cli::inspect_all(),
    })
    .await
    .map_err(|e| format!("读取 CLI 状态失败：{e}"))
}

/// 保存界面里的自定义 CLI 路径/参数；bin 为空表示恢复自动检测
#[tauri::command]
pub(crate) async fn cli_override_save(
    agent: String,
    bin: Option<String>,
    args: Option<String>,
) -> Result<CliStatus, String> {
    let id = AgentId::parse(&agent).ok_or_else(|| format!("未知 Agent：{agent}"))?;
    tokio::task::spawn_blocking(move || {
        coloop_core::agent::set_override(&id, bin, args)?;
        Ok::<CliStatus, String>(cli::inspect(id.clone()))
    })
    .await
    .map_err(|e| format!("保存 CLI 配置失败：{e}"))?
}

/// 彻底重置某个 Agent 的 CLI：退出登录/清除凭据，再清理自检记录、模型缓存、临时工作区与自定义路径
#[tauri::command]
pub(crate) async fn cli_reset(agent: String, root: Option<String>) -> Result<ResetReport, String> {
    let id = AgentId::parse(&agent).ok_or_else(|| format!("未知 Agent：{agent}"))?;
    let root_p = root
        .map(|r| clean_dir(&r))
        .filter(|p| !p.as_os_str().is_empty());
    tokio::task::spawn_blocking(move || cli::reset(id, root_p.as_deref()))
        .await
        .map_err(|e| format!("重置 CLI 失败：{e}"))
}

/// 结束某个 Agent 残留或冲突的后台进程，便于重新自检 / 派发
#[tauri::command]
pub(crate) async fn cli_restart_processes(agent: String) -> Result<ProcessRestartReport, String> {
    let id = AgentId::parse(&agent).ok_or_else(|| format!("未知 Agent：{agent}"))?;
    tokio::task::spawn_blocking(move || cli::restart_processes(id))
        .await
        .map_err(|e| format!("重启相关进程失败：{e}"))?
}

/// 选择本机 CLI 可执行文件
#[tauri::command]
pub(crate) async fn pick_cli_file(window: tauri::WebviewWindow) -> Option<String> {
    tokio::task::spawn_blocking(move || {
        rfd::FileDialog::new()
            .set_title("选择 CLI 可执行文件")
            .set_parent(&window)
            .add_filter("CLI 可执行文件", &["exe", "cmd", "bat", "com", "ps1"])
            .add_filter("所有文件", &["*"])
            .pick_file()
            .map(|p| p.to_string_lossy().to_string())
    })
    .await
    .ok()
    .flatten()
}

#[derive(Serialize)]
pub(crate) struct AgentInfo {
    id: String,
    display: String,
    bin: String,
    args: Vec<String>,
    model: Option<String>,
    exists: bool,
    /// 上次自检是否通过且仍在有效期内；None = 从未自检
    ok: Option<bool>,
    checked_at: Option<String>,
    /// 上次自检曾通过但已过期，需要重新自检
    expired: bool,
    /// 是否受管平台（有平台级策略注入与专属自检）；通用 ACP 为 false
    managed: bool,
}
