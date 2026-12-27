//! 任务扩展元数据：分类、归档、起止时间与测试门禁结果。
//!
//! 这些字段不进 coloop-core 的 `Task` 结构，而是按任务 id 存在
//! `.project-os/task-meta.json`；返回给前端的任务 JSON 在边界处合并这些字段。
//! 同时兼容旧数据：旧任务的 `title` 直接存的是预设分类（如「优化」「修复」），
//! 读出时拆成 `category` + 由任务说明派生的标题。

use crate::gate::{self, GateResult};
use coloop_core::gitops::PrecheckResult;
use coloop_core::task::{self, Task};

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
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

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
fn load_unattended_ids(root: &Path) -> Vec<String> {
    std::fs::read_to_string(root.join(".project-os").join("unattended.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<String>>(&t).ok())
        .unwrap_or_default()
}
const LEGACY_CATEGORIES: &[&str] = &[
    "修复", "新增", "增加功能", "删除", "优化", "重构", "文档", "询问",
];

pub fn is_inquiry_category(category: &str) -> bool {
    category.trim() == INQUIRY_CATEGORY
}

static META_LOCK: Mutex<()> = Mutex::new(());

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

pub fn meta_path(root: &Path) -> PathBuf {
    root.join(".project-os").join("task-meta.json")
}

pub fn load_all(root: &Path) -> HashMap<String, TaskMeta> {
    std::fs::read_to_string(meta_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<HashMap<String, TaskMeta>>(&t).ok())
        .unwrap_or_default()
}

pub fn save_all(root: &Path, map: &HashMap<String, TaskMeta>) -> Result<(), String> {
    let p = meta_path(root);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建 .project-os 失败：{e}"))?;
    }
    let text =
        serde_json::to_string_pretty(map).map_err(|e| format!("序列化任务元数据失败：{e}"))?;
    std::fs::write(&p, text).map_err(|e| format!("写入任务元数据失败：{e}"))
}

pub fn get(root: &Path, id: &str) -> TaskMeta {
    load_all(root).remove(id).unwrap_or_default()
}

pub fn update(
    root: &Path,
    id: &str,
    patch: impl FnOnce(&mut TaskMeta),
) -> Result<TaskMeta, String> {
    let _guard = META_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load_all(root);
    let entry = all.entry(id.to_string()).or_default();
    patch(entry);
    let out = entry.clone();
    save_all(root, &all)?;
    Ok(out)
}

pub fn update_many(
    root: &Path,
    ids: &[String],
    mut patch: impl FnMut(&mut TaskMeta),
) -> Result<(), String> {
    let _guard = META_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load_all(root);
    for id in ids {
        let entry = all.entry(id.clone()).or_default();
        patch(entry);
    }
    save_all(root, &all)
}

pub fn remove(root: &Path, id: &str) -> Result<(), String> {
    let _guard = META_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load_all(root);
    if all.remove(id).is_some() {
        save_all(root, &all)?;
    }
    Ok(())
}

/// 单行摘要：压缩空白后截取前 `max_chars` 个字符
pub fn goal_summary(goal: &str, max_chars: usize) -> String {
    let flat: String = goal.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = flat.chars().collect();
    if chars.len() <= max_chars {
        flat
    } else {
        format!("{}…", chars[..max_chars].iter().collect::<String>())
    }
}

pub fn is_legacy_category_title(title: &str) -> bool {
    LEGACY_CATEGORIES.contains(&title.trim())
}

/// 有效分类：优先取元数据里的 category；旧数据从 title 里识别预设分类
pub fn effective_category(task_title: &str, meta_category: &str) -> Option<String> {
    let c = meta_category.trim();
    if !c.is_empty() {
        return Some(c.to_string());
    }
    let t = task_title.trim();
    if LEGACY_CATEGORIES.contains(&t) {
        Some(if t == "增加功能" {
            "新增".to_string()
        } else {
            t.to_string()
        })
    } else {
        None
    }
}

/// 标题整理：空标题 / 仍是预设分类 / 「未命名任务」一律保留为空，展示时回退为「分类#ID」
pub fn clean_title(title: &str, _goal: &str, _category: &str) -> String {
    let t = title.trim();
    if t.is_empty() || t == "未命名任务" || LEGACY_CATEGORIES.contains(&t) {
        String::new()
    } else {
        t.to_string()
    }
}

/// 通知等场景用的展示标题（无元数据时用标题里携带的分类）
pub fn display_title(task: &Task) -> String {
    let title = clean_title(&task.title, &task.goal, "");
    if !title.is_empty() {
        return title;
    }
    let cat = effective_category(&task.title, "").unwrap_or_default();
    let cat = if cat.is_empty() { "任务".to_string() } else { cat };
    format!("{}#{}", cat, task.id)
}

/// 带分类元数据的展示标题：标题留空时显示「分类#ID」
pub fn display_title_with(task: &Task, meta: &TaskMeta) -> String {
    let title = clean_title(&task.title, &task.goal, "");
    if !title.is_empty() {
        return title;
    }
    let cat = effective_category(&task.title, &meta.category).unwrap_or_default();
    let cat = if cat.is_empty() { "任务".to_string() } else { cat };
    format!("{}#{}", cat, task.id)
}

/// 给前端的任务 JSON：合并扩展字段并统一展示标题。
///
/// `slim` 为 true 时是列表专用摘要：剥离详情重型字段
/// （`last_reply` / `replies` / `knowledge_candidate`），这些字段由前端按需调
/// `task_detail` 拉取并在本地缓存合并；列表只保留标题 / 摘要 / 状态等渲染字段。
fn enrich_task_inner(
    task: &Task,
    meta: &TaskMeta,
    mem_default: Option<&str>,
    unattended: bool,
    slim: bool,
) -> Value {
    let category = effective_category(&task.title, &meta.category).unwrap_or_default();
    let title = clean_title(&task.title, &task.goal, &category);
    let display = display_title_with(task, meta);
    let (permission_preset, permission_preset_explicit) =
        resolve_preset(meta.permission_preset.as_deref(), mem_default, unattended);
    let replies: Vec<ReplyEntry> = if slim {
        Vec::new()
    } else if !meta.replies.is_empty() {
        meta.replies
            .iter()
            .filter(|r| !r.text.trim().is_empty())
            .cloned()
            .collect()
    } else {
        task.last_reply
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|text| {
                vec![ReplyEntry {
                    text: text.to_string(),
                    ts: task.updated_at,
                    status: task.status.clone(),
                }]
            })
            .unwrap_or_default()
    };
    let mut v = serde_json::to_value(task).unwrap_or(Value::Null);
    if let Some(o) = v.as_object_mut() {
        // 列表摘要不带详情重型字段（任务结构里自带的也要剔除）
        if slim {
            o.remove("last_reply");
            o.remove("knowledge_candidate");
        }
        o.insert("title".into(), json!(title));
        o.insert("display_title".into(), json!(display));
        o.insert("category".into(), json!(category));
        o.insert("archived".into(), json!(meta.archived));
        o.insert("archived_at".into(), json!(meta.archived_at));
        o.insert("started_at".into(), json!(meta.started_at));
        o.insert("ended_at".into(), json!(meta.ended_at));
        o.insert("gate_result".into(), json!(meta.gate_result));
        o.insert("merge_state".into(), json!(meta.merge_state));
        if !slim {
            o.insert("replies".into(), json!(replies));
        }
        o.insert("session_desynced".into(), json!(meta.session_desynced));
        o.insert("reverted_turn".into(), json!(meta.reverted_turn));
o.insert("permission_preset".into(), json!(permission_preset));
        o.insert(
            "permission_preset_explicit".into(),
            json!(permission_preset_explicit),
        );
        o.insert("parent_id".into(), json!(meta.parent_id));
        o.insert("delegate_reason".into(), json!(meta.delegate_reason));
        o.insert("delegated".into(), json!(meta.parent_id.is_some()));
    }
    v
}

/// 完整任务 JSON（单任务返回）：含 `last_reply` / `replies` / `knowledge_candidate` 等详情字段。
pub fn enrich_task_with(
    task: &Task,
    meta: &TaskMeta,
    mem_default: Option<&str>,
    unattended: bool,
) -> Value {
    enrich_task_inner(task, meta, mem_default, unattended, false)
}

/// 列表专用摘要 JSON：不含 `last_reply` / `replies` / `knowledge_candidate`，其余字段与完整 enrich 一致。
pub fn enrich_task_slim_with(
    task: &Task,
    meta: &TaskMeta,
    mem_default: Option<&str>,
    unattended: bool,
) -> Value {
    enrich_task_inner(task, meta, mem_default, unattended, true)
}

pub fn enrich_task(root: &Path, task: &Task) -> Value {
let mem_default = coloop_core::memory::load_memory(root).default_permission_preset;
    let unattended = load_unattended_ids(root).contains(&task.id);
    let meta = get(root, &task.id);
    let mut v = enrich_task_with(task, &meta, mem_default.as_deref(), unattended);
    if let Some(o) = v.as_object_mut() {
        let turns = coloop_core::checkpoint::list(root, &task.id).turns.len();
        o.insert("checkpoint_turns".into(), json!(turns));
        let parent_title = meta
            .parent_id
            .as_deref()
            .and_then(|pid| task::get_task(root, pid))
            .map(|p| display_title(&p));
        o.insert("parent_title".into(), json!(parent_title));
    }
    v
}

/// 列表批量 enrich：`slim` 为 true 时剥离详情重型字段（见 [`enrich_task_inner`]）。
fn enrich_tasks_inner(root: &Path, tasks: &[Task], slim: bool) -> Vec<Value> {
    let all = load_all(root);
    let counts = coloop_core::checkpoint::turn_counts(root);
let mem_default = coloop_core::memory::load_memory(root).default_permission_preset;
    let unattended_ids = load_unattended_ids(root);
    let by_id: HashMap<&str, &Task> = tasks.iter().map(|t| (t.id.as_str(), t)).collect();
    tasks
        .iter()
        .map(|t| {
            let meta = all.get(&t.id).cloned().unwrap_or_default();
            let unattended = unattended_ids.contains(&t.id);
            let mut v = if slim {
                enrich_task_slim_with(t, &meta, mem_default.as_deref(), unattended)
            } else {
                enrich_task_with(t, &meta, mem_default.as_deref(), unattended)
            };
            if let Some(o) = v.as_object_mut() {
                let turns = counts.get(&t.id).copied().unwrap_or(0);
                o.insert("checkpoint_turns".into(), json!(turns));
                let parent_title = meta
                    .parent_id
                    .as_deref()
                    .and_then(|pid| by_id.get(pid))
                    .map(|p| display_title(p));
                o.insert("parent_title".into(), json!(parent_title));
            }
            v
        })
        .collect()
}

/// 完整列表 enrich：每条都带详情字段（单任务 / 局部返回场景使用）。
pub fn enrich_tasks(root: &Path, tasks: &[Task]) -> Vec<Value> {
    enrich_tasks_inner(root, tasks, false)
}

/// 列表专用摘要 enrich：不含 `last_reply` / `replies` / `knowledge_candidate`。
pub fn enrich_tasks_slim(root: &Path, tasks: &[Task]) -> Vec<Value> {
    enrich_tasks_inner(root, tasks, true)
}

/// 合并前的测试门禁检查：
/// - 未配置检查 / 测试命令时，`allow_unconfigured` 为 false 则拒绝（前端展示警告弹窗后可为 true 放行）；
/// - 已配置命令时，未运行、未通过或结果对应旧提交一律拒绝，不受 `allow_unconfigured` 影响。
pub fn gate_block_reason(
    root: &Path,
    task: &Task,
    branch: &str,
    allow_unconfigured: bool,
) -> Option<String> {
    let cfg = gate::load_config(root);
    if !cfg.is_configured() {
        if allow_unconfigured {
            return None;
        }
        return Some(
            "测试门禁未配置：请先在分支详情配置检查 / 测试命令，运行通过后再合并".to_string(),
        );
    }
    let meta = get(root, &task.id);
    let Some(res) = meta.gate_result else {
        return Some(
            "测试门禁未通过：已配置测试命令但尚未运行，请先在分支详情里运行测试".to_string(),
        );
    };
    if !res.passed {
        return Some(format!(
            "测试门禁未通过：{}。请在分支详情里查看输出并修复后重新运行",
            res.note
        ));
    }
    if let Some(head) = gate::rev_parse(root, branch) {
        if res.head.is_empty() || res.head != head {
            return Some("测试门禁结果已过期：测试之后任务分支又有新提交，请重新运行测试".to_string());
        }
    }
    None
}

/// 合并与派发前的前置任务校验：引用的任务必须全部已合并或已完成
pub fn refs_block_reason(tasks: &[Task], task: &Task) -> Option<String> {
    if task.refs.is_empty() {
        return None;
    }
    let mut pending: Vec<String> = Vec::new();
    for rid in task::normalize_refs(&task.refs, Some(&task.id)) {
        match tasks.iter().find(|t| t.id == rid) {
            Some(r) if task::is_done_status(&r.status) => {}
            Some(r) => pending.push(format!(
                "{}「{}」（{}）",
                r.id,
                display_title(r),
                task::status_label(r.status.trim())
            )),
            None => pending.push(format!("{rid}（不存在）")),
        }
    }
    if pending.is_empty() {
        None
    } else {
        Some(format!(
            "前置任务未完成：{}。请先完成或合并前置任务后再继续",
            pending.join("、")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use coloop_core::task::AcceptanceItem;

    #[test]
    fn resolve_preset_maps_legacy_defaults_and_explicit() {
        // 显式值生效
        assert_eq!(
            resolve_preset(Some("auto"), None, false),
            ("auto".to_string(), true)
        );
        // 旧无人值守映射为 full，优先于项目默认
        assert_eq!(
            resolve_preset(None, Some("auto"), true),
            ("full".to_string(), false)
        );
        // 显式值非法时回退到旧无人值守
        assert_eq!(
            resolve_preset(Some("bogus"), None, true),
            ("full".to_string(), false)
        );
        // 无显式、无旧数据时取项目默认
        assert_eq!(
            resolve_preset(None, Some("full"), false),
            ("full".to_string(), false)
        );
        // 全部缺省 → supervised
        assert_eq!(
            resolve_preset(None, None, false),
            ("supervised".to_string(), false)
        );
    }

    #[test]
    fn enrich_carries_effective_preset() {
        let t = Task {
            id: "t-preset".into(),
            title: "修复".into(),
            goal: "示例".into(),
            ..Default::default()
        };
        let meta = TaskMeta::default();
        let v = enrich_task_with(&t, &meta, Some("auto"), true);
        assert_eq!(v["permission_preset"], "full");
        assert_eq!(v["permission_preset_explicit"], false);
    }

    #[test]
    fn slim_enrich_strips_detail_fields_keeps_summary() {
        let t = Task {
            id: "t-slim".into(),
            title: "修复".into(),
            goal: "把按钮改短".into(),
            acceptance: vec![AcceptanceItem {
                text: "验收一条".into(),
                done: false,
                note: None,
            }],
            changed_files: vec!["src/a.js".into()],
            last_reply: Some("最近一次长回复".into()),
            knowledge_candidate: Some(coloop_core::task::KnowledgeCandidate {
                text: "候选知识".into(),
                kind: "norm".into(),
                at: 1,
            }),
            ..Default::default()
        };
        let mut meta = TaskMeta::default();
        meta.replies = vec![ReplyEntry {
            text: "历史回复".into(),
            ts: 2,
            status: "review".into(),
        }];
        let v = enrich_task_slim_with(&t, &meta, None, false);
        // 详情重型字段一律不进列表响应
        assert!(v.get("last_reply").is_none());
        assert!(v.get("replies").is_none());
        assert!(v.get("knowledge_candidate").is_none());
        // 列表渲染 / 搜索 / 摘要要用的字段保留
        assert_eq!(v["id"], "t-slim");
        assert_eq!(v["goal"], "把按钮改短");
        assert_eq!(v["acceptance"][0]["text"], "验收一条");
        assert_eq!(v["changed_files"][0], "src/a.js");
        assert_eq!(v["category"], "修复");
    }

    #[test]
    fn full_enrich_replies_priority_and_last_reply_fallback() {
        let t = Task {
            id: "t-replies".into(),
            title: "x".into(),
            status: "review".into(),
            updated_at: 5,
            last_reply: Some("兜底回复".into()),
            ..Default::default()
        };
        // meta.replies 优先，last_reply 仍作为任务字段原样保留
        let mut meta = TaskMeta::default();
        meta.replies = vec![ReplyEntry {
            text: "历史回复".into(),
            ts: 2,
            status: "review".into(),
        }];
        let v = enrich_task_with(&t, &meta, None, false);
        let replies = v["replies"].as_array().expect("完整 enrich 应带 replies");
        assert_eq!(replies[0]["text"], "历史回复");
        assert_eq!(v["last_reply"], "兜底回复");

        // meta.replies 为空时回退：last_reply 包成一条历史回复
        let meta2 = TaskMeta::default();
        let v2 = enrich_task_with(&t, &meta2, None, false);
        let replies2 = v2["replies"].as_array().expect("回退也应生成一条 replies");
        assert_eq!(replies2[0]["text"], "兜底回复");
    }

    #[test]
    fn slim_tasks_list_strips_detail_fields() {
        let root = std::env::temp_dir().join(format!("coloop-slim-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let tasks = vec![Task {
            id: "t-list".into(),
            title: "y".into(),
            goal: "目标说明".into(),
            last_reply: Some("回复".into()),
            ..Default::default()
        }];
        let list = enrich_tasks_slim(&root, &tasks);
        assert_eq!(list.len(), 1);
        assert!(list[0].get("last_reply").is_none());
        assert!(list[0].get("replies").is_none());
        assert!(list[0].get("knowledge_candidate").is_none());
        assert_eq!(list[0]["goal"], "目标说明");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn legacy_category_title_is_split() {
        let t = Task {
            id: "t-1".into(),
            title: "优化".into(),
            goal: "把列表按钮改短，并补充搜索与排序\n第二行".into(),
            ..Default::default()
        };
        let meta = TaskMeta::default();
        let v = enrich_task_with(&t, &meta, None, false);
        assert_eq!(v["category"], "优化");
        assert_eq!(v["title"], "");
        assert_eq!(v["display_title"], "优化#t-1");
        assert_eq!(v["archived"], false);

        let t2 = Task {
            id: "t-2".into(),
            title: "增加功能".into(),
            goal: "加一个导出按钮".into(),
            ..Default::default()
        };
        let v2 = enrich_task_with(&t2, &meta, None, false);
        assert_eq!(v2["category"], "新增");
        assert_eq!(v2["title"], "");
        assert_eq!(v2["display_title"], "新增#t-2");

        let t3 = Task {
            id: "t-3".into(),
            title: "检查文档".into(),
            goal: "看一下 README".into(),
            ..Default::default()
        };
        let v3 = enrich_task_with(&t3, &meta, None, false);
        assert_eq!(v3["category"], "");
        assert_eq!(v3["title"], "检查文档");

        let mut meta4 = TaskMeta::default();
        meta4.category = "修复".into();
        let t4 = Task {
            id: "t-4".into(),
            title: "".into(),
            goal: "修一下".into(),
            ..Default::default()
        };
        let v4 = enrich_task_with(&t4, &meta4, None, false);
        assert_eq!(v4["title"], "");
        assert_eq!(v4["display_title"], "修复#t-4");
    }

    #[test]
    fn meta_update_and_clean_title() {
        let root = std::env::temp_dir().join(format!("coloop-meta-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        update(&root, "t-1", |m| {
            m.category = "修复".into();
            m.archived = true;
        })
        .unwrap();
        let ids = vec!["t-1".to_string(), "t-2".to_string()];
        update_many(&root, &ids, |m| m.archived = true).unwrap();
        assert!(get(&root, "t-1").archived);
        assert!(get(&root, "t-2").archived);
        assert_eq!(get(&root, "t-1").category, "修复");
        remove(&root, "t-1").unwrap();
        assert_eq!(get(&root, "t-1"), TaskMeta::default());

        assert_eq!(clean_title("", "做点什么", "优化"), "");
        assert_eq!(clean_title("优化", "", "优化"), "");
        assert_eq!(clean_title("  修好登录页 ", "goal", ""), "修好登录页");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn merge_state_roundtrip_and_enrich() {
        let root = std::env::temp_dir().join(format!("coloop-meta-merge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        update(&root, "t-9", |m| {
            m.merge_state = Some(MergeState {
                main_head: "abc123".into(),
                conflicts: vec!["docs/a.md".into()],
                started_at: 123,
            });
        })
        .unwrap();
        let meta = get(&root, "t-9");
        let ms = meta.merge_state.clone().expect("应保存 merge_state");
        assert_eq!(ms.main_head, "abc123");
        assert_eq!(ms.conflicts, vec!["docs/a.md".to_string()]);
        let t = Task {
            id: "t-9".into(),
            title: "x".into(),
            ..Default::default()
        };
        let v = enrich_task_with(&t, &meta, None, false);
        assert_eq!(v["merge_state"]["conflicts"][0], "docs/a.md");
        assert_eq!(v["merge_state"]["main_head"], "abc123");

        update(&root, "t-9", |m| m.merge_state = None).unwrap();
        assert!(get(&root, "t-9").merge_state.is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn gate_blocks_when_unconfigured() {
        let root = std::env::temp_dir().join(format!("coloop-gate-block-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let t = Task {
            id: "t-g".into(),
            title: "x".into(),
            ..Default::default()
        };
        let reason = gate_block_reason(&root, &t, "main", false).expect("未配置且未确认应拒绝合并");
        assert!(reason.contains("未配置"), "reason: {reason}");
        assert!(
            gate_block_reason(&root, &t, "main", true).is_none(),
            "用户确认后未配置应允许合并"
        );

        // 已配置命令后：即使确认跳过“未配置”，也必须在合并前运行并通过门禁
        std::fs::create_dir_all(root.join(".project-os")).unwrap();
        std::fs::write(
            root.join(".project-os").join("gates.json"),
            r#"{"test_command":"echo ok","lint_command":""}"#,
        )
        .unwrap();
        let reason =
            gate_block_reason(&root, &t, "main", true).expect("已配置但未运行时即使确认也应拒绝");
        assert!(reason.contains("尚未运行"), "reason: {reason}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn refs_must_be_done_before_dispatch_or_merge() {
        let mk = |id: &str, status: &str| Task {
            id: id.into(),
            title: format!("任务 {id}"),
            status: status.into(),
            ..Default::default()
        };
        let mut task = mk("t-new", "draft");
        task.refs = vec!["t-old".into()];
        let mut tasks = vec![mk("t-old", "review"), task.clone()];
        let reason = refs_block_reason(&tasks, &task).expect("前置任务未完成应拒绝");
        assert!(reason.contains("前置任务未完成") && reason.contains("t-old"), "{reason}");

        tasks[0].status = "merged".into();
        assert!(refs_block_reason(&tasks, &task).is_none());

        tasks[0].status = "completed".into();
        assert!(refs_block_reason(&tasks, &task).is_none());

        task.refs = vec!["t-missing".into()];
        let reason = refs_block_reason(&tasks, &task).expect("缺失的前置任务应拒绝");
        assert!(reason.contains("不存在"), "{reason}");
    }
}