use crate::check::AgentCheck;
use serde::Serialize;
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
pub(super) struct ProcessEntry {
    pub(super) name: String,
    pub(super) pid: u32,
    pub(super) command_line: String,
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
