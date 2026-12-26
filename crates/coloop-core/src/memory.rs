//! 项目记忆：`.project-os/memory.json`（随 Git 版本化）。
//!
//! 记住每个项目上次的选择：默认 Agent、各 Agent 的模型与思考强度、权限确认超时、
//! 板块决定方式（chip，不记具体板块）、无人值守开关、分支页筛选。新建任务时直接回填，不必每次重选。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const DEFAULT_ASK_TIMEOUT_SECS: u64 = 120;
pub const MIN_ASK_TIMEOUT_SECS: u64 = 10;
pub const MAX_ASK_TIMEOUT_SECS: u64 = 600;

/// 某个 Agent 上次用的模型与思考强度
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AgentPref {
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub thought_config_id: Option<String>,
    #[serde(default)]
    pub thought_level: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProjectMemory {
    #[serde(default = "default_version")]
    pub version: u32,
    /// 新建任务默认选中的 Agent id
    #[serde(default)]
    pub default_agent: Option<String>,
    /// 各 Agent 的模型 / 思考强度偏好
    #[serde(default)]
    pub agents: BTreeMap<String, AgentPref>,
    /// 权限确认超时（秒）
    #[serde(default)]
    pub ask_timeout_secs: Option<u64>,
    /// 板块决定方式：fixed | agent（只记到 chip，不记具体板块）
    #[serde(default)]
    pub sector_mode: Option<String>,
    /// 新建任务时「无人值守模式」是否打开（旧字段；新任务改用 `default_permission_preset`）
    #[serde(default)]
    pub unattended: Option<bool>,
    /// 项目默认权限预设：`supervised | accept_edits | auto | full`
    #[serde(default)]
    pub default_permission_preset: Option<String>,
    /// 分支页上次停留的筛选
    #[serde(default)]
    pub branch_filter: Option<String>,
    /// 新建任务上次使用的分类
    #[serde(default)]
    pub last_category: Option<String>,
    #[serde(default)]
    pub updated_at: i64,
}

fn default_version() -> u32 {
    1
}

/// 局部更新：缺省字段表示不改；字符串传空串表示清空
#[derive(Debug, Clone, Deserialize, Default)]
pub struct MemoryPatch {
    #[serde(default)]
    pub default_agent: Option<String>,
    #[serde(default)]
    pub agents: Option<BTreeMap<String, AgentPref>>,
    #[serde(default)]
    pub ask_timeout_secs: Option<u64>,
    #[serde(default)]
    pub sector_mode: Option<String>,
    #[serde(default)]
    pub unattended: Option<bool>,
    #[serde(default)]
    pub default_permission_preset: Option<String>,
    #[serde(default)]
    pub branch_filter: Option<String>,
    #[serde(default)]
    pub last_category: Option<String>,
}

fn clean_opt(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

pub fn clamp_timeout(secs: u64) -> u64 {
    secs.clamp(MIN_ASK_TIMEOUT_SECS, MAX_ASK_TIMEOUT_SECS)
}

pub fn memory_path(root: &Path) -> PathBuf {
    root.join(".project-os").join("memory.json")
}

pub fn load_memory(root: &Path) -> ProjectMemory {
    let mut mem: ProjectMemory = std::fs::read_to_string(memory_path(root))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    mem.ask_timeout_secs = mem.ask_timeout_secs.map(clamp_timeout);
    mem
}

pub fn save_memory(root: &Path, mem: &ProjectMemory) -> Result<(), String> {
    let p = memory_path(root);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建 .project-os 失败：{e}"))?;
    }
    let text = serde_json::to_string_pretty(mem).map_err(|e| format!("序列化项目记忆失败：{e}"))?;
    std::fs::write(&p, text).map_err(|e| format!("写入项目记忆失败：{e}"))
}

/// 合并局部更新并落盘，返回最新记忆
pub fn apply_patch(root: &Path, patch: &MemoryPatch) -> Result<ProjectMemory, String> {
    let mut mem = load_memory(root);
    if let Some(a) = &patch.default_agent {
        mem.default_agent = clean_opt(a);
    }
    if let Some(map) = &patch.agents {
        let mut out: BTreeMap<String, AgentPref> = BTreeMap::new();
        for (id, pref) in map {
            let id = id.trim();
            if id.is_empty() {
                continue;
            }
            out.insert(
                id.to_string(),
                AgentPref {
                    model: pref.model.as_deref().and_then(clean_opt),
                    thought_config_id: pref.thought_config_id.as_deref().and_then(clean_opt),
                    thought_level: pref.thought_level.as_deref().and_then(clean_opt),
                },
            );
        }
        mem.agents = out;
    }
    if let Some(secs) = patch.ask_timeout_secs {
        mem.ask_timeout_secs = Some(clamp_timeout(secs));
    }
    if let Some(mode) = &patch.sector_mode {
        mem.sector_mode = match mode.trim() {
            "agent" => Some("agent".to_string()),
            "fixed" => Some("fixed".to_string()),
            _ => mem.sector_mode,
        };
    }
    if let Some(v) = patch.unattended {
        mem.unattended = Some(v);
    }
    if let Some(preset) = &patch.default_permission_preset {
        mem.default_permission_preset =
            crate::policy::PermissionPreset::parse(preset).map(|p| p.as_str().to_string());
    }
    if let Some(f) = &patch.branch_filter {
        mem.branch_filter = clean_opt(f);
    }
    if let Some(c) = &patch.last_category {
        mem.last_category = clean_opt(c);
    }
    mem.updated_at = chrono::Utc::now().timestamp();
    save_memory(root, &mem)?;
    Ok(mem)
}

/// 派发时的权限确认超时：显式传入优先，其次项目记忆，最后默认值
pub fn resolve_ask_timeout(root: &Path, provided: Option<u64>) -> u64 {
    if let Some(v) = provided {
        return clamp_timeout(v);
    }
    load_memory(root)
        .ask_timeout_secs
        .unwrap_or(DEFAULT_ASK_TIMEOUT_SECS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patch_merges_and_clamps() {
        let root = std::env::temp_dir().join(format!("coloop-mem-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        // 没有记忆文件时给出默认值
        assert_eq!(resolve_ask_timeout(&root, None), DEFAULT_ASK_TIMEOUT_SECS);

        let mem = apply_patch(
            &root,
            &MemoryPatch {
                default_agent: Some("opencode".into()),
                ask_timeout_secs: Some(5),
                sector_mode: Some("agent".into()),
                unattended: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(mem.default_agent.as_deref(), Some("opencode"));
        assert_eq!(mem.ask_timeout_secs, Some(MIN_ASK_TIMEOUT_SECS));
        assert_eq!(mem.sector_mode.as_deref(), Some("agent"));
        assert_eq!(mem.unattended, Some(true));
        assert_eq!(resolve_ask_timeout(&root, None), MIN_ASK_TIMEOUT_SECS);
        assert_eq!(resolve_ask_timeout(&root, Some(300)), 300);

        // 局部更新不动其他字段；空串清空
        let mem = apply_patch(
            &root,
            &MemoryPatch {
                default_agent: Some("".into()),
                agents: Some(BTreeMap::from([(
                    "dsh".to_string(),
                    AgentPref {
                        model: Some(" deepseek ".into()),
                        thought_config_id: Some("thought_level".into()),
                        thought_level: Some("high".into()),
                    },
                )])),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(mem.default_agent, None);
        assert_eq!(mem.sector_mode.as_deref(), Some("agent"));
        assert_eq!(mem.unattended, Some(true));
        assert_eq!(mem.agents["dsh"].model.as_deref(), Some("deepseek"));
        assert_eq!(mem.agents["dsh"].thought_level.as_deref(), Some("high"));

        let reloaded = load_memory(&root);
        assert_eq!(reloaded.agents.len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }
}
