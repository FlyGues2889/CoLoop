//! Agent 注册表：可执行路径、参数、默认模型、策略注入方式。
//!
//! 分两级：
//! - 受管 Agent（OpenCode / WorkBuddy / DSH / 豆包）：有平台级策略注入与三项安全自检。
//! - 通用 ACP Agent（内置目录 + 用户自定义）：只依赖 ACP 协议协商、权限回调与 CoLoop 侧板块沙箱，
//!   不声明平台级防篡改能力。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const DEFAULT_OPENCODE_BIN: &str =
    "C:/Users/LviFly/AppData/Local/Programs/ai.opencode.desktop/resources/opencode-cli.exe";
pub const DEFAULT_WORKBUDDY_BIN: &str =
    "C:/Users/LviFly/.workbuddy/binaries/node/versions/22.23.4-6/node.exe";
pub const DEFAULT_WORKBUDDY_SCRIPT: &str =
    "D:/workbuddycli/node_modules/@tencent-ai/codebuddy-code/bin/codebuddy-acp-server";
pub const DEFAULT_DSH_BIN: &str = "D:/DSH/resources/runtime/cli/bin/dsh.cmd";
pub const DEFAULT_DOUBAO_BIN: &str = "D:/doubao-cli/node_modules/.bin/doubao.cmd";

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
}

pub const BUILTIN_ACP: &[BuiltinAcp] = &[
    BuiltinAcp {
        id: "claude-agent",
        display: "Claude Agent",
        launchers: &["npx.cmd", "npx"],
        args: &["-y", "@agentclientprotocol/claude-agent-acp"],
        login_command: Some("claude login"),
        login_hint: "通过 npx 适配器启动；需先在终端完成 Claude Code 登录或配置 ANTHROPIC_API_KEY",
    },
    BuiltinAcp {
        id: "codex",
        display: "Codex",
        launchers: &["npx.cmd", "npx"],
        args: &["-y", "@agentclientprotocol/codex-acp"],
        login_command: Some("codex login"),
        login_hint: "通过 npx 适配器启动；需先完成 Codex / ChatGPT 登录或配置 OPENAI_API_KEY",
    },
    BuiltinAcp {
        id: "gemini",
        display: "Gemini CLI",
        launchers: &["gemini.cmd", "gemini.exe", "gemini"],
        args: &["--acp"],
        login_command: Some("gemini"),
        login_hint: "先运行 gemini 完成 Google 登录，或配置 GEMINI_API_KEY / GOOGLE_AI_API_KEY",
    },
    BuiltinAcp {
        id: "copilot",
        display: "GitHub Copilot CLI",
        launchers: &["copilot.cmd", "copilot.exe", "copilot"],
        args: &["--acp", "--stdio"],
        login_command: Some("copilot auth login"),
        login_hint: "公开预览能力；需先完成 GitHub Copilot 登录",
    },
    BuiltinAcp {
        id: "cursor",
        display: "Cursor",
        launchers: &["cursor-agent.exe", "cursor-agent.cmd", "cursor-agent"],
        args: &["acp"],
        login_command: Some("cursor-agent login"),
        login_hint: "需先完成 Cursor 登录或配置 CURSOR_API_KEY；注意其阻塞式提问可能需要人工应答",
    },
    BuiltinAcp {
        id: "qwen-code",
        display: "Qwen Code",
        launchers: &["qwen.cmd", "qwen.exe", "qwen"],
        args: &["--acp", "--experimental-skills"],
        login_command: Some("qwen"),
        login_hint: "先运行 qwen 完成通义千问登录或配置对应 API Key",
    },
    BuiltinAcp {
        id: "kimi",
        display: "Kimi Code",
        launchers: &["kimi.cmd", "kimi.exe", "kimi"],
        args: &["acp"],
        login_command: Some("kimi login"),
        login_hint: "先完成 Kimi 登录或配置 MOONSHOT_API_KEY",
    },
    BuiltinAcp {
        id: "glm",
        display: "GLM Agent",
        launchers: &["glm-acp-agent.cmd", "glm-acp-agent.exe", "glm-acp-agent"],
        args: &[],
        login_command: None,
        login_hint: "需配置 Z.AI Coding Plan 凭据；支持会话 load/fork/resume",
    },
    BuiltinAcp {
        id: "minimax-code",
        display: "MiniMax Code",
        launchers: &["npx.cmd", "npx"],
        args: &["-y", "@minimax-ai/code", "acp"],
        login_command: None,
        login_hint: "通过 npx 启动；需先配置 MiniMax 凭据",
    },
    BuiltinAcp {
        id: "cline",
        display: "Cline",
        launchers: &["cline.cmd", "cline.exe", "cline"],
        args: &["--acp"],
        login_command: None,
        login_hint: "需先完成 Cline 的供应商配置",
    },
    BuiltinAcp {
        id: "kilo",
        display: "Kilo",
        launchers: &["kilo.exe", "kilo.cmd", "kilo"],
        args: &["acp"],
        login_command: None,
        login_hint: "需先完成 Kilo Code 登录或配置供应商密钥",
    },
    BuiltinAcp {
        id: "kiro",
        display: "Kiro CLI",
        launchers: &["kiro-cli.exe", "kiro-cli.cmd", "kiro-cli"],
        args: &["acp"],
        login_command: Some("kiro-cli login"),
        login_hint: "先完成 Kiro 登录",
    },
    BuiltinAcp {
        id: "auggie",
        display: "Auggie CLI",
        launchers: &["auggie.cmd", "auggie.exe", "auggie"],
        args: &["--acp"],
        login_command: Some("auggie login"),
        login_hint: "Augment Code 的 ACP CLI；需先完成登录",
    },
    BuiltinAcp {
        id: "amp",
        display: "Amp",
        launchers: &["amp-acp.exe", "amp-acp.cmd", "amp-acp"],
        args: &[],
        login_command: None,
        login_hint: "需先完成 Amp 登录",
    },
    BuiltinAcp {
        id: "goose",
        display: "Goose",
        launchers: &["goose.exe", "goose.cmd", "goose"],
        args: &["acp"],
        login_command: None,
        login_hint: "开源可扩展 Agent；需配置模型供应商",
    },
    BuiltinAcp {
        id: "junie",
        display: "Junie",
        launchers: &["junie.exe", "junie.cmd", "junie"],
        args: &["--acp", "true"],
        login_command: None,
        login_hint: "JetBrains Junie；需先完成登录",
    },
    BuiltinAcp {
        id: "qoder",
        display: "Qoder CLI",
        launchers: &["qoder.cmd", "qoder.exe", "qoder"],
        args: &["--acp"],
        login_command: None,
        login_hint: "需先完成 Qoder 登录",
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
    std::fs::write(&p, text).map_err(|e| format!("保存自定义 ACP 配置失败：{e}"))
}

pub fn custom_agent(id: &str) -> Option<CustomAcpAgent> {
    load_custom_agents().into_iter().find(|a| a.id == id)
}

pub fn slug_valid(id: &str) -> bool {
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 48
        && bytes[0].is_ascii_lowercase()
        && bytes.iter().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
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
        login_command: agent.login_command.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
        login_hint: agent.login_hint.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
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

    /// 是否受管平台（有平台级策略注入与专属自检）
    pub fn is_managed(&self) -> bool {
        !matches!(self, AgentId::Generic(_))
    }

    /// 是否支持用 session/load 在原会话续聊（DSH 未声明 load_session；通用 ACP 由握手能力判定）
    pub fn supports_session_resume(&self) -> bool {
        !matches!(self, AgentId::Dsh)
    }

    /// 可执行文件：`COLOOP_<ID>_BIN` 环境变量 > 界面自定义 > 内置默认/自动发现
    pub fn bin(&self) -> String {
        let key = format!("COLOOP_{}_BIN", self.id().to_ascii_uppercase());
        if let Ok(v) = std::env::var(&key) {
            let v = v.trim().to_string();
            if !v.is_empty() {
                return v;
            }
        }
        if let Some(b) = override_of(self).and_then(|o| o.bin) {
            let b = b.trim().to_string();
            if !b.is_empty() {
                return b;
            }
        }
        if let AgentId::Generic(id) = self {
            if let Some(c) = custom_agent(id) {
                return c.bin;
            }
        }
        let d = self.default_bin();
        if Path::new(&d).is_file() {
            return d;
        }
        self.discover_bin().unwrap_or(d)
    }

    /// 本机常见安装位置与 PATH 的兜底发现（不递归全盘）
    pub fn discover_bin(&self) -> Option<String> {
        let local = std::env::var("LOCALAPPDATA").ok();
        let roaming = std::env::var("APPDATA").ok();
        let mut candidates: Vec<PathBuf> = vec![];
        match self {
            AgentId::OpenCode => {
                if let Some(l) = &local {
                    candidates.push(PathBuf::from(l).join("Programs/ai.opencode.desktop/resources/opencode-cli.exe"));
                    candidates.push(PathBuf::from(l).join("Programs/opencode/opencode.exe"));
                }
                if let Some(r) = &roaming {
                    candidates.push(PathBuf::from(r).join("npm/opencode.cmd"));
                }
                if let Some(p) = find_in_path(&["opencode-cli.exe", "opencode.exe", "opencode.cmd", "opencode"]) {
                    return Some(p);
                }
            }
            AgentId::WorkBuddy => {
                if let Some(p) = find_in_path(&["codebuddy-acp-server.exe", "codebuddy-acp-server.cmd", "codebuddy-acp-server"]) {
                    return Some(p);
                }
            }
            AgentId::Dsh => {
                candidates.push(PathBuf::from("D:/DSH/resources/runtime/cli/bin/dsh.cmd"));
                if let Some(p) = find_in_path(&["dsh.exe", "dsh.cmd", "dsh"]) {
                    return Some(p);
                }
            }
            AgentId::Doubao => {
                candidates.push(PathBuf::from("D:/doubao-cli/node_modules/.bin/doubao.cmd"));
                if let Some(r) = &roaming {
                    candidates.push(PathBuf::from(r).join("npm/doubao.cmd"));
                }
                if let Some(p) = find_in_path(&["doubao.exe", "doubao.cmd", "doubao"]) {
                    return Some(p);
                }
            }
            AgentId::Generic(id) => {
                if let Some(b) = builtin_spec(id) {
                    if let Some(p) = find_in_path(b.launchers) {
                        return Some(p);
                    }
                }
            }
        }
        candidates.into_iter().find(|p| p.is_file()).map(|p| p.to_string_lossy().to_string())
    }

    pub fn default_bin(&self) -> String {
        match self {
            AgentId::OpenCode => DEFAULT_OPENCODE_BIN.to_string(),
            AgentId::WorkBuddy => DEFAULT_WORKBUDDY_BIN.to_string(),
            AgentId::Dsh => DEFAULT_DSH_BIN.to_string(),
            AgentId::Doubao => DEFAULT_DOUBAO_BIN.to_string(),
            AgentId::Generic(id) => {
                if let Some(b) = builtin_spec(id) {
                    b.launchers.first().copied().unwrap_or("").to_string()
                } else if let Some(c) = custom_agent(id) {
                    c.bin
                } else {
                    String::new()
                }
            }
        }
    }

    /// 参数：`COLOOP_<ID>_ARGS`（空格分隔）> 界面自定义 > 内置默认
    pub fn args(&self) -> Vec<String> {
        let key = format!("COLOOP_{}_ARGS", self.id().to_ascii_uppercase());
        if let Ok(v) = std::env::var(&key) {
            return split_args(&v);
        }
        if let Some(a) = override_of(self).and_then(|o| o.args) {
            if !a.is_empty() {
                return a;
            }
        }
        // WorkBuddy 默认形态是 node.exe + ACP server 脚本；换成非 node 的可执行文件时不再附加脚本参数
        if matches!(self, AgentId::WorkBuddy) && !is_node_bin(&self.bin()) {
            return vec![];
        }
        self.default_args()
    }

    pub fn default_args(&self) -> Vec<String> {
        match self {
            AgentId::OpenCode => vec!["acp".to_string()],
            AgentId::WorkBuddy => vec![DEFAULT_WORKBUDDY_SCRIPT.to_string()],
            AgentId::Dsh => vec!["--profile".to_string(), "acp".to_string()],
            AgentId::Doubao => vec!["acp".to_string(), "serve".to_string()],
            AgentId::Generic(id) => {
                if let Some(b) = builtin_spec(id) {
                    b.args.iter().map(|s| s.to_string()).collect()
                } else if let Some(c) = custom_agent(id) {
                    c.args
                } else {
                    vec![]
                }
            }
        }
    }

    /// 可执行文件来源：env（环境变量覆盖）/ custom（界面自定义）/ detected（自动发现）/ default（内置默认）
    pub fn bin_source(&self) -> &'static str {
        let key = format!("COLOOP_{}_BIN", self.id().to_ascii_uppercase());
        if std::env::var(&key).map(|v| !v.trim().is_empty()).unwrap_or(false) {
            return "env";
        }
        if let Some(b) = override_of(self).and_then(|o| o.bin) {
            if !b.trim().is_empty() {
                return "custom";
            }
        }
        if let AgentId::Generic(id) = self {
            if custom_agent(id).is_some() {
                return "custom";
            }
        }
        let d = self.default_bin();
        if self.bin() == d {
            "default"
        } else if !Path::new(&d).is_file() {
            "detected"
        } else {
            "default"
        }
    }

    /// 是否需要显式设置模型（WorkBuddy 的默认模型会静默空转）
    pub fn default_model(&self) -> Option<String> {
        match self {
            AgentId::WorkBuddy => Some(DEFAULT_WORKBUDDY_MODEL.to_string()),
            _ => None,
        }
    }

    /// 登录命令提示（通用 ACP 目录条目）
    pub fn login_command(&self) -> Option<String> {
        match self {
            AgentId::OpenCode => Some("opencode auth login".into()),
            AgentId::Doubao => Some("doubao auth login".into()),
            AgentId::Generic(id) => {
                if let Some(b) = builtin_spec(id) {
                    b.login_command.map(|s| s.to_string())
                } else {
                    custom_agent(id).and_then(|c| c.login_command)
                }
            }
            _ => None,
        }
    }

    pub fn login_hint(&self) -> Option<String> {
        match self {
            AgentId::Generic(id) => {
                if let Some(b) = builtin_spec(id) {
                    Some(b.login_hint.to_string())
                } else {
                    custom_agent(id).and_then(|c| c.login_hint)
                }
            }
            _ => None,
        }
    }

    pub fn exists(&self) -> bool {
        PathBuf::from(self.bin()).is_file()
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
    let bin = bin
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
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

pub fn split_args(s: &str) -> Vec<String> {
    s.split_whitespace().map(|x| x.to_string()).collect()
}

fn is_node_bin(bin: &str) -> bool {
    let b = bin.trim().trim_matches('"').replace('\\', "/").to_ascii_lowercase();
    b.ends_with("/node.exe") || b.ends_with("/node") || b == "node.exe" || b == "node"
}

fn find_in_path(names: &[&str]) -> Option<String> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for name in names {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p.to_string_lossy().to_string());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_catalog_has_seventeen_entries() {
        assert_eq!(BUILTIN_ACP.len(), 17);
        assert_eq!(AgentId::all().len(), 21); // 4 受管 + 17 内置通用
    }

    #[test]
    fn parse_managed_and_generic() {
        assert_eq!(AgentId::parse("opencode"), Some(AgentId::OpenCode));
        assert_eq!(AgentId::parse("WB"), Some(AgentId::WorkBuddy));
        assert_eq!(
            AgentId::parse("claude-agent"),
            Some(AgentId::Generic("claude-agent".into()))
        );
        assert_eq!(AgentId::parse("not-an-agent"), None);
    }

    #[test]
    fn generic_display_and_args() {
        let a = AgentId::Generic("claude-agent".into());
        assert_eq!(a.display(), "Claude Agent");
        assert_eq!(a.default_args(), vec!["-y", "@agentclientprotocol/claude-agent-acp"]);
        assert!(!a.is_managed());
        assert!(AgentId::OpenCode.is_managed());
    }

    #[test]
    fn slug_rules_reject_reserved_and_invalid() {
        assert!(slug_valid("my-acp"));
        assert!(!slug_valid("OpenCode"));
        assert!(!slug_valid("claude-agent"));
        assert!(!slug_valid("bad id"));
        assert!(!slug_valid("-bad"));
    }
}
