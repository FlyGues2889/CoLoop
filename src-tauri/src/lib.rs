//! CoLoop Tauri 外壳：把 coloop-core 的能力暴露给前端。

mod contract_verify;
mod gate;
mod gitmaint;
mod session;
mod sysnotify;
mod taskbar;
mod commands;
mod rpc_contract;
mod taskmeta;

use coloop_core::agent::AgentId;
use coloop_core::audit::{AuditStore, EventRow, SessionSummary, VerdictStats};
use coloop_core::check::{
    check_agent, data_dir, load_check_record, save_check_record, setup_env, AgentCheck, CheckRecord,
};
use coloop_core::cli::{self, CliStatus, ProcessRestartReport, ResetReport};
use coloop_core::contract::{self, Contract};
use coloop_core::gitops;
use coloop_core::gitops::{
    abort_worktree_merge, branch_exists, branch_merge, branch_precheck,
    cleanup_merged_branch, commit_paths, commit_paths_as_user, commit_task_worktree,
    current_branch, delete_branch, dirty_paths, ensure_task_worktree,
    finalize_worktree_merge, has_unmerged_conflicts, is_git_repo, isolation_dir, isolation_root,
    merge_head_exists, merge_plan, path_key, prune_stale_worktrees, resolve_worktree_path,
    restore_stash, rev_parse,
    stash_dirty, unmerged_paths, worktree_add, worktree_merge_main, worktree_of,
    worktree_remove_force, CommitOutcome, MergePlan, MergeResult, PrecheckResult, StashOutcome,
};
use coloop_core::knowledge::{self, KnowledgeItem};
use coloop_core::integrations;
use coloop_core::journal;
use coloop_core::memory::{self, MemoryPatch, ProjectMemory};
use coloop_core::models::{self, AgentModelInfo};
use coloop_core::policy::{self, Policy};
use coloop_core::project::{
    self, forget_project, load_projects, remember_project, scan_project, CommitInfo, ProjectEntry,
    ProjectInfo, SectorConfig,
};
use coloop_core::runner::{
    run_session, AskAnswer, AskHandler, AskPrompt, ElicitationAnswer, ElicitationAnswerKind,
    ElicitationHandler, ElicitationPrompt, EventHandler, PermissionMode, RunOutcome, RunRequest,
};
use coloop_core::scope_mcp;
use coloop_core::task::{self, SectorProposal, Task};
use serde::Serialize;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tokio::sync::oneshot;

struct PendingPerm {
    tx: oneshot::Sender<AskAnswer>,
    /// 会话标识：任务 id 或工作区路径
    key: String,
}

/// 挂起的「申请额外修改范围」请求（由 AI 通过内置 MCP 工具发起，等待用户在弹窗中决定）
struct PendingScope {
    tx: mpsc::Sender<bool>,
    /// 会话标识：task:<任务 id>
    key: String,
}

/// 挂起的人工提问（elicitation/create）：等待用户在提问弹窗中提交 / 拒绝 / 取消
struct PendingElicit {
    tx: oneshot::Sender<ElicitationAnswer>,
    /// 会话标识：task:<任务 id>
    key: String,
}

#[derive(Default)]
struct PermGate {
    pending: HashMap<String, PendingPerm>,
    scope_pending: HashMap<String, PendingScope>,
    elicit_pending: HashMap<String, PendingElicit>,
    /// 会话级自动放行：key → 审计理由（本会话无限制 / 无人值守模式）
    unlimited: HashMap<String, String>,
}

impl PermGate {
    /// 拒绝某个会话（任务 id / 工作区路径）下所有挂起的权限请求、范围申请与提问，并清掉它的批量放行标记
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
        let scope_ids: Vec<String> = self
            .scope_pending
            .iter()
            .filter(|(_, p)| p.key == key)
            .map(|(k, _)| k.clone())
            .collect();
        for id in scope_ids {
            if let Some(entry) = self.scope_pending.remove(&id) {
                let _ = entry.tx.send(false);
            }
        }
        let elicit_ids: Vec<String> = self
            .elicit_pending
            .iter()
            .filter(|(_, p)| p.key == key)
            .map(|(k, _)| k.clone())
            .collect();
        for id in elicit_ids {
            if let Some(entry) = self.elicit_pending.remove(&id) {
                let _ = entry.tx.send(ElicitationAnswer::cancel(reason));
            }
        }
    }
}

/// 内置 MCP 控制通道（仅监听 127.0.0.1，要求令牌）：MCP 子进程 → 桌面端弹窗审批
struct ScopeControlInfo {
    addr: String,
    token: String,
}

static SCOPE_CONTROL: OnceLock<ScopeControlInfo> = OnceLock::new();

#[derive(Default)]
struct AppState {
    gate: Arc<Mutex<PermGate>>,
    /// 正在本进程执行的派发：任务 id → 取消令牌
    running: Arc<Mutex<HashMap<String, session::CancelToken>>>,
    /// 正在本进程执行的任务连接状态：任务 id → 连接句柄（刷新检测 / 活动页查看是否重连）
    connections: Arc<Mutex<HashMap<String, session::ConnectionHandle>>>,
    /// 任务栏状态中心：进度条 / 覆盖图标 / 标题前缀 / 通知去重
    taskbar: Arc<taskbar::TaskbarCenter>,
    /// 本进程已做过一次重型维护（恢复孤立任务、清理 worktree、写快照）的项目根
    maintained: Arc<Mutex<std::collections::HashSet<String>>>,
    /// 启动时后台探测到的各 Agent 平台共享 MCP / Skill 列表
    integrations: Arc<Mutex<Option<integrations::SharedIntegrations>>>,
}

/// 任务执行槽位守卫：任务收尾（含提前失败返回）时自动从运行表 / 连接表移除，
/// 避免提前写入 running 状态后残留「本进程执行中」标记
struct RunningGuard {
    running: Arc<Mutex<HashMap<String, session::CancelToken>>>,
    connections: Arc<Mutex<HashMap<String, session::ConnectionHandle>>>,
    taskbar: Arc<taskbar::TaskbarCenter>,
    app: AppHandle,
    id: String,
}

impl Drop for RunningGuard {
    fn drop(&mut self) {
        self.running.lock().unwrap().remove(&self.id);
        self.connections.lock().unwrap().remove(&self.id);
        self.taskbar.running_remove(&self.app, &self.id);
    }
}

/// 通知前端任务数据发生变化，用于即时刷新列表（前端做短防抖合并）
pub(crate) fn emit_task_changed(app: &AppHandle, root: &Path, reason: &str, task_id: Option<&str>) {
    let _ = app.emit(
        "task-changed",
        serde_json::json!({
            "root": root.to_string_lossy(),
            "reason": reason,
            "taskId": task_id,
            "ts": chrono::Utc::now().timestamp_millis(),
        }),
    );
}

fn taskbar_center(app: &AppHandle) -> Option<Arc<taskbar::TaskbarCenter>> {
    app.try_state::<AppState>().map(|s| s.taskbar.clone())
}

/// 等待确认守卫：挂起请求结束（回答 / 拒绝 / 超时 / 任务取消 / future 丢弃）时
/// 自动从任务栏角标移除该来源，避免「待确认」残留
struct ConfirmGuard {
    app: AppHandle,
    id: String,
}

impl ConfirmGuard {
    fn new(app: &AppHandle, id: &str) -> Self {
        if let Some(tb) = taskbar_center(app) {
            tb.confirm_add(app, id);
        }
        Self {
            app: app.clone(),
            id: id.to_string(),
        }
    }
}

impl Drop for ConfirmGuard {
    fn drop(&mut self) {
        if let Some(tb) = taskbar_center(&self.app) {
            tb.confirm_remove(&self.app, &self.id);
        }
    }
}

/// 应用关闭中标记：避免重复拦截窗口关闭事件
static CLOSING: AtomicBool = AtomicBool::new(false);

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

pub(crate) fn clear_unattended(root: &Path, id: &str) {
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

fn taskbar_notify(
    app: &AppHandle,
    kind: taskbar::NoticeKind,
    tag: Option<&str>,
    title: &str,
    body: &str,
) {
    if let Some(tb) = app.try_state::<AppState>().map(|s| s.taskbar.clone()) {
        tb.notify(app, kind, tag, title, body);
    } else {
        sysnotify::show_toast(kind, title, body);
    }
}

/// 被引用并随本任务一并完成的任务：发系统通知
fn notify_cascaded(app: &AppHandle, root: &Path, tasks: &[Task]) {
    let meta = taskmeta::load_all(root);
    for t in tasks {
        let m = meta.get(&t.id).cloned().unwrap_or_default();
        let body = format!("「{}」已随关联任务完成", taskmeta::display_title_with(t, &m));
        let short: String = body.chars().take(180).collect();
        taskbar_notify(
            app,
            taskbar::NoticeKind::Done,
            Some(&t.id),
            "CoLoop · 关联任务完成",
            &short,
        );
    }
}

/// 状态 → 系统通知文案。
/// 只通知「后台需要用户回来处理」的状态（待审批 / 待审查 / 执行失败）；
/// 草稿、开始执行、已合并、已完成、已终止都由用户当场操作触发，界面已有即时反馈，不再重复发系统通知。
fn status_notice(status: &str, title: &str, last_error: Option<&str>) -> Option<(String, String)> {
    let (label, body) = match status {
        "awaiting_approval" => (
            "待审批",
            format!("「{title}」的板块建议已生成，等待你审批"),
        ),
        "review" => ("待审查", format!("「{title}」执行结束，等待审查")),
        "failed" => (
            "执行失败",
            match last_error.map(str::trim).filter(|s| !s.is_empty()) {
                Some(err) => format!("「{title}」{err}"),
                None => format!("「{title}」未知原因，请到任务详情查看"),
            },
        ),
        _ => return None,
    };
    Some((format!("CoLoop · {label}"), body))
}

/// 发系统通知（失败静默，不阻断主流程）
fn notify_status(app: &AppHandle, root: &Path, t: &Task) {
    let display = taskmeta::display_title_with(t, &taskmeta::get(root, &t.id));
    if let Some((title, body)) =
        status_notice(&t.status, &display, t.last_error.as_deref())
    {
        let kind = match t.status.as_str() {
            "awaiting_approval" => taskbar::NoticeKind::Confirm,
            "failed" => taskbar::NoticeKind::Failed,
            _ => taskbar::NoticeKind::Done,
        };
        let short: String = body.chars().take(180).collect();
        taskbar_notify(app, kind, Some(&t.id), &title, &short);
    }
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
fn ensure_agent_ready(id: &AgentId) -> Result<(), String> {
    match load_check_record(id.clone()) {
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
fn workbuddy_guard(id: &AgentId, ws: &Path) -> Result<(), String> {
    if id.id() != "workbuddy" {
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
            let kind_label = match p.kind.as_str() {
                "read" => "读取",
                "edit" => "写入",
                "execute" => "命令",
                "fetch" => "网络",
                _ => "操作",
            };
            let sector_reason = p
                .danger_reason
                .as_deref()
                .and_then(|r| r.strip_prefix(session::SECTOR_REQUEST_PREFIX))
                .map(|s| s.to_string());
            let sector_outside = sector_reason.is_some();
            let tool_label = p.tool.clone().unwrap_or_else(|| kind_label.to_string());
            let detail = if !p.title.trim().is_empty() {
                p.title.clone()
            } else {
                p.command.clone().unwrap_or_default()
            };
            let body = if sector_outside {
                if detail.trim().is_empty() {
                    format!("{tool_label} 申请跨出板块限制")
                } else {
                    format!("{tool_label} 申请跨出板块限制：{detail}")
                }
            } else if detail.trim().is_empty() {
                format!("{tool_label} 请求{kind_label}权限")
            } else {
                format!("{tool_label} 请求{kind_label}权限：{detail}")
            };
            let short: String = body.chars().take(180).collect();
            let _confirm_guard = ConfirmGuard::new(&app, &req_id);
            taskbar_notify(
                &app,
                taskbar::NoticeKind::Confirm,
                Some(&req_id),
                if sector_outside {
                    "CoLoop · 跨出板块申请"
                } else {
                    "CoLoop · 权限请求"
                },
                &short,
            );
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
                "permissionPreset": p.permission_preset,
                "sectorOutside": sector_outside,
                "sectorReason": sector_reason,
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

/// 等待取消令牌（None 时永不触发）
async fn wait_cancel_token(tok: Option<session::CancelToken>) {
    match tok {
        Some(t) => t.cancelled().await,
        None => std::future::pending::<()>().await,
    }
}

/// 提问等待守卫：无论正常回答、超时、取消还是 future 被丢弃，都清理挂起项并通知前端关闭弹窗
struct ElicitGuard {
    app: AppHandle,
    gate: Arc<Mutex<PermGate>>,
    id: String,
    task_id: Option<String>,
    action: String,
}

impl Drop for ElicitGuard {
    fn drop(&mut self) {
        self.gate.lock().unwrap().elicit_pending.remove(&self.id);
        let _ = self.app.emit(
            "elicitation-resolved",
            serde_json::json!({
                "id": self.id,
                "taskId": self.task_id,
                "action": self.action,
            }),
        );
    }
}

/// 结构化提问处理回调：无论只读询问任务还是无人值守模式，都挂起等待人工回答，绝不自动代答。
/// 超时自动 cancel（不自动 accept），任务取消时立即 cancel。
fn make_elicitation_handler(
    app: AppHandle,
    gate: Arc<Mutex<PermGate>>,
    task_id: Option<String>,
    key: String,
    cancel: Option<session::CancelToken>,
) -> ElicitationHandler {
    Arc::new(move |p: ElicitationPrompt| {
        let app = app.clone();
        let gate = gate.clone();
        let task_id = task_id.clone();
        let key = key.clone();
        let cancel = cancel.clone();
        Box::pin(async move {
            let req_id = p.id.clone();
            let (tx, rx) = oneshot::channel::<ElicitationAnswer>();
            gate.lock().unwrap().elicit_pending.insert(
                req_id.clone(),
                PendingElicit {
                    tx,
                    key: key.clone(),
                },
            );
            let short: String = p
                .message
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(180)
                .collect();
            let _confirm_guard = ConfirmGuard::new(&app, &req_id);
            taskbar_notify(
                &app,
                taskbar::NoticeKind::Confirm,
                Some(&req_id),
                "CoLoop · 提问待回答",
                &short,
            );
            let mut payload =
                serde_json::to_value(&p).unwrap_or_else(|_| serde_json::json!({}));
            if let Some(obj) = payload.as_object_mut() {
                obj.insert("taskId".to_string(), serde_json::json!(task_id));
            }
            let _ = app.emit("elicitation-request", payload);

            let mut guard = ElicitGuard {
                app: app.clone(),
                gate: gate.clone(),
                id: req_id.clone(),
                task_id: task_id.clone(),
                action: "cancel".to_string(),
            };
            let timeout_secs = p.timeout_secs.max(1);
            let answer = {
                let rx_fut = rx;
                tokio::select! {
                    res = tokio::time::timeout(Duration::from_secs(timeout_secs), rx_fut) => match res {
                        Ok(Ok(a)) => a,
                        Ok(Err(_)) => ElicitationAnswer::cancel("请求已结束"),
                        Err(_) => ElicitationAnswer::cancel(format!("{timeout_secs} 秒无响应，已自动取消")),
                    },
                    _ = wait_cancel_token(cancel) => ElicitationAnswer::cancel("任务已取消"),
                }
            };
            guard.action = answer.action.as_str().to_string();
            drop(guard);
            answer
        })
    })
}

#[allow(clippy::too_many_arguments)]
async fn dispatch_to_agent(
    app: AppHandle,
    gate: Arc<Mutex<PermGate>>,
    key: String,
    unattended: bool,
    permission_preset: policy::PermissionPreset,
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
    conn: Option<session::ConnectionHandle>,
    read_only: bool,
) -> RunOutcome {
    let audit = AuditStore::open_default().ok().map(Arc::new);
    let policy = Policy::load_for_workspace(policy_root);

    let managed = isolation_dir(Some(policy_root), "_managed");
    let _ = std::fs::create_dir_all(&managed);
    let env = setup_env(&agent, &managed);

    if unattended && !read_only {
        gate.lock().unwrap().unlimited.insert(
            key.clone(),
            "无人值守模式：自动放行所有操作，不再询问".to_string(),
        );
    }
    // 只读任务（询问）：除策略自动放行的只读操作外，其余权限请求一律拒绝，不改文件也不弹窗
    let ask_handler: AskHandler = if read_only {
        Arc::new(|p: AskPrompt| {
            Box::pin(async move {
                let what = p.title.trim().to_string();
                AskAnswer::deny(if what.is_empty() {
                    "询问任务只读：不修改文件".to_string()
                } else {
                    format!("询问任务只读：不修改文件（{what}）")
                })
            })
        })
    } else {
        make_ask_handler(app.clone(), gate.clone(), task_id.clone(), key.clone())
    };
    // 结构化提问：只读询问 / 无人值守同样等待人工回答，不自动代答
    let elicitation_handler: ElicitationHandler = make_elicitation_handler(
        app.clone(),
        gate.clone(),
        task_id.clone(),
        key.clone(),
        cancel.clone(),
    );

    // 执行过程实时推给前端：工具调用 / 思考 / 回复 / 用量 / 权限裁决
    let on_event: Option<EventHandler> = task_id.clone().map(|tid| {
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

    let on_session: Option<Arc<dyn Fn(&str) + Send + Sync>> = task_id.as_ref().map(|tid| {
        let root_p = policy_root.to_path_buf();
        let tid = tid.clone();
        let saved = Arc::new(Mutex::new(Option::<String>::None));
        Arc::new(move |sid: &str| {
            let sid = sid.trim();
            if sid.is_empty() {
                return;
            }
            let mut last = saved.lock().unwrap();
            if last.as_deref() == Some(sid) {
                return;
            }
            *last = Some(sid.to_string());
            let _ = task::update_task(&root_p, &tid, |cur| {
                if cur.session_id.as_deref() != Some(sid) {
                    cur.session_id = Some(sid.to_string());
                }
            });
        }) as Arc<dyn Fn(&str) + Send + Sync>
    });

    // 非只读任务都注入内置 coloop MCP 服务，向 AI 暴露「申请额外修改范围」工具；
    // 没有板块范围限制时调用会直接返回“无需申请”，不弹窗
    let mut mcp_servers = if read_only {
        Vec::new()
    } else {
        integrations::session_mcp_servers(policy_root)
    };
    if !read_only {
        if let (Some(info), Some(tid), Ok(exe)) = (
            SCOPE_CONTROL.get(),
            task_id.as_deref(),
            std::env::current_exe(),
        ) {
            mcp_servers.push(scope_mcp::server(
                &exe,
                policy_root,
                tid,
                &info.addr,
                &info.token,
                ask_timeout,
            ));
        }
    }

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
            elicitation_handler: Some(elicitation_handler),
            on_event,
            sector_scopes,
            permission_preset,
            mcp_servers,
        },
        resume,
        cancel,
        conn,
        on_session,
    )
    .await;
    // 会话结束：清掉本会话的无限制标记，下次派发重新按正常流程确认
    gate.lock().unwrap().unlimited.remove(&key);
    outcome
}

#[tauri::command]
fn answer_scope_request(state: State<'_, AppState>, id: String, allow: bool) -> bool {
    let entry = state.gate.lock().unwrap().scope_pending.remove(&id);
    match entry {
        Some(e) => e.tx.send(allow).is_ok(),
        None => false,
    }
}

/// 回答人工提问：返回是否成功投递；已回答 / 已超时 / 已取消时安全返回 false，不重复作答
#[tauri::command]
fn answer_elicitation(
    state: State<'_, AppState>,
    id: String,
    action: String,
    content: Option<serde_json::Value>,
) -> bool {
    let Some(kind) = ElicitationAnswerKind::parse(&action) else {
        return false;
    };
    let accept_content = if kind == ElicitationAnswerKind::Accept {
        match content {
            None | Some(serde_json::Value::Null) => Some(serde_json::json!({})),
            Some(v @ serde_json::Value::Object(_)) => Some(v),
            Some(_) => return false,
        }
    } else {
        None
    };
    let Some(entry) = state.gate.lock().unwrap().elicit_pending.remove(&id) else {
        return false;
    };
    let ans = match kind {
        ElicitationAnswerKind::Accept => ElicitationAnswer::accept(accept_content),
        ElicitationAnswerKind::Decline => ElicitationAnswer::decline("用户无法回答"),
        ElicitationAnswerKind::Cancel => ElicitationAnswer::cancel("用户取消请求"),
    };
    entry.tx.send(ans).is_ok()
}

// ---------------- 内置 MCP 控制通道：申请额外修改范围 ----------------

fn start_scope_control(
    app: AppHandle,
    gate: Arc<Mutex<PermGate>>,
    running: Arc<Mutex<HashMap<String, session::CancelToken>>>,
    connections: Arc<Mutex<HashMap<String, session::ConnectionHandle>>>,
) -> Result<(), String> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| format!("绑定控制通道失败：{e}"))?;
    let addr = listener
        .local_addr()
        .map_err(|e| format!("读取控制通道地址失败：{e}"))?
        .to_string();
    let token = format!(
        "{:016x}{:08x}",
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default() as u64,
        std::process::id()
    );
    SCOPE_CONTROL
        .set(ScopeControlInfo {
            addr: addr.clone(),
            token: token.clone(),
        })
        .ok();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { break };
            let app = app.clone();
            let gate = gate.clone();
            let running = running.clone();
            let connections = connections.clone();
            let token = token.clone();
            std::thread::spawn(move || {
                handle_scope_control_conn(stream, app, gate, running, connections, &token);
            });
        }
    });
    Ok(())
}

fn scope_control_reply(approved: bool, message: impl Into<String>, scopes: &[String]) -> serde_json::Value {
    serde_json::json!({
        "approved": approved,
        "message": message.into(),
        "scopes": scopes,
    })
}

fn handle_scope_control_conn(
    mut stream: TcpStream,
    app: AppHandle,
    gate: Arc<Mutex<PermGate>>,
    running: Arc<Mutex<HashMap<String, session::CancelToken>>>,
    connections: Arc<Mutex<HashMap<String, session::ConnectionHandle>>>,
    token: &str,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut reader = match stream.try_clone() {
        Ok(s) => BufReader::new(s),
        Err(_) => return,
    };
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let reply = match serde_json::from_str::<scope_mcp::ScopeControlRequest>(line.trim()) {
        Ok(req) if req.token() == token => match &req {
            scope_mcp::ScopeControlRequest::Scope(s) => {
                handle_scope_request(&app, &gate, &running, &connections, s)
            }
            scope_mcp::ScopeControlRequest::Delegate(d) => {
                handle_delegate_request(&app, &gate, &running, &connections, d)
            }
        },
        Ok(_) => scope_control_reply(false, "控制令牌无效", &[]),
        Err(e) => scope_control_reply(false, format!("请求格式错误：{e}"), &[]),
    };
    let mut out = serde_json::to_string(&reply).unwrap_or_default();
    out.push('\n');
    let _ = stream.write_all(out.as_bytes());
    let _ = stream.flush();
}

fn handle_scope_request(
    app: &AppHandle,
    gate: &Arc<Mutex<PermGate>>,
    running: &Arc<Mutex<HashMap<String, session::CancelToken>>>,
    connections: &Arc<Mutex<HashMap<String, session::ConnectionHandle>>>,
    req: &scope_mcp::ScopeRequest,
) -> serde_json::Value {
    let root = clean_dir(&req.project_root);
    if req.task_id.trim().is_empty() {
        return scope_control_reply(false, "缺少任务标识，无法申请额外修改范围", &[]);
    }
    let Some(task) = task::get_task(&root, &req.task_id) else {
        return scope_control_reply(false, "任务不存在或已被删除", &[]);
    };
    let Some(cancel) = running.lock().unwrap().get(&req.task_id).cloned() else {
        return scope_control_reply(false, "任务当前不在执行中，无法申请额外修改范围", &[]);
    };
    let workspace = task
        .worktree
        .as_ref()
        .map(PathBuf::from)
        .filter(|w| w.is_dir())
        .unwrap_or_else(|| root.clone());
    let current = cancel.scopes();
    let (needed, rejected, rejected_note) =
        match scope_mcp::precheck_scope_request(&workspace, &current, &req.paths) {
            scope_mcp::ScopePrecheck::NothingRequested { message, .. } => {
                return scope_control_reply(false, message, &current);
            }
            scope_mcp::ScopePrecheck::NoRestriction { message, .. } => {
                return scope_control_reply(true, message, &current);
            }
            scope_mcp::ScopePrecheck::AlreadyInScope { message, .. } => {
                return scope_control_reply(true, message, &current);
            }
            scope_mcp::ScopePrecheck::NeedsApproval {
                needed,
                rejected,
                rejected_note,
            } => (needed, rejected, rejected_note),
        };

    let key = format!("task:{}", req.task_id);
    let persist = |extra: &[String]| {
        let _ = taskmeta::update(&root, &req.task_id, |m| {
            scope_mcp::merge_extra_scopes(&mut m.extra_scopes, extra);
        });
    };

    // 无人值守 / 本会话无限制：本会话本来就会放行跨范围操作，直接告知 AI 无需申请，不静默写入任务范围
    let preset_full = taskmeta::resolve_preset(
        taskmeta::get(&root, &req.task_id).permission_preset.as_deref(),
        memory::load_memory(&root).default_permission_preset.as_deref(),
        load_unattended(&root).iter().any(|x| x == &req.task_id),
    )
    .0
        == taskmeta::PRESET_FULL;
    if let Some(reason) = gate.lock().unwrap().unlimited.get(&key).cloned() {
        return scope_control_reply(
            true,
            format!(
                "{}，本会话内可以直接修改这些路径，无需额外申请（本次不会改动任务的允许修改范围）。{rejected_note}",
                reason
            ),
            &current,
        );
    }
    if preset_full {
        return scope_control_reply(
            true,
            format!(
                "权限预设为「完全访问」：可以直接修改这些路径，无需额外申请（本次不会改动任务的允许修改范围）。{rejected_note}"
            ),
            &current,
        );
    }

    let timeout_secs = scope_mcp::normalize_timeout_secs(req.timeout_secs);
    let req_id = format!(
        "scope-{}",
        chrono::Utc::now()
            .timestamp_nanos_opt()
            .unwrap_or_default()
    );
    let (tx, rx) = mpsc::channel::<bool>();
    gate.lock().unwrap().scope_pending.insert(
        req_id.clone(),
        PendingScope {
            tx,
            key: key.clone(),
        },
    );

    let reason = req.reason.trim().to_string();
    let conn = connections.lock().unwrap().get(&req.task_id).cloned();
    if let Some(c) = &conn {
        c.begin_wait_input();
    }
    let path_text = needed.join("、");
    let short: String = format!("{path_text}（{}）", if reason.is_empty() { "未说明原因" } else { &reason })
        .chars()
        .take(180)
        .collect();
    let _confirm_guard = ConfirmGuard::new(app, &req_id);
    taskbar_notify(
        app,
        taskbar::NoticeKind::Confirm,
        Some(&req_id),
        "CoLoop · 申请额外修改范围",
        &short,
    );
    let payload = serde_json::json!({
        "id": req_id,
        "taskId": req.task_id,
        "taskTitle": taskmeta::display_title(&task),
        "paths": needed,
        "rejected": rejected,
        "reason": reason,
        "currentScopes": current,
        "timeoutSecs": timeout_secs,
    });
    let _ = app.emit("scope-request", payload);

    let decision = scope_mcp::await_scope_decision(&rx, Duration::from_secs(timeout_secs));
    if let Some(c) = &conn {
        c.end_wait_input();
    }
    gate.lock().unwrap().scope_pending.remove(&req_id);
    let decision = if decision == scope_mcp::ScopeDecision::Approved && cancel.is_cancelled() {
        scope_mcp::ScopeDecision::Cancelled
    } else {
        decision
    };
    let outcome = scope_mcp::resolve_scope_decision(&current, &needed, decision);
    match decision {
        scope_mcp::ScopeDecision::Approved => {
            let all = cancel.add_scopes(&outcome.added);
            persist(&outcome.added);
            if let Ok(store) = AuditStore::open_default() {
                let sid = conn
                    .as_ref()
                    .map(|c| c.snapshot().session_id)
                    .unwrap_or_default();
                let agent = conn
                    .as_ref()
                    .map(|c| c.snapshot().agent)
                    .unwrap_or_default();
                store.record_event(
                    &sid,
                    &agent,
                    "scope_request",
                    &serde_json::json!({
                        "decision": "allow",
                        "paths": needed,
                        "reason": reason,
                        "scopes": all,
                    })
                    .to_string(),
                );
            }
            scope_control_reply(
                true,
                format!(
                    "用户已批准额外修改范围：{}。这些路径已加入本任务的允许修改范围（后续继续会话同样有效），当前允许范围：{}。现在可以继续修改这些路径。{rejected_note}",
                    needed.join("、"),
                    all.join("、")
                ),
                &all,
            )
        }
        scope_mcp::ScopeDecision::Denied => scope_control_reply(
            false,
            format!("用户拒绝了额外修改范围申请。请不要修改当前范围外的文件；继续在现有范围内完成，或向用户说明为什么需要这些路径后再次申请。{rejected_note}"),
            &current,
        ),
        scope_mcp::ScopeDecision::TimedOut => scope_control_reply(
            false,
            format!(
                "{} 秒内未收到用户决定，已自动拒绝额外修改范围申请。请不要修改当前范围外的文件。{rejected_note}",
                timeout_secs
            ),
            &current,
        ),
        scope_mcp::ScopeDecision::Cancelled => scope_control_reply(
            false,
            format!("任务已取消，申请已作废。请不要修改当前范围外的文件。{rejected_note}"),
            &current,
        ),
    }
}

// ---------------- 委派子任务：delegate_task 控制通道 ----------------

fn handle_delegate_request(
    app: &AppHandle,
    _gate: &Arc<Mutex<PermGate>>,
    _running: &Arc<Mutex<HashMap<String, session::CancelToken>>>,
    _connections: &Arc<Mutex<HashMap<String, session::ConnectionHandle>>>,
    req: &scope_mcp::DelegateControlRequest,
) -> serde_json::Value {
    let root = clean_dir(&req.project_root);
    if req.task_id.trim().is_empty() {
        return scope_control_reply(false, "缺少任务标识，无法委派子任务", &[]);
    }
    let Some(parent) = task::get_task(&root, &req.task_id) else {
        return scope_control_reply(false, "父任务不存在或已被删除", &[]);
    };
    let parent_meta = taskmeta::get(&root, &parent.id);
    let known_agents: Vec<String> = AgentId::all().iter().map(|a| a.id().to_string()).collect();
    match delegate_create(&root, &parent, &parent_meta, &req.delegate, &known_agents) {
        Ok(child) => {
            let _ = journal::append(
                &root,
                &journal::NewEvent {
                    task_id: child.id.clone(),
                    kind: journal::EV_TASK_DELEGATED.into(),
                    payload: serde_json::json!({
                        "child_id": child.id,
                        "parent_id": parent.id,
                        "title": child.title,
                    }),
                    outbox: vec![],
                },
            );
            emit_task_changed(app, &root, journal::EV_TASK_DELEGATED, Some(&child.id));
            let display = taskmeta::display_title(&child);
            taskbar_notify(
                app,
                taskbar::NoticeKind::Done,
                Some(&child.id),
                "CoLoop · Agent 委派了新任务",
                &display,
            );
            let message = format!(
                "已创建草稿子任务「{}」（{}），状态为草稿，等待用户批准并派发；请不要假设它已开始执行，你可以继续完成父任务中不依赖它的部分。",
                display, child.id
            );
            scope_control_reply(true, message, &[])
        }
        Err(e) => scope_control_reply(false, e, &[]),
    }
}

/// 委派创建子任务：校验层级 / 数量 / Agent / 条款，继承父任务板块与契约字段，落盘草稿子任务。
/// 不接触 AppHandle，便于单测。
fn delegate_create(
    root: &Path,
    parent: &Task,
    parent_meta: &taskmeta::TaskMeta,
    input: &scope_mcp::DelegateInput,
    known_agents: &[String],
) -> Result<Task, String> {
    if taskmeta::is_inquiry_category(&parent_meta.category) {
        return Err("询问类只读任务不能委派子任务".to_string());
    }
    if parent_meta.parent_id.is_some() {
        return Err("只允许一层委派：当前任务本身已是子任务，不能再委派子任务".to_string());
    }
    let all = task::load_tasks(root);
    let all_meta = taskmeta::load_all(root);
    let children = all
        .iter()
        .filter(|t| {
            all_meta
                .get(&t.id)
                .map(|m| {
                    m.parent_id.as_deref() == Some(parent.id.as_str()) && !m.archived
                })
                .unwrap_or(false)
        })
        .count();
    if children >= scope_mcp::MAX_DELEGATE_CHILDREN {
        return Err(format!(
            "每个父任务最多委派 {} 个子任务",
            scope_mcp::MAX_DELEGATE_CHILDREN
        ));
    }
    // Agent：空沿用父任务；非空必须是已知 Agent
    let agent = match input.agent.as_deref().filter(|s| !s.is_empty()) {
        Some(a) => {
            let id = AgentId::parse(a).ok_or_else(|| {
                format!("未知 Agent：{}；可用 Agent：{}", a, known_agents.join("、"))
            })?;
            if !known_agents.iter().any(|x| x == id.id()) {
                return Err(format!("未知 Agent：{}；可用 Agent：{}", a, known_agents.join("、")));
            }
            id.id().to_string()
        }
        None => parent.agent.clone(),
    };
    // 条款：仅父任务绑定契约时生效，校验条款存在；父任务无契约则忽略 clause_id
    let mut contract_clause = parent.contract_clause.clone();
    if let Some(clause) = input.clause_id.as_deref().filter(|s| !s.is_empty()) {
        if let Some(cid) = parent.contract_id.as_deref() {
            let contract = contract::get(root, cid)
                .ok_or_else(|| "父任务绑定的契约不存在".to_string())?;
            if !contract.clauses.iter().any(|c| c.id == clause) {
                return Err(format!("契约条款 {} 不存在", clause));
            }
            contract_clause = Some(clause.to_string());
        }
    }
    let acceptance = input
        .acceptance
        .iter()
        .map(|text| task::AcceptanceItem {
            text: text.clone(),
            done: false,
            note: None,
        })
        .collect();
    let child = Task {
        id: String::new(),
        title: input.title.clone(),
        goal: input.goal.clone(),
        acceptance,
        acceptance_mode: "manual".to_string(),
        agent,
        model: parent.model.clone(),
        thought_config_id: parent.thought_config_id.clone(),
        thought_level: parent.thought_level.clone(),
        sector: parent.sector.clone(),
        sectors: parent.sectors.clone(),
        sector_mode: parent.sector_mode.clone(),
        sector_approved: parent.sector_approved,
        proposal: parent.proposal.clone(),
        status: "draft".to_string(),
        contract_id: parent.contract_id.clone(),
        contract_version: parent.contract_version,
        contract_clause,
        ..Default::default()
    };
    let list = task::upsert_task(root, &child)?;
    let saved = list.first().cloned().ok_or_else(|| "保存子任务失败".to_string())?;
    let parent_category =
        taskmeta::effective_category(&parent.title, &parent_meta.category).unwrap_or_default();
    taskmeta::update(root, &saved.id, |m| {
        m.parent_id = Some(parent.id.clone());
        m.delegate_reason = input.reason.clone();
        m.category = parent_category;
    })?;
    Ok(saved)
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
    ensure_agent_ready(&id)?;

    let ws = PathBuf::from(workspace.trim());
    if !ws.is_dir() {
        return Err(format!("工作区目录不存在：{}", ws.display()));
    }
    let ws = clean_dir(&workspace);
    workbuddy_guard(&id, &ws)?;

    let gate = state.gate.clone();
    let timeout = memory::resolve_ask_timeout(&ws, ask_timeout);
    let key = format!("ws:{}", ws.display());
    let outcome = dispatch_to_agent(
        app,
        gate,
        key,
        false,
        policy::PermissionPreset::Supervised,
        id.clone(),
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
        None,
        false,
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

/// 启动进度：把当前真实执行的后台步骤发给前端全局加载器（实时文案）
fn emit_boot_progress(app: &AppHandle, text: &str) {
    let _ = app.emit("boot-progress", serde_json::json!({ "text": text }));
}

/// 显示主窗口前的统一窗口定位：取消置顶并居中到当前屏幕
fn reveal_main_window(window: &tauri::WebviewWindow) {
    let _ = window.set_always_on_top(false);
    let _ = window.center();
    let _ = window.show();
    let _ = window.set_focus();
}

/// 前端首帧加载器就绪后显示主窗口（窗口在配置里以隐藏状态创建，避免先露出白屏）
#[tauri::command]
fn app_ready(window: tauri::WebviewWindow) {
    reveal_main_window(&window);
    let app = window.app_handle();
    if let Some(tb) = taskbar_center(app) {
        tb.set_foreground(app, true);
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .manage(AppState {
            ..Default::default()
        })
        .setup(|app| {
            // 启动内置 MCP 控制通道：AI 申请额外修改范围时经由本机回环通道弹出确认框
            let state = app.state::<AppState>();
            if let Err(e) = start_scope_control(
                app.handle().clone(),
                state.gate.clone(),
                state.running.clone(),
                state.connections.clone(),
            ) {
                eprintln!("[scope] {e}");
            }
            // 启动后立即在后台探测本机所有 Agent 平台的 MCP / Skill，结果缓存供知识库共享列表展示
            let integrations_slot = state.integrations.clone();
            let integrations_handle = app.handle().clone();
            std::thread::spawn(move || {
                let result = integrations::detect_shared();
                if let Ok(mut slot) = integrations_slot.lock() {
                    *slot = Some(result.clone());
                }
                let _ = integrations_handle.emit("integrations-updated", result);
            });
            // 兜底：前端异常没机会调用 app_ready 时，超时后也要把窗口亮出来，避免应用隐身
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(10)).await;
                if let Some(win) = handle.get_webview_window("main") {
                    if !win.is_visible().unwrap_or(true) {
                        reveal_main_window(&win);
                    }
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::Focused(focused) = event {
                let app = window.app_handle();
                if let Some(tb) = taskbar_center(app) {
                    tb.set_foreground(app, *focused);
                }
                return;
            }
            let WindowEvent::CloseRequested { api, .. } = event else {
                return;
            };
            let state = window.state::<AppState>();
            let running: Vec<(String, session::CancelToken)> = state
                .running
                .lock()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            if running.is_empty() {
                return;
            }
            // 已经在关闭等待中（或等待超时后的再次关闭）：直接放行，避免窗口关不掉
            if CLOSING.swap(true, Ordering::SeqCst) {
                return;
            }
            // 关闭应用时先取消执行中的任务并等它们落盘最终状态（含 session_id），
            // 下次打开可以继续原会话，不会留下卡在执行中的任务
            api.prevent_close();
            let gate = state.gate.clone();
            for (id, tok) in &running {
                gate.lock()
                    .unwrap()
                    .deny_key(&format!("task:{id}"), "应用正在关闭");
                tok.cancel();
            }
            // 退出时结束全部内嵌终端会话，避免残留子进程
            commands::review::kill_all();
            let running_map = state.running.clone();
            let win = window.clone();
            tauri::async_runtime::spawn(async move {
                let deadline = tokio::time::Instant::now()
                    + Duration::from_secs(session::CANCEL_GRACE_SECS + 5);
                loop {
                    if running_map.lock().unwrap().is_empty()
                        || tokio::time::Instant::now() >= deadline
                    {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                let _ = win.close();
            });
        })
        .invoke_handler(tauri::generate_handler![
            app_ready,
            commands::agents::list_agents,
            commands::agents::agent_models,
            commands::agents::last_check,
            commands::agents::run_check,
            commands::agents::cli_status,
            commands::agents::cli_override_save,
            commands::agents::cli_reset,
            commands::agents::cli_restart_processes,
            commands::agents::acp_catalog_list,
            commands::agents::acp_custom_save,
            commands::agents::acp_custom_delete,
            commands::agents::pick_cli_file,
            run_task,
            answer_permission,
            answer_elicitation,
            answer_scope_request,
            commands::audit::audit_sessions,
            commands::audit::audit_events,
            commands::audit::audit_stats,
            commands::projects::projects_list,
            commands::projects::project_open,
            commands::projects::project_forget,
            commands::projects::sector_config_get,
            commands::projects::sector_config_save,
            commands::projects::map_export,
            commands::projects::pick_project_folder,
            commands::tasks::tasks_list,
            commands::turns::task_checkpoints,
            commands::turns::task_checkpoint_diff,
            commands::turns::task_checkpoint_revert,
            commands::turns::task_journal,
            commands::review::task_review_diff,
            commands::review::task_review_tree,
            commands::review::task_review_file,
            commands::review::task_terminal_open,
            commands::review::task_terminal_write,
            commands::review::task_terminal_resize,
            commands::review::task_terminal_close,
            commands::review::task_terminal_attach,
            commands::review::task_pr_prepare,
            commands::review::task_pr_push_open,
            commands::review::task_pr_create_gh,
            commands::tasks::task_upsert,
            commands::gates::task_acceptance_generate,
            commands::tasks::task_delete,
            commands::tasks::task_archive,
            commands::tasks::task_archive_finished,
            commands::tasks::task_delete_many,
            commands::tasks::task_recover_orphans,
            commands::tasks::task_cancel,
            commands::tasks::task_interject,
            commands::audit::task_connection_status,
            commands::audit::task_check_connection,
            commands::orchestrator::task_resume,
            commands::orchestrator::task_redispatch,
            commands::gates::gate_config_get,
            commands::gates::gate_config_generate,
            commands::gates::gate_config_save,
            commands::gates::task_run_gates,
            commands::gates::task_unattended_list,
            commands::gates::task_unattended_set,
            commands::gates::task_set_permission_preset,
            commands::orchestrator::task_dispatch,
            commands::orchestrator::task_commit,
            commands::gates::task_propose,
            commands::gates::task_approve,
            commands::orchestrator::task_merge,
            commands::orchestrator::task_mark_complete,
            commands::branches::branch_check,
            commands::branches::branch_log,
            commands::branches::branch_merge_run,
            commands::branches::branch_merge_plan,
            commands::branches::task_resolve_conflict,
            commands::branches::task_resolve_state,
            commands::branches::task_abort_resolve,
            commands::branches::branch_resolve_open,
            commands::branches::branch_resolve_state,
            commands::branches::branch_resolve_close,
            commands::branches::branch_delete_run,
            commands::branches::branch_mark_complete,
            commands::branches::repo_refs,
            commands::branches::repo_state,
            commands::branches::commit_graph,
            commands::branches::commit_detail,
            commands::branches::file_diff,
            commands::branches::stage_paths,
            commands::branches::unstage_paths,
            commands::branches::discard_paths,
            commands::branches::commit_staged,
            commands::branches::stash_push,
            commands::branches::stash_pop,
            commands::branches::stash_drop,
            commands::branches::tag_create,
            commands::branches::tag_delete,
            commands::branches::branch_create,
            commands::branches::branch_switch,
            commands::branches::branch_rename,
            commands::branches::git_fetch,
            commands::branches::git_pull,
            commands::branches::git_push,
            commands::branches::cherry_pick,
            commands::branches::revert,
            commands::branches::git_reset,
            commands::knowledge::integrations_shared,
            commands::gates::contract_list,
            commands::gates::contract_generate,
            commands::gates::contract_save,
            commands::gates::contract_approve,
            commands::gates::contract_delete,
            commands::gates::contract_verify,
            commands::gates::contract_verify_get,
            commands::knowledge::knowledge_list,
            commands::knowledge::knowledge_upsert,
            commands::knowledge::knowledge_delete,
            commands::knowledge::memory_get,
            commands::knowledge::memory_save,
            commands::knowledge::task_knowledge_confirm,
            commands::knowledge::task_knowledge_dismiss,
            commands::settings::policy_info,
            commands::settings::policy_init,
            commands::settings::app_paths,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod scope_request_tests {
    use super::*;
    use coloop_core::policy::path_in_scope;

    fn root_for(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("coloop-scope-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(".project-os")).unwrap();
        root
    }

    fn allowed(scopes: &[String], rel: &str) -> bool {
        scopes.iter().any(|sc| path_in_scope(sc, rel))
    }

    #[test]
    fn approval_updates_live_scopes_persists_extra_scopes_and_survives_resume() {
        let root = root_for("approve");
        let workspace = root.join("ws");
        std::fs::create_dir_all(workspace.join("docs")).unwrap();
        std::fs::create_dir_all(workspace.join("src")).unwrap();
        let cancel = session::CancelToken::with_scopes(vec!["src".to_string()]);
        let current = cancel.scopes();
        assert!(!allowed(&current, "docs/guide.md"));

        let plan = scope_mcp::precheck_scope_request(
            &workspace,
            &current,
            &vec!["docs".to_string(), ".project-os".to_string()],
        );
        let (needed, rejected) = match plan {
            scope_mcp::ScopePrecheck::NeedsApproval { needed, rejected, rejected_note } => {
                assert!(rejected_note.contains("已忽略"));
                (needed, rejected)
            }
            other => panic!("expected NeedsApproval, got {other:?}"),
        };
        assert_eq!(needed, vec!["docs".to_string()]);
        assert_eq!(rejected.len(), 1);
        assert!(!allowed(&cancel.scopes(), "docs/guide.md"));

        let outcome = scope_mcp::resolve_scope_decision(
            &current,
            &needed,
            scope_mcp::ScopeDecision::Approved,
        );
        let live = cancel.add_scopes(&outcome.added);
        taskmeta::update(&root, "t-approve", |m| {
            scope_mcp::merge_extra_scopes(&mut m.extra_scopes, &outcome.added);
        })
        .unwrap();
        assert!(allowed(&live, "docs/guide.md"));
        assert!(allowed(&cancel.scopes(), "docs/guide.md"));
        assert_eq!(taskmeta::get(&root, "t-approve").extra_scopes, vec!["docs".to_string()]);

        let mut resumed = vec!["src".to_string()];
        scope_mcp::merge_extra_scopes(&mut resumed, &taskmeta::get(&root, "t-approve").extra_scopes);
        assert!(allowed(&resumed, "docs/guide.md"));
        let again = scope_mcp::precheck_scope_request(
            &workspace,
            &resumed,
            &vec!["docs".to_string()],
        );
        assert!(matches!(again, scope_mcp::ScopePrecheck::AlreadyInScope { .. }));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn deny_and_timeout_do_not_update_scopes_or_persist_extra_scopes() {
        let root = root_for("deny");
        let workspace = root.join("ws");
        std::fs::create_dir_all(workspace.join("docs")).unwrap();
        std::fs::create_dir_all(workspace.join("src")).unwrap();
        let current = vec!["src".to_string()];
        let needed = vec!["docs".to_string()];
        for (idx, decision) in [scope_mcp::ScopeDecision::Denied, scope_mcp::ScopeDecision::TimedOut]
            .into_iter()
            .enumerate()
        {
            let task_id = format!("t-deny-{idx}");
            let cancel = session::CancelToken::with_scopes(current.clone());
            let outcome = scope_mcp::resolve_scope_decision(&current, &needed, decision);
            assert!(!outcome.approved);
            let live = cancel.add_scopes(&outcome.added);
            taskmeta::update(&root, &task_id, |m| {
                scope_mcp::merge_extra_scopes(&mut m.extra_scopes, &outcome.added);
            })
            .unwrap();
            assert_eq!(live, current);
            assert!(!allowed(&cancel.scopes(), "docs/guide.md"));
            assert!(taskmeta::get(&root, &task_id).extra_scopes.is_empty());
            let still_out = scope_mcp::precheck_scope_request(
                &workspace,
                &cancel.scopes(),
                &needed,
            );
            assert!(matches!(still_out, scope_mcp::ScopePrecheck::NeedsApproval { .. }));
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod delegate_tests {
    use super::*;
    use coloop_core::contract::{Clause, Contract};
    use coloop_core::scope_mcp::DelegateInput;

    fn root_for(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("coloop-del-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(".project-os")).unwrap();
        root
    }

    fn make_parent(root: &Path) -> Task {
        let parent = Task {
            id: String::new(),
            title: "父任务：整体改造登录流程".to_string(),
            goal: "整体改造登录流程。".to_string(),
            acceptance: vec![],
            acceptance_mode: "manual".to_string(),
            agent: "opencode".to_string(),
            sectors: vec!["frontend".to_string()],
            sector_mode: "agent".to_string(),
            sector_approved: true,
            contract_id: Some("c-1".to_string()),
            contract_clause: Some("C1".to_string()),
            contract_version: 1,
            ..Default::default()
        };
        let list = task::upsert_task(root, &parent).unwrap();
        list.first().cloned().unwrap()
    }

    fn delegate_input(clause_id: Option<&str>) -> DelegateInput {
        DelegateInput {
            title: "修登录页".to_string(),
            goal: "修复登录页校验提示，确保错误信息可见。".to_string(),
            acceptance: vec!["校验提示可见".to_string()],
            agent: None,
            reason: "登录校验独立成项".to_string(),
            clause_id: clause_id.map(|s| s.to_string()),
        }
    }

    fn known_agents() -> Vec<String> {
        vec!["opencode".to_string(), "workbuddy".to_string()]
    }

    fn save_contract(root: &Path) {
        let contract = Contract {
            id: "c-1".to_string(),
            title: "登录流程契约".to_string(),
            clauses: vec![Clause {
                id: "C1".to_string(),
                title: "前端校验".to_string(),
                owner: "前端".to_string(),
                assertion: "校验提示可见".to_string(),
            }],
            version: 1,
            status: "locked".to_string(),
            ..Default::default()
        };
        contract::save(root, &[contract]).unwrap();
    }

    #[test]
    fn delegate_creates_draft_child_and_inherits_fields() {
        let root = root_for("ok");
        let parent = make_parent(&root);
        taskmeta::update(&root, &parent.id, |m| m.category = "开发".to_string()).unwrap();
        let parent_meta = taskmeta::get(&root, &parent.id);

        let child = delegate_create(
            &root,
            &parent,
            &parent_meta,
            &delegate_input(None),
            &known_agents(),
        )
        .unwrap();

        assert_eq!(child.status, "draft");
        assert_eq!(child.agent, "opencode");
        assert_eq!(child.sectors, vec!["frontend".to_string()]);
        assert_eq!(child.sector_mode, "agent");
        assert!(child.sector_approved);
        assert_eq!(child.contract_id, Some("c-1".to_string()));
        assert_eq!(child.contract_clause, Some("C1".to_string()));

        let meta = taskmeta::get(&root, &child.id);
        assert_eq!(meta.parent_id, Some(parent.id.clone()));
        assert_eq!(meta.delegate_reason, "登录校验独立成项");
        assert_eq!(meta.category, "开发");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn delegate_rejects_second_level() {
        let root = root_for("level2");
        let parent = make_parent(&root);
        let mut parent_meta = taskmeta::get(&root, &parent.id);
        parent_meta.parent_id = Some("t-other".to_string());
        let err = delegate_create(
            &root,
            &parent,
            &parent_meta,
            &delegate_input(None),
            &known_agents(),
        )
        .unwrap_err();
        assert!(err.contains("一层"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn delegate_rejects_sixth_child() {
        let root = root_for("sixth");
        let parent = make_parent(&root);
        let parent_meta = taskmeta::get(&root, &parent.id);
        for i in 0..5 {
            let child = Task {
                id: String::new(),
                title: format!("子任务 {i}"),
                goal: "子任务任务说明。".to_string(),
                ..Default::default()
            };
            let list = task::upsert_task(&root, &child).unwrap();
            let cid = list.first().unwrap().id.clone();
            taskmeta::update(&root, &cid, |m| m.parent_id = Some(parent.id.clone())).unwrap();
        }
        let err = delegate_create(
            &root,
            &parent,
            &parent_meta,
            &delegate_input(None),
            &known_agents(),
        )
        .unwrap_err();
        assert!(err.contains("最多"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn delegate_rejects_unknown_agent() {
        let root = root_for("agent");
        let parent = make_parent(&root);
        let parent_meta = taskmeta::get(&root, &parent.id);
        let mut input = delegate_input(None);
        input.agent = Some("nope".to_string());
        let err = delegate_create(&root, &parent, &parent_meta, &input, &known_agents()).unwrap_err();
        assert!(err.contains("未知 Agent"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn delegate_rejects_inquiry_parent() {
        let root = root_for("inquiry");
        let parent = make_parent(&root);
        let mut parent_meta = taskmeta::get(&root, &parent.id);
        parent_meta.category = "询问".to_string();
        let err = delegate_create(
            &root,
            &parent,
            &parent_meta,
            &delegate_input(None),
            &known_agents(),
        )
        .unwrap_err();
        assert!(err.contains("只读"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn delegate_clause_id_existing_accepted_missing_rejected() {
        let root = root_for("clause");
        save_contract(&root);
        let parent = make_parent(&root);
        let parent_meta = taskmeta::get(&root, &parent.id);

        let ok = delegate_create(
            &root,
            &parent,
            &parent_meta,
            &delegate_input(Some("C1")),
            &known_agents(),
        )
        .unwrap();
        assert_eq!(ok.contract_clause, Some("C1".to_string()));

        let err = delegate_create(
            &root,
            &parent,
            &parent_meta,
            &delegate_input(Some("C9")),
            &known_agents(),
        )
        .unwrap_err();
        assert!(err.contains("C9"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
