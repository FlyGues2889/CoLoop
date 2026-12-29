use crate::gate::GateResult;
use coloop_core::gitops::PrecheckResult;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
/// 任务分支最近一次合并预检结果（存进 task-meta.json）
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct PrecheckInfo {
    #[serde(default)]
    pub branch: String,
    #[serde(default)]
    pub target: String,
    #[serde(default)]
    pub clean: bool,
    #[serde(default)]
    pub conflicts: Vec<String>,
    #[serde(default)]
    pub message: String,
}

impl From<PrecheckResult> for PrecheckInfo {
    fn from(p: PrecheckResult) -> Self {
        Self {
            branch: p.branch,
            target: p.target,
            clean: p.clean,
            conflicts: p.conflicts,
            message: p.message,
        }
    }
}

#[allow(dead_code)]
pub const CATEGORIES: &[&str] = &["修复", "新增", "删除", "优化", "重构", "文档", "询问"];
/// 询问分类：只回答问题、给出建议，不修改文件，也不涉及板块
pub const INQUIRY_CATEGORY: &str = "询问";

/// 权限预设四档（与 `coloop_core::policy::PermissionPreset` 对应）
pub const PRESET_SUPERVISED: &str = "supervised";
pub const PRESET_FULL: &str = "full";

pub fn valid_preset(s: &str) -> bool {
    coloop_core::policy::PermissionPreset::parse(s).is_some()
}

/// 生效档位：显式值 > 旧无人值守（映射 full）> 项目默认 > supervised。
/// 返回 `(档位, 是否显式指定)`。
pub fn resolve_preset(
    explicit: Option<&str>,
    mem_default: Option<&str>,
    unattended: bool,
) -> (String, bool) {
    if let Some(p) = explicit.and_then(coloop_core::policy::PermissionPreset::parse) {
        return (p.as_str().to_string(), true);
    }
    if unattended {
        return (PRESET_FULL.to_string(), false);
    }
    if let Some(p) = mem_default.and_then(coloop_core::policy::PermissionPreset::parse) {
        return (p.as_str().to_string(), false);
    }
    (PRESET_SUPERVISED.to_string(), false)
}

/// 读取旧的无人值守任务 id 列表（兼容 `unattended.json`，新数据走 `permission_preset`）
pub(super) fn load_unattended_ids(root: &Path) -> Vec<String> {
    std::fs::read_to_string(root.join(".project-os").join("unattended.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<String>>(&t).ok())
        .unwrap_or_default()
}
pub(super) const LEGACY_CATEGORIES: &[&str] = &[
    "修复",
    "新增",
    "增加功能",
    "删除",
    "优化",
    "重构",
    "文档",
    "询问",
];

pub fn is_inquiry_category(category: &str) -> bool {
    category.trim() == INQUIRY_CATEGORY
}

/// 任务分支正在解决与主分支的合并冲突
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct MergeState {
    #[serde(default)]
    pub main_head: String,
    #[serde(default)]
    pub conflicts: Vec<String>,
    #[serde(default)]
    pub started_at: i64,
}

/// 任务某一次执行结束时保存的最终回复
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct ReplyEntry {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub ts: i64,
    #[serde(default)]
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct TaskMeta {
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub archived_at: i64,
    #[serde(default)]
    pub started_at: i64,
    #[serde(default)]
    pub ended_at: i64,
    #[serde(default)]
    pub gate_result: Option<GateResult>,
    #[serde(default)]
    pub merge_state: Option<MergeState>,
    /// 用户在任务执行中额外批准的修改范围（相对工作区根目录；目录或具体文件）
    #[serde(default)]
    pub extra_scopes: Vec<String>,
    /// 最近一次自动预检（提交后同步主分支时刷新）
    #[serde(default)]
    pub precheck: Option<PrecheckInfo>,
    /// 多轮执行的历史回复（按时间从旧到新追加）
    #[serde(default)]
    pub replies: Vec<ReplyEntry>,
    /// 文件已回退到某个回合，但 Agent 会话没法回退：下一次继续会话要开新会话并带交接说明
    #[serde(default)]
    pub session_desynced: bool,
    /// 最近一次回退到的回合号（0 = 未回退过）
    #[serde(default)]
    pub reverted_turn: u32,
    /// 显式指定的权限预设（`supervised | accept_edits | auto | full`；缺省走项目默认）
    #[serde(default)]
    pub permission_preset: Option<String>,
    /// 委派来源：父任务 id（由 Agent 通过 `delegate_task` 工具创建的子任务才有）
    #[serde(default)]
    pub parent_id: Option<String>,
    /// 委派原因：Agent 说明为什么拆分、和父任务的关系
    #[serde(default)]
    pub delegate_reason: String,
}

/// 旧版 JSON 路径（仅用于首次自动迁移与兜底读取，新数据不落 JSON）。
pub fn meta_path(root: &Path) -> PathBuf {
    root.join(".project-os").join("task-meta.json")
}
/// 归档保留天数：归档状态保持超过该天数的任务，在启动回收时自动清除（连同任务行）。
pub const ARCHIVE_RETENTION_DAYS: i64 = 30;
