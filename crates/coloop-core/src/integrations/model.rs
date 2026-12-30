use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const CONFIG_FILE: &str = ".project-os/integrations.json";
pub const SKILLS_DIR: &str = ".project-os/skills";

const AGENT_OPENCODE: &str = "OpenCode";
const AGENT_WORKBUDDY: &str = "WorkBuddy";
const AGENT_DSH: &str = "DSH";
const AGENT_DOUBAO: &str = "豆包";
const AGENT_CLAUDE: &str = "Claude Code";
const AGENT_CODEX: &str = "Codex";
const AGENT_ANTIGRAVITY: &str = "Antigravity";

pub(crate) const ID_OPENCODE: &str = "opencode";
pub(crate) const ID_WORKBUDDY: &str = "workbuddy";
pub(crate) const ID_DSH: &str = "dsh";
pub(crate) const ID_DOUBAO: &str = "doubao";
pub(crate) const ID_CLAUDE: &str = "claude";
pub(crate) const ID_CODEX: &str = "codex";
pub(crate) const ID_ANTIGRAVITY: &str = "antigravity";

#[derive(Debug, Clone, Copy)]
pub(crate) struct PlatformDef {
    pub(crate) id: &'static str,
    pub(crate) name: &'static str,
}

pub(crate) const PLATFORM_DEFS: &[PlatformDef] = &[
    PlatformDef {
        id: ID_OPENCODE,
        name: AGENT_OPENCODE,
    },
    PlatformDef {
        id: ID_WORKBUDDY,
        name: AGENT_WORKBUDDY,
    },
    PlatformDef {
        id: ID_DSH,
        name: AGENT_DSH,
    },
    PlatformDef {
        id: ID_DOUBAO,
        name: AGENT_DOUBAO,
    },
    PlatformDef {
        id: ID_CLAUDE,
        name: AGENT_CLAUDE,
    },
    PlatformDef {
        id: ID_CODEX,
        name: AGENT_CODEX,
    },
    PlatformDef {
        id: ID_ANTIGRAVITY,
        name: AGENT_ANTIGRAVITY,
    },
];

pub(crate) fn platform_name(id: &str) -> &'static str {
    PLATFORM_DEFS
        .iter()
        .find(|p| p.id == id)
        .map(|p| p.name)
        .unwrap_or("未知平台")
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct PlatformSource {
    pub platform_id: String,
    pub platform_name: String,
    /// 该平台上的配置或 Skill 目录位置（不含 env / header 等凭据）
    pub path: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct PlatformInfo {
    pub id: String,
    pub name: String,
    /// 本机是否探测到该 Agent 平台（配置目录、配置文件或 Skill 目录存在）
    pub available: bool,
    /// 探测到的配置位置
    pub paths: Vec<String>,
    pub mcp_count: usize,
    pub skill_count: usize,
    pub warning_count: usize,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SharedMcp {
    pub name: String,
    pub transport: String,
    /// 提供该 MCP 的平台显示名（与 sources 对应）
    pub platforms: Vec<String>,
    pub sources: Vec<PlatformSource>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SharedSkill {
    pub name: String,
    /// 提供该 Skill 的平台显示名（与 sources 对应）
    pub platforms: Vec<String>,
    pub sources: Vec<PlatformSource>,
}

/// 知识库「共享 MCP / Skill」数据：全部来自本机探测，前端不做硬编码。
#[derive(Debug, Clone, Default, Serialize)]
pub struct SharedIntegrations {
    pub platforms: Vec<PlatformInfo>,
    pub mcps: Vec<SharedMcp>,
    pub skills: Vec<SharedSkill>,
    pub warnings: Vec<String>,
    pub scanned_at: i64,
}

#[derive(Debug, Clone, Default)]
pub struct SkillInfo {
    pub name: String,
    pub agents: Vec<String>,
    pub sources: Vec<PlatformSource>,
    pub dir: PathBuf,
}

#[derive(Debug, Clone, Default)]
pub struct McpInfo {
    pub name: String,
    pub transport: String,
    pub agents: Vec<String>,
    pub sources: Vec<PlatformSource>,
    pub from_machine: bool,
    pub from_extra: bool,
}

#[derive(Debug, Clone, Default)]
pub struct MachineScan {
    pub platforms: Vec<PlatformInfo>,
    pub skills: Vec<SkillInfo>,
    pub mcps: Vec<McpInfo>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct MaterializeOutcome {
    pub copied: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct ProjectIntegrations {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub mcp_enabled: Vec<String>,
    #[serde(default)]
    pub extra_skill_paths: Vec<String>,
    #[serde(default)]
    pub extra_mcp: BTreeMap<String, ExtraMcp>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct ExtraMcp {
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default, rename = "type", alias = "transport")]
    pub transport: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
}
