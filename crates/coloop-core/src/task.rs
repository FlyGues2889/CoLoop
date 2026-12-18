//! 任务存储：`.project-os/tasks.json`（随 Git 版本化）。
//! 状态机：draft → running → review → merged / completed / terminated / failed。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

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

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Task {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub goal: String,
    #[serde(default)]
    pub acceptance: Vec<AcceptanceItem>,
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
}

pub fn tasks_path(root: &Path) -> PathBuf {
    root.join(".project-os").join("tasks.json")
}

pub fn new_task_id() -> String {
    format!(
        "t-{:08x}",
        (chrono::Utc::now().timestamp_millis() as u64) & 0xffff_ffff
    )
}

pub fn load_tasks(root: &Path) -> Vec<Task> {
    std::fs::read_to_string(tasks_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<Task>>(&t).ok())
        .unwrap_or_default()
}

pub fn save_tasks(root: &Path, tasks: &[Task]) -> Result<(), String> {
    let p = tasks_path(root);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建 .project-os 失败：{e}"))?;
    }
    let text = serde_json::to_string_pretty(tasks).map_err(|e| format!("序列化任务失败：{e}"))?;
    std::fs::write(&p, text).map_err(|e| format!("写入任务失败：{e}"))
}

/// 新建或更新任务；`task.id` 为空时新建。返回最新任务列表（新任务排最前）
pub fn upsert_task(root: &Path, task: &Task) -> Result<Vec<Task>, String> {
    let mut tasks = load_tasks(root);
    let now = chrono::Utc::now().timestamp();
    let mut t = task.clone();
    if t.id.trim().is_empty() {
        t.id = new_task_id();
        t.created_at = now;
        if t.status.trim().is_empty() {
            t.status = "draft".to_string();
        }
        t.updated_at = now;
        tasks.insert(0, t);
    } else {
        t.updated_at = now;
        if t.created_at == 0 {
            t.created_at = now;
        }
        if let Some(slot) = tasks.iter_mut().find(|x| x.id == t.id) {
            *slot = t;
        } else {
            tasks.insert(0, t);
        }
    }
    save_tasks(root, &tasks)?;
    Ok(tasks)
}

pub fn delete_task(root: &Path, id: &str) -> Result<Vec<Task>, String> {
    let mut tasks = load_tasks(root);
    tasks.retain(|t| t.id != id);
    save_tasks(root, &tasks)?;
    Ok(tasks)
}

pub fn get_task(root: &Path, id: &str) -> Option<Task> {
    load_tasks(root).into_iter().find(|t| t.id == id)
}

pub fn set_status(root: &Path, id: &str, status: &str, patch: impl FnOnce(&mut Task)) -> Option<Task> {
    let mut tasks = load_tasks(root);
    let slot = tasks.iter_mut().find(|t| t.id == id)?;
    slot.status = status.to_string();
    slot.updated_at = chrono::Utc::now().timestamp();
    patch(slot);
    let out = slot.clone();
    let _ = save_tasks(root, &tasks);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_crud_roundtrip() {
        let root = std::env::temp_dir().join(format!("coloop-task-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mut t = Task {
            title: "示例".into(),
            goal: "做点什么".into(),
            agent: "opencode".into(),
            acceptance: vec![AcceptanceItem {
                text: "文件存在".into(),
                done: false,
            }],
            ..Default::default()
        };
        let list = upsert_task(&root, &t).unwrap();
        assert_eq!(list.len(), 1);
        assert!(list[0].id.starts_with("t-"));
        assert_eq!(list[0].status, "draft");
        let id = list[0].id.clone();

        t.id = id.clone();
        t.title = "改过".into();
        let list = upsert_task(&root, &t).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].title, "改过");

        let got = get_task(&root, &id).unwrap();
        assert_eq!(got.title, "改过");

        let list = delete_task(&root, &id).unwrap();
        assert!(list.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
