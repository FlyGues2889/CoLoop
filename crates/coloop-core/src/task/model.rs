//! 任务数据模型、状态常量与纯函数工具（不含 SQLite 存取）。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub fn status_label(s: &str) -> &'static str {
    match s {
        "draft" => "草稿",
        "awaiting_approval" => "待审批",
        "running" => "执行中",
        "review" => "待审查",
        "merged" => "已合并",
        "completed" => "已完成",
        "terminated" => "已终止",
        "failed" => "失败",
        _ => "未知",
    }
}

pub fn is_done_status(s: &str) -> bool {
    s == "merged" || s == "completed"
}

pub const STATUSES: &[&str] = &[
    "draft",
    "awaiting_approval",
    "running",
    "review",
    "merged",
    "completed",
    "terminated",
    "failed",
];

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AcceptanceItem {
    pub text: String,
    #[serde(default)]
    pub done: bool,
    /// AI 逐条验收后的说明（可选）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Agent 提出的板块建议（需人工审批后才允许开工）
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SectorProposal {
    /// 建议的板块 id（必须来自项目地图的板块 id）
    pub sectors: Vec<String>,
    /// Agent 原始回复（截断保存）
    pub raw: String,
    pub at: i64,
}

/// 任务完成时生成的知识候选：在任务内确认（写入知识库）或忽略
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct KnowledgeCandidate {
    pub text: String,
    /// norm（规范）| consensus（共识）
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub at: i64,
}

/// 由任务标题与正文生成一条知识候选（通知与状态判断留在任务里，不直接写入知识库）
pub fn make_knowledge_candidate(title: &str, goal: &str) -> KnowledgeCandidate {
    let brief: String = goal.trim().chars().take(120).collect();
    let text = format!(
        "任务「{}」完成：{}",
        title.trim(),
        brief.replace(['\n', '\r'], " ")
    );
    KnowledgeCandidate {
        text: text.chars().take(200).collect(),
        kind: "norm".to_string(),
        at: chrono::Utc::now().timestamp(),
    }
}

/// 接力计划中的单步执行配置（Agent / 模型 / 思考强度）。
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct RelayStep {
    pub agent: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub thought_level: Option<String>,
    #[serde(default)]
    pub thought_config_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Task {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub goal: String,
    #[serde(default)]
    pub acceptance: Vec<AcceptanceItem>,
    /// 验收标准来源：ai（AI 生成）| manual（手工填写）
    #[serde(default)]
    pub acceptance_mode: String,
    /// Agent id：opencode / workbuddy / dsh
    #[serde(default)]
    pub agent: String,
    /// 最近一次派发时该 Agent 生效的模型
    #[serde(default)]
    pub model: Option<String>,
    /// 思考强度配置项 id（来自 Agent 的 ACP configOptions，例如 thought_level）
    #[serde(default)]
    pub thought_config_id: Option<String>,
    /// 思考强度配置值（例如 low / medium / high），None = 平台默认
    #[serde(default)]
    pub thought_level: Option<String>,
    /// 主板块 id（来自项目地图；兼容旧任务，取多选列表第一个）
    #[serde(default)]
    pub sector: Option<String>,
    /// 多选板块 id 列表
    #[serde(default)]
    pub sectors: Vec<String>,
    /// 板块决定方式：fixed（人工选择，默认）| agent（Agent 提案 + 人工审批）
    #[serde(default)]
    pub sector_mode: String,
    /// Agent 模式下是否已审批通过
    #[serde(default)]
    pub sector_approved: bool,
    /// Agent 提出的板块建议
    #[serde(default)]
    pub proposal: Option<SectorProposal>,
    /// draft | running | review | merged | terminated | failed
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub worktree: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    /// 最近一次执行结束时 AI 的最终回复
    #[serde(default)]
    pub last_reply: Option<String>,
    /// 最近一次执行错误（如果有）
    #[serde(default)]
    pub last_error: Option<String>,
    /// 最近一次执行修改的文件（相对项目根目录）
    #[serde(default)]
    pub changed_files: Vec<String>,
    /// 引用的旧任务 id：本任务完成/合并时，这些任务一并标记为已完成
    #[serde(default)]
    pub refs: Vec<String>,
    /// 被后续任务引用并一并完成时，记录来源任务 id
    #[serde(default)]
    pub resolved_by: Option<String>,
    /// 绑定的协作契约 id（同一协作组的子任务共享同一契约）
    #[serde(default)]
    pub contract_id: Option<String>,
    /// 派发时锁定的契约版本（契约升版后旧版本任务需重新对齐）
    #[serde(default)]
    pub contract_version: u32,
    /// 本任务负责的契约条款号，如 C1
    #[serde(default)]
    pub contract_clause: Option<String>,
    /// 任务完成时生成的知识候选（在任务内确认或忽略）
    #[serde(default)]
    pub knowledge_candidate: Option<KnowledgeCandidate>,
    /// 所属对比批次 id（`cb-` + 8hex）；普通 / 接力任务为空
    #[serde(default)]
    pub collab_batch_id: Option<String>,
    /// 对比批次角色：`candidate`（候选）/ `primary`（已晋升主任务）
    #[serde(default)]
    pub collab_role: Option<String>,
    /// 批次内候选序号（1 起）
    #[serde(default)]
    pub candidate_index: Option<u32>,
    /// 接力计划（有序）；非接力任务为空
    #[serde(default)]
    pub relay_plan: Option<Vec<RelayStep>>,
    /// 当前接力回合在 `relay_plan` 中的下标（0 起）
    #[serde(default)]
    pub relay_index: Option<u32>,
}

/// 旧版 JSON 路径（仅用于首次自动迁移与兜底读取，新数据不落 JSON）。
pub fn tasks_path(root: &Path) -> PathBuf {
    root.join(".project-os").join("tasks.json")
}

pub fn new_task_id() -> String {
    format!(
        "t-{:08x}",
        (chrono::Utc::now().timestamp_millis() as u64) & 0xffff_ffff
    )
}

/// 归一化引用任务 id 列表：去除空白与重复、剔除自引用，并兼容旧数据里被按字符拆开的 id 数组
pub fn normalize_refs(raw: &[String], self_id: Option<&str>) -> Vec<String> {
    let parts: Vec<String> = raw
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let mut out: Vec<String> = if !parts.is_empty() && parts.iter().all(|x| x.chars().count() <= 1)
    {
        let joined = parts.concat();
        let mut ids = Vec::new();
        let mut cur = String::new();
        for ch in joined.chars() {
            if ch == 't' && !cur.is_empty() && (cur.starts_with("t-") || cur.len() > 2) {
                ids.push(cur);
                cur = ch.to_string();
            } else {
                cur.push(ch);
            }
        }
        if !cur.is_empty() {
            ids.push(cur);
        }
        if ids.is_empty() { vec![joined] } else { ids }
    } else {
        parts
    };
    let mut dedup: Vec<String> = Vec::new();
    for id in out.drain(..) {
        if self_id.map(|s| s == id).unwrap_or(false) {
            continue;
        }
        if !dedup.contains(&id) {
            dedup.push(id);
        }
    }
    dedup
}
