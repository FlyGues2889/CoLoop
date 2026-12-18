//! Agent 注册表：可执行路径、参数、默认模型、策略注入方式。

use std::path::PathBuf;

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

    /// 可执行文件：`COLOOP_<ID>_BIN` 环境变量可覆盖
    pub fn bin(&self) -> String {
        let key = format!("COLOOP_{}_BIN", self.id().to_ascii_uppercase());
        std::env::var(&key).unwrap_or_else(|_| self.default_bin().to_string())
    }

    /// 参数：`COLOOP_<ID>_ARGS`（空格分隔）可覆盖
    pub fn args(&self) -> Vec<String> {
        let key = format!("COLOOP_{}_ARGS", self.id().to_ascii_uppercase());
        match std::env::var(&key) {
            Ok(v) => v.split_whitespace().map(|s| s.to_string()).collect(),
            Err(_) => self.default_args(),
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
        PathBuf::from(self.bin()).exists()
    }
}
