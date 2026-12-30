//! Agent 注册表：可执行路径、参数、默认模型、策略注入方式。
//!
//! 分两级：
//! - 受管 Agent（OpenCode / WorkBuddy / DSH / 豆包）：有平台级策略注入与三项安全自检。
//! - 通用 ACP Agent（内置目录 + 用户自定义）：只依赖 ACP 协议协商、权限回调与 CoLoop 侧板块沙箱，
//!   不声明平台级防篡改能力。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

// 历史兼容常量：不再内置个人机器的绝对路径。受管 Agent 的可执行文件一律在运行时按
// 环境变量 > 界面自定义 > PATH/常见安装目录自动发现解析；这些符号名保留以免破坏外部引用。
pub const DEFAULT_OPENCODE_BIN: &str = "";
pub const DEFAULT_WORKBUDDY_BIN: &str = "";
/// WorkBuddy ACP 服务脚本的模块名（运行时在 pnpm 全局目录，及兼容历史 npm 全局前缀 / 工作目录下解析完整路径）。
pub const DEFAULT_WORKBUDDY_SCRIPT: &str = "codebuddy-acp-server";
pub const DEFAULT_DSH_BIN: &str = "";
pub const DEFAULT_DOUBAO_BIN: &str = "";

/// WorkBuddy 默认模型不可用（hy4-preview 会静默空转），必须显式切换
pub const DEFAULT_WORKBUDDY_MODEL: &str = "deepseek-v4.1-flash";

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AgentId {
    OpenCode,
    WorkBuddy,
    Dsh,
    Doubao,
    /// 通用 ACP Agent：内置目录条目或用户在界面登记的自定义 ACP CLI
    Generic(String),
}

/// 内置通用 ACP 目录条目（不含已受管的 4 个平台）。
/// 启动命令来自 ACP 官方 agents 页与 Registry；不安装、不下载，仅在本机已安装时发现。
#[derive(Debug, Clone, Copy)]
pub struct BuiltinAcp {
    pub id: &'static str,
    pub display: &'static str,
    /// PATH / 常见安装位置的可执行名候选
    pub launchers: &'static [&'static str],
    /// 启动参数
    pub args: &'static [&'static str],
    /// 登录命令提示（可选）
    pub login_command: Option<&'static str>,
    pub login_hint: &'static str,
    /// 是否支持通过 session/load 恢复历史会话
    pub supports_session_resume: bool,
}

pub const BUILTIN_ACP: &[BuiltinAcp] = &[
    BuiltinAcp {
        id: "claude-agent",
        display: "Claude Agent",
        launchers: &["pnpm.cmd", "pnpm"],
        args: &["dlx", "@agentclientprotocol/claude-agent-acp"],
        login_command: Some("claude login"),
        login_hint: "通过 pnpm dlx 适配器启动；需先在终端完成 Claude Code 登录或配置 ANTHROPIC_API_KEY",
        supports_session_resume: true,
    },
    BuiltinAcp {
        id: "codex",
        display: "Codex",
        launchers: &["pnpm.cmd", "pnpm"],
        args: &["dlx", "@agentclientprotocol/codex-acp"],
        login_command: Some("codex login"),
        login_hint: "通过 pnpm dlx 适配器启动；需先完成 Codex / ChatGPT 登录或配置 OPENAI_API_KEY",
        supports_session_resume: true,
    },
    BuiltinAcp {
        id: "antigravity",
        display: "Antigravity",
        launchers: &["agy.exe", "agy.cmd", "agy"],
        args: &["acp"],
        login_command: Some("agy acp --login"),
        login_hint: "先运行 agy acp --login 完成 Google 登录；Windows 默认安装于 %LOCALAPPDATA%\\agy\\bin\\agy.exe",
        supports_session_resume: false,
    },
    BuiltinAcp {
        id: "copilot",
        display: "GitHub Copilot CLI",
        launchers: &["copilot.cmd", "copilot.exe", "copilot"],
        args: &["--acp", "--stdio"],
        login_command: Some("copilot auth login"),
        login_hint: "公开预览能力；需先完成 GitHub Copilot 登录",
        supports_session_resume: true,
    },
    BuiltinAcp {
        id: "cursor",
        display: "Cursor",
        launchers: &["cursor-agent.exe", "cursor-agent.cmd", "cursor-agent"],
        args: &["acp"],
        login_command: Some("cursor-agent login"),
        login_hint: "需先完成 Cursor 登录或配置 CURSOR_API_KEY；注意其阻塞式提问可能需要人工应答",
        supports_session_resume: true,
    },
    BuiltinAcp {
        id: "qwen-code",
        display: "Qwen Code",
        launchers: &["qwen.cmd", "qwen.exe", "qwen"],
        args: &["--acp", "--experimental-skills"],
        login_command: Some("qwen"),
        login_hint: "先运行 qwen 完成通义千问登录或配置对应 API Key",
        supports_session_resume: true,
    },
    BuiltinAcp {
        id: "kimi",
        display: "Kimi Code",
        launchers: &["kimi.cmd", "kimi.exe", "kimi"],
        args: &["acp"],
        login_command: Some("kimi login"),
        login_hint: "先完成 Kimi 登录或配置 MOONSHOT_API_KEY",
        supports_session_resume: true,
    },
    BuiltinAcp {
        id: "glm",
        display: "GLM Agent",
        launchers: &["glm-acp-agent.cmd", "glm-acp-agent.exe", "glm-acp-agent"],
        args: &[],
        login_command: None,
        login_hint: "需配置 Z.AI Coding Plan 凭据；支持会话 load/fork/resume",
        supports_session_resume: true,
    },
    BuiltinAcp {
        id: "minimax-code",
        display: "MiniMax Code",
        launchers: &["pnpm.cmd", "pnpm"],
        args: &["dlx", "@minimax-ai/code", "acp"],
        login_command: None,
        login_hint: "通过 pnpm dlx 启动；需先配置 MiniMax 凭据",
        supports_session_resume: true,
    },
    BuiltinAcp {
        id: "cline",
        display: "Cline",
        launchers: &["cline.cmd", "cline.exe", "cline"],
        args: &["--acp"],
        login_command: None,
        login_hint: "需先完成 Cline 的供应商配置",
        supports_session_resume: true,
    },
    BuiltinAcp {
        id: "kilo",
        display: "Kilo",
        launchers: &["kilo.exe", "kilo.cmd", "kilo"],
        args: &["acp"],
        login_command: None,
        login_hint: "需先完成 Kilo Code 登录或配置供应商密钥",
        supports_session_resume: true,
    },
    BuiltinAcp {
        id: "kiro",
        display: "Kiro CLI",
        launchers: &["kiro-cli.exe", "kiro-cli.cmd", "kiro-cli"],
        args: &["acp"],
        login_command: Some("kiro-cli login"),
        login_hint: "先完成 Kiro 登录",
        supports_session_resume: true,
    },
    BuiltinAcp {
        id: "auggie",
        display: "Auggie CLI",
        launchers: &["auggie.cmd", "auggie.exe", "auggie"],
        args: &["--acp"],
        login_command: Some("auggie login"),
        login_hint: "Augment Code 的 ACP CLI；需先完成登录",
        supports_session_resume: true,
    },
    BuiltinAcp {
        id: "amp",
        display: "Amp",
        launchers: &["amp-acp.exe", "amp-acp.cmd", "amp-acp"],
        args: &[],
        login_command: None,
        login_hint: "需先完成 Amp 登录",
        supports_session_resume: true,
    },
    BuiltinAcp {
        id: "goose",
        display: "Goose",
        launchers: &["goose.exe", "goose.cmd", "goose"],
        args: &["acp"],
        login_command: None,
        login_hint: "开源可扩展 Agent；需配置模型供应商",
        supports_session_resume: true,
    },
    BuiltinAcp {
        id: "junie",
        display: "Junie",
        launchers: &["junie.exe", "junie.cmd", "junie"],
        args: &["--acp", "true"],
        login_command: None,
        login_hint: "JetBrains Junie；需先完成登录",
        supports_session_resume: true,
    },
    BuiltinAcp {
        id: "qoder",
        display: "Qoder CLI",
        launchers: &["qoder.cmd", "qoder.exe", "qoder"],
        args: &["--acp"],
        login_command: None,
        login_hint: "需先完成 Qoder 登录",
        supports_session_resume: true,
    },
];

/// 用户登记的自定义 ACP CLI（应用数据目录里的 acp-agents.json）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CustomAcpAgent {
    /// 小写 kebab id，如 `my-acp`
    pub id: String,
    pub display: String,
    pub bin: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub login_command: Option<String>,
    #[serde(default)]
    pub login_hint: Option<String>,
}

/// 自定义 ACP 登记表的对外摘要（前端展示用）
#[derive(Debug, Clone, Serialize)]
pub struct AcpAgentSummary {
    pub id: String,
    pub display: String,
    pub bin: String,
    pub args: Vec<String>,
    pub login_command: Option<String>,
    pub login_hint: Option<String>,
    /// builtin | custom
    pub source: String,
    pub managed: bool,
}

pub fn builtin_spec(id: &str) -> Option<&'static BuiltinAcp> {
    BUILTIN_ACP.iter().find(|b| b.id == id)
}

fn custom_agents_path() -> PathBuf {
    crate::check::data_dir().join("acp-agents.json")
}

pub fn load_custom_agents() -> Vec<CustomAcpAgent> {
    std::fs::read_to_string(custom_agents_path())
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<CustomAcpAgent>>(&t).ok())
        .unwrap_or_default()
}

fn save_custom_agents(list: &[CustomAcpAgent]) -> Result<(), String> {
    let p = custom_agents_path();
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建配置目录失败：{e}"))?;
    }
    let text = serde_json::to_string_pretty(list).map_err(|e| e.to_string())?;
    // 原子写入：先写同目录临时文件再替换，避免并发读取到被截断的内容
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = p.with_extension(format!("json.tmp-{}-{nanos}", std::process::id()));
    std::fs::write(&tmp, text).map_err(|e| format!("保存自定义 ACP 配置失败：{e}"))?;
    std::fs::rename(&tmp, &p).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("保存自定义 ACP 配置失败：{e}")
    })
}

pub fn custom_agent(id: &str) -> Option<CustomAcpAgent> {
    load_custom_agents().into_iter().find(|a| a.id == id)
}

pub fn slug_valid(id: &str) -> bool {
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 48
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
        && !id.ends_with('-')
        && !["opencode", "workbuddy", "dsh", "doubao"].contains(&id)
        && builtin_spec(id).is_none()
}

/// 新增或更新一个自定义 ACP Agent；返回保存后的条目
pub fn save_custom_agent(agent: CustomAcpAgent) -> Result<CustomAcpAgent, String> {
    let id = agent.id.trim().to_ascii_lowercase();
    if !slug_valid(&id) {
        return Err("ID 需为小写字母/数字/连字符，且不能与内置 Agent 冲突".into());
    }
    let display = agent.display.trim().to_string();
    if display.is_empty() {
        return Err("请填写显示名称".into());
    }
    let bin = agent.bin.trim().to_string();
    if bin.is_empty() {
        return Err("请填写可执行文件路径".into());
    }
    let entry = CustomAcpAgent {
        id,
        display,
        bin,
        args: agent.args,
        login_command: agent
            .login_command
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        login_hint: agent
            .login_hint
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
    };
    let mut list = load_custom_agents();
    if let Some(x) = list.iter_mut().find(|a| a.id == entry.id) {
        *x = entry.clone();
    } else {
        list.push(entry.clone());
    }
    save_custom_agents(&list)?;
    invalidate_agent_state(&AgentId::Generic(entry.id.clone()));
    Ok(entry)
}

/// 删除自定义 ACP Agent；返回是否原来存在
pub fn delete_custom_agent(id: &str) -> Result<bool, String> {
    let mut list = load_custom_agents();
    let before = list.len();
    list.retain(|a| a.id != id);
    let existed = list.len() != before;
    if existed {
        save_custom_agents(&list)?;
        invalidate_agent_state(&AgentId::Generic(id.to_string()));
    }
    Ok(existed)
}

/// 目录摘要：内置通用 + 用户自定义（供前端「添加自定义 ACP」的建议列表）
pub fn acp_catalog() -> Vec<AcpAgentSummary> {
    let mut out: Vec<AcpAgentSummary> = BUILTIN_ACP
        .iter()
        .map(|b| AcpAgentSummary {
            id: b.id.into(),
            display: b.display.into(),
            bin: b.launchers.first().copied().unwrap_or("").into(),
            args: b.args.iter().map(|s| s.to_string()).collect(),
            login_command: b.login_command.map(|s| s.to_string()),
            login_hint: Some(b.login_hint.to_string()),
            source: "builtin".into(),
            managed: false,
        })
        .collect();
    for c in load_custom_agents() {
        out.push(AcpAgentSummary {
            id: c.id.clone(),
            display: c.display.clone(),
            bin: c.bin.clone(),
            args: c.args.clone(),
            login_command: c.login_command.clone(),
            login_hint: c.login_hint.clone(),
            source: "custom".into(),
            managed: false,
        });
    }
    out
}

impl AgentId {
    /// 全部可用 Agent：4 个受管 + 17 个内置通用 ACP + 用户自定义 ACP
    pub fn all() -> Vec<AgentId> {
        let mut out = vec![
            AgentId::OpenCode,
            AgentId::WorkBuddy,
            AgentId::Dsh,
            AgentId::Doubao,
        ];
        for b in BUILTIN_ACP {
            out.push(AgentId::Generic(b.id.to_string()));
        }
        for c in load_custom_agents() {
            out.push(AgentId::Generic(c.id));
        }
        out
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "opencode" => Some(AgentId::OpenCode),
            "workbuddy" | "wb" | "codebuddy" => Some(AgentId::WorkBuddy),
            "dsh" => Some(AgentId::Dsh),
            "doubao" | "doubao-cli" | "db" => Some(AgentId::Doubao),
            id if builtin_spec(id).is_some() || custom_agent(id).is_some() => {
                Some(AgentId::Generic(id.to_string()))
            }
            _ => None,
        }
    }

    pub fn id(&self) -> &str {
        match self {
            AgentId::OpenCode => "opencode",
            AgentId::WorkBuddy => "workbuddy",
            AgentId::Dsh => "dsh",
            AgentId::Doubao => "doubao",
            AgentId::Generic(id) => id.as_str(),
        }
    }

    pub fn display(&self) -> String {
        match self {
            AgentId::OpenCode => "OpenCode".into(),
            AgentId::WorkBuddy => "WorkBuddy Code".into(),
            AgentId::Dsh => "DSH (DeepSeek Harness)".into(),
            AgentId::Doubao => "豆包 (Doubao)".into(),
            AgentId::Generic(id) => {
                if let Some(b) = builtin_spec(id) {
                    b.display.to_string()
                } else if let Some(c) = custom_agent(id) {
                    c.display
                } else {
                    id.clone()
                }
            }
        }
    }

    /// 是否受管平台（有平台级策略注入与专属自检）——由 Provider 驱动注册表决定
    pub fn is_managed(&self) -> bool {
        crate::provider::adapter_of(self).is_managed(self)
    }

    /// 使用已读取的 loadSession 探测缓存判断是否支持续聊（静态禁用项优先返回 false）
    pub fn supports_session_resume_with_cache(&self, cached_supported: Option<bool>) -> bool {
        if !crate::provider::adapter_of(self).supports_session_resume(self) {
            return false;
        }
        cached_supported.unwrap_or(true)
    }

    /// 是否支持用 session/load 在原会话续聊（静态禁用项直接返回 false；其余优先采用探测缓存的 loadSession 能力）
    pub fn supports_session_resume(&self) -> bool {
        if !crate::provider::adapter_of(self).supports_session_resume(self) {
            return false;
        }
        self.supports_session_resume_with_cache(crate::models::cached_supports_session_resume(
            self.clone(),
        ))
    }

    /// 可执行文件：`COLOOP_<ID>_BIN` 环境变量 > 界面自定义 > 运行时自动发现 > 内置兜底名
    pub fn bin(&self) -> String {
        self.resolve_bin().unwrap_or_else(|_| self.default_bin())
    }

    /// 解析可执行文件：环境变量 > 界面自定义 > 用户自定义 ACP 登记 > 自动发现。
    /// 全部失败时返回带中文引导的错误，说明安装方式与环境变量兜底。
    pub fn resolve_bin(&self) -> Result<String, String> {
        let ctx = ResolveCtx::real();
        match self.resolve_bin_ctx(&ctx) {
            Some(p) => Ok(p),
            None => Err(self.missing_hint()),
        }
    }

    fn resolve_bin_ctx(&self, ctx: &ResolveCtx) -> Option<String> {
        let key = format!("COLOOP_{}_BIN", self.id().to_ascii_uppercase());
        if let Some(v) = ctx.var(&key) {
            return Some(v);
        }
        if let Some(b) = self.override_bin() {
            return Some(b);
        }
        if let AgentId::Generic(id) = self
            && let Some(c) = custom_agent(id)
        {
            return Some(c.bin);
        }
        discover_bin_ctx(self, ctx).map(|p| p.to_string_lossy().to_string())
    }

    /// 无可用 CLI 时的中文引导：安装说明 + Agent 页面指定路径 + 环境变量兜底。
    pub fn missing_hint(&self) -> String {
        let key = format!("COLOOP_{}_BIN", self.id().to_ascii_uppercase());
        let install = match self {
            AgentId::OpenCode => "安装 OpenCode 桌面端或命令行工具",
            AgentId::WorkBuddy => "安装 WorkBuddy Code（含其内置 Node 运行时）",
            AgentId::Dsh => "安装 DSH (DeepSeek Harness) CLI",
            AgentId::Doubao => "安装豆包命令行工具",
            AgentId::Generic(_) => "安装该通用 ACP CLI",
        };
        format!(
            "未发现 {}（{}）。请先{}，或在 Agent 页面 / 设置中手动指定可执行文件路径；\
             也可设置环境变量 {} 指向该 CLI。",
            self.display(),
            self.id(),
            install,
            key,
        )
    }

    fn env_bin(&self) -> Option<String> {
        let key = format!("COLOOP_{}_BIN", self.id().to_ascii_uppercase());
        std::env::var(&key)
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    }

    fn override_bin(&self) -> Option<String> {
        override_of(self)
            .and_then(|o| o.bin)
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    }

    /// 本机常见安装位置与 PATH 的兜底发现（不递归全盘）
    pub fn discover_bin(&self) -> Option<String> {
        let ctx = ResolveCtx::real();
        discover_bin_ctx(self, &ctx).map(|p| p.to_string_lossy().to_string())
    }

    /// WorkBuddy ACP 脚本：自动发现完整路径；找不到时返回内置模块名兜底。
    pub fn workbuddy_script(&self) -> String {
        let ctx = ResolveCtx::real();
        discover_workbuddy_script(&ctx)
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| DEFAULT_WORKBUDDY_SCRIPT.to_string())
    }

    pub fn default_bin(&self) -> String {
        crate::provider::driver_of(self).default_bin
    }

    /// 参数：`COLOOP_<ID>_ARGS`（空格分隔）> 界面自定义 > 内置默认
    pub fn args(&self) -> Vec<String> {
        let key = format!("COLOOP_{}_ARGS", self.id().to_ascii_uppercase());
        if let Ok(v) = std::env::var(&key) {
            return split_args(&v);
        }
        if let Some(a) = override_of(self).and_then(|o| o.args)
            && !a.is_empty()
        {
            return a;
        }
        // WorkBuddy 默认形态是 node.exe + ACP server 脚本；换成非 node 的可执行文件时不再附加脚本参数
        if matches!(self, AgentId::WorkBuddy) && !is_node_bin(&self.bin()) {
            return vec![];
        }
        if matches!(self, AgentId::WorkBuddy) {
            return vec![self.workbuddy_script()];
        }
        let default = self.default_args();
        if default.first().map(String::as_str) == Some("dlx") && !is_pnpm_bin(&self.bin()) {
            return strip_dlx_args(default);
        }
        default
    }

    pub fn default_args(&self) -> Vec<String> {
        crate::provider::driver_of(self).default_args
    }

    /// 可执行文件来源：env（环境变量覆盖）/ custom（界面自定义）/ detected（自动发现）/ default（内置默认）
    pub fn bin_source(&self) -> &'static str {
        if self.env_bin().is_some() {
            return "env";
        }
        if self.override_bin().is_some() {
            return "custom";
        }
        if let AgentId::Generic(id) = self
            && custom_agent(id).is_some()
        {
            return "custom";
        }
        if self.discover_bin().is_some() {
            "detected"
        } else {
            "default"
        }
    }

    /// 是否需要显式设置模型（WorkBuddy 的默认模型会静默空转）
    pub fn default_model(&self) -> Option<String> {
        crate::provider::driver_of(self).default_model
    }

    /// 登录命令提示（通用 ACP 目录条目）
    pub fn login_command(&self) -> Option<String> {
        crate::provider::driver_of(self).login_command
    }

    pub fn login_hint(&self) -> Option<String> {
        crate::provider::driver_of(self).login_hint
    }

    /// 复用已解析的 bin 与 args 检查可执行文件是否存在，避免重复扫盘 / 查 PATH。
    pub fn exists_for(&self, bin: &str, args: &[String]) -> bool {
        if !PathBuf::from(bin).is_file() {
            return false;
        }
        // WorkBuddy 以 node.exe 启动时，必须同时存在有效的 ACP 脚本文件；
        // 仅有内置 node.exe 但找不到 codebuddy-acp-server 脚本时不能判定为已安装。
        if matches!(self, AgentId::WorkBuddy) && is_node_bin(bin) {
            return args.first().is_some_and(|s| PathBuf::from(s).is_file());
        }
        true
    }

    pub fn exists(&self) -> bool {
        let bin = self.bin();
        if !PathBuf::from(&bin).is_file() {
            return false;
        }
        if matches!(self, AgentId::WorkBuddy) && is_node_bin(&bin) {
            let args = self.args();
            return self.exists_for(&bin, &args);
        }
        true
    }
}

/* ---------------- 用户自定义 CLI 路径 / 参数（应用数据目录里的 cli-overrides.json） ---------------- */

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct CliOverride {
    #[serde(default)]
    pub bin: Option<String>,
    #[serde(default)]
    pub args: Option<Vec<String>>,
}

fn overrides_path() -> PathBuf {
    crate::check::data_dir().join("cli-overrides.json")
}

fn load_overrides() -> BTreeMap<String, CliOverride> {
    std::fs::read_to_string(overrides_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_overrides(map: &BTreeMap<String, CliOverride>) -> Result<(), String> {
    let p = overrides_path();
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建配置目录失败：{e}"))?;
    }
    let text = serde_json::to_string_pretty(map).map_err(|e| e.to_string())?;
    std::fs::write(&p, text).map_err(|e| format!("保存 CLI 配置失败：{e}"))
}

/// 读取用户为某个 Agent 保存的自定义可执行文件/参数
pub fn override_of(agent: &AgentId) -> Option<CliOverride> {
    load_overrides().get(agent.id()).cloned()
}

/// 保存自定义 CLI 配置；bin / args 传空表示清除对应覆盖。返回保存后的配置（全部为空时返回 None）。
pub fn set_override(
    agent: &AgentId,
    bin: Option<String>,
    args: Option<String>,
) -> Result<Option<CliOverride>, String> {
    let bin = bin.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let args_v = args.map(|s| split_args(&s)).filter(|v| !v.is_empty());
    let mut map = load_overrides();
    let prev = map.get(agent.id()).cloned();
    if bin.is_none() && args_v.is_none() {
        map.remove(agent.id());
        save_overrides(&map)?;
        if prev.is_some() {
            invalidate_agent_state(agent);
        }
        return Ok(None);
    }
    let entry = CliOverride { bin, args: args_v };
    map.insert(agent.id().to_string(), entry.clone());
    save_overrides(&map)?;
    if prev.as_ref() != Some(&entry) {
        invalidate_agent_state(agent);
    }
    Ok(Some(entry))
}

/// 清除某个 Agent 的自定义 CLI 配置；返回是否原来存在
pub fn clear_override(agent: &AgentId) -> Result<bool, String> {
    let mut map = load_overrides();
    let existed = map.remove(agent.id()).is_some();
    if existed {
        save_overrides(&map)?;
        invalidate_agent_state(agent);
    }
    Ok(existed)
}

/// 换了 CLI 路径/参数后，旧 CLI 的自检与模型缓存不再可信
fn invalidate_agent_state(agent: &AgentId) {
    let d = crate::check::data_dir();
    let _ = std::fs::remove_file(d.join("checks").join(format!("{}.json", agent.id())));
    let _ = std::fs::remove_file(d.join("models").join(format!("{}.json", agent.id())));
}

#[path = "agent_resolve.rs"]
mod resolve;
pub(crate) use resolve::*;
pub fn split_args(s: &str) -> Vec<String> {
    s.split_whitespace().map(|x| x.to_string()).collect()
}

fn is_node_bin(bin: &str) -> bool {
    let b = bin
        .trim()
        .trim_matches('"')
        .replace('\\', "/")
        .to_ascii_lowercase();
    b.ends_with("/node.exe") || b.ends_with("/node") || b == "node.exe" || b == "node"
}

fn is_pnpm_bin(bin: &str) -> bool {
    let b = bin
        .trim()
        .trim_matches('"')
        .replace('\\', "/")
        .to_ascii_lowercase();
    let name = b.rsplit('/').next().unwrap_or(b.as_str());
    matches!(name, "pnpm" | "pnpm.cmd" | "pnpm.exe")
}

/// 当用户通过 `pnpm add -g` 安装了直连适配器二进制后，剥离默认参数前导的 `dlx <pkg>`。
pub(crate) fn strip_dlx_args(args: Vec<String>) -> Vec<String> {
    if args.len() >= 2 && args[0] == "dlx" {
        args[2..].to_vec()
    } else {
        args
    }
}

#[cfg(test)]
#[path = "agent_tests.rs"]
mod tests;
