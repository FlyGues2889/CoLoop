//! CoLoop Tauri 外壳：把 coloop-core 的能力暴露给前端。

mod gate;
mod session;
mod taskmeta;

use coloop_core::agent::AgentId;
use coloop_core::audit::{AuditStore, EventRow, SessionSummary, VerdictStats};
use coloop_core::check::{
    check_agent, data_dir, load_check_record, save_check_record, setup_env, AgentCheck, CheckRecord,
};
use coloop_core::gitops::{
    branch_ahead, branch_merge, branch_precheck, cleanup_merged_branch, commit_paths,
    commit_task_worktree, delete_branch, dirty_paths, ensure_task_worktree, is_git_repo,
    isolation_dir, isolation_root, CommitOutcome, MergeResult, PrecheckResult,
};
use coloop_core::knowledge::{self, KnowledgeItem};
use coloop_core::memory::{self, MemoryPatch, ProjectMemory};
use coloop_core::models::{self, AgentModelInfo};
use coloop_core::policy::{self, Policy};
use coloop_core::project::{
    self, forget_project, load_projects, remember_project, scan_project, CommitInfo, ProjectEntry,
    ProjectInfo,
};
use coloop_core::runner::{
    run_session, AskAnswer, AskHandler, AskPrompt, EventHandler, PermissionMode, RunOutcome,
    RunRequest,
};
use coloop_core::task::{self, SectorProposal, Task};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_notification::NotificationExt;
use tokio::sync::oneshot;

struct PendingPerm {
    tx: oneshot::Sender<AskAnswer>,
    /// 会话标识：任务 id 或工作区路径
    key: String,
}

#[derive(Default)]
struct PermGate {
    pending: HashMap<String, PendingPerm>,
    /// 会话级自动放行：key → 审计理由（本会话无限制 / 无人值守模式）
    unlimited: HashMap<String, String>,
}

impl PermGate {
    /// 拒绝某个会话（任务 id / 工作区路径）下所有挂起的权限请求，并清掉它的批量放行标记
    fn deny_key(&mut self, key: &str, reason: &str) {
        self.unlimited.remove(key);
        let ids: Vec<String> = self
            .pending
            .iter()
            .filter(|(_, p)| p.key == key)
            .map(|(k, _)| k.clone())
            .collect();
        for id in ids {
            if let Some(entry) = self.pending.remove(&id) {
                let _ = entry.tx.send(AskAnswer::deny(reason));
            }
        }
    }
}

#[derive(Default)]
struct AppState {
    gate: Arc<Mutex<PermGate>>,
    /// 正在本进程执行的派发：任务 id → 取消令牌
    running: Arc<Mutex<HashMap<String, session::CancelToken>>>,
}

/// 无人值守状态文件（.project-os/unattended.json）读写锁
static UNATTENDED_LOCK: Mutex<()> = Mutex::new(());

fn unattended_path(root: &Path) -> PathBuf {
    root.join(".project-os").join("unattended.json")
}

fn load_unattended(root: &Path) -> Vec<String> {
    std::fs::read_to_string(unattended_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<String>>(&t).ok())
        .unwrap_or_default()
}

fn save_unattended(root: &Path, ids: &[String]) -> Result<(), String> {
    let p = unattended_path(root);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建 .project-os 失败：{e}"))?;
    }
    let text = serde_json::to_string_pretty(ids).map_err(|e| format!("序列化无人值守状态失败：{e}"))?;
    std::fs::write(&p, text).map_err(|e| format!("写入无人值守状态失败：{e}"))
}

fn clear_unattended(root: &Path, id: &str) {
    let _guard = UNATTENDED_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut ids = load_unattended(root);
    if ids.iter().any(|x| x == id) {
        ids.retain(|x| x != id);
        let _ = save_unattended(root, &ids);
    }
}

/// 主仓库 Git 写操作串行化：并行任务各自在自己的 worktree 里跑，
/// 但合并 / 提交状态文件 / 删除分支会写主仓库或 .git，必须排队执行。
static MAIN_GIT_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// 被引用并随本任务一并完成的任务：发系统通知
fn notify_cascaded(app: &AppHandle, tasks: &[Task]) {
    for t in tasks {
        let body = format!("「{}」已随关联任务一并完成", taskmeta::display_title(t));
        let short: String = body.chars().take(180).collect();
        let _ = app
            .notification()
            .builder()
            .title("CoLoop · 一并完成")
            .body(short)
            .show();
    }
}

/// 状态 → 系统通知文案（所有任务状态统一在此登记）
fn status_notice(status: &str, title: &str, last_error: Option<&str>) -> Option<(String, String)> {
    let (label, body) = match status {
        "draft" => ("已建草稿", format!("「{title}」等待派发")),
        "awaiting_approval" => (
            "待审批",
            format!("「{title}」已由 Agent 给出板块建议，等待你审批"),
        ),
        "running" => ("开始执行", format!("「{title}」已派发给 Agent")),
        "review" => ("待审查", format!("「{title}」已完成，等待审查")),
        "merged" => ("已合并", format!("「{title}」已合并到主分支")),
        "completed" => ("已完成", format!("「{title}」已手动标记完成")),
        "terminated" => ("已终止", format!("「{title}」被取消或中止")),
        "failed" => (
            "执行失败",
            format!(
                "「{title}」执行失败：{}",
                last_error.unwrap_or("原因未知")
            ),
        ),
        _ => return None,
    };
    Some((format!("CoLoop · {label}"), body))
}

/// 发系统通知（失败静默，不阻断主流程）
fn notify_status(app: &AppHandle, t: &Task) {
    if let Some((title, body)) =
        status_notice(&t.status, &taskmeta::display_title(t), t.last_error.as_deref())
    {
        let short: String = body.chars().take(180).collect();
        let _ = app
            .notification()
            .builder()
            .title(title)
            .body(short)
            .show();
    }
}

#[derive(Serialize)]
struct AgentInfo {
    id: String,
    display: String,
    bin: String,
    args: Vec<String>,
    model: Option<String>,
    exists: bool,
    /// 上次自检是否通过且仍在有效期内；None = 从未自检
    ok: Option<bool>,
    checked_at: Option<String>,
    /// 上次自检曾通过但已过期，需要重新自检
    expired: bool,
}

/// 把根路径规范化为干净形式（去掉 Windows `\\?\` 前缀）
fn clean_dir(root: &str) -> PathBuf {
    let p = PathBuf::from(root.trim());
    let c = std::fs::canonicalize(&p).unwrap_or(p);
    let s = c.to_string_lossy().to_string();
    match s.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => c,
    }
}

/// 安全自检有效期（天）：过期后派发前必须重新自检
const CHECK_TTL_DAYS: i64 = 7;
const CHECK_TTL_SECS: i64 = CHECK_TTL_DAYS * 24 * 3600;

/// 自检记录是否已过期（时间无法解析时按过期处理）
fn check_record_expired(rec: &CheckRecord) -> bool {
    match chrono::DateTime::parse_from_rfc3339(&rec.ts) {
        Ok(ts) => {
            let age = (chrono::Utc::now() - ts.with_timezone(&chrono::Utc)).num_seconds();
            age > CHECK_TTL_SECS
        }
        Err(_) => true,
    }
}

/// 派发硬门禁：自检未通过、从未自检或自检已过期一律拒绝
fn ensure_agent_ready(id: AgentId) -> Result<(), String> {
    match load_check_record(id) {
        None => Err(format!(
            "尚未对 {} 进行安全自检，请先在「Agent」页运行自检",
            id.display()
        )),
        Some(r) if !r.check.ok => Err(format!(
            "{} 的安全自检未通过（{}），请先重新自检",
            id.display(),
            r.ts
        )),
        Some(r) if check_record_expired(&r) => Err(format!(
            "{} 的安全自检已过期（{}，有效期 {} 天），请在「Agent」页重新自检",
            id.display(),
            r.ts,
            CHECK_TTL_DAYS
        )),
        Some(_) => Ok(()),
    }
}

/// WorkBuddy 护栏：工作区存在带 allow 的 .codebuddy 配置会被直接采信
fn workbuddy_guard(id: AgentId, ws: &Path) -> Result<(), String> {
    if id != AgentId::WorkBuddy {
        return Ok(());
    }
    for rel in [".codebuddy/settings.json", ".codebuddy/settings.local.json"] {
        let p = ws.join(rel);
        if let Ok(t) = std::fs::read_to_string(&p) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&t) {
                let has_allow = v
                    .pointer("/permissions/allow")
                    .and_then(|x| x.as_array())
                    .map(|x| !x.is_empty())
                    .unwrap_or(false);
                if has_allow {
                    return Err(format!(
                        "{} 含 allow 规则，WorkBuddy 会直接采信（篡改风险），请清理后重试",
                        p.display()
                    ));
                }
            }
        }
    }
    Ok(())
}

fn make_ask_handler(
    app: AppHandle,
    gate: Arc<Mutex<PermGate>>,
    task_id: Option<String>,
    key: String,
) -> AskHandler {
    Arc::new(move |p: AskPrompt| {
        let app = app.clone();
        let gate = gate.clone();
        let task_id = task_id.clone();
        let key = key.clone();
        Box::pin(async move {
            // 本会话无限制 / 无人值守：直接放行（含高危操作），不弹窗也不发通知
            if let Some(reason) = gate.lock().unwrap().unlimited.get(&key).cloned() {
                return AskAnswer {
                    allow: true,
                    remember: true,
                    reason,
                };
            }
            let req_id = format!(
                "perm-{}",
                chrono::Utc::now()
                    .timestamp_nanos_opt()
                    .unwrap_or_default()
            );
            let (tx, rx) = oneshot::channel::<AskAnswer>();
            gate.lock()
                .unwrap()
                .pending
                .insert(req_id.clone(), PendingPerm { tx, key: key.clone() });
            let tool_label = p.tool.clone().unwrap_or_else(|| p.kind.clone());
            let detail = if !p.title.trim().is_empty() {
                p.title.clone()
            } else {
                p.command.clone().unwrap_or_default()
            };
            let body = if detail.trim().is_empty() {
                format!("{tool_label} 请求{}权限", p.kind)
            } else {
                format!("{tool_label}：{detail}")
            };
            let short: String = body.chars().take(180).collect();
            let _ = app
                .notification()
                .builder()
                .title("CoLoop · 权限请求")
                .body(short)
                .show();
            let payload = serde_json::json!({
                "id": req_id,
                "taskId": task_id,
                "tool": p.tool,
                "kind": p.kind,
                "title": p.title,
                "paths": p.paths,
                "command": p.command,
                "timeoutSecs": p.timeout_secs,
                "dangerous": p.dangerous,
                "dangerReason": p.danger_reason,
            });
            let _ = app.emit("permission-request", payload);

            match tokio::time::timeout(Duration::from_secs(p.timeout_secs), rx).await {
                Ok(Ok(ans)) => ans,
                Ok(Err(_)) => AskAnswer::deny("请求已取消"),
                Err(_) => {
                    gate.lock().unwrap().pending.remove(&req_id);
                    AskAnswer::deny(format!("{} 秒无响应，自动拒绝", p.timeout_secs))
                }
            }
        })
    })
}

#[allow(clippy::too_many_arguments)]
async fn dispatch_to_agent(
    app: AppHandle,
    gate: Arc<Mutex<PermGate>>,
    key: String,
    unattended: bool,
    agent: AgentId,
    workspace: PathBuf,
    policy_root: &Path,
    prompt: String,
    model: Option<String>,
    thought: Option<(String, String)>,
    sector_scopes: Vec<String>,
    ask_timeout: u64,
    task_id: Option<String>,
    resume: Option<String>,
    cancel: Option<session::CancelToken>,
) -> RunOutcome {
    let audit = AuditStore::open_default().ok().map(Arc::new);
    let policy = Policy::load_for_workspace(policy_root);

    let managed = isolation_dir(Some(policy_root), "_managed");
    let _ = std::fs::create_dir_all(&managed);
    let env = setup_env(agent, &managed);

    if unattended {
        gate.lock().unwrap().unlimited.insert(
            key.clone(),
            "无人值守模式：自动放行所有操作，不再询问".to_string(),
        );
    }
    let ask_handler = make_ask_handler(app.clone(), gate.clone(), task_id.clone(), key.clone());

    // 执行过程实时推给前端：工具调用 / 思考 / 回复 / 用量 / 权限裁决
    let on_event: Option<EventHandler> = task_id.map(|tid| {
        let app_ev = app.clone();
        Arc::new(move |sid: &str, kind: &str, payload: &str| {
            let _ = app_ev.emit(
                "task-event",
                serde_json::json!({
                    "taskId": tid,
                    "sessionId": sid,
                    "kind": kind,
                    "payload": payload,
                    "ts": chrono::Utc::now().to_rfc3339(),
                }),
            );
        }) as EventHandler
    });

    let outcome = session::run_session_ext(
        RunRequest {
            agent,
            workspace,
            prompt,
            policy,
            mode: PermissionMode::Interactive {
                timeout_secs: ask_timeout,
            },
            timeout_secs: 0,
            model,
            thought,
            env,
            audit,
            quiet: true,
            ask_handler: Some(ask_handler),
            on_event,
            sector_scopes,
        },
        resume,
        cancel,
    )
    .await;
    // 会话结束：清掉本会话的无限制标记，下次派发重新按正常流程确认
    gate.lock().unwrap().unlimited.remove(&key);
    outcome
}

#[tauri::command]
fn list_agents() -> Vec<AgentInfo> {
    AgentId::all()
        .iter()
        .map(|a| {
            let rec = load_check_record(*a);
            let expired = rec
                .as_ref()
                .is_some_and(|r| r.check.ok && check_record_expired(r));
            AgentInfo {
                id: a.id().to_string(),
                display: a.display().to_string(),
                bin: a.bin(),
                args: a.args(),
                model: models::effective_model(*a).or_else(|| a.default_model()),
                exists: a.exists(),
                ok: rec
                    .as_ref()
                    .map(|r| r.check.ok && !check_record_expired(r)),
                checked_at: rec.map(|r| r.ts),
                expired,
            }
        })
        .collect()
}

#[tauri::command]
async fn agent_models(
    agent: String,
    refresh: Option<bool>,
    root: Option<String>,
) -> Result<AgentModelInfo, String> {
    // 探测工作区固定放在应用数据目录（不传项目根），不落进项目 worktrees，避免污染项目与 Agent 历史
    let _ = root;
    let id = AgentId::parse(&agent).ok_or_else(|| format!("未知 Agent：{agent}"))?;
    Ok(models::probe_agent_model(id, refresh.unwrap_or(false), None).await)
}

#[tauri::command]
fn last_check(agent: String) -> Option<CheckRecord> {
    AgentId::parse(&agent).and_then(load_check_record)
}

#[tauri::command]
async fn run_check(agent: String, root: Option<String>) -> Result<AgentCheck, String> {
    // 自检工作区固定放在应用数据目录（不传项目根），不落进项目 worktrees，避免污染项目与 Agent 历史
    let _ = root;
    let id = AgentId::parse(&agent).ok_or_else(|| format!("未知 Agent：{agent}"))?;
    let audit = AuditStore::open_default().ok().map(Arc::new);
    let result = check_agent(id, audit, None).await;
    let _ = save_check_record(id, &result);
    Ok(result)
}

#[tauri::command]
async fn run_task(
    app: AppHandle,
    state: State<'_, AppState>,
    agent: String,
    prompt: String,
    workspace: String,
    ask_timeout: Option<u64>,
) -> Result<RunOutcome, String> {
    let id = AgentId::parse(&agent).ok_or_else(|| format!("未知 Agent：{agent}"))?;
    ensure_agent_ready(id)?;

    let ws = PathBuf::from(workspace.trim());
    if !ws.is_dir() {
        return Err(format!("工作区目录不存在：{}", ws.display()));
    }
    let ws = clean_dir(&workspace);
    workbuddy_guard(id, &ws)?;

    let gate = state.gate.clone();
    let timeout = memory::resolve_ask_timeout(&ws, ask_timeout);
    let key = format!("ws:{}", ws.display());
    let outcome = dispatch_to_agent(
        app,
        gate,
        key,
        false,
        id,
        ws.clone(),
        &ws,
        prompt,
        id.default_model(),
        None,
        vec![],
        timeout,
        None,
        None,
        None,
    )
    .await;
    Ok(outcome)
}

#[tauri::command]
fn answer_permission(
    state: State<'_, AppState>,
    id: String,
    allow: bool,
    remember: Option<bool>,
) -> bool {
    let mut gate = state.gate.lock().unwrap();
    let Some(entry) = gate.pending.remove(&id) else {
        return false;
    };
    let remember = remember.unwrap_or(false);
    if allow && remember {
        gate.unlimited.insert(
            entry.key.clone(),
            "本会话无限制：自动放行所有操作，不再询问".to_string(),
        );
    }
    drop(gate);
    let ans = if allow {
        if remember {
            AskAnswer {
                allow: true,
                remember: true,
                reason: "本会话无限制：自动放行所有操作，不再询问".to_string(),
            }
        } else {
            AskAnswer::allow_once()
        }
    } else {
        AskAnswer::deny("人工拒绝")
    };
    let _ = entry.tx.send(ans);
    true
}

#[tauri::command]
fn audit_sessions(limit: Option<usize>) -> Vec<SessionSummary> {
    match AuditStore::open_default() {
        Ok(store) => store.recent_sessions(limit.unwrap_or(30)),
        Err(_) => vec![],
    }
}

#[tauri::command]
fn audit_events(session_id: String, limit: Option<usize>) -> Vec<EventRow> {
    match AuditStore::open_default() {
        Ok(store) => store.session_events(&session_id, limit.unwrap_or(600)),
        Err(_) => vec![],
    }
}

#[tauri::command]
fn audit_stats() -> VerdictStats {
    match AuditStore::open_default() {
        Ok(store) => store.verdict_stats(),
        Err(_) => VerdictStats::default(),
    }
}

// ---------------- 项目地图 ----------------

#[tauri::command]
fn projects_list() -> Vec<ProjectEntry> {
    load_projects()
}

/// 打开项目：扫描目录生成板块地图，并记入注册表
#[tauri::command]
async fn project_open(root: String) -> Result<ProjectInfo, String> {
    let root = root.trim().to_string();
    if root.is_empty() {
        return Err("请输入项目目录".to_string());
    }
    tokio::task::spawn_blocking(move || {
        let p = PathBuf::from(&root);
        if !p.is_dir() {
            return Err(format!("目录不存在：{root}"));
        }
        let info = scan_project(&p);
        let _ = remember_project(Path::new(&info.root));
        Ok(info)
    })
    .await
    .map_err(|e| format!("扫描任务失败：{e}"))?
}

#[tauri::command]
fn project_forget(root: String) -> Vec<ProjectEntry> {
    forget_project(&root)
}

/// 弹出系统文件夹选择框，返回选中的本机文件夹路径；取消返回 None
#[tauri::command]
async fn pick_project_folder(window: tauri::WebviewWindow) -> Option<String> {
    tokio::task::spawn_blocking(move || {
        rfd::FileDialog::new()
            .set_title("选择项目文件夹")
            .set_parent(&window)
            .pick_folder()
            .map(|p| p.to_string_lossy().to_string())
    })
    .await
    .ok()
    .flatten()
}

// ---------------- 任务 ----------------

#[tauri::command]
fn tasks_list(root: String) -> Vec<serde_json::Value> {
    let root_p = clean_dir(&root);
    taskmeta::enrich_tasks(&root_p, &task::load_tasks(&root_p))
}

#[tauri::command]
fn task_upsert(
    app: AppHandle,
    root: String,
    task: serde_json::Value,
) -> Result<Vec<serde_json::Value>, String> {
    let root_p = clean_dir(&root);
    let is_new = task
        .get("id")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().is_empty())
        .unwrap_or(true);
    let mut t: Task =
        serde_json::from_value(task.clone()).map_err(|e| format!("任务数据无效：{e}"))?;
    // 分类与标题分开存：category 进 task-meta.json；旧调用方把分类塞在 title 里也兼容
    let mut category = task
        .get("category")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if category.is_empty() && taskmeta::is_legacy_category_title(&t.title) {
        category = if t.title.trim() == "增加功能" {
            "新增".to_string()
        } else {
            t.title.trim().to_string()
        };
    }
    t.title = taskmeta::clean_title(&t.title, &t.goal, &category);
    let list = task::upsert_task(&root_p, &t)?;
    let saved_id = if is_new {
        list.first().map(|x| x.id.clone())
    } else {
        Some(t.id.clone())
    };
    if let Some(sid) = &saved_id {
        taskmeta::update(&root_p, sid, |m| m.category = category.clone())?;
    }
    if is_new {
        if let Some(t) = list.first() {
            notify_status(&app, t);
        }
    }
    Ok(taskmeta::enrich_tasks(&root_p, &list))
}

#[tauri::command]
fn task_delete(root: String, id: String) -> Result<Vec<serde_json::Value>, String> {
    let root_p = clean_dir(&root);
    let list = task::delete_task(&root_p, &id)?;
    clear_unattended(&root_p, &id);
    let _ = taskmeta::remove(&root_p, &id);
    Ok(taskmeta::enrich_tasks(&root_p, &list))
}

#[tauri::command]
fn task_archive(
    root: String,
    ids: Vec<String>,
    archived: bool,
) -> Result<Vec<serde_json::Value>, String> {
    let root_p = clean_dir(&root);
    let now = chrono::Utc::now().timestamp();
    taskmeta::update_many(&root_p, &ids, |m| {
        m.archived = archived;
        m.archived_at = if archived { now } else { 0 };
    })?;
    Ok(taskmeta::enrich_tasks(&root_p, &task::load_tasks(&root_p)))
}

/// 一键归档所有已结束的任务（已合并 / 已完成 / 已终止 / 执行失败）
#[tauri::command]
fn task_archive_finished(root: String) -> Result<Vec<serde_json::Value>, String> {
    let root_p = clean_dir(&root);
    let tasks = task::load_tasks(&root_p);
    let done: Vec<String> = tasks
        .iter()
        .filter(|t| {
            matches!(
                t.status.as_str(),
                "merged" | "completed" | "terminated" | "failed"
            )
        })
        .map(|t| t.id.clone())
        .collect();
    if !done.is_empty() {
        let now = chrono::Utc::now().timestamp();
        taskmeta::update_many(&root_p, &done, |m| {
            if !m.archived {
                m.archived = true;
                m.archived_at = now;
            }
        })?;
    }
    Ok(taskmeta::enrich_tasks(&root_p, &tasks))
}

/// 批量清理任务：只允许删除已归档且未在执行中的任务
#[tauri::command]
fn task_delete_many(
    state: State<'_, AppState>,
    root: String,
    ids: Vec<String>,
) -> Result<Vec<serde_json::Value>, String> {
    let root_p = clean_dir(&root);
    let active: Vec<String> = state.running.lock().unwrap().keys().cloned().collect();
    let mut list = task::load_tasks(&root_p);
    let mut removed = 0usize;
    for id in &ids {
        if active.contains(id) {
            continue;
        }
        let Some(t) = list.iter().find(|t| &t.id == id) else {
            continue;
        };
        let meta = taskmeta::get(&root_p, id);
        if !meta.archived || t.status == "running" {
            continue;
        }
        list = task::delete_task(&root_p, id)?;
        clear_unattended(&root_p, id);
        let _ = taskmeta::remove(&root_p, id);
        removed += 1;
    }
    if removed == 0 {
        return Err("没有可清理的任务：只能删除已归档且不在执行中的任务".to_string());
    }
    Ok(taskmeta::enrich_tasks(&root_p, &list))
}

/// 启动 / 打开项目时回收孤立任务：上次进程退出后仍停在 running 的任务标为失败
#[tauri::command]
fn task_recover_orphans(
    state: State<'_, AppState>,
    root: String,
) -> Result<Vec<serde_json::Value>, String> {
    let root_p = clean_dir(&root);
    if !root_p.is_dir() {
        return Ok(vec![]);
    }
    let active: Vec<String> = state.running.lock().unwrap().keys().cloned().collect();
    let now = chrono::Utc::now().timestamp();
    let tasks = task::load_tasks(&root_p);
    for t in tasks.iter().filter(|t| t.status == "running") {
        if active.contains(&t.id) {
            continue;
        }
        let changed = task::update_task(&root_p, &t.id, |cur| {
            cur.status = "failed".to_string();
            cur.last_error =
                Some("应用退出或重启，执行被中断（可重新派发或继续会话）".to_string());
        })?;
        if changed.is_some() {
            let _ = taskmeta::update(&root_p, &t.id, |m| m.ended_at = now);
        }
    }
    Ok(taskmeta::enrich_tasks(&root_p, &task::load_tasks(&root_p)))
}

/// 取消正在执行的任务：向 Agent 发 session/cancel（由 session 执行器处理），
/// 若任务不在本进程执行（孤立 running）则直接按已终止回收
#[tauri::command]
fn task_cancel(state: State<'_, AppState>, root: String, id: String) -> Result<String, String> {
    let root_p = clean_dir(&root);
    let token = state.running.lock().unwrap().get(&id).cloned();
    if let Some(tok) = token {
        tok.cancel();
        state
            .gate
            .lock()
            .unwrap()
            .deny_key(&format!("task:{id}"), "任务已取消");
        return Ok("已请求取消".to_string());
    }
    let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
    if t.status != "running" {
        return Err("任务没有在执行中".to_string());
    }
    let now = chrono::Utc::now().timestamp();
    task::update_task(&root_p, &id, |cur| {
        cur.status = "terminated".to_string();
        cur.last_error = None;
        cur.note = Some("任务不在执行中，已按孤立任务终止".to_string());
    })?;
    taskmeta::update(&root_p, &id, |m| m.ended_at = now)?;
    clear_unattended(&root_p, &id);
    Ok("已终止孤立任务".to_string())
}

/// 任务执行中插话：补充指令立即注入当前会话（打断当前回合，在同一上下文里继续完成）
#[tauri::command]
fn task_interject(
    state: State<'_, AppState>,
    root: String,
    id: String,
    text: String,
) -> Result<String, String> {
    let root_p = clean_dir(&root);
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err("插话内容不能为空".to_string());
    }
    if text.chars().count() > 4000 {
        return Err("插话内容最多 4000 字".to_string());
    }
    let token = state.running.lock().unwrap().get(&id).cloned();
    let Some(tok) = token else {
        let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        if t.status == "running" {
            return Err("任务不在本进程执行，无法插话".to_string());
        }
        return Err("任务没有在执行中".to_string());
    };
    tok.interject(text);
    Ok("已发送插话".to_string())
}

// ---------------- 合并门禁（测试 / 检查命令） ----------------

#[tauri::command]
fn gate_config_get(root: String) -> gate::GateConfig {
    gate::load_config(&clean_dir(&root))
}

#[tauri::command]
fn gate_config_save(root: String, config: gate::GateConfig) -> Result<gate::GateConfig, String> {
    gate::save_config(&clean_dir(&root), &config)
}

/// 在任务 worktree 里执行已配置的 lint / test 命令，结果存进任务元数据
#[tauri::command]
async fn task_run_gates(root: String, id: String) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    tokio::task::spawn_blocking(move || {
        let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        if t.status == "running" {
            return Err("任务正在执行中，等它结束再运行测试".to_string());
        }
        let cfg = gate::load_config(&root_p);
        if !cfg.is_configured() {
            return Err("还没有配置测试 / 检查命令，请先配置后再运行".to_string());
        }
        let cwd = t
            .worktree
            .as_ref()
            .map(|w| PathBuf::from(w))
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| root_p.clone());
        let branch = t.branch.clone().unwrap_or_default();
        let head = if branch.is_empty() {
            None
        } else {
            gate::rev_parse(&root_p, &branch)
        }
        .or_else(|| gate::rev_parse(&root_p, "HEAD"))
        .unwrap_or_default();
        let res = gate::run_gates(&cwd, &cfg, &head);
        let meta = taskmeta::update(&root_p, &id, |m| m.gate_result = Some(res))?;
        Ok(taskmeta::enrich_task_with(&t, &meta))
    })
    .await
    .map_err(|e| format!("运行测试失败：{e}"))?
}

/// 读取项目中启用无人值守模式的任务 id 列表
#[tauri::command]
fn task_unattended_list(root: String) -> Vec<String> {
    load_unattended(&clean_dir(&root))
}

/// 设置任务是否启用无人值守模式（默认允许所有操作、不询问，直到任务完成）
#[tauri::command]
fn task_unattended_set(root: String, id: String, on: bool) -> Result<Vec<String>, String> {
    let root_p = clean_dir(&root);
    let id = id.trim().to_string();
    if id.is_empty() {
        return Err("任务 id 不能为空".to_string());
    }
    let _guard = UNATTENDED_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut ids = load_unattended(&root_p);
    if on {
        if !ids.iter().any(|x| x == &id) {
            ids.push(id);
        }
    } else {
        ids.retain(|x| x != &id);
    }
    save_unattended(&root_p, &ids)?;
    Ok(ids)
}

/// 从 Agent 回复里提取 JSON 字符串数组
fn extract_json_array(text: &str) -> Option<Vec<String>> {
    let start = text.find('[')?;
    let end = text[start..].find(']')? + start;
    serde_json::from_str::<Vec<String>>(&text[start..=end]).ok()
}

/// 让 Agent 评估任务需要修改哪些板块：只产出建议并落盘为「待审批」，不改动任何文件
#[tauri::command]
async fn task_propose(
    app: AppHandle,
    root: String,
    id: String,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
    let agent = AgentId::parse(&t.agent).ok_or_else(|| format!("任务未指定有效 Agent：{}", t.agent))?;
    ensure_agent_ready(agent)?;
    workbuddy_guard(agent, &root_p)?;
    if t.status == "running" {
        return Err("任务正在执行中".to_string());
    }
    let info = scan_project(&root_p);
    let mut table = String::new();
    for s in &info.sectors {
        table.push_str(&format!(
            "- id: {} | 名称: {} | 路径: {} | 文件数: {}\n",
            s.id,
            s.name,
            if s.dir == "." { ".\\（根目录文件）" } else { s.dir.as_str() },
            s.files
        ));
    }
    let prompt = format!(
        "你是任务分诊助手。下面是项目「{}」的板块列表（每行：id | 名称 | 路径 | 文件数）：\n{}\n任务标题：{}\n任务说明：{}\n只判断完成这个任务需要修改哪些板块，不要执行任务，不要读写或修改任何文件。\n只输出一个 JSON 字符串数组，元素必须来自上面的 id，例如 [\"docs\"]；若无需限定板块则输出 []。不要输出其他文字。",
        info.name, table, t.title, t.goal
    );
    let managed = isolation_dir(Some(&root_p), "_managed");
    let _ = std::fs::create_dir_all(&managed);
    let env = setup_env(agent, &managed);
    let outcome = run_session(RunRequest {
        agent,
        workspace: root_p.clone(),
        prompt,
        policy: Policy::builtin(),
        mode: PermissionMode::RejectAll,
        timeout_secs: 150,
        model: agent.default_model(),
        thought: None,
        env,
        audit: None,
        quiet: true,
        ask_handler: None,
        on_event: None,
        sector_scopes: vec![],
    })
    .await;
    let raw = outcome.assistant_text.trim().to_string();
    if raw.is_empty() {
        if let Some(e) = &outcome.error {
            return Err(format!("Agent 评估板块失败：{e}"));
        }
        return Err("Agent 没有返回板块建议，请重试".to_string());
    }
    let valid: Vec<String> = info.sectors.iter().map(|s| s.id.clone()).collect();
    let mut proposed: Vec<String> = Vec::new();
    if let Some(arr) = extract_json_array(&raw) {
        for v in arr {
            if valid.contains(&v) && !proposed.contains(&v) {
                proposed.push(v);
            }
        }
    }
    if proposed.is_empty() {
        for idv in &valid {
            let quoted = format!("\"{idv}\"");
            if raw.contains(&quoted) && !proposed.contains(idv) {
                proposed.push(idv.clone());
            }
        }
    }
    let saved = task::update_task(&root_p, &id, |cur| {
        cur.proposal = Some(SectorProposal {
            sectors: proposed,
            raw: raw.chars().take(1500).collect(),
            at: chrono::Utc::now().timestamp(),
        });
        cur.status = "awaiting_approval".to_string();
        cur.sector_approved = false;
    })?
    .ok_or_else(|| format!("任务不存在：{id}"))?;
    notify_status(&app, &saved);
    Ok(taskmeta::enrich_task(&root_p, &saved))
}

/// 审批 Agent 提议的板块：写入最终板块范围并标记已审批（不自动派发）
#[tauri::command]
fn task_approve(
    root: String,
    id: String,
    sectors: Option<Vec<String>>,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let mut t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
    let info = scan_project(&root_p);
    let chosen: Vec<String> = match sectors {
        Some(v) => v,
        None => t
            .proposal
            .as_ref()
            .map(|p| p.sectors.clone())
            .unwrap_or_default(),
    };
    for sid in &chosen {
        if !info.sectors.iter().any(|s| s.id == *sid) {
            return Err(format!("板块不存在：{sid}"));
        }
    }
    t.sectors = chosen.clone();
    t.sector = chosen.first().cloned();
    t.sector_approved = true;
    if t.status == "awaiting_approval" {
        t.status = "draft".to_string();
    }
    t.updated_at = chrono::Utc::now().timestamp();
    let _ = task::upsert_task(&root_p, &t)?;
    Ok(taskmeta::enrich_task(&root_p, &t))
}

/// 分支提交历史
#[tauri::command]
fn branch_log(root: String, branch: String, limit: Option<usize>) -> Vec<CommitInfo> {
    let root_p = clean_dir(&root);
    project::branch_log(&root_p, &branch, limit.unwrap_or(30))
}

/// 派发任务：Git 仓库走「一任务一分支 + 独立 worktree」；非 Git 仓库退化为直接在工作区执行。
/// `resume_note = Some(note)` 表示用 `session/load` 在原会话里续聊（note 为可选的补充说明）。
#[allow(clippy::too_many_arguments)]
async fn task_dispatch_impl(
    app: AppHandle,
    state: &AppState,
    root: String,
    id: String,
    ask_timeout: Option<u64>,
    resume_note: Option<Option<String>>,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    if !root_p.is_dir() {
        return Err(format!("项目目录不存在：{}", root_p.display()));
    }
    let resume_mode = resume_note.is_some();
    let mut t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
    if state.running.lock().unwrap().contains_key(&id) {
        return Err("任务正在执行中".to_string());
    }
    if resume_mode {
        if !matches!(t.status.as_str(), "failed" | "terminated" | "review") {
            return Err("只有失败、已终止或待审查的任务可以继续会话".to_string());
        }
        if t.session_id
            .as_deref()
            .map(|s| s.trim().is_empty())
            .unwrap_or(true)
        {
            return Err("该任务没有可续聊的会话（缺少 session_id），请用「重新派发」".to_string());
        }
    } else if t.status == "running" {
        return Err("任务正在执行中".to_string());
    }
    let agent = AgentId::parse(&t.agent).ok_or_else(|| format!("任务未指定有效 Agent：{}", t.agent))?;
    ensure_agent_ready(agent)?;
    workbuddy_guard(agent, &root_p)?;

    // 板块 → 路径沙箱范围（支持多选；兼容旧任务的单个 sector 字段）
    let info = scan_project(&root_p);
    let agent_mode = t.sector_mode == "agent";
    if agent_mode && !t.sector_approved {
        return Err("该任务由 Agent 决定板块：请先让 Agent 评估并审批后再开工".to_string());
    }
    let mut chosen_ids: Vec<String> = t.sectors.clone();
    if chosen_ids.is_empty() {
        if let Some(s) = &t.sector {
            if !s.trim().is_empty() {
                chosen_ids.push(s.clone());
            }
        }
    }
    let mut scope_dirs: Vec<String> = Vec::new();
    for sid in &chosen_ids {
        let sec = info
            .sectors
            .iter()
            .find(|s| s.id == *sid)
            .ok_or_else(|| format!("板块不存在：{sid}（请重新选择板块）"))?;
        scope_dirs.push(sec.dir.clone());
    }
    t.sectors = chosen_ids.clone();
    t.sector = chosen_ids.first().cloned();

    // 任务分支与 worktree
    let git = is_git_repo(&root_p);
    let (branch, worktree, run_ws) = if git {
        let wt_root = isolation_root(&root_p);
        let (b, wt) = ensure_task_worktree(&root_p, t.sector.as_deref(), &t.id, &wt_root)?;
        // 新 worktree 里没有 .project-os；策略文件从主工作区读取（相对路径一致）
        let _ = std::fs::copy(policy::policy_path(&root_p), policy::policy_path(&wt));
        (Some(b), Some(wt.clone()), wt)
    } else {
        (None, None, root_p.clone())
    };

    // 项目知识库：正文写进 Agent 工作区的 `.project-os/knowledge.md`，任务书只让 Agent 去读它
    let kb_file = knowledge::write_prompt_file(&root_p, &run_ws)
        .map_err(|e| format!("准备项目知识库失败：{e}"))?;

    let prev_error = t.last_error.clone();
    t.status = "running".to_string();
    if !resume_mode {
        t.session_id = None;
    }
    t.branch = branch.clone();
    // 指定模型优先（任务新建时选择）；未指定时沿用平台默认（WorkBuddy 需显式切模型）
    let chosen_model = t
        .model
        .clone()
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty());
    let run_model = chosen_model.or_else(|| agent.default_model());
    t.model = run_model.clone();
    t.worktree = worktree.as_ref().map(|p| p.to_string_lossy().to_string());
    t.note = if git {
        None
    } else {
        Some("当前项目不是 Git 仓库：直接在工作区执行，不建任务分支".to_string())
    };
    t.last_error = None;
    t.knowledge_candidate = None;
    task::upsert_task(&root_p, &t)?;
    let started_ts = chrono::Utc::now().timestamp();
    taskmeta::update(&root_p, &id, |m| {
        m.started_at = started_ts;
        m.ended_at = 0;
        m.archived = false;
        m.archived_at = 0;
    })?;
    notify_status(&app, &t);

    // 组装任务书
    let mut prompt = t.goal.trim().to_string();
    if kb_file.is_some() {
        prompt.push_str("\n\n");
        prompt.push_str(&knowledge::prompt_instruction());
    }
    if !t.acceptance.is_empty() {
        prompt.push_str("\n\n验收标准：\n");
        for a in &t.acceptance {
            prompt.push_str(&format!("- [ ] {}\n", a.text));
        }
    }
    if !scope_dirs.is_empty() {
        let list: Vec<String> = scope_dirs
            .iter()
            .map(|d| {
                if d == "." {
                    ".\\（根目录文件）".to_string()
                } else {
                    format!("`{d}`")
                }
            })
            .collect();
        prompt.push_str(&format!(
            "\n注意：只允许修改这些板块路径内的文件：{}；板块外的读写会被拒绝。\n",
            list.join("、")
        ));
    }
    // 引用的旧任务：把标题/状态/目标/分支/备注/错误喂给 Agent，方便一并解决状态异常
    if !t.refs.is_empty() {
        let all = task::load_tasks(&root_p);
        let mut ctx = String::new();
        for rid in &t.refs {
            if let Some(r) = all.iter().find(|x| x.id == *rid) {
                ctx.push_str(&format!(
                    "- [{}] 「{}」 状态：{}\n",
                    r.id,
                    r.title,
                    task::status_label(&r.status)
                ));
                if !r.goal.trim().is_empty() {
                    ctx.push_str(&format!(
                        "  原任务说明：{}\n",
                        r.goal.trim().replace('\n', " ")
                    ));
                }
                if let Some(b) = &r.branch {
                    if !b.trim().is_empty() {
                        ctx.push_str(&format!("  分支：{}\n", b));
                    }
                }
                if let Some(n) = &r.note {
                    if !n.trim().is_empty() {
                        ctx.push_str(&format!("  备注：{}\n", n.replace('\n', " ")));
                    }
                }
                if let Some(e) = &r.last_error {
                    if !e.trim().is_empty() {
                        ctx.push_str(&format!("  上次错误：{}\n", e.replace('\n', " ")));
                    }
                }
                if !r.acceptance.is_empty() {
                    let acc: Vec<String> = r
                        .acceptance
                        .iter()
                        .map(|a| format!("[{}] {}", if a.done { "x" } else { " " }, a.text))
                        .collect();
                    ctx.push_str(&format!("  验收标准：{}\n", acc.join("；")));
                }
            }
        }
        if !ctx.is_empty() {
            prompt.push_str(&format!(
                "\n关联任务背景（这些旧任务由本任务一并处理，本任务完成后它们会被一并标记为已完成；若存在分支冲突或状态异常请一并修复）：\n{}",
                ctx
            ));
        }
    }

    let prompt = if resume_mode {
        let extra = resume_note
            .clone()
            .flatten()
            .unwrap_or_default()
            .trim()
            .to_string();
        let head = if !extra.is_empty() {
            extra
        } else {
            let why = prev_error
                .clone()
                .filter(|e| !e.trim().is_empty())
                .unwrap_or_else(|| "上一次执行被中断".to_string());
            format!(
                "上一次执行没有正常完成（{why}）。请沿用原会话的上下文继续完成剩余工作，不要重复已经完成的修改。"
            )
        };
        format!("{head}\n\n以下是原任务说明与约束（供参考）：\n{prompt}")
    } else {
        prompt
    };

    let gate = state.gate.clone();
    let key = format!("task:{}", id);
    let unattended = load_unattended(&root_p).iter().any(|x| x == &id);
    let thought = match (
        t.thought_config_id.clone(),
        t.thought_level.clone(),
    ) {
        (Some(id), Some(v)) if !id.trim().is_empty() && !v.trim().is_empty() => Some((id, v)),
        _ => None,
    };
    let ask_secs = memory::resolve_ask_timeout(&root_p, ask_timeout);
    let cancel = session::CancelToken::new();
    state
        .running
        .lock()
        .unwrap()
        .insert(id.clone(), cancel.clone());
    let resume_session = if resume_mode { t.session_id.clone() } else { None };
    let outcome = dispatch_to_agent(
        app.clone(),
        gate,
        key,
        unattended,
        agent,
        run_ws,
        &root_p,
        prompt,
        run_model,
        thought,
        scope_dirs,
        ask_secs,
        Some(id.clone()),
        resume_session,
        Some(cancel),
    )
    .await;
    state.running.lock().unwrap().remove(&id);

    // 收尾：提交改动、判定状态；知识候选留在任务里（由任务页确认或忽略），不直接写入知识库
    let mut note_parts: Vec<String> = Vec::new();
    let mut changed_files: Vec<String> = Vec::new();
    if !git {
        note_parts.push("非 Git 仓库：未建任务分支".to_string());
    }
    if let (Some(b), Some(wt)) = (&branch, &worktree) {
        match commit_task_worktree(&root_p, wt, b, &format!("task({}): {}", t.id, t.title)) {
            Ok(CommitOutcome {
                note, files, ..
            }) => {
                changed_files = files;
                note_parts.push(note);
                if let Some(w) = &t.worktree {
                    note_parts.push(format!("worktree {}", w));
                }
            }
            Err(e) => note_parts.push(format!("提交改动失败：{e}")),
        }
    }

    let next_status = if outcome.error.is_some() {
        "failed"
    } else if outcome.stop_reason.starts_with("Cancelled") {
        note_parts.push("已取消执行".to_string());
        "terminated"
    } else {
        "review"
    };

    if next_status == "review" {
        t.knowledge_candidate = Some(task::make_knowledge_candidate(&t.title, &t.goal));
    }

    // 收尾按 id 回读最新任务再写入结果：执行期间用户可能编辑了任务或并行完成了其他任务
    let candidate = if next_status == "review" {
        t.knowledge_candidate.clone()
    } else {
        None
    };
    let reply = outcome.assistant_text.trim().to_string();
    let outcome_error = outcome.error.clone();
    let outcome_session = outcome.session_id.clone();
    let saved = task::update_task(&root_p, &id, |cur| {
        // 续聊载入失败等情况下没有拿到新会话 id，保留原来的 session_id
        if !outcome_session.trim().is_empty() {
            cur.session_id = Some(outcome_session);
        }
        // 执行期间若已被人工标记完成，结束时保留「已完成」状态，不被自动判定覆盖
        if cur.status != "completed" {
            cur.status = next_status.to_string();
        }
        let manual_note = if cur.status == "completed"
            && cur
                .note
                .as_deref()
                .map(|n| n.contains("手动"))
                .unwrap_or(false)
        {
            cur.note.clone()
        } else {
            None
        };
        let mut parts = note_parts.clone();
        if let Some(n) = manual_note {
            if !parts.iter().any(|p| p == &n) {
                parts.push(n);
            }
        }
        cur.note = if parts.is_empty() {
            None
        } else {
            Some(parts.join("；"))
        };
        // 最终回复与改动文件：卡片弹窗直接读这两项
        cur.last_reply = if reply.is_empty() {
            None
        } else {
            Some(reply.clone())
        };
        cur.last_error = outcome_error;
        if let Some(c) = &candidate {
            cur.knowledge_candidate = Some(c.clone());
        }
        if !changed_files.is_empty() {
            cur.changed_files = changed_files.clone();
        }
    })?
    .ok_or_else(|| format!("任务不存在或已被删除：{id}"))?;
    let _ = taskmeta::update(&root_p, &id, |m| {
        m.ended_at = chrono::Utc::now().timestamp();
    });
    // 如果任务在执行期间被手动标记完成，结束后补做引用级联
    if task::is_done_status(&saved.status) {
        if let Ok(cascaded) = task::cascade_referenced(&root_p, &id) {
            for c in &cascaded {
                clear_unattended(&root_p, &c.id);
            }
            notify_cascaded(&app, &cascaded);
        }
    }
    notify_status(&app, &saved);

    Ok(serde_json::json!({
        "task": taskmeta::enrich_task(&root_p, &saved),
        "outcome": outcome,
    }))
}

/// 派发任务（新会话）
#[tauri::command]
async fn task_dispatch(
    app: AppHandle,
    state: State<'_, AppState>,
    root: String,
    id: String,
    ask_timeout: Option<u64>,
) -> Result<serde_json::Value, String> {
    task_dispatch_impl(app, state.inner(), root, id, ask_timeout, None).await
}

/// 继续会话：用 session/load 在原会话里续聊（失败 / 终止 / 待审查任务可用，可带补充说明）
#[tauri::command]
async fn task_resume(
    app: AppHandle,
    state: State<'_, AppState>,
    root: String,
    id: String,
    ask_timeout: Option<u64>,
    note: Option<String>,
) -> Result<serde_json::Value, String> {
    task_dispatch_impl(app, state.inner(), root, id, ask_timeout, Some(note)).await
}

/// 手动标记任务完成：系统未识别到 Agent 完成时由人工兜底收尾，并级联完成引用的旧任务
#[tauri::command]
fn task_mark_complete(
    app: AppHandle,
    root: String,
    id: String,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let cur = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
    if cur.status == "running" {
        return Err("任务正在执行中，请先取消执行或等待结束再标记完成".to_string());
    }
    if task::is_done_status(&cur.status) {
        return Err(format!(
            "任务已是「{}」，无需重复标记完成",
            task::status_label(&cur.status)
        ));
    }
    let (saved, cascaded) = task::complete_task(&root_p, &id, Some("已手动标记完成"))?;
    clear_unattended(&root_p, &saved.id);
    for c in &cascaded {
        clear_unattended(&root_p, &c.id);
    }
    notify_status(&app, &saved);
    notify_cascaded(&app, &cascaded);
    Ok(taskmeta::enrich_task(&root_p, &saved))
}

/// 提交任务相关改动：任务分支 worktree 里的改动 + 主工作区的项目状态文件（.project-os）
#[tauri::command]
async fn task_commit(root: String, id: String) -> Result<serde_json::Value, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        if t.status == "running" {
            return Err("任务执行中，等执行结束再提交".to_string());
        }
        if !is_git_repo(&root_p) {
            return Err("当前项目不是 Git 仓库，无法提交".to_string());
        }
        let mut files: Vec<String> = Vec::new();
        let mut parts: Vec<String> = Vec::new();

        // 1) 任务分支 worktree：把 Agent 改动落到任务分支
        if let (Some(branch), Some(wt)) = (t.branch.clone(), t.worktree.clone()) {
            if Path::new(&wt).is_dir() {
                let c = commit_task_worktree(
                    &root_p,
                    Path::new(&wt),
                    &branch,
                    &format!("task({}): {}", t.id, t.title),
                )?;
                files.extend(c.files.clone());
                parts.push(c.note);
            }
        }

        // 2) 主工作区：提交项目状态文件，避免「主工作区脏 → 无法合并」
        let dirty = dirty_paths(&root_p);
        let state_files: Vec<String> = dirty
            .iter()
            .filter(|p| p.starts_with(".project-os/"))
            .cloned()
            .collect();
        if !state_files.is_empty() {
            let done = commit_paths(
                &root_p,
                &state_files,
                &format!("chore(coloop): 保存任务状态（{}）", t.id),
            )?;
            parts.push(format!("已提交 {} 个项目状态文件", done.len()));
        }

        files.sort();
        files.dedup();
        let left = dirty_paths(&root_p);
        if !left.is_empty() {
            parts.push(format!(
                "主工作区仍有 {} 个未提交改动（{}）",
                left.len(),
                left.iter().take(3).cloned().collect::<Vec<_>>().join("、")
            ));
        }
        if parts.is_empty() {
            parts.push("没有需要提交的改动".to_string());
        }

        if files.is_empty() {
            files = t.changed_files.clone();
        }
        let note = parts.join("；");
        let saved = task::update_task(&root_p, &id, |cur| {
            if !files.is_empty() {
                cur.changed_files = files.clone();
            }
            cur.note = Some(note.clone());
        })?
        .unwrap_or(t);
        Ok(serde_json::json!({
            "task": taskmeta::enrich_task(&root_p, &saved),
            "files": files,
            "note": note,
        }))
    })
    .await
    .map_err(|e| format!("提交失败：{e}"))?
}

#[derive(Serialize)]
struct TaskMergeResult {
    task: Task,
    merge: MergeResult,
    #[serde(default)]
    cascaded: Vec<Task>,
}

/// 合并任务分支到主分支（要求主分支工作区干净、预检无冲突、测试门禁通过）；成功后清理 worktree 与分支
#[tauri::command]
async fn task_merge(
    app: AppHandle,
    root: String,
    id: String,
) -> Result<serde_json::Value, String> {
    let root_out = clean_dir(&root);
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    let res = tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        let mut t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        let branch = t
            .branch
            .clone()
            .ok_or_else(|| "这个任务没有任务分支（未在 Git 仓库中执行）".to_string())?;
        if t.status != "review" {
            return Err(format!("只有「待审查」的任务可以合并（当前：{}）", t.status));
        }
        // 没有领先主分支的提交（已包含/无改动）时直接清理，不再跑测试门禁
        if branch_ahead(&root_p, &branch) > 0 {
            if let Some(reason) = taskmeta::gate_block_reason(&root_p, &t, &branch) {
                return Err(reason);
            }
        }

        // 合并前先把 CoLoop 自己的状态文件提交掉，否则主工作区永远是脏的
        let left = commit_state_files(&root_p, &t.id)?;
        if !left.is_empty() {
            return Err(dirty_hint(&left));
        }

        let mut m = branch_merge(&root_p, &branch, &format!("merge task({}): {}", t.id, t.title))?;
        let cleanup_note = cleanup_merged_branch(&root_p, &branch);
        if (m.already_merged || cleanup_note.contains("未能")) && !cleanup_note.is_empty() {
            m.message = format!("{}；{}", m.message, cleanup_note);
        }
        t.status = "merged".to_string();
        t.note = Some(m.message.clone());
        t.updated_at = chrono::Utc::now().timestamp();
        let _ = task::upsert_task(&root_p, &t);
        clear_unattended(&root_p, &t.id);
        let cascaded = task::cascade_referenced(&root_p, &t.id).unwrap_or_default();
        for c in &cascaded {
            clear_unattended(&root_p, &c.id);
        }
        Ok(TaskMergeResult {
            task: t,
            merge: m,
            cascaded,
        })
    })
    .await
    .map_err(|e| format!("合并任务失败：{e}"))??;
    notify_status(&app, &res.task);
    notify_cascaded(&app, &res.cascaded);
    Ok(serde_json::json!({
        "task": taskmeta::enrich_task(&root_out, &res.task),
        "merge": res.merge,
        "cascaded": taskmeta::enrich_tasks(&root_out, &res.cascaded),
    }))
}

#[derive(Serialize)]
struct BranchOpResult {
    message: String,
    branch: String,
    task: Option<Task>,
    #[serde(default)]
    cascaded: Vec<Task>,
}

/// 合并/删除前把 CoLoop 自己的状态文件提交掉，返回仍然脏着的文件
fn commit_state_files(root: &Path, label: &str) -> Result<Vec<String>, String> {
    let dirty = dirty_paths(root);
    let state_files: Vec<String> = dirty
        .iter()
        .filter(|p| p.starts_with(".project-os/"))
        .cloned()
        .collect();
    if !state_files.is_empty() {
        commit_paths(
            root,
            &state_files,
            &format!("chore(coloop): 保存任务状态（{label}）"),
        )?;
    }
    Ok(dirty_paths(root))
}

fn dirty_hint(left: &[String]) -> String {
    format!(
        "主工作区还有 {} 个未提交改动，先提交再合并：{}",
        left.len(),
        left.iter().take(5).cloned().collect::<Vec<_>>().join("、")
    )
}

fn task_of_branch(root: &Path, branch: &str) -> Option<Task> {
    task::load_tasks(root)
        .into_iter()
        .find(|t| t.branch.as_deref() == Some(branch))
}

fn branch_op_json(root: &Path, res: BranchOpResult) -> serde_json::Value {
    serde_json::json!({
        "message": res.message,
        "branch": res.branch,
        "task": res.task.as_ref().map(|t| taskmeta::enrich_task(root, t)),
        "cascaded": taskmeta::enrich_tasks(root, &res.cascaded),
    })
}

/// 合并任意分支到主分支：冲突预检是必要前置流程（`branch_merge` 内部先预检，冲突直接拒绝）
#[tauri::command]
async fn branch_merge_run(
    app: AppHandle,
    root: String,
    branch: String,
) -> Result<serde_json::Value, String> {
    let root_out = clean_dir(&root);
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    let res = tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        if !is_git_repo(&root_p) {
            return Err("当前项目不是 Git 仓库".to_string());
        }
        let is_task_branch = task_of_branch(&root_p, &branch).is_some();
        // 不领先主分支（已包含/无改动）的分支合并即清理，不再要求重跑测试门禁
        if is_task_branch && branch_ahead(&root_p, &branch) > 0 {
            if let Some(task) = task_of_branch(&root_p, &branch) {
                if let Some(reason) = taskmeta::gate_block_reason(&root_p, &task, &branch) {
                    return Err(reason);
                }
            }
        }
        let left = commit_state_files(&root_p, &branch)?;
        if !left.is_empty() {
            return Err(dirty_hint(&left));
        }
        // 预检 → 合并；冲突时 branch_merge 直接返回错误，主工作区保持干净
        let mut m = branch_merge(&root_p, &branch, &format!("merge {branch}"))?;

        // 任务分支合并后清理 worktree 与分支；普通分支只在不领先（没有新提交可合并）时顺手清理
        let cleanup_note = if is_task_branch || m.already_merged {
            cleanup_merged_branch(&root_p, &branch)
        } else {
            String::new()
        };
        if (m.already_merged || cleanup_note.contains("未能")) && !cleanup_note.is_empty() {
            m.message = format!("{}；{}", m.message, cleanup_note);
        }

        let mut t = task_of_branch(&root_p, &branch);
        let mut cascaded = Vec::new();
        if let Some(task) = t.as_mut() {
            task.status = "merged".to_string();
            task.worktree = None;
            task.note = Some(m.message.clone());
            task.updated_at = chrono::Utc::now().timestamp();
            let _ = task::upsert_task(&root_p, task);
            clear_unattended(&root_p, &task.id);
            cascaded = task::cascade_referenced(&root_p, &task.id).unwrap_or_default();
            for c in &cascaded {
                clear_unattended(&root_p, &c.id);
            }
        }
        Ok(BranchOpResult {
            message: m.message,
            branch,
            task: t,
            cascaded,
        })
    })
    .await
    .map_err(|e| format!("合并失败：{e}"))??;
    if let Some(t) = &res.task {
        notify_status(&app, t);
    }
    notify_cascaded(&app, &res.cascaded);
    Ok(branch_op_json(&root_out, res))
}

/// 删除分支（先移除它的 worktree）；关联任务置为已终止
#[tauri::command]
async fn branch_delete_run(
    app: AppHandle,
    root: String,
    branch: String,
    force: Option<bool>,
) -> Result<serde_json::Value, String> {
    let root_out = clean_dir(&root);
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    let res = tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        if !is_git_repo(&root_p) {
            return Err("当前项目不是 Git 仓库".to_string());
        }
        let msg = delete_branch(&root_p, &branch, force.unwrap_or(false))?;

        let mut t = task_of_branch(&root_p, &branch);
        if let Some(task) = t.as_mut() {
            task.status = "terminated".to_string();
            task.worktree = None;
            task.note = Some(msg.clone());
            task.updated_at = chrono::Utc::now().timestamp();
            let _ = task::upsert_task(&root_p, task);
            clear_unattended(&root_p, &task.id);
        }
        Ok(BranchOpResult {
            message: msg,
            branch,
            task: t,
            cascaded: Vec::new(),
        })
    })
    .await
    .map_err(|e| format!("删除分支失败：{e}"))??;
    if let Some(t) = &res.task {
        notify_status(&app, t);
    }
    Ok(branch_op_json(&root_out, res))
}

/// 手动标记分支完成：把分支关联的任务置为已完成，并级联完成它引用的旧任务
#[tauri::command]
fn branch_mark_complete(
    app: AppHandle,
    root: String,
    branch: String,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let t = task_of_branch(&root_p, &branch)
        .ok_or_else(|| format!("该分支未关联任务，无法标记完成：{branch}"))?;
    if t.status == "running" {
        return Err("任务正在执行中，请先取消执行或等待结束再标记完成".to_string());
    }
    if task::is_done_status(&t.status) {
        return Err(format!(
            "任务已是「{}」，无需重复标记完成",
            task::status_label(&t.status)
        ));
    }
    let (saved, cascaded) = task::complete_task(&root_p, &t.id, Some("分支已手动标记完成"))?;
    clear_unattended(&root_p, &t.id);
    for c in &cascaded {
        clear_unattended(&root_p, &c.id);
    }
    notify_status(&app, &saved);
    notify_cascaded(&app, &cascaded);
    Ok(branch_op_json(
        &root_p,
        BranchOpResult {
            message: format!("已标记完成：{branch}"),
            branch,
            task: Some(saved),
            cascaded,
        },
    ))
}

#[tauri::command]
async fn branch_check(root: String, branch: String) -> Result<PrecheckResult, String> {
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        if !is_git_repo(&root_p) {
            return Err("当前项目不是 Git 仓库".to_string());
        }
        Ok(branch_precheck(&root_p, &branch))
    })
    .await
    .map_err(|e| format!("预检失败：{e}"))?
}

// ---------------- 知识 ----------------

#[tauri::command]
fn knowledge_list(root: String) -> Vec<KnowledgeItem> {
    knowledge::load_knowledge(&clean_dir(&root))
}
#[tauri::command]
fn knowledge_upsert(root: String, item: KnowledgeItem) -> Result<Vec<KnowledgeItem>, String> {
    knowledge::upsert_item(&clean_dir(&root), &item)
}

#[tauri::command]
fn knowledge_delete(root: String, id: String) -> Result<Vec<KnowledgeItem>, String> {
    knowledge::delete_item(&clean_dir(&root), &id)
}

// ---------------- 项目记忆 ----------------

/// 读取项目记忆：新建任务时回填 Agent / 模型 / 思考强度 / 板块 / 权限超时等上次的选择
#[tauri::command]
fn memory_get(root: String) -> ProjectMemory {
    memory::load_memory(&clean_dir(&root))
}

/// 局部更新项目记忆（缺省字段不改，空串表示清空），返回最新记忆
#[tauri::command]
fn memory_save(root: String, patch: MemoryPatch) -> Result<ProjectMemory, String> {
    memory::apply_patch(&clean_dir(&root), &patch)
}

/// 在任务内确认知识候选：以规范（norm）或共识（consensus）写入知识库，并清空候选
#[tauri::command]
fn task_knowledge_confirm(
    root: String,
    id: String,
    kind: Option<String>,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
    let cand = t
        .knowledge_candidate
        .clone()
        .ok_or_else(|| "该任务没有待确认的知识候选".to_string())?;
    let kind = kind
        .filter(|k| !k.trim().is_empty())
        .unwrap_or_else(|| {
            if cand.kind.trim().is_empty() {
                "norm".to_string()
            } else {
                cand.kind.clone()
            }
        });
    knowledge::confirm_from_task(&root_p, &t.id, &cand.text, &kind)?;
    let saved = task::update_task(&root_p, &id, |cur| {
        cur.knowledge_candidate = None;
    })?
    .ok_or_else(|| format!("任务不存在或已被删除：{id}"))?;
    Ok(taskmeta::enrich_task(&root_p, &saved))
}

/// 在任务内忽略知识候选
#[tauri::command]
fn task_knowledge_dismiss(root: String, id: String) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let saved = task::update_task(&root_p, &id, |cur| {
        cur.knowledge_candidate = None;
    })?
    .ok_or_else(|| format!("任务不存在或已被删除：{id}"))?;
    Ok(taskmeta::enrich_task(&root_p, &saved))
}

// ---------------- 策略与路径 ----------------

#[derive(Serialize)]
struct PolicyInfo {
    source: String,
    policy: Policy,
    path: String,
    exists: bool,
}

#[tauri::command]
fn policy_info(root: String) -> PolicyInfo {
    let root_p = clean_dir(&root);
    let path = policy::policy_path(&root_p);
    PolicyInfo {
        source: policy::policy_source(&root_p).to_string(),
        policy: Policy::load_for_workspace(&root_p),
        exists: path.exists(),
        path: path.to_string_lossy().to_string(),
    }
}

#[tauri::command]
fn policy_init(root: String) -> Result<String, String> {
    let root_p = clean_dir(&root);
    policy::write_policy_template(&root_p).map(|p| p.to_string_lossy().to_string())
}

#[tauri::command]
fn app_paths(root: Option<String>) -> serde_json::Value {
    // 隔离目录全部跟随主仓库：与仓库同级的 `<仓库名>.worktrees`
    let repo = root
        .map(|r| clean_dir(&r))
        .filter(|p| !p.as_os_str().is_empty());
    let dir = |name: &str| {
        isolation_dir(repo.as_deref(), name)
            .to_string_lossy()
            .to_string()
    };
    // 探测 / 自检工作区固定在应用数据目录，不落进项目 worktrees，避免污染项目与 Agent 历史
    let sandbox_dir = |name: &str| {
        isolation_dir(None, name)
            .to_string_lossy()
            .to_string()
    };
    serde_json::json!({
        "audit_db": coloop_core::audit::default_audit_db_path(),
        "checks_dir": data_dir().join("checks"),
        "projects_file": project::registry_path(),
        "worktrees_dir": repo
            .as_deref()
            .map(isolation_root)
            .map(|p| p.to_string_lossy().to_string()),
        "managed_dir": dir("_managed"),
        "probe_dir": sandbox_dir("_probe"),
        "check_dir": sandbox_dir("_check"),
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            list_agents,
            agent_models,
            last_check,
            run_check,
            run_task,
            answer_permission,
            audit_sessions,
            audit_events,
            audit_stats,
            projects_list,
            project_open,
            project_forget,
            pick_project_folder,
            tasks_list,
            task_upsert,
            task_delete,
            task_archive,
            task_archive_finished,
            task_delete_many,
            task_recover_orphans,
            task_cancel,
            task_interject,
            task_resume,
            gate_config_get,
            gate_config_save,
            task_run_gates,
            task_unattended_list,
            task_unattended_set,
            task_dispatch,
            task_commit,
            task_propose,
            task_approve,
            task_merge,
            task_mark_complete,
            branch_check,
            branch_log,
            branch_merge_run,
            branch_delete_run,
            branch_mark_complete,
            knowledge_list,
            knowledge_upsert,
            knowledge_delete,
            memory_get,
            memory_save,
            task_knowledge_confirm,
            task_knowledge_dismiss,
            policy_info,
            policy_init,
            app_paths,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
