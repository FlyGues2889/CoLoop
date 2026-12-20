//! Agent 注册表：可执行路径、参数、默认模型、策略注入方式。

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentId {
    OpenCode,
    WorkBuddy,
    Dsh,
    Doubao,
}

impl AgentId {
    pub fn all() -> [AgentId; 4] {
        [AgentId::OpenCode, AgentId::WorkBuddy, AgentId::Dsh, AgentId::Doubao]
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "opencode" => Some(AgentId::OpenCode),
            "workbuddy" | "wb" | "codebuddy" => Some(AgentId::WorkBuddy),
            "dsh" => Some(AgentId::Dsh),
            "doubao" | "doubao-cli" | "db" => Some(AgentId::Doubao),
            _ => None,
        }
    }

    pub fn id(&self) -> &'static str {
        match self {
            AgentId::OpenCode => "opencode",
            AgentId::WorkBuddy => "workbuddy",
            AgentId::Dsh => "dsh",
            AgentId::Doubao => "doubao",
        }
    }

    pub fn display(&self) -> &'static str {
        match self {
            AgentId::OpenCode => "OpenCode",
            AgentId::WorkBuddy => "WorkBuddy Code",
            AgentId::Dsh => "DSH (DeepSeek Harness)",
            AgentId::Doubao => "豆包 (Doubao)",
        }
    }

    pub fn default_bin(&self) -> &'static str {
        match self {
            AgentId::OpenCode => DEFAULT_OPENCODE_BIN,
            AgentId::WorkBuddy => DEFAULT_WORKBUDDY_BIN,
            AgentId::Dsh => DEFAULT_DSH_BIN,
            AgentId::Doubao => DEFAULT_DOUBAO_BIN,
        }
    }

    pub fn default_args(&self) -> Vec<String> {
        match self {
            AgentId::OpenCode => vec!["acp".to_string()],
            AgentId::WorkBuddy => vec![DEFAULT_WORKBUDDY_SCRIPT.to_string()],
            AgentId::Dsh => vec!["--profile".to_string(), "acp".to_string()],
            AgentId::Doubao => vec!["acp".to_string(), "serve".to_string()],
        }
    }

    /// 可执行文件：`COLOOP_<ID>_BIN` 环境变量 > 界面自定义 > 内置默认（存在时）> 常见目录/PATH 自动发现
    pub fn bin(&self) -> String {
        let key = format!("COLOOP_{}_BIN", self.id().to_ascii_uppercase());
        if let Ok(v) = std::env::var(&key) {
            let v = v.trim().to_string();
            if !v.is_empty() {
                return v;
            }
        }
        if let Some(b) = override_of(*self).and_then(|o| o.bin) {
            let b = b.trim().to_string();
            if !b.is_empty() {
                return b;
            }
        }
        let d = self.default_bin().to_string();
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
        }
        candidates.into_iter().find(|p| p.is_file()).map(|p| p.to_string_lossy().to_string())
    }

    /// 参数：`COLOOP_<ID>_ARGS`（空格分隔）可覆盖，其次用户在界面里保存的自定义参数
    pub fn args(&self) -> Vec<String> {
        let key = format!("COLOOP_{}_ARGS", self.id().to_ascii_uppercase());
        if let Ok(v) = std::env::var(&key) {
            return split_args(&v);
        }
        if let Some(a) = override_of(*self).and_then(|o| o.args) {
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

    /// 可执行文件来源：env（环境变量覆盖）/ custom（界面自定义）/ detected（自动发现）/ default（内置默认）
    pub fn bin_source(&self) -> &'static str {
        let key = format!("COLOOP_{}_BIN", self.id().to_ascii_uppercase());
        if std::env::var(&key).map(|v| !v.trim().is_empty()).unwrap_or(false) {
            return "env";
        }
        if let Some(b) = override_of(*self).and_then(|o| o.bin) {
            if !b.trim().is_empty() {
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
pub fn override_of(agent: AgentId) -> Option<CliOverride> {
    load_overrides().get(agent.id()).cloned()
}

/// 保存自定义 CLI 配置；bin / args 传空表示清除对应覆盖。返回保存后的配置（全部为空时返回 None）。
pub fn set_override(
    agent: AgentId,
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
pub fn clear_override(agent: AgentId) -> Result<bool, String> {
    let mut map = load_overrides();
    let existed = map.remove(agent.id()).is_some();
    if existed {
        save_overrides(&map)?;
        invalidate_agent_state(agent);
    }
    Ok(existed)
}

/// 换了 CLI 路径/参数后，旧 CLI 的自检与模型缓存不再可信
fn invalidate_agent_state(agent: AgentId) {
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
