//! 对比批次：创建 / 索引 / 晋升 / 整批终止，以及批次聚合状态纯函数。
//!
//! 口径见 `docs/collab-modes-and-combos.md` 第二节。批次状态不落库，由候选任务实时聚合。

use crate::prelude::*;
use coloop_core::task::{self, RelayStep, Task};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;

/// RPC 入参成员（Agent / 模型 / 思考强度；兼容 camelCase 键名）。
#[derive(Debug, Clone, Deserialize, Default)]
pub struct CollabMember {
    #[serde(default)]
    pub agent: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default, alias = "thoughtLevel")]
    pub thought_level: Option<String>,
    #[serde(default, alias = "thoughtConfigId")]
    pub thought_config_id: Option<String>,
}

fn trim_opt(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn new_batch_id() -> String {
    format!("cb-{:08x}", rand::random::<u32>())
}

/// 校验成员列表：≥2，且每个 Agent 合法。
pub fn validate_members(members: &[CollabMember]) -> Result<(), String> {
    if members.len() < 2 {
        return Err("至少需要 2 位成员".to_string());
    }
    for m in members {
        let a = m.agent.trim();
        if a.is_empty() {
            return Err("成员缺少 Agent 配置".to_string());
        }
        if AgentId::parse(a).is_none() {
            return Err(format!("未知 Agent：{a}"));
        }
    }
    Ok(())
}

/// 校验接力计划成员（≥2、Agent 合法），转换为持久化的 `RelayStep` 列表。
pub fn validate_relay_plan(members: &[CollabMember]) -> Result<Vec<RelayStep>, String> {
    validate_members(members)?;
    Ok(members
        .iter()
        .map(|m| RelayStep {
            agent: m.agent.trim().to_string(),
            model: trim_opt(m.model.clone()),
            thought_level: trim_opt(m.thought_level.clone()),
            thought_config_id: trim_opt(m.thought_config_id.clone()),
        })
        .collect())
}

fn is_active_status(status: &str) -> bool {
    matches!(status, "running" | "draft" | "awaiting_approval")
}

fn is_terminal_status(status: &str) -> bool {
    matches!(status, "merged" | "completed" | "terminated" | "failed")
}

/// 批次聚合状态（纯函数）。
///
/// `settlement_states`：任务 id → 结算 state（`complete / partial / interrupted / uncertain`），
/// 缺省按 `interrupted` 处理。优先级：promoted > terminated > running > uncertain > done > partial。
pub fn aggregate_status(
    tasks: &[&Task],
    settlement_states: &HashMap<String, Option<String>>,
) -> String {
    if tasks.is_empty() {
        return "running".to_string();
    }
    if tasks
        .iter()
        .any(|t| t.collab_role.as_deref() == Some("primary"))
    {
        return "promoted".to_string();
    }
    if tasks.iter().all(|t| is_terminal_status(&t.status))
        && tasks.iter().all(|t| t.status == "terminated")
    {
        return "terminated".to_string();
    }
    if tasks.iter().any(|t| is_active_status(&t.status)) {
        return "running".to_string();
    }
    let states: Vec<&str> = tasks
        .iter()
        .map(|t| {
            settlement_states
                .get(&t.id)
                .and_then(|s| s.as_deref())
                .unwrap_or("interrupted")
        })
        .collect();
    if states.contains(&"uncertain") {
        return "uncertain".to_string();
    }
    if states.iter().all(|s| *s == "complete") {
        return "done".to_string();
    }
    "partial".to_string()
}

fn settlement_state_of(root: &Path, t: &Task) -> Option<String> {
    crate::settlement::derive(root, t).map(|s| s.state)
}

/// 按批次聚合返回索引视图。
pub fn batch_index(root: &str) -> Result<Value, String> {
    let root_p = clean_dir(root);
    if !root_p.is_dir() {
        return Err(format!("项目目录不存在：{}", root_p.display()));
    }
    let all = task::load_tasks(&root_p);
    let mut groups: HashMap<String, Vec<Task>> = HashMap::new();
    for t in all {
        if let Some(batch) = t.collab_batch_id.as_deref().filter(|s| !s.is_empty()) {
            groups.entry(batch.to_string()).or_default().push(t);
        }
    }
    let mut batches: Vec<Value> = Vec::with_capacity(groups.len());
    for (batch_id, mut tasks) in groups {
        tasks.sort_by_key(|t| t.candidate_index.unwrap_or(u32::MAX));
        let states: HashMap<String, Option<String>> = tasks
            .iter()
            .map(|t| (t.id.clone(), settlement_state_of(&root_p, t)))
            .collect();
        let refs: Vec<&Task> = tasks.iter().collect();
        let status = aggregate_status(&refs, &states);
        let title = tasks
            .first()
            .map(taskmeta::display_title)
            .unwrap_or_default();
        let created_at = tasks.iter().map(|t| t.created_at).min().unwrap_or(0);
        let enriched = taskmeta::enrich_tasks_slim(&root_p, &tasks);
        batches.push(serde_json::json!({
            "batchId": batch_id,
            "title": title,
            "createdAt": created_at,
            "status": status,
            "tasks": enriched,
        }));
    }
    // 最新批次在前
    batches.sort_by(|a, b| {
        let ta = a["createdAt"].as_i64().unwrap_or(0);
        let tb = b["createdAt"].as_i64().unwrap_or(0);
        tb.cmp(&ta)
    });
    Ok(serde_json::json!({ "batches": batches }))
}

/// 从入参任务书对象构造候选任务骨架（共享任务书字段，清空执行态）。
fn base_task_from_value(task: &Value) -> Result<(Task, String, Option<String>), String> {
    let mut base: Task =
        serde_json::from_value(task.clone()).map_err(|e| format!("任务数据无效：{e}"))?;
    let category = task
        .get("category")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let category = if category.is_empty() && taskmeta::is_legacy_category_title(&base.title) {
        if base.title.trim() == "增加功能" {
            "新增".to_string()
        } else {
            base.title.trim().to_string()
        }
    } else {
        category
    };
    base.title = taskmeta::clean_title(&base.title, &base.goal, &category);
    let preset = task
        .get("permission_preset")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    Ok((base, category, preset))
}

/// 创建对比批次。`dispatch = true` 时并发派发候选，RPC 立即返回。
pub fn create_batch(
    host: &Host,
    root: &str,
    task: Value,
    members: Vec<CollabMember>,
    dispatch: bool,
) -> Result<Value, String> {
    let root_p = clean_dir(root);
    if !root_p.is_dir() {
        return Err(format!("项目目录不存在：{}", root_p.display()));
    }
    if members.len() < 2 {
        return Err("对比模式至少需要 2 个候选成员".to_string());
    }
    validate_members(&members)?;
    let (base, category, preset) = base_task_from_value(&task)?;
    let batch_id = new_batch_id();

    let mut saved: Vec<Task> = Vec::with_capacity(members.len());
    for (i, m) in members.iter().enumerate() {
        let mut t = base.clone();
        t.id = String::new();
        t.agent = m.agent.trim().to_string();
        t.model = trim_opt(m.model.clone());
        t.thought_level = trim_opt(m.thought_level.clone());
        t.thought_config_id = trim_opt(m.thought_config_id.clone());
        t.status = "draft".to_string();
        // 清空执行态与既有会话 / 分支，候选各自独立
        t.session_id = None;
        t.branch = None;
        t.worktree = None;
        t.last_reply = None;
        t.last_error = None;
        t.changed_files = Vec::new();
        t.knowledge_candidate = None;
        t.relay_plan = None;
        t.relay_index = None;
        t.collab_batch_id = Some(batch_id.clone());
        t.collab_role = Some("candidate".to_string());
        t.candidate_index = Some(i as u32 + 1);
        let list = task::upsert_task(&root_p, &t)?;
        let s = list
            .first()
            .cloned()
            .ok_or_else(|| "保存候选任务失败".to_string())?;
        taskmeta::update(&root_p, &s.id, |m| {
            m.category = category.clone();
            if let Some(p) = preset.clone() {
                m.permission_preset = Some(p);
            }
        })?;
        saved.push(s);
    }

    if dispatch {
        for s in &saved {
            let host_c = host.clone();
            let root_c = root_p.to_string_lossy().to_string();
            let id = s.id.clone();
            tokio::spawn(async move {
                let _ = crate::commands::orchestrator::task_dispatch(
                    &host_c, root_c, id, None, None, None,
                )
                .await;
            });
        }
    }

    let enriched = taskmeta::enrich_tasks_slim(&root_p, &saved);
    Ok(serde_json::json!({ "batchId": batch_id, "tasks": enriched }))
}

fn batch_tasks(root_p: &Path, batch_id: &str) -> Vec<Task> {
    task::load_tasks(root_p)
        .into_iter()
        .filter(|t| t.collab_batch_id.as_deref() == Some(batch_id))
        .collect()
}

/// 终止单条未结束候选：取消运行中会话，落 terminated，清理 worktree。
fn terminate_candidate(host: &Host, root_p: &Path, t: &Task, reason: &str) {
    if is_terminal_status(&t.status) {
        return;
    }
    if host.running().lock().unwrap().contains_key(&t.id)
        && let Some(tok) = host.running().lock().unwrap().get(&t.id).cloned()
    {
        tok.cancel();
        host.deny_key(&format!("task:{}", t.id), "任务已取消");
    }
    let _ = task::update_task(root_p, &t.id, |cur| {
        cur.status = "terminated".to_string();
        cur.last_error = None;
        let note = crate::commands::orchestrator::append_note_text(cur.note.as_deref(), reason);
        cur.note = Some(note);
    });
    if let Some(cur) = task::get_task(root_p, &t.id) {
        let _ = gitmaint::cleanup_terminal_task_worktree(root_p, &cur);
        crate::commands::review::kill_task(root_p.to_string_lossy().as_ref(), &cur.id);
    }
}

/// 晋升候选为主任务：其余候选终止并清理 worktree。
pub fn promote(host: &Host, root: &str, task_id: &str) -> Result<Value, String> {
    let root_p = clean_dir(root);
    if !root_p.is_dir() {
        return Err(format!("项目目录不存在：{}", root_p.display()));
    }
    let current =
        task::get_task(&root_p, task_id).ok_or_else(|| format!("任务不存在：{task_id}"))?;
    let batch_id = current
        .collab_batch_id
        .clone()
        .ok_or_else(|| "该任务不属于对比批次".to_string())?;
    if matches!(current.collab_role.as_deref(), Some("candidate")) {
        task::update_task(&root_p, task_id, |cur| {
            cur.collab_role = Some("primary".to_string());
        })?;
    }
    let others = batch_tasks(&root_p, &batch_id)
        .into_iter()
        .filter(|t| t.id != task_id)
        .collect::<Vec<Task>>();
    for t in &others {
        terminate_candidate(host, &root_p, t, "已采用其他候选，本候选终止");
    }
    let tasks = batch_tasks(&root_p, &batch_id);
    let enriched = taskmeta::enrich_tasks_slim(&root_p, &tasks);
    Ok(serde_json::json!({ "batchId": batch_id, "tasks": enriched }))
}

/// 整批终止：所有未结束候选终止并清理 worktree。
pub fn cancel_batch(host: &Host, root: &str, batch_id: &str) -> Result<Value, String> {
    let root_p = clean_dir(root);
    if !root_p.is_dir() {
        return Err(format!("项目目录不存在：{}", root_p.display()));
    }
    let tasks = batch_tasks(&root_p, batch_id);
    if tasks.is_empty() {
        return Err(format!("对比批次不存在：{batch_id}"));
    }
    for t in &tasks {
        terminate_candidate(host, &root_p, t, "整批已终止");
    }
    let tasks = batch_tasks(&root_p, batch_id);
    let enriched = taskmeta::enrich_tasks_slim(&root_p, &tasks);
    Ok(serde_json::json!({ "batchId": batch_id, "tasks": enriched }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::HostEvent;
    use coloop_core::task::{AcceptanceItem, Task};
    use tokio::sync::broadcast;

    fn test_host() -> Host {
        let (tx, _rx) = broadcast::channel::<HostEvent>(16);
        Host::new(std::env::temp_dir(), "test-service".to_string(), tx)
    }

    fn temp_root(tag: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("coloop-collab-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn mk_task(id: &str, status: &str, role: Option<&str>, index: Option<u32>) -> Task {
        Task {
            id: id.into(),
            title: "示例".into(),
            goal: "g".into(),
            status: status.into(),
            collab_role: role.map(|s| s.into()),
            candidate_index: index,
            acceptance: vec![AcceptanceItem {
                text: "a".into(),
                done: false,
                note: None,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn validate_rejects_less_than_two() {
        let one = vec![CollabMember {
            agent: "opencode".into(),
            model: None,
            thought_level: None,
            thought_config_id: None,
        }];
        assert!(validate_members(&one).is_err());
        let bad_agent = vec![
            CollabMember {
                agent: "nope".into(),
                model: None,
                thought_level: None,
                thought_config_id: None,
            },
            CollabMember {
                agent: "opencode".into(),
                model: None,
                thought_level: None,
                thought_config_id: None,
            },
        ];
        assert!(validate_members(&bad_agent).is_err());
    }

    #[test]
    fn aggregate_promoted_takes_priority() {
        let a = mk_task("t-1", "review", Some("primary"), None);
        let b = mk_task("t-2", "terminated", Some("candidate"), Some(2));
        let map = HashMap::new();
        assert_eq!(aggregate_status(&[&a, &b], &map), "promoted");
    }

    #[test]
    fn aggregate_all_terminated_is_terminated() {
        let a = mk_task("t-1", "terminated", Some("candidate"), Some(1));
        let b = mk_task("t-2", "failed", Some("candidate"), Some(2));
        let map = HashMap::new();
        // 有一条 failed：不是全部 terminated → 落到 partial
        assert_eq!(aggregate_status(&[&a, &b], &map), "partial");
        let c = mk_task("t-3", "terminated", Some("candidate"), Some(3));
        assert_eq!(aggregate_status(&[&a, &c], &map), "terminated");
    }

    #[test]
    fn aggregate_active_is_running() {
        let a = mk_task("t-1", "running", Some("candidate"), Some(1));
        let b = mk_task("t-2", "review", Some("candidate"), Some(2));
        let map = HashMap::new();
        assert_eq!(aggregate_status(&[&a, &b], &map), "running");
        let d = mk_task("t-3", "draft", Some("candidate"), Some(3));
        assert_eq!(aggregate_status(&[&d, &b], &map), "running");
    }

    #[test]
    fn aggregate_settlement_states() {
        let a = mk_task("t-1", "review", Some("candidate"), Some(1));
        let b = mk_task("t-2", "review", Some("candidate"), Some(2));
        let mut map: HashMap<String, Option<String>> = HashMap::new();
        map.insert("t-1".into(), Some("complete".into()));
        map.insert("t-2".into(), Some("complete".into()));
        assert_eq!(aggregate_status(&[&a, &b], &map), "done");
        map.insert("t-2".into(), Some("uncertain".into()));
        assert_eq!(aggregate_status(&[&a, &b], &map), "uncertain");
        map.insert("t-2".into(), Some("partial".into()));
        assert_eq!(aggregate_status(&[&a, &b], &map), "partial");
    }

    #[test]
    fn create_batch_writes_candidate_fields_and_unique_ids() {
        let root = temp_root("create");
        let task = serde_json::json!({
            "id": "",
            "title": "登录页改造",
            "goal": "修好登录页",
            "status": "draft",
            "category": "修复",
            "acceptance": [ { "text": "页面可登录" } ]
        });
        let members = vec![
            CollabMember {
                agent: "opencode".into(),
                model: Some("model-a".into()),
                thought_level: Some("high".into()),
                thought_config_id: None,
            },
            CollabMember {
                agent: "workbuddy".into(),
                model: None,
                thought_level: None,
                thought_config_id: None,
            },
        ];
        let out = create_batch(&test_host(), root.to_str().unwrap(), task, members, false).unwrap();
        let batch_id = out["batchId"].as_str().unwrap().to_string();
        assert!(batch_id.starts_with("cb-"));
        let mut tasks: Vec<Task> = task::load_tasks(&root);
        assert_eq!(tasks.len(), 2);
        let ids: std::collections::HashSet<&str> = tasks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids.len(), 2);
        tasks.sort_by_key(|t| t.candidate_index.unwrap_or(u32::MAX));
        for (i, t) in tasks.iter().enumerate() {
            assert_eq!(t.collab_batch_id.as_deref(), Some(batch_id.as_str()));
            assert_eq!(t.collab_role.as_deref(), Some("candidate"));
            assert_eq!(t.candidate_index, Some(i as u32 + 1));
            assert_eq!(t.status, "draft");
            assert_eq!(t.goal, "修好登录页");
        }
        assert_eq!(tasks[0].agent, "opencode");
        assert_eq!(tasks[0].model.as_deref(), Some("model-a"));
        assert_eq!(tasks[1].agent, "workbuddy");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn promote_marks_primary_and_terminates_others() {
        let root = temp_root("promote");
        let batch = "cb-abc12345";
        let mk = |id: &str, role: &str, status: &str| Task {
            id: id.into(),
            title: "t".into(),
            goal: "g".into(),
            status: status.into(),
            collab_batch_id: Some(batch.into()),
            collab_role: Some(role.into()),
            ..Default::default()
        };
        let a = mk("t-1", "candidate", "review");
        let b = mk("t-2", "candidate", "review");
        let c = mk("t-3", "candidate", "review");
        for t in [&a, &b, &c] {
            task::upsert_task(&root, t).unwrap();
        }
        let out = promote(&test_host(), root.to_str().unwrap(), "t-1").unwrap();
        assert_eq!(out["batchId"], batch);
        let after: Vec<Task> = task::load_tasks(&root);
        let p = after.iter().find(|t| t.id == "t-1").unwrap();
        assert_eq!(p.collab_role.as_deref(), Some("primary"));
        for id in ["t-2", "t-3"] {
            let t = after.iter().find(|x| x.id == id).unwrap();
            assert_eq!(t.status, "terminated");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn relay_plan_validates_and_persists() {
        let members = vec![
            CollabMember {
                agent: "opencode".into(),
                model: Some("m-a".into()),
                thought_level: Some("high".into()),
                thought_config_id: None,
            },
            CollabMember {
                agent: "workbuddy".into(),
                model: None,
                thought_level: None,
                thought_config_id: None,
            },
        ];
        let plan = validate_relay_plan(&members).unwrap();
        assert_eq!(plan.len(), 2);
        assert_eq!(plan[0].agent, "opencode");
        assert_eq!(plan[0].model.as_deref(), Some("m-a"));
        // 不足 2 位报错
        let one = members[..1].to_vec();
        assert!(validate_relay_plan(&one).is_err());
        // 坏 Agent 报错
        let bad = vec![
            members[0].clone(),
            CollabMember {
                agent: "nope".into(),
                model: None,
                thought_level: None,
                thought_config_id: None,
            },
        ];
        assert!(validate_relay_plan(&bad).is_err());

        // SQLite 落库回读：relay_plan / relay_index 随任务持久化
        let root = temp_root("relay");
        let mut t = Task {
            id: "t-relay".into(),
            title: "t".into(),
            goal: "g".into(),
            status: "draft".into(),
            ..Default::default()
        };
        t.relay_plan = Some(plan);
        t.relay_index = Some(0);
        task::upsert_task(&root, &t).unwrap();
        let loaded = task::get_task(&root, "t-relay").unwrap();
        assert_eq!(loaded.relay_index, Some(0));
        assert_eq!(loaded.relay_plan.as_ref().unwrap().len(), 2);
        assert_eq!(loaded.relay_plan.as_ref().unwrap()[1].agent, "workbuddy");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn cancel_batch_terminates_all() {
        let root = temp_root("cancel");
        let batch = "cb-deadbeef";
        let mk = |id: &str, status: &str| Task {
            id: id.into(),
            title: "t".into(),
            goal: "g".into(),
            status: status.into(),
            collab_batch_id: Some(batch.into()),
            collab_role: Some("candidate".into()),
            ..Default::default()
        };
        task::upsert_task(&root, &mk("t-1", "running")).unwrap();
        task::upsert_task(&root, &mk("t-2", "review")).unwrap();
        cancel_batch(&test_host(), root.to_str().unwrap(), batch).unwrap();
        let after: Vec<Task> = task::load_tasks(&root);
        assert!(after.iter().all(|t| t.status == "terminated"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
