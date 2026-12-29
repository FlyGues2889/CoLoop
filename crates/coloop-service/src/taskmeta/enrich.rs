use super::models::{ReplyEntry, TaskMeta, load_unattended_ids, resolve_preset};
use super::store::{get, load_all};
use super::titles::{clean_title, display_title, display_title_with, effective_category};
use crate::gate;
use coloop_core::task::{self, Task};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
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
        let settlement = crate::settlement::derive(root, task)
            .map(|s| serde_json::to_value(s).unwrap_or(Value::Null))
            .unwrap_or(Value::Null);
        o.insert("settlement".into(), settlement);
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
                let settlement = crate::settlement::settle_slim(root, t).unwrap_or(Value::Null);
                o.insert("settlement".into(), settlement);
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
    if let Some(head) = gate::rev_parse(root, branch)
        && (res.head.is_empty() || res.head != head)
    {
        return Some("测试门禁结果已过期：测试之后任务分支又有新提交，请重新运行测试".to_string());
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
