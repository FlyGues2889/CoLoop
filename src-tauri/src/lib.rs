//! CoLoop Tauri 外壳：把 coloop-core 的能力暴露给前端。

mod contract_verify;
mod gate;
mod gitmaint;
mod session;
mod sysnotify;
mod taskbar;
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
fn emit_task_changed(app: &AppHandle, root: &Path, reason: &str, task_id: Option<&str>) {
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
    /// 是否受管平台（有平台级策略注入与专属自检）；通用 ACP 为 false
    managed: bool,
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
        Ok(req) if req.token == token => {
            handle_scope_request(&app, &gate, &running, &connections, req)
        }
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
    req: scope_mcp::ScopeControlRequest,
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

#[tauri::command]
fn list_agents() -> Vec<AgentInfo> {
    AgentId::all()
        .iter()
        .map(|a| {
            let rec = load_check_record(a.clone());
            let expired = rec
                .as_ref()
                .is_some_and(|r| r.check.ok && check_record_expired(r));
            AgentInfo {
                id: a.id().to_string(),
                display: a.display().to_string(),
                bin: a.bin(),
                args: a.args(),
                model: models::effective_model(a.clone()).or_else(|| a.default_model()),
                exists: a.exists(),
                ok: rec
                    .as_ref()
                    .map(|r| r.check.ok && !check_record_expired(r)),
                checked_at: rec.map(|r| r.ts),
                expired,
                managed: a.is_managed(),
            }
        })
        .collect()
}

#[tauri::command]
fn acp_catalog_list() -> Vec<coloop_core::agent::AcpAgentSummary> {
    coloop_core::agent::acp_catalog()
}

#[tauri::command]
fn acp_custom_save(agent: coloop_core::agent::CustomAcpAgent) -> Result<coloop_core::agent::CustomAcpAgent, String> {
    coloop_core::agent::save_custom_agent(agent)
}

#[tauri::command]
fn acp_custom_delete(id: String) -> Result<bool, String> {
    coloop_core::agent::delete_custom_agent(&id)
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
    let result = check_agent(id.clone(), audit, None).await;
    let _ = save_check_record(id.clone(), &result);
    Ok(result)
}

/// CLI 状态中心：可执行文件 / 版本 / 登录或环境 / 最近自检 / 诊断建议
#[tauri::command]
async fn cli_status(agent: Option<String>) -> Result<Vec<CliStatus>, String> {
    let only = match agent {
        Some(a) => Some(AgentId::parse(&a).ok_or_else(|| format!("未知 Agent：{a}"))?),
        None => None,
    };
    tokio::task::spawn_blocking(move || match only {
        Some(a) => vec![cli::inspect(a)],
        None => cli::inspect_all(),
    })
    .await
    .map_err(|e| format!("读取 CLI 状态失败：{e}"))
}

/// 保存界面里的自定义 CLI 路径/参数；bin 为空表示恢复自动检测
#[tauri::command]
async fn cli_override_save(
    agent: String,
    bin: Option<String>,
    args: Option<String>,
) -> Result<CliStatus, String> {
    let id = AgentId::parse(&agent).ok_or_else(|| format!("未知 Agent：{agent}"))?;
    tokio::task::spawn_blocking(move || {
        coloop_core::agent::set_override(&id, bin, args)?;
        Ok::<CliStatus, String>(cli::inspect(id.clone()))
    })
    .await
    .map_err(|e| format!("保存 CLI 配置失败：{e}"))?
}

/// 彻底重置某个 Agent 的 CLI：退出登录/清除凭据，再清理自检记录、模型缓存、临时工作区与自定义路径
#[tauri::command]
async fn cli_reset(agent: String, root: Option<String>) -> Result<ResetReport, String> {
    let id = AgentId::parse(&agent).ok_or_else(|| format!("未知 Agent：{agent}"))?;
    let root_p = root
        .map(|r| clean_dir(&r))
        .filter(|p| !p.as_os_str().is_empty());
    tokio::task::spawn_blocking(move || cli::reset(id, root_p.as_deref()))
        .await
        .map_err(|e| format!("重置 CLI 失败：{e}"))
}

/// 结束某个 Agent 残留或冲突的后台进程，便于重新自检 / 派发
#[tauri::command]
async fn cli_restart_processes(agent: String) -> Result<ProcessRestartReport, String> {
    let id = AgentId::parse(&agent).ok_or_else(|| format!("未知 Agent：{agent}"))?;
    tokio::task::spawn_blocking(move || cli::restart_processes(id))
        .await
        .map_err(|e| format!("重启相关进程失败：{e}"))?
}

/// 选择本机 CLI 可执行文件
#[tauri::command]
async fn pick_cli_file(window: tauri::WebviewWindow) -> Option<String> {
    tokio::task::spawn_blocking(move || {
        rfd::FileDialog::new()
            .set_title("选择 CLI 可执行文件")
            .set_parent(&window)
            .add_filter("CLI 可执行文件", &["exe", "cmd", "bat", "com", "ps1"])
            .add_filter("所有文件", &["*"])
            .pick_file()
            .map(|p| p.to_string_lossy().to_string())
    })
    .await
    .ok()
    .flatten()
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

#[tauri::command]
async fn audit_sessions(
    app: AppHandle,
    limit: Option<usize>,
) -> Vec<SessionSummary> {
    let connections = app.state::<AppState>().connections.clone();
    let limit = limit.unwrap_or(30);
    // 审计库可能很大（命中旧库时还要补覆盖索引），放到阻塞线程池，避免卡住主线程 / 界面
    tokio::task::spawn_blocking(move || {
        // 刷新活动 / 对话页时顺带检测一次运行中任务的连接，检测事件会被随后的 audit_events 读到
        let _ = check_connections(&app, &connections, false);
        match AuditStore::open_default() {
            Ok(store) => store.recent_sessions(limit),
            Err(_) => vec![],
        }
    })
    .await
    .unwrap_or_default()
}

/// 读取会话最近 limit 条事件（按时间正序返回），保证长会话刷新后也能看到最新的连接 / 重连记录
fn recent_session_events(session_id: &str, limit: usize) -> Vec<EventRow> {
    let path = coloop_core::audit::default_audit_db_path();
    let Ok(conn) = rusqlite::Connection::open(&path) else {
        return vec![];
    };
    // 执行中 Agent 可能正在并发写事件，给读连接留一点等锁时间，避免偶发读到空列表
    let _ = conn.busy_timeout(std::time::Duration::from_secs(3));
    let Ok(mut st) = conn.prepare(
        "SELECT ts, kind, payload FROM events WHERE session_id=?1 ORDER BY id DESC LIMIT ?2",
    ) else {
        return vec![];
    };
    let rows = st.query_map(rusqlite::params![session_id, limit as i64], |r| {
        Ok(EventRow {
            ts: r.get(0)?,
            kind: r.get(1)?,
            payload: r.get(2)?,
        })
    });
    let Ok(it) = rows else {
        return vec![];
    };
    let mut events: Vec<EventRow> = it.filter_map(|x| x.ok()).collect();
    events.reverse();
    events
}

#[tauri::command]
fn audit_events(session_id: String, limit: Option<usize>) -> Vec<EventRow> {
    recent_session_events(&session_id, limit.unwrap_or(600))
}

/// 刷新时检测运行中任务的 Agent 连接：把检测结果写入会话事件流（活动 / 对话可见）；
/// 连接已中断、正在重连或长时间无响应的，立即触发一次重连，不等退避计时。
fn check_running_connections(
    app: &AppHandle,
    state: &AppState,
    emit_live: bool,
) -> Vec<serde_json::Value> {
    check_connections(app, &state.connections, emit_live)
}

fn check_connections(
    app: &AppHandle,
    connections: &Arc<Mutex<HashMap<String, session::ConnectionHandle>>>,
    emit_live: bool,
) -> Vec<serde_json::Value> {
    let handles: Vec<(String, session::ConnectionHandle)> = connections
        .lock()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let mut out = Vec::new();
    let store = AuditStore::open_default().ok();
    for (task_id, handle) in handles {
        let snap = handle.snapshot();
        let stale = snap.status == "connected"
            && snap.last_activity_secs > session::STALE_ACTIVITY_SECS
            && snap.waiting_input == 0;
        let (phase, message) = match snap.status.as_str() {
            "reconnecting" => ("reconnecting", format!("连接检测：{}", snap.message)),
            "lost" => ("lost", format!("连接检测：{}，已请求立即重连", snap.message)),
            "failed" => ("failed", format!("连接检测：{}", snap.message)),
            "connecting" => ("connecting", "连接检测：正在建立连接".to_string()),
            _ if snap.waiting_input > 0 => (
                "ok",
                "连接检测：连接正常（正在等待权限确认）".to_string(),
            ),
            _ if stale => (
                "stale",
                format!(
                    "连接检测：已 {} 秒无响应，正在尝试重新连接",
                    snap.last_activity_secs
                ),
            ),
            _ => (
                "ok",
                format!(
                    "连接检测：连接正常（最近活动 {} 秒前）",
                    snap.last_activity_secs
                ),
            ),
        };
        let need_reconnect =
            snap.status == "reconnecting" || snap.status == "lost" || phase == "stale";
        if need_reconnect {
            let why = if phase == "stale" {
                "刷新检测：会话长时间无响应"
            } else if snap.status == "lost" {
                "刷新检测：连接已中断，立即重连"
            } else {
                "刷新检测：立即继续重连"
            };
            handle.request_reconnect(why);
        }
        let payload = serde_json::json!({
            "kind": "connection",
            "phase": phase,
            "status": snap.status,
            "message": message,
            "attempt": snap.attempt,
            "maxAttempts": session::RECONNECT_MAX_ATTEMPTS,
            "reason": snap.last_error,
            "sessionId": snap.session_id,
        });
        let payload_str = payload.to_string();
        if !snap.session_id.trim().is_empty() {
            if let Some(store) = &store {
                let agent = if snap.agent.trim().is_empty() {
                    "coloop"
                } else {
                    snap.agent.as_str()
                };
                store.record_event(&snap.session_id, agent, "connection", &payload_str);
            }
        }
        if emit_live {
            let _ = app.emit(
                "task-event",
                serde_json::json!({
                    "taskId": task_id,
                    "sessionId": snap.session_id,
                    "kind": "connection",
                    "payload": payload_str,
                    "ts": chrono::Utc::now().to_rfc3339(),
                }),
            );
        }
        out.push(serde_json::json!({
            "taskId": task_id,
            "agent": snap.agent,
            "status": snap.status,
            "phase": phase,
            "message": message,
            "attempt": snap.attempt,
            "sessionId": snap.session_id,
            "lastError": snap.last_error,
            "lastActivitySecs": snap.last_activity_secs,
        }));
    }
    out
}

/// 仅读取当前运行中任务的连接状态（不写事件）
#[tauri::command]
fn task_connection_status(state: State<'_, AppState>) -> Vec<serde_json::Value> {
    let handles: Vec<(String, session::ConnectionHandle)> = state
        .connections
        .lock()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    handles
        .into_iter()
        .map(|(task_id, handle)| {
            let snap = handle.snapshot();
            serde_json::json!({
                "taskId": task_id,
                "agent": snap.agent,
                "status": snap.status,
                "message": snap.message,
                "attempt": snap.attempt,
                "sessionId": snap.session_id,
                "lastError": snap.last_error,
                "lastActivitySecs": snap.last_activity_secs,
                "updatedAt": snap.updated_at,
            })
        })
        .collect()
}

/// 主动检测运行中任务的 Agent 连接：返回状态并把检测事件写入会话事件流
#[tauri::command]
fn task_check_connection(app: AppHandle, state: State<'_, AppState>) -> Vec<serde_json::Value> {
    check_running_connections(&app, state.inner(), true)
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

/// 打开项目：扫描目录生成板块地图，并记入注册表；
/// 顺带回收上次进程退出后遗留的 running 任务，保证重启后任务可继续会话 / 关闭
#[tauri::command]
async fn project_open(
    app: AppHandle,
    state: State<'_, AppState>,
    root: String,
) -> Result<ProjectInfo, String> {
    let root = root.trim().to_string();
    if root.is_empty() {
        return Err("请输入项目目录".to_string());
    }
    let root_p = clean_dir(&root);
    if !root_p.is_dir() {
        return Err(format!("目录不存在：{root}"));
    }
    // 重型维护（回收孤立任务、整理运行态文件、清理终态/残留 worktree）每个项目根在本进程只做一次；
    // 后续打开项目或轮询刷新只扫描目录与任务，避免每次 project_open 周期性卡顿
    let first_time = {
        let mut maintained = state.maintained.lock().unwrap_or_else(|e| e.into_inner());
        maintained.insert(root_p.to_string_lossy().to_string())
    };
    if first_time {
        emit_boot_progress(&app, "正在回收上次中断的任务…");
        let _ = recover_orphans(&app, state.inner(), &root_p);
    }
    let dir_name = root_p
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| root_p.to_string_lossy().to_string());
    emit_boot_progress(&app, &format!("正在扫描项目「{dir_name}」的目录与板块…"));
    let active: Vec<String> = state.running.lock().unwrap().keys().cloned().collect();
    let app_scan = app.clone();
    tokio::task::spawn_blocking(move || {
        let p = root_p;
        let mut info = scan_project(&p);
        let info_root = std::path::PathBuf::from(&info.root);
        emit_boot_progress(&app_scan, "正在读取任务与会话记录…");
        let tasks = task::load_tasks(&info_root);
        if is_git_repo(&info_root) {
            if first_time {
                emit_boot_progress(&app_scan, "正在整理 Git 工作树与运行态文件…");
                // 旧仓库打开时自动把运行态文件移出版本控制并补齐 .gitignore 规则
                let _ = gitmaint::ensure_runtime_files_untracked(&info_root);
                // 终态任务遗留的 worktree 顺手清理（改动先落到任务分支，分支保留）
                for t in &tasks {
                    if matches!(
                        t.status.as_str(),
                        "merged" | "completed" | "terminated" | "failed"
                    ) {
                        let _ = gitmaint::cleanup_terminal_task_worktree(&info_root, t);
                    }
                }
                // 打开项目时顺手清掉 `<仓库>.worktrees` 下未登记在 git worktree list 的残留目录
                let mut keep = active;
                for t in &tasks {
                    if t.status == "running" && !keep.contains(&t.id) {
                        keep.push(t.id.clone());
                    }
                }
                let _ = prune_stale_worktrees(&info_root, &keep);
            }
        }
        emit_boot_progress(&app_scan, "正在汇总项目状态…");
        project::record_snapshot(&info_root, &mut info, &tasks);
        let _ = remember_project(&info_root);
        Ok(info)
    })
    .await
    .map_err(|e| format!("扫描任务失败：{e}"))?
}

#[tauri::command]
fn project_forget(root: String) -> Vec<ProjectEntry> {
    forget_project(&root)
}

/// 读取自定义板块配置（.project-os/sectors.json）
#[tauri::command]
fn sector_config_get(root: String) -> SectorConfig {
    project::load_sector_config(&clean_dir(&root))
}

/// 保存自定义板块配置，返回最新项目地图
#[tauri::command]
async fn sector_config_save(root: String, config: SectorConfig) -> Result<ProjectInfo, String> {
    let root_p = clean_dir(&root);
    project::save_sector_config(&root_p, &config)?;
    tokio::task::spawn_blocking(move || {
        let mut info = scan_project(&root_p);
        let tasks = task::load_tasks(&root_p);
        project::record_snapshot(&root_p, &mut info, &tasks);
        Ok(info)
    })
    .await
    .map_err(|e| format!("扫描任务失败：{e}"))?
}

/// 导出一份项目地图文本（markdown / svg）到 .project-os/exports/，返回写入路径
#[tauri::command]
fn map_export(root: String, kind: String, content: String) -> Result<String, String> {
    let root_p = clean_dir(&root);
    let ext = if kind == "svg" { "svg" } else { "md" };
    let dir = root_p.join(".project-os").join("exports");
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建导出目录失败：{e}"))?;
    let name = format!("map-{}.{}", chrono::Utc::now().format("%Y%m%d-%H%M%S"), ext);
    let path = dir.join(&name);
    std::fs::write(&path, content).map_err(|e| format!("写入导出文件失败：{e}"))?;
    Ok(path.to_string_lossy().to_string())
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
async fn tasks_list(root: String) -> Result<Vec<serde_json::Value>, String> {
    let root_p = clean_dir(&root);
    tokio::task::spawn_blocking(move || taskmeta::enrich_tasks(&root_p, &task::load_tasks(&root_p)))
        .await
        .map_err(|e| format!("读取任务失败：{e}"))
}

#[tauri::command]
async fn task_upsert(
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
    let emit_root = root_p.clone();
    let (list, saved_id) = tokio::task::spawn_blocking(move || -> Result<(Vec<serde_json::Value>, Option<String>), String> {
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
        // 标题允许留空：空标题 / 旧数据里的分类标题都存为空串，展示时回退为「分类#ID」
        t.title = taskmeta::clean_title(&t.title, &t.goal, &category);
        t.refs = task::normalize_refs(&t.refs, None);
        if taskmeta::is_inquiry_category(&category) {
            // 询问任务只读回答：不修改文件，也不涉及板块（清掉板块选择与评估结果）
            t.sectors.clear();
            t.sector = None;
            t.sector_mode = "fixed".to_string();
            t.sector_approved = false;
            t.proposal = None;
            if t.status == "awaiting_approval" {
                t.status = "draft".to_string();
            }
        }
        let list = task::upsert_task(&root_p, &t)?;
        let saved_id = if is_new {
            list.first().map(|x| x.id.clone())
        } else {
            Some(t.id.clone())
        };
        if let Some(sid) = &saved_id {
            taskmeta::update(&root_p, sid, |m| m.category = category.clone())?;
        }
        Ok((taskmeta::enrich_tasks(&root_p, &list), saved_id))
    })
    .await
    .map_err(|e| format!("保存任务失败：{e}"))??;
    emit_task_changed(
        &app,
        &emit_root,
        if is_new { "task_created" } else { "task_updated" },
        saved_id.as_deref(),
    );
    if let Some(sid) = &saved_id {
        if let Some(tb) = taskbar_center(&app) {
            // 任务不再处于待审批（或被删除/改回草稿）时同步移除待确认角标
            if let Some(t) = task::get_task(&emit_root, sid) {
                if t.status != "awaiting_approval" {
                    tb.confirm_remove(&app, sid);
                }
            } else {
                tb.confirm_remove(&app, sid);
            }
        }
    }
    Ok(list)
}

#[tauri::command]
async fn task_delete(
    app: AppHandle,
    root: String,
    id: String,
) -> Result<Vec<serde_json::Value>, String> {
    let root_p = clean_dir(&root);
    let emit_root = root_p.clone();
    let delete_id = id.clone();
    let list = tokio::task::spawn_blocking(move || -> Result<Vec<serde_json::Value>, String> {
        let list = task::delete_task(&root_p, &id)?;
        clear_unattended(&root_p, &id);
        let _ = taskmeta::remove(&root_p, &id);
        Ok(taskmeta::enrich_tasks(&root_p, &list))
    })
    .await
    .map_err(|e| format!("删除任务失败：{e}"))??;
    if let Some(tb) = taskbar_center(&app) {
        tb.confirm_remove(&app, &delete_id);
    }
    emit_task_changed(&app, &emit_root, "task_deleted", Some(&delete_id));
    Ok(list)
}

#[tauri::command]
async fn task_archive(
    app: AppHandle,
    root: String,
    ids: Vec<String>,
    archived: bool,
) -> Result<Vec<serde_json::Value>, String> {
    let root_p = clean_dir(&root);
    let emit_root = root_p.clone();
    let list = tokio::task::spawn_blocking(move || -> Result<Vec<serde_json::Value>, String> {
        let now = chrono::Utc::now().timestamp();
        taskmeta::update_many(&root_p, &ids, |m| {
            m.archived = archived;
            m.archived_at = if archived { now } else { 0 };
        })?;
        Ok(taskmeta::enrich_tasks(&root_p, &task::load_tasks(&root_p)))
    })
    .await
    .map_err(|e| format!("归档任务失败：{e}"))??;
    emit_task_changed(&app, &emit_root, "task_archived", None);
    Ok(list)
}

/// 一键归档所有已结束的任务（已合并 / 已完成 / 已终止 / 执行失败）
#[tauri::command]
async fn task_archive_finished(
    app: AppHandle,
    root: String,
) -> Result<Vec<serde_json::Value>, String> {
    let root_p = clean_dir(&root);
    let emit_root = root_p.clone();
    let (tasks, changed) =
        tokio::task::spawn_blocking(move || -> Result<(Vec<serde_json::Value>, bool), String> {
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
            let changed = !done.is_empty();
            if changed {
                let now = chrono::Utc::now().timestamp();
                taskmeta::update_many(&root_p, &done, |m| {
                    if !m.archived {
                        m.archived = true;
                        m.archived_at = now;
                    }
                })?;
            }
            Ok((taskmeta::enrich_tasks(&root_p, &tasks), changed))
        })
        .await
        .map_err(|e| format!("归档任务失败：{e}"))??;
    if changed {
        emit_task_changed(&app, &emit_root, "task_archived", None);
    }
    Ok(tasks)
}

/// 批量清理任务：只允许删除已归档且未在执行中的任务
#[tauri::command]
async fn task_delete_many(
    app: AppHandle,
    state: State<'_, AppState>,
    root: String,
    ids: Vec<String>,
) -> Result<Vec<serde_json::Value>, String> {
    let root_p = clean_dir(&root);
    let emit_root = root_p.clone();
    let active: Vec<String> = state.running.lock().unwrap().keys().cloned().collect();
    let (list, removed_ids) =
        tokio::task::spawn_blocking(move || -> Result<(Vec<serde_json::Value>, Vec<String>), String> {
            let mut list = task::load_tasks(&root_p);
            let mut removed = 0usize;
            let mut removed_ids: Vec<String> = Vec::new();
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
                removed_ids.push(id.clone());
            }
            if removed == 0 {
                return Err("没有可清理的任务：只能删除已归档且不在执行中的任务".to_string());
            }
            Ok((taskmeta::enrich_tasks(&root_p, &list), removed_ids))
        })
        .await
        .map_err(|e| format!("清理任务失败：{e}"))??;
    if let Some(tb) = taskbar_center(&app) {
        for id in &removed_ids {
            tb.confirm_remove(&app, id);
        }
    }
    emit_task_changed(&app, &emit_root, "task_deleted_many", None);
    Ok(list)
}

/// 回收孤立任务：不在本进程执行却仍停在 running 的任务标为失败；
/// 若该任务已有会话 id，把断开信息写入原会话事件流（活动页仍能检测到这次会话）。
/// 本进程正在执行的任务不受影响。
fn recover_orphans(
    app: &AppHandle,
    state: &AppState,
    root_p: &Path,
) -> Vec<serde_json::Value> {
    let active: Vec<String> = state.running.lock().unwrap().keys().cloned().collect();
    let now = chrono::Utc::now().timestamp();
    let tasks = task::load_tasks(root_p);
    let store = AuditStore::open_default().ok();
    for t in tasks.iter().filter(|t| t.status == "running") {
        if active.contains(&t.id) {
            continue;
        }
        let changed = task::update_task(root_p, &t.id, |cur| {
            cur.status = "failed".to_string();
            cur.last_error =
                Some("应用退出或重启，执行被中断（可重新派发或继续会话）".to_string());
        })
        .ok()
        .flatten();
        if changed.is_none() {
            continue;
        }
        let _ = taskmeta::update(root_p, &t.id, |m| m.ended_at = now);
        clear_unattended(root_p, &t.id);
        if let Some(cur) = task::get_task(root_p, &t.id) {
            let _ = gitmaint::cleanup_terminal_task_worktree(root_p, &cur);
        }
        let Some(sid) = t
            .session_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let payload = serde_json::json!({
            "kind": "connection",
            "phase": "failed",
            "status": "failed",
            "message": "连接检测：应用退出或重启，原会话连接已断开（任务已标记失败，可继续会话）",
            "attempt": 0,
            "maxAttempts": session::RECONNECT_MAX_ATTEMPTS,
            "reason": "应用退出或重启",
            "sessionId": sid,
        })
        .to_string();
        if let Some(store) = &store {
            let agent = if t.agent.trim().is_empty() {
                "coloop"
            } else {
                t.agent.as_str()
            };
            store.record_event(sid, agent, "connection", &payload);
        }
        let _ = app.emit(
            "task-event",
            serde_json::json!({
                "taskId": t.id,
                "sessionId": sid,
                "kind": "connection",
                "payload": payload,
                "ts": chrono::Utc::now().to_rfc3339(),
            }),
        );
    }
    taskmeta::enrich_tasks(root_p, &task::load_tasks(root_p))
}

/// 启动 / 打开项目时回收孤立任务：上次进程退出后仍停在 running 的任务标为失败；
/// 同时做一次运行中任务的连接检测（刷新任务页即可在活动 / 对话里看到是否已重新连接）
#[tauri::command]
fn task_recover_orphans(
    app: AppHandle,
    state: State<'_, AppState>,
    root: String,
) -> Result<Vec<serde_json::Value>, String> {
    let root_p = clean_dir(&root);
    if !root_p.is_dir() {
        return Ok(vec![]);
    }
    let _ = check_running_connections(&app, state.inner(), true);
    Ok(recover_orphans(&app, state.inner(), &root_p))
}

/// 取消正在执行的任务：向 Agent 发 session/cancel（由 session 执行器处理），
/// 若任务不在本进程执行（孤立 running）则直接按已终止回收
#[tauri::command]
fn task_cancel(
    app: AppHandle,
    state: State<'_, AppState>,
    root: String,
    id: String,
) -> Result<String, String> {
    let root_p = clean_dir(&root);
    let token = state.running.lock().unwrap().get(&id).cloned();
    if let Some(tok) = token {
        tok.cancel();
        state
            .gate
            .lock()
            .unwrap()
            .deny_key(&format!("task:{id}"), "任务已取消");
        emit_task_changed(&app, &root_p, "task_cancel_requested", Some(&id));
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
    if let Some(cur) = task::get_task(&root_p, &id) {
        let _ = gitmaint::cleanup_terminal_task_worktree(&root_p, &cur);
    }
    if let Some(tb) = taskbar_center(&app) {
        tb.running_remove(&app, &id);
        tb.confirm_remove(&app, &id);
    }
    emit_task_changed(&app, &root_p, "task_terminated", Some(&id));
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

/// 解析模型回复里的 JSON 字符串数组（兼容 markdown 代码块与对象数组）
fn parse_string_array(raw: &str) -> Option<Vec<String>> {
    let start = raw.find('[')?;
    let end = raw.rfind(']')?;
    if end < start {
        return None;
    }
    let slice = &raw[start..=end];
    if let Ok(v) = serde_json::from_str::<Vec<String>>(slice) {
        return Some(v);
    }
    if let Ok(v) = serde_json::from_str::<Vec<serde_json::Value>>(slice) {
        let out: Vec<String> = v
            .iter()
            .filter_map(|x| {
                x.as_str()
                    .map(|s| s.to_string())
                    .or_else(|| x.get("text").and_then(|t| t.as_str()).map(|s| s.to_string()))
            })
            .collect();
        if !out.is_empty() {
            return Some(out);
        }
    }
    None
}

/// 选一个可用于只读辅助生成（验收标准 / 门禁命令）的 Agent：优先指定 Agent，否则第一个已就绪的
fn pick_helper_agent(root: &Path, preferred: Option<&str>) -> Option<AgentId> {
    if let Some(id) = preferred.and_then(AgentId::parse) {
        if id.exists() && ensure_agent_ready(&id).is_ok() && workbuddy_guard(&id, root).is_ok() {
            return Some(id);
        }
    }
    AgentId::all().into_iter().find(|a| {
        a.exists() && ensure_agent_ready(a).is_ok() && workbuddy_guard(a, root).is_ok()
    })
}

async fn run_helper_prompt(
    root: &Path,
    agent: AgentId,
    workspace: &Path,
    prompt: String,
    timeout_secs: u64,
) -> Result<String, String> {
    let managed = isolation_dir(Some(root), "_managed");
    let _ = std::fs::create_dir_all(&managed);
    let env = setup_env(&agent, &managed);
    let model = agent.default_model();
    let outcome = run_session(RunRequest {
        agent,
        workspace: workspace.to_path_buf(),
        prompt,
        policy: Policy::builtin(),
        mode: PermissionMode::RejectAll,
        timeout_secs,
        model,
        thought: None,
        env,
        audit: None,
        quiet: true,
        ask_handler: None,
        elicitation_handler: None,
        on_event: None,
        sector_scopes: vec![],
        mcp_servers: vec![],
    })
    .await;
    let text = outcome.assistant_text.trim().to_string();
    if text.is_empty() {
        Err(outcome
            .error
            .filter(|e| !e.trim().is_empty())
            .unwrap_or_else(|| "AI 没有返回内容".to_string()))
    } else {
        Ok(text)
    }
}

fn fallback_acceptance(category: &str, title: &str, goal: &str) -> Vec<String> {
    let summary = taskmeta::goal_summary(goal, 42);
    let subject = if !summary.is_empty() {
        summary.clone()
    } else if !title.trim().is_empty() {
        title.trim().to_string()
    } else {
        "任务说明中的全部要求".to_string()
    };
    let mut out: Vec<String> = Vec::new();
    match category.trim() {
        "修复" => out.push("原问题不再复现，相关行为恢复正常".to_string()),
        "新增" => out.push("新增功能按任务说明可用，且不影响既有功能".to_string()),
        "删除" => out.push("待删除内容已彻底移除，无残留引用或死代码".to_string()),
        "优化" => out.push("优化目标达成，原有行为保持兼容".to_string()),
        "重构" => out.push("重构后外部行为等价，接口与约定保持不变".to_string()),
        "文档" => out.push("文档内容与当前实现一致，表述清晰完整".to_string()),
        _ => out.push(format!("完成：{subject}")),
    }
    if !out[0].contains(&subject) && !summary.is_empty() {
        out.insert(0, format!("完成：{subject}"));
    }
    out.push("改动范围与任务说明一致，未引入无关修改".to_string());
    out.push("相关检查或测试通过，无新增明显问题".to_string());
    out
}

/// 让 AI 生成任务验收标准（默认用于新建任务；无可用 Agent 时退回本地模板）
#[tauri::command]
async fn task_acceptance_generate(
    root: String,
    category: String,
    title: String,
    goal: String,
    sectors: Option<Vec<String>>,
    agent: Option<String>,
) -> Result<Vec<String>, String> {
    let root_p = clean_dir(&root);
    if goal.trim().is_empty() && title.trim().is_empty() {
        return Ok(Vec::new());
    }
    let scan_root = root_p.clone();
    let info = tokio::task::spawn_blocking(move || scan_project(&scan_root))
        .await
        .map_err(|e| format!("扫描项目失败：{e}"))?;
    let sector_names: Vec<String> = sectors
        .unwrap_or_default()
        .iter()
        .filter_map(|id| info.sectors.iter().find(|s| &s.id == id).map(|s| s.name.clone()))
        .collect();
    let prompt = format!(
        "你是任务验收标准生成助手。请根据下面的任务信息，写出 3-6 条可以逐条验证、简洁明确的验收标准（每条一句话，避免空话）。\n项目：{}\n分类：{}\n标题：{}\n任务说明：\n{}\n涉及板块：{}\n只输出一个 JSON 字符串数组，例如 [\"...\",\"...\"]，不要输出其他文字。",
        info.name,
        category.trim(),
        title.trim(),
        goal.trim(),
        if sector_names.is_empty() { "整个项目".to_string() } else { sector_names.join("、") }
    );
    let mut items: Vec<String> = Vec::new();
    if let Some(ag) = pick_helper_agent(&root_p, agent.as_deref()) {
        if let Ok(raw) = run_helper_prompt(&root_p, ag, &root_p, prompt, 90).await {
            if let Some(arr) = parse_string_array(&raw) {
                for x in arr {
                    let t = x.trim().trim_start_matches(['-', '*', '•', ' ']).trim().to_string();
                    if t.chars().count() >= 2 && !items.contains(&t) && items.len() < 6 {
                        items.push(t);
                    }
                }
            } else {
                for line in raw.lines() {
                    let t = line
                        .trim()
                        .trim_start_matches(['-', '*', '•', ' '])
                        .split_once('、')
                        .map(|(_, b)| b.trim().to_string())
                        .unwrap_or_else(|| {
                            line.trim()
                                .trim_start_matches(['-', '*', '•', ' '])
                                .to_string()
                        });
                    let t = t
                        .trim_start_matches(|c: char| c.is_ascii_digit())
                        .trim_start_matches(['.', '、', ')', '）', ' '])
                        .trim()
                        .to_string();
                    if t.chars().count() >= 4 && !items.contains(&t) && items.len() < 6 {
                        items.push(t);
                    }
                }
            }
        }
    }
    if items.is_empty() {
        items = fallback_acceptance(&category, &title, &goal);
    }
    Ok(items)
}

/// 从 AI 回复中提取契约 JSON 对象
fn parse_contract_json(raw: &str) -> Option<serde_json::Value> {
    let s = raw.trim();
    let start = s.find('{')?;
    let end = s.rfind('}')?;
    if end <= start {
        return None;
    }
    serde_json::from_str(&s[start..=end]).ok()
}

/// 列出项目协作契约
#[tauri::command]
fn contract_list(root: String) -> Vec<Contract> {
    contract::load(&clean_dir(&root))
}

/// 让主 Agent 先产出方案与结构化契约（只读生成草稿，不自动锁定）
#[tauri::command]
async fn contract_generate(
    root: String,
    title: String,
    goal: String,
    agent: Option<String>,
) -> Result<Contract, String> {
    let root_p = clean_dir(&root);
    let prompt = format!(
        "你是多 Agent 协作的方案与契约设计助手。请基于下面的需求，先定清楚接口、职责归属与幂等约束，再产出一份可供多个 Agent 分头执行的契约。\n\
要求：\n\
1. 明确接口定义（数据格式、字段、调用方式），避免两侧各自假设；\n\
2. 每条职责只归属一个角色，注明由哪个角色负责，其他角色不得重复实现；\n\
3. 写出可逐条机器或人工核验的断言，尤其要防止重复处理（如重复加水印、重复计数）；\n\
4. 契约用中文，简洁可执行，不空谈。\n\
需求名称：{}\n需求说明：\n{}\n\
只输出一个 JSON 对象，格式：{{\"title\":\"契约名称\",\"goal\":\"目标摘要\",\"body\":\"Markdown 方案正文（含接口定义、职责归属、幂等约束）\",\"clauses\":[{{\"title\":\"条款标题\",\"owner\":\"职责归属角色\",\"assertion\":\"可检断言\"}}]}}，不要输出其他文字。",
        title.trim(),
        goal.trim()
    );
    let ag = pick_helper_agent(&root_p, agent.as_deref())
        .ok_or_else(|| "没有可用的 Agent 生成契约，请先在 Agent 页完成自检".to_string())?;
    let raw = run_helper_prompt(&root_p, ag, &root_p, prompt, 120).await?;
    let v = parse_contract_json(&raw)
        .ok_or_else(|| "AI 未返回可解析的契约 JSON，请手工填写方案与条款".to_string())?;
    let clauses: Vec<coloop_core::contract::Clause> = v
        .get("clauses")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .enumerate()
                .map(|(i, c)| coloop_core::contract::Clause {
                    id: format!("C{}", i + 1),
                    title: c.get("title").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    owner: c.get("owner").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    assertion: c.get("assertion").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                })
                .collect()
        })
        .unwrap_or_default();
    let body = v.get("body").and_then(|x| x.as_str()).unwrap_or("").to_string();
    if body.trim().is_empty() && clauses.is_empty() {
        return Err("AI 生成的契约缺少方案正文与条款，请手工补充".to_string());
    }
    let out = Contract {
        id: String::new(),
        title: v
            .get("title")
            .and_then(|x| x.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(title.trim())
            .to_string(),
        goal: v
            .get("goal")
            .and_then(|x| x.as_str())
            .unwrap_or(goal.trim())
            .to_string(),
        body,
        clauses,
        ..Default::default()
    };
    Ok(contract::upsert(&root_p, &out)?.into_iter().next().unwrap_or(out))
}

/// 保存契约草稿，或对已锁定契约修改后升版保存
#[tauri::command]
fn contract_save(root: String, item: Contract) -> Result<Vec<Contract>, String> {
    let root_p = clean_dir(&root);
    let old_version = if item.id.trim().is_empty() {
        None
    } else {
        contract::get(&root_p, item.id.trim()).map(|c| c.version)
    };
    let list = contract::upsert(&root_p, &item)?;
    if let Some(old) = old_version {
        if let Some(saved) = list.iter().find(|c| c.id == item.id.trim()) {
            if saved.version != old {
                contract_verify::remove_result(&root_p, &saved.id);
            }
        }
    }
    Ok(list)
}

/// 人工审批并锁定契约版本
#[tauri::command]
fn contract_approve(root: String, id: String, version: Option<u32>) -> Result<Contract, String> {
    let root_p = clean_dir(&root);
    let out = contract::approve(&root_p, &id.trim(), version)?;
    contract_verify::remove_result(&root_p, &out.id);
    Ok(out)
}

#[tauri::command]
fn contract_delete(root: String, id: String) -> Result<Vec<Contract>, String> {
    contract::delete(&clean_dir(&root), &id.trim())
}

/// 读取契约最近一次联合验收结果（未验收返回 null）
#[tauri::command]
fn contract_verify_get(
    root: String,
    id: String,
) -> Option<contract_verify::VerifyResult> {
    contract_verify::load_all(&clean_dir(&root)).remove(&id)
}

/// 联合验收：按契约条款逐条核对同组任务分支的 diff，结果落盘并参与合并阻断
#[tauri::command]
async fn contract_verify(
    root: String,
    id: String,
    agent: Option<String>,
) -> Result<contract_verify::VerifyResult, String> {
    let root_p = clean_dir(&root);
    let c = contract::get(&root_p, &id.trim())
        .ok_or_else(|| format!("契约不存在：{}", id.trim()))?;
    if !contract::is_locked(&c) {
        return Err("契约尚未审批锁定，不能联合验收".to_string());
    }
    if c.clauses.is_empty() {
        return Err("契约没有可检条款，无法联合验收".to_string());
    }
    let all = task::load_tasks(&root_p);
    let group: Vec<&Task> = all
        .iter()
        .filter(|t| t.contract_id.as_deref().map(str::trim) == Some(c.id.as_str()))
        .collect();
    if group.is_empty() {
        return Err("该契约还没有绑定任务".to_string());
    }
    let pending: Vec<String> = group
        .iter()
        .filter(|t| t.status == "draft" || t.status == "running")
        .map(|t| t.id.clone())
        .collect();
    if !pending.is_empty() {
        return Err(format!("还有任务未进入待审查：{}", pending.join("、")));
    }

    let mut clauses_text = String::new();
    for cl in &c.clauses {
        clauses_text.push_str(&format!(
            "- {} {}（归属：{}）：{}\n",
            cl.id,
            cl.title,
            if cl.owner.is_empty() { "未指定" } else { cl.owner.as_str() },
            cl.assertion
        ));
    }
    let mut diffs = String::new();
    let mut heads: HashMap<String, String> = HashMap::new();
    let mut task_ids: Vec<String> = Vec::new();
    for t in &group {
        let Some(b) = t.branch.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        task_ids.push(t.id.clone());
        heads.insert(b.to_string(), coloop_core::gitops::rev_parse(&root_p, b).unwrap_or_default());
        let diff = coloop_core::gitops::branch_diff(&root_p, b, 6000);
        diffs.push_str(&format!(
            "\n### 任务 {}「{}」· 负责条款 {} · 分支 {}\n```diff\n{}\n```\n",
            t.id,
            if t.title.trim().is_empty() { t.id.as_str() } else { t.title.trim() },
            t.contract_clause.as_deref().unwrap_or("未指定"),
            b,
            if diff.is_empty() { "（无 diff）" } else { diff.as_str() }
        ));
    }
    if diffs.is_empty() {
        return Err("组内任务均无任务分支，无法联合验收".to_string());
    }
    let prompt = format!(
        "你是多 Agent 协作的契约联合验收助手。请只读对照契约条款与各任务分支的实际 diff，严格逐条核验；不要修改任何文件，不要推测未出现在 diff 中的实现。\n\
契约《{}》v{}\n方案正文：\n{}\n条款：\n{}\n各任务分支改动：{}\n\
请只输出一个 JSON 数组，每个元素对应一条条款（顺序与上面一致），格式 [{{\"id\":\"C1\",\"passed\":true,\"reason\":\"简短依据，注明对应文件\"}}]，不要输出其他文字。",
        c.title,
        c.version,
        c.body,
        clauses_text,
        diffs
    );
    let ag = pick_helper_agent(&root_p, agent.as_deref())
        .ok_or_else(|| "没有可用的 Agent 执行联合验收，请先在 Agent 页完成自检".to_string())?;
    let raw = run_helper_prompt(&root_p, ag, &root_p, prompt, 180).await?;
    let verdicts = contract_verify::parse_verdicts(&raw, c.clauses.len())
        .ok_or_else(|| "AI 返回的联合验收结果无法解析".to_string())?;
    let clauses: Vec<contract_verify::ClauseVerdict> = c
        .clauses
        .iter()
        .zip(verdicts)
        .map(|(cl, (passed, reason))| contract_verify::ClauseVerdict {
            id: cl.id.clone(),
            title: cl.title.clone(),
            owner: cl.owner.clone(),
            assertion: cl.assertion.clone(),
            passed,
            reason,
        })
        .collect();
    let passed = clauses.iter().all(|x| x.passed);
    let res = contract_verify::VerifyResult {
        contract_id: c.id.clone(),
        version: c.version,
        passed,
        ran_at: chrono::Utc::now().timestamp(),
        task_ids,
        heads,
        clauses,
        note: if passed {
            "全部契约条款通过".to_string()
        } else {
            "存在未通过的契约条款".to_string()
        },
    };
    contract_verify::save_result(&root_p, &res)?;
    Ok(res)
}

fn fallback_gate_config(root: &Path) -> gate::GateConfig {
    let mut cfg = gate::GateConfig::default();
    let pm = if root.join("pnpm-lock.yaml").exists() {
        "pnpm"
    } else if root.join("yarn.lock").exists() {
        "yarn"
    } else if root.join("bun.lockb").exists() || root.join("bun.lock").exists() {
        "bun"
    } else {
        "npm"
    };
    if let Ok(text) = std::fs::read_to_string(root.join("package.json")) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(scripts) = v.get("scripts").and_then(|s| s.as_object()) {
                for key in ["lint", "check", "typecheck", "format:check"] {
                    if scripts.contains_key(key) {
                        cfg.lint_command = format!("{pm} run {key}");
                        break;
                    }
                }
                for key in ["test", "test:unit", "test:ci"] {
                    if scripts.contains_key(key) {
                        cfg.test_command = format!("{pm} run {key}");
                        break;
                    }
                }
            }
        }
    }
    if root.join("Cargo.toml").exists() {
        if cfg.test_command.trim().is_empty() {
            cfg.test_command = "cargo test".to_string();
        }
        if cfg.lint_command.trim().is_empty() {
            cfg.lint_command = "cargo clippy --all-targets -- -D warnings".to_string();
        }
    }
    if cfg.test_command.trim().is_empty()
        && (root.join("pyproject.toml").exists()
            || root.join("pytest.ini").exists()
            || root.join("tests").is_dir())
    {
        cfg.test_command = "pytest".to_string();
        if cfg.lint_command.trim().is_empty() && root.join("pyproject.toml").exists() {
            cfg.lint_command = "ruff check .".to_string();
        }
    }
    if cfg.test_command.trim().is_empty() && root.join("go.mod").exists() {
        cfg.test_command = "go test ./...".to_string();
        if cfg.lint_command.trim().is_empty() {
            cfg.lint_command = "go vet ./...".to_string();
        }
    }
    cfg
}

/// 让 AI 根据项目结构生成分支验证命令（lint / test），默认用于门禁配置
#[tauri::command]
async fn gate_config_generate(
    root: String,
    agent: Option<String>,
    task_id: Option<String>,
) -> Result<gate::GateConfig, String> {
    let root_p = clean_dir(&root);
    let fallback = fallback_gate_config(&root_p);
    let mut desc = String::new();
    if let Ok(rd) = std::fs::read_dir(&root_p) {
        let mut names: Vec<String> = rd
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| !n.starts_with('.') && n != "node_modules" && n != "target")
            .collect();
        names.sort();
        names.truncate(24);
        desc.push_str(&format!("根目录文件：{}\n", names.join("、")));
    }
    if let Ok(text) = std::fs::read_to_string(root_p.join("package.json")) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(scripts) = v.get("scripts").and_then(|s| s.as_object()) {
                let list: Vec<String> = scripts
                    .iter()
                    .map(|(k, v)| format!("{k}: {}", v.as_str().unwrap_or("")))
                    .collect();
                desc.push_str(&format!("package.json scripts：{}\n", list.join("；")));
            }
        }
    }
    for f in ["Cargo.toml", "pyproject.toml", "Makefile", "go.mod", "pnpm-lock.yaml", "package-lock.json", "yarn.lock"] {
        if root_p.join(f).exists() {
            desc.push_str(&format!("存在 {f}\n"));
        }
    }
    let preferred = agent
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            task_id
                .and_then(|id| task::get_task(&root_p, &id))
                .map(|t| t.agent)
                .filter(|s| !s.trim().is_empty())
        });
    let mut cfg = gate::GateConfig::default();
    if let Some(ag) = pick_helper_agent(&root_p, preferred.as_deref()) {
        let prompt = format!(
            "你是项目构建验证助手。根据下面的项目信息，推荐可直接在项目根目录执行的 lint 命令与 test 命令（只给单条命令，不要解释）。\n{}\n只输出一个 JSON 对象，例如 {{\"lint_command\":\"npm run lint\",\"test_command\":\"npm test\"}}；没有合适命令的字段填空字符串。不要输出其他文字。",
            desc
        );
        if let Ok(raw) = run_helper_prompt(&root_p, ag, &root_p, prompt, 60).await {
            if let (Some(s), Some(e)) = (raw.find('{'), raw.rfind('}')) {
                if e > s {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw[s..=e]) {
                        cfg.lint_command = v
                            .get("lint_command")
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        cfg.test_command = v
                            .get("test_command")
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .trim()
                            .to_string();
                    }
                }
            }
        }
    }
    if cfg.lint_command.trim().is_empty() && cfg.test_command.trim().is_empty() {
        cfg = fallback;
    } else {
        if cfg.lint_command.trim().is_empty() {
            cfg.lint_command = fallback.lint_command.clone();
        }
        if cfg.test_command.trim().is_empty() {
            cfg.test_command = fallback.test_command.clone();
        }
    }
    Ok(cfg)
}

fn parse_acceptance_verdicts(raw: &str, len: usize) -> Option<Vec<(bool, Option<String>)>> {
    let start = raw.find('[')?;
    let end = raw.rfind(']')?;
    if end < start {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(&raw[start..=end]).ok()?;
    let arr = v.as_array()?;
    let mut slots: Vec<Option<(bool, Option<String>)>> = vec![None; len];
    for (i, item) in arr.iter().enumerate() {
        let idx = item
            .get("index")
            .and_then(|x| x.as_u64())
            .map(|n| n.saturating_sub(1) as usize)
            .unwrap_or(i);
        let passed = item
            .get("passed")
            .or_else(|| item.get("done"))
            .or_else(|| item.get("ok"))
            .and_then(|x| x.as_bool())?;
        let note = item
            .get("reason")
            .or_else(|| item.get("note"))
            .and_then(|x| x.as_str())
            .map(|s| s.trim().chars().take(140).collect::<String>())
            .filter(|s| !s.is_empty());
        if idx < len {
            slots[idx] = Some((passed, note));
        }
    }
    if slots.iter().any(|x| x.is_none()) {
        return None;
    }
    Some(slots.into_iter().map(|x| x.unwrap()).collect())
}

/// 让 AI 逐条验证验收标准并返回打勾结果（只读检查工作区，不改文件）
async fn verify_acceptance_with_ai(
    root: &Path,
    agent: AgentId,
    workspace: &Path,
    scopes: Vec<String>,
    model: Option<String>,
    task: &Task,
    changed_files: &[String],
    last_reply: &str,
) -> Result<Vec<task::AcceptanceItem>, String> {
    let mut list = String::new();
    for (i, a) in task.acceptance.iter().enumerate() {
        list.push_str(&format!("{}. {}\n", i + 1, a.text));
    }
    let files = if changed_files.is_empty() {
        "（无改动文件记录）".to_string()
    } else {
        changed_files.join("、")
    };
    let reply_brief: String = last_reply.trim().chars().take(1200).collect();
    let prompt = format!(
        "你是验收审查助手。请只读检查当前工作区的实际改动，严格逐条核验下列验收标准是否已经满足；不要修改任何文件。\n任务标题：{}\n任务说明：\n{}\n改动文件：{}\n执行时最终回复：\n{}\n验收标准（共 {} 条）：\n{}\n请逐条给出是否通过及简短依据。只输出一个 JSON 数组，每个元素格式 {{\"index\":1,\"passed\":true,\"reason\":\"...\"}}，index 从 1 开始，不要输出其他文字。",
        if task.title.trim().is_empty() { task.id.as_str() } else { task.title.trim() },
        task.goal.trim(),
        files,
        reply_brief,
        task.acceptance.len(),
        list
    );
    let managed = isolation_dir(Some(root), "_managed");
    let _ = std::fs::create_dir_all(&managed);
    let env = setup_env(&agent, &managed);
    let model = model.or_else(|| agent.default_model());
    let outcome = run_session(RunRequest {
        agent,
        workspace: workspace.to_path_buf(),
        prompt,
        policy: Policy::builtin(),
        mode: PermissionMode::RejectAll,
        timeout_secs: 120,
        model,
        thought: None,
        env,
        audit: None,
        quiet: true,
        ask_handler: None,
        elicitation_handler: None,
        on_event: None,
        sector_scopes: scopes,
        mcp_servers: vec![],
    })
    .await;
    let raw = outcome.assistant_text.trim().to_string();
    if raw.is_empty() {
        return Err(outcome
            .error
            .filter(|e| !e.trim().is_empty())
            .unwrap_or_else(|| "AI 没有返回验收结果".to_string()));
    }
    let verdicts = parse_acceptance_verdicts(&raw, task.acceptance.len())
        .ok_or_else(|| "AI 返回的验收结果无法解析".to_string())?;
    Ok(task
        .acceptance
        .iter()
        .zip(verdicts)
        .map(|(a, (passed, note))| task::AcceptanceItem {
            text: a.text.clone(),
            done: passed,
            note,
        })
        .collect())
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
    ensure_agent_ready(&agent)?;
    workbuddy_guard(&agent, &root_p)?;
    if t.status == "running" {
        return Err("任务正在执行中".to_string());
    }
    if taskmeta::is_inquiry_category(&taskmeta::get(&root_p, &id).category) {
        return Err("询问任务只读回答，不涉及板块，无需评估".to_string());
    }
    let scan_root = root_p.clone();
    let info = tokio::task::spawn_blocking(move || scan_project(&scan_root))
        .await
        .map_err(|e| format!("扫描项目失败：{e}"))?;
    let mut table = String::new();
    for s in &info.sectors {
        let dirs: Vec<String> = s
            .scope_dirs()
            .iter()
            .map(|d| if d == "." { ".\\（根目录文件）".to_string() } else { d.clone() })
            .collect();
        table.push_str(&format!(
            "- id: {} | 名称: {} | 路径: {} | 文件数: {}\n",
            s.id, s.name, dirs.join("、"), s.files
        ));
    }
    let prompt = format!(
        "你是任务分诊助手。下面是项目「{}」的板块列表（每行：id | 名称 | 路径 | 文件数）：\n{}\n任务标题：{}\n任务说明：{}\n只判断完成这个任务需要修改哪些板块，不要执行任务，不要读写或修改任何文件。\n只输出一个 JSON 字符串数组，元素必须来自上面的 id，例如 [\"docs\"]；若无需限定板块则输出 []。不要输出其他文字。",
        info.name, table, t.title, t.goal
    );
    let managed = isolation_dir(Some(&root_p), "_managed");
    let _ = std::fs::create_dir_all(&managed);
    let env = setup_env(&agent, &managed);
    let model = agent.default_model();
    let outcome = run_session(RunRequest {
        agent,
        workspace: root_p.clone(),
        prompt,
        policy: Policy::builtin(),
        mode: PermissionMode::RejectAll,
        timeout_secs: 150,
        model,
        thought: None,
        env,
        audit: None,
        quiet: true,
        ask_handler: None,
        elicitation_handler: None,
        on_event: None,
        sector_scopes: vec![],
        mcp_servers: vec![],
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
    if let Some(tb) = taskbar_center(&app) {
        tb.confirm_add(&app, &id);
    }
    emit_task_changed(&app, &root_p, "task_proposed", Some(&id));
    notify_status(&app, &root_p, &saved);
    Ok(taskmeta::enrich_task(&root_p, &saved))
}

/// 审批 Agent 提议的板块：写入最终板块范围并标记已审批（不自动派发）
#[tauri::command]
async fn task_approve(
    app: AppHandle,
    root: String,
    id: String,
    sectors: Option<Vec<String>>,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let emit_root = root_p.clone();
    let tid = id.clone();
    let saved = tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let mut t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        if taskmeta::is_inquiry_category(&taskmeta::get(&root_p, &id).category) {
            // 询问任务不涉及板块：审批不写入任何板块，直接回到草稿
            t.sectors.clear();
            t.sector = None;
            t.sector_mode = "fixed".to_string();
            t.sector_approved = false;
            t.proposal = None;
            if t.status == "awaiting_approval" {
                t.status = "draft".to_string();
            }
            t.updated_at = chrono::Utc::now().timestamp();
            let _ = task::upsert_task(&root_p, &t)?;
            return Ok(taskmeta::enrich_task(&root_p, &t));
        }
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
    })
    .await
    .map_err(|e| format!("审批任务失败：{e}"))??;
    if let Some(tb) = taskbar_center(&app) {
        tb.confirm_remove(&app, &tid);
    }
    emit_task_changed(&app, &emit_root, "task_approved", Some(&tid));
    Ok(saved)
}

/// 分支提交历史
#[tauri::command]
fn branch_log(root: String, branch: String, limit: Option<usize>) -> Vec<CommitInfo> {
    let root_p = clean_dir(&root);
    project::branch_log(&root_p, &branch, limit.unwrap_or(30))
}

/// 继续会话 / 重新派发时可选覆盖的执行配置（Agent 平台、模型、思考强度）。
/// 未传的字段保持任务原值；字符串为空表示改回平台默认。
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct TaskRunOverrides {
    agent: Option<String>,
    model: Option<String>,
    #[serde(alias = "thought_config_id")]
    thought_config_id: Option<String>,
    #[serde(alias = "thought_level")]
    thought_level: Option<String>,
}

/// 契约版本校验：任务绑定了契约时，契约必须已审批锁定且版本一致，否则拒绝派发 / 合并
fn contract_check(root: &Path, t: &Task) -> Result<(), String> {
    let Some(cid) = t
        .contract_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Ok(());
    };
    let Some(c) = contract::get(root, cid) else {
        return Err(format!("任务绑定的契约不存在（{cid}），请重新对齐契约后再继续"));
    };
    if !contract::is_locked(&c) {
        return Err(format!(
            "契约《{}》尚未审批锁定，不能派发绑定任务",
            c.title
        ));
    }
    if t.contract_version != c.version {
        return Err(format!(
            "契约《{}》已升级到 v{}，本任务绑定 v{}，请重新对齐后再继续",
            c.title, c.version, t.contract_version
        ));
    }
    Ok(())
}

/// 派发任务：Git 仓库走「一任务一分支 + 独立 worktree」；非 Git 仓库退化为直接在工作区执行。
/// `resume_note = Some(note)` 表示用 `session/load` 在原会话里续聊（note 为可选的补充说明）。
/// `redispatch = true` 表示「带补充说明重新派发」：保留原任务书与上一次回复作为引用，开新会话。
#[allow(clippy::too_many_arguments)]
async fn task_dispatch_impl(
    app: AppHandle,
    state: &AppState,
    root: String,
    id: String,
    ask_timeout: Option<u64>,
    resume_note: Option<Option<String>>,
    note: Option<String>,
    redispatch: bool,
    pre_reserved: bool,
    overrides: Option<TaskRunOverrides>,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    if !root_p.is_dir() {
        return Err(format!("项目目录不存在：{}", root_p.display()));
    }
    if CLOSING.load(Ordering::SeqCst) {
        return Err("应用正在关闭，无法派发任务".to_string());
    }
    let resume_requested = resume_note.is_some();
    let mut resume_note = resume_note;
    let mut note = note;
    let mut redispatch = redispatch;
    let mut t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
    let origin_status = t.status.clone();
    let origin_note = t.note.clone();
    if !pre_reserved && state.running.lock().unwrap().contains_key(&id) {
        return Err("任务正在执行中".to_string());
    }
    let original_agent = t.agent.clone();
    if let Some(ov) = overrides {
        if let Some(a) = ov.agent.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
            t.agent = a.to_string();
        }
        let agent_changed = t.agent.trim() != original_agent.trim();
        if agent_changed {
            // 旧平台的模型与思考强度配置不能沿用到新平台，未显式指定时回退平台默认
            t.model = None;
            t.thought_config_id = None;
            t.thought_level = None;
        }
        if let Some(m) = ov.model {
            let m = m.trim();
            t.model = if m.is_empty() { None } else { Some(m.to_string()) };
        }
        if let Some(level) = ov.thought_level {
            let level = level.trim();
            if level.is_empty() {
                t.thought_level = None;
                t.thought_config_id = None;
            } else {
                t.thought_level = Some(level.to_string());
                if let Some(cfg) = ov.thought_config_id {
                    let cfg = cfg.trim();
                    t.thought_config_id = if cfg.is_empty() { None } else { Some(cfg.to_string()) };
                } else if agent_changed {
                    t.thought_config_id = None;
                }
            }
        } else if let Some(cfg) = ov.thought_config_id {
            let cfg = cfg.trim();
            if t.thought_level.as_deref().map(str::trim).unwrap_or("").is_empty() || cfg.is_empty() {
                t.thought_config_id = None;
            } else {
                t.thought_config_id = Some(cfg.to_string());
            }
        }
    }
    let agent_changed = t.agent.trim() != original_agent.trim();
    if resume_requested && agent_changed {
        // 旧 session 属于原平台，切换 Agent 平台后无法再 session/load：
        // 改为在任务原分支上开新会话，并把原任务说明、上一次回复与补充信息一并带入。
        if let Some(extra) = resume_note.take().and_then(|v| v) {
            note = Some(extra);
        }
        resume_note = None;
        redispatch = true;
    }
    let resume_mode = resume_note.is_some();
    if !resume_mode && taskmeta::get(&root_p, &id).merge_state.is_some() {
        return Err("任务正在解决合并冲突，请先放弃解决冲突或使用「继续会话」让 Agent 继续".to_string());
    }
    if resume_requested {
        if !matches!(
            t.status.as_str(),
            "failed" | "terminated" | "review" | "completed" | "merged"
        ) {
            return Err("只有失败、已终止、待审查、已完成或已合并的任务可以继续会话".to_string());
        }
        if resume_mode && !pre_reserved {
            if t.session_id
                .as_deref()
                .map(|s| s.trim().is_empty())
                .unwrap_or(true)
            {
                return Err("该任务没有可续聊的会话（缺少 session_id），请用「重新派发」".to_string());
            }
            let agent =
                AgentId::parse(&t.agent).ok_or_else(|| format!("任务未指定有效 Agent：{}", t.agent))?;
            if !agent.supports_session_resume() {
                return Err(format!(
                    "{} 不支持恢复历史会话，请改用「重新派发」",
                    agent.display()
                ));
            }
        }
    } else if t.status == "running" {
        return Err("任务正在执行中".to_string());
    }
    if redispatch
        && !matches!(
            t.status.as_str(),
            "failed" | "terminated" | "review" | "completed" | "merged"
        )
    {
        return Err(
            "只有失败、已终止、待审查、已完成或已合并的任务可以带补充说明重新派发".to_string(),
        );
    }
    let agent = AgentId::parse(&t.agent).ok_or_else(|| format!("任务未指定有效 Agent：{}", t.agent))?;
    ensure_agent_ready(&agent)?;
    workbuddy_guard(&agent, &root_p)?;

    // 询问分类：只读回答，不修改文件、不涉及板块、不建分支
    let inquiry = taskmeta::is_inquiry_category(&taskmeta::get(&root_p, &id).category);
    // 前置任务校验：引用的任务必须全部已合并或已完成，才允许派发（继续会话 / 切换平台继续不受限，便于处理遗留问题）
    if !inquiry && !resume_requested {
        let all = task::load_tasks(&root_p);
        if let Some(reason) = taskmeta::refs_block_reason(&all, &t) {
            return Err(reason);
        }
        contract_check(&root_p, &t)?;
    }

    // 板块 → 路径沙箱范围（支持多选；兼容旧任务的单个 sector 字段）
    let scan_root = root_p.clone();
    let info = tokio::task::spawn_blocking(move || scan_project(&scan_root))
        .await
        .map_err(|e| format!("扫描项目失败：{e}"))?;
    let mut chosen_ids: Vec<String> = Vec::new();
    let mut scope_dirs: Vec<String> = Vec::new();
    if !inquiry {
        let agent_mode = t.sector_mode == "agent";
        if agent_mode && !t.sector_approved {
            return Err("该任务由 Agent 决定板块：请先让 Agent 评估并审批后再开工".to_string());
        }
        chosen_ids = t.sectors.clone();
        if chosen_ids.is_empty() {
            if let Some(s) = &t.sector {
                if !s.trim().is_empty() {
                    chosen_ids.push(s.clone());
                }
            }
        }
        for sid in &chosen_ids {
            let sec = info
                .sectors
                .iter()
                .find(|s| s.id == *sid)
                .ok_or_else(|| format!("板块不存在：{sid}（请重新选择板块）"))?;
            for d in sec.scope_dirs() {
                if !scope_dirs.contains(&d) {
                    scope_dirs.push(d);
                }
            }
        }
    }
    // 冲突解决会话：把冲突文件所在目录临时追加进沙箱范围（取父目录，根目录文件用 "."）
    let merge_state = if resume_mode && !inquiry {
        taskmeta::get(&root_p, &id).merge_state
    } else {
        None
    };
    let in_resolve = merge_state.is_some();
    if let Some(ms) = &merge_state {
        for f in &ms.conflicts {
            let dir = match f.rsplit_once('/') {
                Some((d, _)) if !d.is_empty() => d.to_string(),
                _ => ".".to_string(),
            };
            if !scope_dirs.contains(&dir) {
                scope_dirs.push(dir);
            }
        }
    }
    // 任务此前经用户批准的额外修改范围：本次派发 / 继续会话一并生效
    if !inquiry {
        for extra in taskmeta::get(&root_p, &id).extra_scopes {
            if !extra.trim().is_empty() && !scope_dirs.iter().any(|x| x.eq_ignore_ascii_case(&extra)) {
                scope_dirs.push(extra);
            }
        }
    }
    t.sectors = chosen_ids.clone();
    t.sector = chosen_ids.first().cloned();
    if inquiry {
        t.sector_mode = "fixed".to_string();
    }

    // 任务分支与 worktree
    let git = is_git_repo(&root_p);
    let (branch, worktree, run_ws) = if inquiry {
        // 询问任务直接在主工作区只读执行：不建分支也不建 worktree
        (None, None, root_p.clone())
    } else if git {
        let wt_root = isolation_root(&root_p);
        let (b, wt) = ensure_task_worktree(&root_p, t.sector.as_deref(), &t.id, &wt_root)?;
        // 新 worktree 里没有 .project-os；策略文件从主工作区读取（相对路径一致）
        let _ = std::fs::copy(policy::policy_path(&root_p), policy::policy_path(&wt));
        (Some(b), Some(wt.clone()), wt)
    } else {
        (None, None, root_p.clone())
    };

    // 项目知识库：只注入通用约定 + 本任务所选板块的约定；正文写进 Agent 工作区
    // 询问任务只读：不写任何文件，直接引用主工作区里已有的知识库
    let kb_file = if inquiry {
        None
    } else {
        let mut sector_names: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
        for s in &info.sectors {
            sector_names.insert(s.id.clone(), s.name.clone());
        }
        let kb_scope: Option<&[String]> = if chosen_ids.is_empty() {
            None
        } else {
            Some(chosen_ids.as_slice())
        };
        knowledge::write_prompt_file_for(&root_p, &run_ws, kb_scope, &sector_names)
            .map_err(|e| format!("准备项目知识库失败：{e}"))?
    };
    let contract_file = if inquiry {
        None
    } else if let Some(cid) = t.contract_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        contract::write_prompt_file(&root_p, &run_ws, cid)
            .map_err(|e| format!("准备协作契约失败：{e}"))?
    } else {
        None
    };

    // 先占住执行槽位再落盘 running 状态：避免应用重启回收孤立任务时误伤刚派发的任务
    let cancel = session::CancelToken::with_scopes(scope_dirs.clone());
    let conn = session::ConnectionHandle::new();
    state
        .running
        .lock()
        .unwrap()
        .insert(id.clone(), cancel.clone());
    state
        .connections
        .lock()
        .unwrap()
        .insert(id.clone(), conn.clone());
    let _running_guard = RunningGuard {
        running: state.running.clone(),
        connections: state.connections.clone(),
        taskbar: state.taskbar.clone(),
        app: app.clone(),
        id: id.clone(),
    };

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
    t.note = if inquiry {
        Some("询问任务：只读回答，不修改文件、不涉及板块，不建任务分支".to_string())
    } else if git {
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
    // 进入运行态：清掉待审批角标、点亮任务栏进度条并立即通知前端刷新
    state.taskbar.confirm_remove(&app, &id);
    state.taskbar.running_add(&app, &id);
    emit_task_changed(&app, &root_p, "task_running", Some(&id));

    // 组装任务书
    let mut prompt = t.goal.trim().to_string();
    if inquiry {
        prompt = format!(
            "这是一次只读的询问任务：只回答问题或给出建议，不要修改任何文件，也不要执行会改动文件的命令。\n\n{prompt}"
        );
    }
    if kb_file.is_some() || (inquiry && root_p.join(knowledge::PROMPT_FILE).exists()) {
        prompt.push_str("\n\n");
        prompt.push_str(&knowledge::prompt_instruction());
    }
    if contract_file.is_some() || (inquiry && root_p.join(contract::PROMPT_FILE).exists()) {
        prompt.push_str("\n\n");
        prompt.push_str(&contract::prompt_instruction());
    }
    if let Some(clause) = t.contract_clause.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        prompt.push_str(&format!(
            "\n本任务负责的契约条款：{clause}；其他条款由协作组内的其他任务负责，不要越权实现。"
        ));
    }
    if !t.acceptance.is_empty() {
        prompt.push_str("\n\n验收标准：\n");
        for a in &t.acceptance {
            prompt.push_str(&format!("- [ ] {}\n", a.text));
        }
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
            if inquiry {
                prompt.push_str(&format!("\n关联任务背景（仅供参考）：\n{ctx}"));
            } else {
                prompt.push_str(&format!(
                    "\n关联任务背景（这些旧任务由本任务一并处理，本任务完成后它们会被一并标记为已完成；若存在分支冲突或状态异常请一并修复）：\n{}",
                    ctx
                ));
            }
        }
    }

    let mut prompt = if resume_mode {
        let extra = resume_note
            .clone()
            .flatten()
            .unwrap_or_default()
            .trim()
            .to_string();
        if !extra.is_empty() {
            extra
        } else if matches!(origin_status.as_str(), "completed" | "merged") {
            format!(
                "该任务此前已标记为「{}」，请沿用原会话的上下文继续处理。",
                task::status_label(&origin_status)
            )
        } else {
            let why = prev_error
                .clone()
                .filter(|e| !e.trim().is_empty())
                .unwrap_or_else(|| "上一次执行被中断".to_string());
            format!(
                "上一次执行没有正常完成（{why}）。请沿用原会话的上下文继续完成剩余工作，不要重复已经完成的修改。"
            )
        }
    } else {
        prompt
    };
    if !resume_mode {
        let note_txt = note.clone().unwrap_or_default().trim().to_string();
        if redispatch || !note_txt.is_empty() {
            let prev_reply = t.last_reply.as_deref().unwrap_or("").trim().to_string();
            if !prev_reply.is_empty() {
                let excerpt: String = prev_reply.chars().take(4000).collect();
                prompt.push_str(
                    "\n\n此前已有一轮执行。上一次的回复如下（仅作背景引用，请在此基础上继续处理，不要简单重复）：\n",
                );
                prompt.push_str(&excerpt);
                if prev_reply.chars().count() > 4000 {
                    prompt.push_str("\n…（以上引用已截断）");
                }
                prompt.push('\n');
            }
            if !note_txt.is_empty() {
                prompt.push_str("\n用户补充说明：\n");
                prompt.push_str(&note_txt);
                prompt.push('\n');
            } else if redispatch {
                prompt.push_str(
                    "\n请根据原任务说明与上一次回复，继续处理未完成、需要修正或需要补充的内容。\n",
                );
            }
        }
    }
    if !inquiry && !scope_dirs.is_empty() {
        // 首次派发与继续会话都带上当前允许范围与申请入口，AI 可随时调用工具申请额外修改范围
        prompt.push_str("\n\n");
        prompt.push_str(&scope_mcp::prompt_note(&scope_dirs));
    }

    let gate = state.gate.clone();
    let key = format!("task:{}", id);
    let unattended = !inquiry && load_unattended(&root_p).iter().any(|x| x == &id);
    let thought = match (
        t.thought_config_id.clone(),
        t.thought_level.clone(),
    ) {
        (Some(id), Some(v)) if !id.trim().is_empty() && !v.trim().is_empty() => Some((id, v)),
        _ => None,
    };
    let ask_secs = memory::resolve_ask_timeout(&root_p, ask_timeout);
    let resume_session = if resume_mode { t.session_id.clone() } else { None };
    let verify_scopes = scope_dirs.clone();
    let verify_model = run_model.clone();
    let verify_ws = worktree.clone().unwrap_or_else(|| root_p.clone());
    let outcome = dispatch_to_agent(
        app.clone(),
        gate,
        key,
        unattended,
        agent.clone(),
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
        Some(conn),
        inquiry,
    )
    .await;
    // 执行槽位由 _running_guard 在返回时统一移除

    // 冲突解决会话的硬校验：未解决 / 未提交都不能按正常收尾处理
    let mut resolve_error: Option<String> = None;
    if in_resolve {
        if let (Some(_), Some(wt)) = (&branch, &worktree) {
            let un = unmerged_paths(wt);
            if !un.is_empty() || has_unmerged_conflicts(wt) {
                resolve_error = Some(if un.is_empty() {
                    "仍有未解决冲突，请先解决冲突并提交".to_string()
                } else {
                    format!("仍有未解决冲突：{}", un.join("、"))
                });
            } else if merge_head_exists(wt) {
                // Agent 改了但没提交：补一个合并提交
                match finalize_worktree_merge(wt) {
                    Ok(_) => {
                        let _ = taskmeta::update(&root_p, &id, |m| m.merge_state = None);
                    }
                    Err(e) => {
                        resolve_error = Some(format!("生成合并提交失败：{e}"));
                    }
                }
            } else {
                let _ = taskmeta::update(&root_p, &id, |m| m.merge_state = None);
            }
        }
    }

    // 收尾：提交改动、判定状态；知识候选留在任务里（由任务页确认或忽略），不直接写入知识库
    let mut note_parts: Vec<String> = Vec::new();
    let mut changed_files: Vec<String> = Vec::new();
    if inquiry {
        note_parts.push("询问任务：只读回答，不修改文件、不涉及板块".to_string());
    }
    if !git && !inquiry {
        note_parts.push("非 Git 仓库：未建任务分支".to_string());
    }
    let mut committed_ok = false;
    if resolve_error.is_none() && !inquiry {
        if let (Some(b), Some(wt)) = (&branch, &worktree) {
            match commit_task_worktree(&root_p, wt, b, &format!("task({}): {}", t.id, t.title)) {
                Ok(CommitOutcome {
                    note, files, ..
                }) => {
                    committed_ok = true;
                    changed_files = files;
                    note_parts.push(note);
                    if let Some(w) = &t.worktree {
                        note_parts.push(format!("worktree {}", w));
                    }
                }
                Err(e) => note_parts.push(format!("提交改动失败：{e}")),
            }
        }
    }

    let next_status = if outcome.error.is_some() || resolve_error.is_some() {
        "failed"
    } else if outcome.stop_reason.starts_with("Cancelled") {
        note_parts.push("已取消执行".to_string());
        "terminated"
    } else {
        "review"
    };

    // 执行阶段结束：先把最终状态、回复与错误落盘，立即结束运行态并通知，
    // 后续的主分支同步 / AI 验收 / 知识库收尾不再阻塞状态更新与系统通知
    let candidate = if next_status == "review" && !inquiry {
        Some(task::make_knowledge_candidate(&t.title, &t.goal))
    } else {
        None
    };
    let reply = outcome.assistant_text.trim().to_string();
    let outcome_error = resolve_error.clone().or_else(|| outcome.error.clone());
    let outcome_session = outcome.session_id.clone();
    let mut saved = task::update_task(&root_p, &id, |cur| {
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
        // 已完成 / 已合并任务继续会话：保留原备注，新收尾说明追加在后面
        if matches!(origin_status.as_str(), "completed" | "merged") {
            if let Some(old) = origin_note.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if !parts.iter().any(|p| p.contains(old)) {
                    parts.insert(0, old.to_string());
                }
            }
        }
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
        // 最终回复与改动文件：卡片弹窗直接读这两项；失败 / 终止且无新回复时保留上一次 last_reply，不清空上下文
        cur.last_reply = if reply.is_empty() {
            cur.last_reply.clone()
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
    let ended_ts = chrono::Utc::now().timestamp();
    let prev_reply = t.last_reply.as_deref().map(str::trim).unwrap_or("").to_string();
    let prev_reply_ts = t.updated_at;
    let prev_status = origin_status.clone();
    let _ = taskmeta::update(&root_p, &id, |m| {
        if !reply.is_empty() {
            let last_kept = m
                .replies
                .last()
                .map(|r| r.text.trim() == prev_reply)
                .unwrap_or(false);
            if !prev_reply.is_empty() && !last_kept {
                let ts = if m.ended_at > 0 { m.ended_at } else { prev_reply_ts };
                m.replies.push(taskmeta::ReplyEntry {
                    text: prev_reply.clone(),
                    ts,
                    status: prev_status.clone(),
                });
            }
            m.replies.push(taskmeta::ReplyEntry {
                text: reply.clone(),
                ts: ended_ts,
                status: next_status.to_string(),
            });
        }
        m.ended_at = ended_ts;
    });
    state.taskbar.running_remove(&app, &id);
    emit_task_changed(&app, &root_p, "task_finished", Some(&id));
    let saved_for_notify = task::get_task(&root_p, &id).unwrap_or_else(|| saved.clone());
    notify_status(&app, &root_p, &saved_for_notify);

    // ---- 以下为耗时的收尾增强：不再影响任务状态与通知的及时性 ----
    let mut extra_note_parts: Vec<String> = Vec::new();

    // 提交后自动并入最新主分支并刷新预检（冲突则记录 merge_state 等 Agent 解决）
    if next_status == "review" && committed_ok {
        if let (Some(b), Some(wt)) = (&branch, &worktree) {
            let sync_res = {
                let _git_guard = MAIN_GIT_LOCK.lock().await;
                let root_s = root_p.clone();
                let b_s = b.clone();
                let wt_s = wt.clone();
                let t_s = t.clone();
                tokio::task::spawn_blocking(move || {
                    gitmaint::sync_task_branch_with_main(&root_s, &t_s, &b_s, &wt_s)
                })
                .await
            };
            match sync_res {
                Ok(sync) if !sync.note.is_empty() => extra_note_parts.push(sync.note),
                Err(e) => extra_note_parts.push(format!("自动同步主分支失败：{e}")),
                _ => {}
            }
        }
    }

    // 验收标准逐条核验：任务进入待审查后，让 AI 只读检查实际改动并自行打勾（含手工填写的验收标准）
    let mut verified_acceptance: Option<Vec<task::AcceptanceItem>> = None;
    let mut acceptance_note: Option<String> = None;
    if next_status == "review" && !inquiry {
        let latest = task::get_task(&root_p, &id).unwrap_or_else(|| t.clone());
        if !latest.acceptance.is_empty() {
            let reply_for_verify = outcome.assistant_text.trim().to_string();
            match verify_acceptance_with_ai(
                &root_p,
                agent.clone(),
                &verify_ws,
                verify_scopes,
                verify_model,
                &latest,
                &changed_files,
                &reply_for_verify,
            )
            .await
            {
                Ok(items) => {
                    let total = items.len();
                    let passed = items.iter().filter(|a| a.done).count();
                    let failed: Vec<String> = items
                        .iter()
                        .filter(|a| !a.done)
                        .map(|a| a.text.clone())
                        .collect();
                    acceptance_note = Some(if failed.is_empty() {
                        format!("AI 已逐条验证验收标准：{passed}/{total} 条通过并打勾")
                    } else {
                        format!(
                            "AI 已逐条验证验收标准：{passed}/{total} 条通过；未通过：{}",
                            failed.join("、")
                        )
                    });
                    verified_acceptance = Some(items);
                }
                Err(e) => {
                    acceptance_note = Some(format!("AI 验收验证未完成：{e}"));
                }
            }
        }
    }

    // 验收结果回写：只补充验收勾选与收尾说明，不改状态，也不再发系统通知
    if let Some(n) = &acceptance_note {
        if !extra_note_parts.iter().any(|p| p == n) {
            extra_note_parts.push(n.clone());
        }
    }
    if !extra_note_parts.is_empty() || verified_acceptance.is_some() {
        if let Ok(Some(updated)) = task::update_task(&root_p, &id, |cur| {
            let mut joined = cur.note.clone().unwrap_or_default();
            for p in &extra_note_parts {
                if !joined.contains(p.as_str()) {
                    if !joined.is_empty() {
                        joined.push('；');
                    }
                    joined.push_str(p);
                }
            }
            cur.note = if joined.is_empty() {
                None
            } else {
                Some(joined)
            };
            if let Some(items) = &verified_acceptance {
                cur.acceptance = items.clone();
            }
        }) {
            saved = updated;
        }
    }
    let saved = task::get_task(&root_p, &id).unwrap_or(saved);
    emit_task_changed(&app, &root_p, "task_settled", Some(&id));
    // 板块大改：改动文件数 ≥ 5 或占板块文件数 30% 以上，旧约定标为待复核
    if !changed_files.is_empty() {
        let mut big: Vec<String> = vec![];
        for s in &info.sectors {
            let scopes = s.scope_dirs();
            let hits = changed_files
                .iter()
                .filter(|f| {
                    let f = f.replace('\\', "/");
                    scopes.iter().any(|d| {
                        if d == "." {
                            !f.contains('/')
                        } else {
                            f == *d || f.starts_with(&format!("{d}/"))
                        }
                    })
                })
                .count() as u64;
            if hits >= 5 || (hits > 0 && s.files > 0 && hits * 10 >= s.files * 3) {
                big.push(s.id.clone());
            }
        }
        if !big.is_empty() {
            let note = format!(
                "所属板块近期大改（任务 {} 改了 {} 个文件），请复核是否仍适用",
                id,
                changed_files.len()
            );
            let _ = knowledge::mark_sector_for_review(&root_p, &big, &note);
        }
    }
    // 如果任务在执行期间被手动标记完成，结束后补做引用级联（询问任务只读，不改动其它任务）
    if !inquiry && task::is_done_status(&saved.status) {
        if let Ok(cascaded) = task::cascade_referenced(&root_p, &id) {
            for c in &cascaded {
                clear_unattended(&root_p, &c.id);
            }
            notify_cascaded(&app, &root_p, &cascaded);
            if !cascaded.is_empty() {
                emit_task_changed(&app, &root_p, "task_cascade", Some(&id));
            }
        }
    }
    // 终态任务顺手清理 worktree（改动先落到任务分支，分支保留；冲突解决中跳过）
    if !inquiry && matches!(saved.status.as_str(), "failed" | "terminated" | "completed") {
        let _ = gitmaint::cleanup_terminal_task_worktree(&root_p, &saved);
    }
    let saved = task::get_task(&root_p, &id).unwrap_or(saved);

    Ok(serde_json::json!({
        "task": taskmeta::enrich_task(&root_p, &saved),
        "outcome": outcome,
    }))
}

/// 派发任务（新会话），可带可选补充说明 `note`
#[tauri::command]
async fn task_dispatch(
    app: AppHandle,
    state: State<'_, AppState>,
    root: String,
    id: String,
    ask_timeout: Option<u64>,
    note: Option<String>,
) -> Result<serde_json::Value, String> {
    task_dispatch_impl(app, state.inner(), root, id, ask_timeout, None, note, false, false, None).await
}

/// 继续会话：用 session/load 在原会话里续聊（失败 / 终止 / 待审查 / 已完成 / 已合并任务可用，可带补充说明）
/// 可同时覆盖 Agent 平台、模型与思考强度；切换平台时自动改为新会话并带入原任务上下文。
#[tauri::command]
async fn task_resume(
    app: AppHandle,
    state: State<'_, AppState>,
    root: String,
    id: String,
    ask_timeout: Option<u64>,
    note: Option<String>,
    overrides: Option<TaskRunOverrides>,
) -> Result<serde_json::Value, String> {
    task_dispatch_impl(
        app,
        state.inner(),
        root,
        id,
        ask_timeout,
        Some(note),
        None,
        false,
        false,
        overrides,
    )
    .await
}

/// 带补充说明重新派发：不支持 session/load 或缺少 session_id 的 Agent 降级路径。
/// 保留原任务书与上一次回复作为引用，带上用户补充说明开新会话；询问类只读任务同样适用并保持只读。
/// 同样支持覆盖 Agent 平台、模型与思考强度。
#[tauri::command]
async fn task_redispatch(
    app: AppHandle,
    state: State<'_, AppState>,
    root: String,
    id: String,
    ask_timeout: Option<u64>,
    note: Option<String>,
    overrides: Option<TaskRunOverrides>,
) -> Result<serde_json::Value, String> {
    task_dispatch_impl(
        app,
        state.inner(),
        root,
        id,
        ask_timeout,
        None,
        Some(note.unwrap_or_default()),
        true,
        false,
        overrides,
    )
    .await
}

/// 手动标记任务完成：系统未识别到 Agent 完成时由人工兜底收尾，并级联完成引用的旧任务
#[tauri::command]
async fn task_mark_complete(
    app: AppHandle,
    root: String,
    id: String,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let emit_root = root_p.clone();
    let tid = id.clone();
    let app_bg = app.clone();
    let enriched =
        tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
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
            let _ = gitmaint::cleanup_terminal_task_worktree(&root_p, &saved);
            if !cascaded.is_empty() {
                notify_cascaded(&app_bg, &root_p, &cascaded);
            }
            let saved = task::get_task(&root_p, &saved.id).unwrap_or(saved);
            Ok(taskmeta::enrich_task(&root_p, &saved))
        })
        .await
        .map_err(|e| format!("标记完成失败：{e}"))??;
    if let Some(tb) = taskbar_center(&app) {
        tb.confirm_remove(&app, &tid);
    }
    emit_task_changed(&app, &emit_root, "task_completed", Some(&tid));
    Ok(enriched)
}

/// 合并备注：保留已有备注，追加新说明（已包含时不重复追加）
fn append_note_text(existing: Option<&str>, addition: &str) -> String {
    let addition = addition.trim();
    let old = existing.map(str::trim).filter(|s| !s.is_empty());
    match old {
        Some(old) if addition.is_empty() || old.contains(addition) => old.to_string(),
        Some(old) => format!("{old}；{addition}"),
        None => addition.to_string(),
    }
}

/// 提交任务相关改动：任务分支 worktree 里的改动 + 主工作区的项目状态文件（.project-os）
#[tauri::command]
async fn task_commit(
    app: AppHandle,
    root: String,
    id: String,
) -> Result<serde_json::Value, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    let emit_root = clean_dir(&root);
    let emit_id = id.clone();
    let out = tokio::task::spawn_blocking(move || {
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
        let mut branch_wt: Option<(String, PathBuf)> = None;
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
                branch_wt = Some((branch, PathBuf::from(wt)));
            }
        }

        // 2) 主工作区：只提交项目配置文件（运行态文件已忽略，不再产生自动提交）
        let dirty = dirty_paths(&root_p);
        let state_files: Vec<String> = dirty
            .iter()
            .filter(|p| p.starts_with(".project-os/") && !gitmaint::is_runtime_state_path(p))
            .cloned()
            .collect();
        if !state_files.is_empty() {
            let done = commit_paths(
                &root_p,
                &state_files,
                &format!("chore(coloop): 保存项目配置（{}）", t.id),
            )?;
            parts.push(format!("已提交 {} 个项目配置文件", done.len()));
        }

        // 3) 提交后自动并入最新主分支并刷新预检（冲突解决中不自动改分支）
        if let Some((branch, wt)) = &branch_wt {
            if taskmeta::get(&root_p, &id).merge_state.is_none() {
                let out = gitmaint::sync_task_branch_with_main(&root_p, &t, branch, wt);
                if !out.note.is_empty() {
                    parts.push(out.note);
                }
            }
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
            cur.note = Some(append_note_text(cur.note.as_deref(), &note));
        })?
        .unwrap_or(t);
        Ok(serde_json::json!({
            "task": taskmeta::enrich_task(&root_p, &saved),
            "files": files,
            "note": note,
        }))
    })
    .await
    .map_err(|e| format!("提交失败：{e}"))??;
    emit_task_changed(&app, &emit_root, "task_committed", Some(&emit_id));
    Ok(out)
}

#[derive(Debug, Clone, serde::Deserialize, Default)]
struct MergeOpt {
    /// "commit" | "stash" | "abort"（默认 abort）
    #[serde(default)]
    dirty_action: Option<String>,
    #[serde(default)]
    commit_message: Option<String>,
    /// 未配置测试门禁时，用户已在警告弹窗确认“仍然合并”
    #[serde(default)]
    allow_unconfigured_gate: bool,
}

/// 主工作区脏改动与分支改动重叠时的结构化阻断信息
#[derive(Debug, Clone, Serialize, serde::Deserialize, Default)]
struct DirtyBlock {
    overlap: Vec<String>,
    other_dirty: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
enum MergeErr {
    Text(String),
    Dirty(DirtyBlock),
}

impl From<String> for MergeErr {
    fn from(s: String) -> Self {
        MergeErr::Text(s)
    }
}

fn dirty_block_of(plan: &MergePlan) -> DirtyBlock {
    let overlap_keys: Vec<String> = plan.overlap.iter().map(|p| path_key(p)).collect();
    let mut other: Vec<String> = Vec::new();
    for e in &plan.dirty {
        let k = path_key(&e.path);
        if !overlap_keys.contains(&k) && !other.iter().any(|p| path_key(p) == k) {
            other.push(e.path.clone());
        }
    }
    DirtyBlock {
        overlap: plan.overlap.clone(),
        other_dirty: other,
    }
}

/// 按合并计划执行合并：不重叠的脏改动直接放行；重叠时按 opt 提交 / 暂存 / 阻断（默认）
fn apply_merge_opt(
    root: &Path,
    branch: &str,
    message: &str,
    opt: &MergeOpt,
) -> Result<MergeResult, MergeErr> {
    let plan = merge_plan(root, branch);
    let action = opt.dirty_action.as_deref().unwrap_or("abort").trim();
    let mut stash_oid: Option<String> = None;
    if !plan.overlap.is_empty() {
        match action {
            "commit" => {
                let msg = opt.commit_message.as_deref().unwrap_or("").trim();
                if msg.is_empty() {
                    return Err(MergeErr::Dirty(dirty_block_of(&plan)));
                }
                commit_paths_as_user(root, &plan.overlap, msg)?;
            }
            "stash" => {
                stash_oid = Some(stash_dirty(root, &format!("coloop pre-merge {branch}"))?);
            }
            _ => return Err(MergeErr::Dirty(dirty_block_of(&plan))),
        }
    }
    match branch_merge(root, branch, message) {
        Ok(mut m) => {
            if let Some(oid) = stash_oid {
                match restore_stash(root, &oid) {
                    Ok(out) if out.conflict => {
                        m.message = format!(
                            "{}；已合并，本地改动保留在 stash@{{0}}，请在主工作区解决",
                            m.message
                        );
                        m.stash = Some(out);
                    }
                    Ok(out) => {
                        m.message = format!("{}；已恢复暂存的本地改动", m.message);
                        m.stash = Some(out);
                    }
                    Err(e) => {
                        m.message = format!("{}；合并成功但恢复本地改动失败：{}", m.message, e);
                        m.stash = Some(StashOutcome {
                            oid,
                            restored: false,
                            conflict: false,
                        });
                    }
                }
            }
            Ok(m)
        }
        Err(e) => {
            if let Some(oid) = stash_oid {
                match restore_stash(root, &oid) {
                    Ok(out) if out.conflict => Err(MergeErr::Text(format!(
                        "合并失败，已回滚：{e}；恢复暂存改动发生冲突，本地改动保留在 stash（oid {oid}）"
                    ))),
                    Ok(_) => Err(MergeErr::Text(format!("合并失败，已回滚：{e}"))),
                    Err(re) => Err(MergeErr::Text(format!(
                        "合并失败，已回滚：{e}；恢复暂存改动失败：{re}；暂存 oid {oid}"
                    ))),
                }
            } else {
                Err(MergeErr::Text(e))
            }
        }
    }
}

#[derive(Serialize)]
struct TaskMergeResult {
    task: Task,
    merge: MergeResult,
    #[serde(default)]
    cascaded: Vec<Task>,
}

/// 合并任务分支到主分支（要求测试门禁通过；本地脏改动按重叠情况处理）；成功后清理 worktree 与分支
#[tauri::command]
async fn task_merge(
    app: AppHandle,
    root: String,
    id: String,
    opt: Option<MergeOpt>,
) -> Result<serde_json::Value, MergeErr> {
    let root_out = clean_dir(&root);
    let opt = opt.unwrap_or_default();
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    let res = tokio::task::spawn_blocking(move || -> Result<TaskMergeResult, MergeErr> {
        let root_p = clean_dir(&root);
        let mut t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        let branch = t
            .branch
            .clone()
            .ok_or_else(|| "这个任务没有任务分支（未在 Git 仓库中执行）".to_string())?;
        if t.status != "review" {
            return Err(format!("只有「待审查」的任务可以合并（当前：{}）", t.status).into());
        }
        if taskmeta::get(&root_p, &id).merge_state.is_some() {
            return Err("任务正在解决合并冲突，请先完成或放弃冲突解决".to_string().into());
        }
        // 前置任务校验：引用的任务必须全部已合并或已完成
        let all_tasks = task::load_tasks(&root_p);
        if let Some(reason) = taskmeta::refs_block_reason(&all_tasks, &t) {
            return Err(reason.into());
        }
        contract_check(&root_p, &t)?;
        if let Some(reason) = contract_verify::block_reason(&root_p, &t) {
            return Err(reason.into());
        }
        // worktree 里未提交的改动先落到任务分支：否则分支领先 0 提交会被当作「已合并」，
        // 随后清理 worktree 时强制移除，改动全部丢失。补提交后再做测试门禁校验（HEAD 变了门禁需重跑）
        let pending_note = gitmaint::commit_pending_task_worktree(&root_p, &mut t, &branch)?;
        if pending_note.is_some() {
            let _ = task::upsert_task(&root_p, &t);
        }
        // 测试门禁：未配置时须前端确认（allow_unconfigured_gate）后才放行；已配置时未运行、未通过或过期一律拒绝
        if let Some(reason) =
            taskmeta::gate_block_reason(&root_p, &t, &branch, opt.allow_unconfigured_gate)
        {
            return Err(reason.into());
        }
        let skipped_gate = !gate::load_config(&root_p).is_configured();
        let branch_files = if t.changed_files.is_empty() {
            gitmaint::branch_changed_files(&root_p, &branch)
        } else {
            Vec::new()
        };

        // 合并前先把 CoLoop 自己的状态文件提交掉
        let _left = commit_state_files(&root_p, &t.id)?;

        let mut m = apply_merge_opt(
            &root_p,
            &branch,
            &format!("merge task({}): {}", t.id, t.title),
            &opt,
        )?;
        let cleanup_note = cleanup_merged_branch(&root_p, &branch);
        if (m.already_merged || cleanup_note.contains("未能")) && !cleanup_note.is_empty() {
            m.message = format!("{}；{}", m.message, cleanup_note);
        }
        if skipped_gate {
            m.message = format!("{}（测试门禁未配置，已确认跳过）", m.message);
        }
        if let Some(n) = pending_note {
            m.message = format!("{n}；{}", m.message);
        }
        gitmaint::record_task_changed_files(&mut t, branch_files);
        t.status = "merged".to_string();
        t.worktree = None;
        t.note = Some(append_note_text(t.note.as_deref(), &m.message));
        t.updated_at = chrono::Utc::now().timestamp();
        let _ = task::upsert_task(&root_p, &t);
        let _ = taskmeta::update(&root_p, &t.id, |meta| meta.merge_state = None);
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
    .map_err(|e| MergeErr::Text(format!("合并任务失败：{e}")))??;
    notify_cascaded(&app, &root_out, &res.cascaded);
    if let Some(tb) = taskbar_center(&app) {
        tb.confirm_remove(&app, &res.task.id);
        for c in &res.cascaded {
            tb.confirm_remove(&app, &c.id);
        }
    }
    emit_task_changed(&app, &root_out, "task_merged", Some(&res.task.id));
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

/// 合并/删除前把 CoLoop 自己的项目配置提交掉（运行态文件不在此列），返回仍然脏着的文件
fn commit_state_files(root: &Path, label: &str) -> Result<Vec<String>, String> {
    let dirty = dirty_paths(root);
    let state_files: Vec<String> = dirty
        .iter()
        .filter(|p| p.starts_with(".project-os/") && !gitmaint::is_runtime_state_path(p))
        .cloned()
        .collect();
    if !state_files.is_empty() {
        commit_paths(
            root,
            &state_files,
            &format!("chore(coloop): 保存项目配置（{label}）"),
        )?;
    }
    Ok(dirty_paths(root))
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

/// 合并前计划：提交状态文件后计算分支改动、脏文件、重叠与冲突（只读，不改主工作区文件）
#[tauri::command]
async fn branch_merge_plan(root: String, branch: String) -> Result<serde_json::Value, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        if !is_git_repo(&root_p) {
            return Err("当前项目不是 Git 仓库".to_string());
        }
        if !branch_exists(&root_p, &branch) {
            return Err(format!("分支不存在：{branch}"));
        }
        if current_branch(&root_p) == branch {
            return Err("不能合并当前所在分支".to_string());
        }
        // 任务分支：先把 worktree 中未提交的改动补提交到分支，让计划里的领先数、改动与冲突预检
        // 和实际合并保持一致；冲突解决中或任务执行中不补提交，避免把半成品提前落盘
        if let Some(mut task) = task_of_branch(&root_p, &branch) {
            let meta = taskmeta::get(&root_p, &task.id);
            if meta.merge_state.is_none() && task.status != "running" {
                if gitmaint::commit_pending_task_worktree(&root_p, &mut task, &branch)?.is_some() {
                    let _ = task::upsert_task(&root_p, &task);
                }
            }
        }
        let _ = commit_state_files(&root_p, &branch)?;
        let plan = merge_plan(&root_p, &branch);
        Ok(serde_json::json!(plan))
    })
    .await
    .map_err(|e| format!("读取合并计划失败：{e}"))?
}

/// 合并任意分支到主分支：按合并计划处理脏改动，冲突预检不通过则拒绝
#[tauri::command]
async fn branch_merge_run(
    app: AppHandle,
    state: State<'_, AppState>,
    root: String,
    branch: String,
    opt: Option<MergeOpt>,
) -> Result<serde_json::Value, MergeErr> {
    let root_out = clean_dir(&root);
    let opt = opt.unwrap_or_default();
    let running = state.running.clone();
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    let res = tokio::task::spawn_blocking(move || -> Result<BranchOpResult, MergeErr> {
        let root_p = clean_dir(&root);
        if !is_git_repo(&root_p) {
            return Err("当前项目不是 Git 仓库".to_string().into());
        }
        let mut branch_task = task_of_branch(&root_p, &branch);
        if let Some(task) = &branch_task {
            // 任务执行中（含解决冲突）不允许合并半成品
            if task.status == "running" || running.lock().unwrap().contains_key(&task.id) {
                return Err("任务正在执行中，等执行结束再合并".to_string().into());
            }
            if taskmeta::get(&root_p, &task.id).merge_state.is_some() {
                return Err("任务正在解决合并冲突，请先完成或放弃冲突解决".to_string().into());
            }
            // 前置任务校验：引用的任务必须全部已合并或已完成
            let all_tasks = task::load_tasks(&root_p);
            if let Some(reason) = taskmeta::refs_block_reason(&all_tasks, task) {
                return Err(reason.into());
            }
            contract_check(&root_p, task)?;
            if let Some(reason) = contract_verify::block_reason(&root_p, task) {
                return Err(reason.into());
            }
        }
        // 合并前兜底：任务 worktree 里未提交的改动先落到任务分支（补提交后再校验测试门禁）
        let mut pending_note: Option<String> = None;
        let mut branch_files: Vec<String> = Vec::new();
        if let Some(task) = branch_task.as_mut() {
            if let Some(note) = gitmaint::commit_pending_task_worktree(&root_p, task, &branch)? {
                let _ = task::upsert_task(&root_p, task);
                pending_note = Some(note);
            }
            if task.changed_files.is_empty() {
                branch_files = gitmaint::branch_changed_files(&root_p, &branch);
            }
        }
        if let Some(task) = &branch_task {
            // 测试门禁：未配置时须前端确认（allow_unconfigured_gate）后才放行；已配置时未运行、未通过或过期一律拒绝
            if let Some(reason) = taskmeta::gate_block_reason(
                &root_p,
                task,
                &branch,
                opt.allow_unconfigured_gate,
            ) {
                return Err(reason.into());
            }
        }
        let skipped_gate =
            branch_task.is_some() && !gate::load_config(&root_p).is_configured();
        let _left = commit_state_files(&root_p, &branch)?;
        let mut m = apply_merge_opt(&root_p, &branch, &format!("merge {branch}"), &opt)?;

        // 任务分支合并后清理 worktree 与分支；普通分支只在不领先（没有新提交可合并）时顺手清理
        let is_task_branch = branch_task.is_some();
        let cleanup_note = if is_task_branch || m.already_merged {
            cleanup_merged_branch(&root_p, &branch)
        } else {
            String::new()
        };
        if (m.already_merged || cleanup_note.contains("未能")) && !cleanup_note.is_empty() {
            m.message = format!("{}；{}", m.message, cleanup_note);
        }
        if skipped_gate {
            m.message = format!("{}（测试门禁未配置，已确认跳过）", m.message);
        }
        if let Some(n) = pending_note {
            m.message = format!("{n}；{}", m.message);
        }

        let mut t = branch_task;
        let mut cascaded = Vec::new();
        if let Some(task) = t.as_mut() {
            gitmaint::record_task_changed_files(task, branch_files);
            task.status = "merged".to_string();
            task.worktree = None;
            task.note = Some(m.message.clone());
            task.updated_at = chrono::Utc::now().timestamp();
            let _ = task::upsert_task(&root_p, task);
            let _ = taskmeta::update(&root_p, &task.id, |meta| meta.merge_state = None);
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
    .map_err(|e| MergeErr::Text(format!("合并失败：{e}")))??;
    notify_cascaded(&app, &root_out, &res.cascaded);
    Ok(branch_op_json(&root_out, res))
}

enum ResolvePrep {
    Ready { conflicts: Vec<String> },
    Done { message: String },
}

fn task_worktree_path(root: &Path, t: &Task) -> Option<PathBuf> {
    if let Some(w) = t
        .worktree
        .as_ref()
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
    {
        return Some(w);
    }
    if let Some(b) = t.branch.as_deref() {
        if let Some(w) = worktree_of(root, b) {
            return Some(w);
        }
    }
    let fallback = isolation_root(root).join(&t.id);
    if fallback.is_dir() {
        Some(fallback)
    } else {
        None
    }
}

fn resolve_conflict_prompt(conflicts: &[String]) -> String {
    let list: Vec<String> = conflicts.iter().map(|c| format!("- {c}")).collect();
    format!(
        "主分支已更新，当前任务分支与主分支存在冲突。冲突文件：\n{}\n\n请先读冲突文件（含 <<<<<<< / ======= / >>>>>>> 标记），结合原任务目标保留双方有效改动并解决冲突；\n不要执行 git merge --abort，不要修改主工作区；完成后运行相关验证并把结果提交到当前任务分支。",
        list.join("\n")
    )
}

/// 让任务原来的 Agent 在任务 worktree 里解决与主分支的合并冲突（沿用原会话续聊）
#[tauri::command]
async fn task_resolve_conflict(
    app: AppHandle,
    state: State<'_, AppState>,
    root: String,
    id: String,
    ask_timeout: Option<u64>,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    if !is_git_repo(&root_p) {
        return Err("当前项目不是 Git 仓库".to_string());
    }
    let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
    let branch = t
        .branch
        .clone()
        .filter(|b| !b.trim().is_empty())
        .ok_or_else(|| "这个任务没有任务分支（未在 Git 仓库中执行）".to_string())?;
    if !matches!(t.status.as_str(), "review" | "failed" | "terminated") {
        return Err(format!(
            "只有待审查、失败或已终止的任务可以让 Agent 解决冲突（当前：{}）",
            task::status_label(&t.status)
        ));
    }
    let agent = AgentId::parse(&t.agent).ok_or_else(|| format!("任务未指定有效 Agent：{}", t.agent))?;
    ensure_agent_ready(&agent)?;
    workbuddy_guard(&agent, &root_p)?;

    // 先占位，避免重复点击并发进入准备流程
    let placeholder = session::CancelToken::new();
    {
        let mut running = state.running.lock().unwrap();
        if running.contains_key(&id) {
            return Err("任务正在执行中".to_string());
        }
        running.insert(id.clone(), placeholder);
    }

    let prep_res = async {
        let _git_guard = MAIN_GIT_LOCK.lock().await;
        let root_c = root_p.clone();
        let id_c = id.clone();
        let branch_c = branch.clone();
        let t_c = t.clone();
        tokio::task::spawn_blocking(move || -> Result<ResolvePrep, String> {
            if !branch_exists(&root_c, &branch_c) {
                return Err(format!("任务分支不存在：{branch_c}"));
            }
            let wt_root = isolation_root(&root_c);
            let (b, wt) = ensure_task_worktree(&root_c, t_c.sector.as_deref(), &t_c.id, &wt_root)?;
            if b != branch_c {
                return Err(format!("任务 worktree 分支不一致：期望 {branch_c}，实际 {b}"));
            }
            let msg = format!("task({}): {}", t_c.id, t_c.title);
            if merge_head_exists(&wt) {
                // 上次解决被中断：不重新 merge，直接读当前冲突继续
                let unresolved = unmerged_paths(&wt);
                if !unresolved.is_empty() {
                    let existing = taskmeta::get(&root_c, &id_c).merge_state;
                    let main_head = existing
                        .as_ref()
                        .map(|m| m.main_head.clone())
                        .filter(|h| !h.is_empty())
                        .unwrap_or_default();
                    let started_at = existing.map(|m| m.started_at).unwrap_or(0);
                    taskmeta::update(&root_c, &id_c, |m| {
                        m.merge_state = Some(taskmeta::MergeState {
                            main_head: main_head.clone(),
                            conflicts: unresolved.clone(),
                            started_at: if started_at > 0 {
                                started_at
                            } else {
                                chrono::Utc::now().timestamp()
                            },
                        });
                    })?;
                    return Ok(ResolvePrep::Ready {
                        conflicts: unresolved,
                    });
                }
                // 冲突已解决但没提交：补合并提交
                commit_task_worktree(&root_c, &wt, &branch_c, &msg)?;
                if merge_head_exists(&wt) {
                    finalize_worktree_merge(&wt)?;
                }
                taskmeta::update(&root_c, &id_c, |m| m.merge_state = None)?;
                return Ok(ResolvePrep::Done {
                    message: "主分支已并入，无冲突，重新预检即可".to_string(),
                });
            }

            // 工作区还有未提交改动：先落到任务分支
            commit_task_worktree(&root_c, &wt, &branch_c, &msg)?;
            let pre = branch_precheck(&root_c, &branch_c);
            if pre.clean {
                taskmeta::update(&root_c, &id_c, |m| m.merge_state = None)?;
                return Ok(ResolvePrep::Done {
                    message: "无冲突，可直接合并".to_string(),
                });
            }
            let target = pre.target.clone();
            let main_head = rev_parse(&root_c, &target).unwrap_or_default();
            let attempt = worktree_merge_main(&wt, &target);
            if attempt.merged {
                taskmeta::update(&root_c, &id_c, |m| m.merge_state = None)?;
                return Ok(ResolvePrep::Done {
                    message: "主分支已并入，无冲突，重新预检即可".to_string(),
                });
            }
            if attempt.conflicts.is_empty() {
                let _ = abort_worktree_merge(&wt);
                return Err(format!("合并主分支失败：{}", attempt.error));
            }
            let now = chrono::Utc::now().timestamp();
            taskmeta::update(&root_c, &id_c, |m| {
                m.merge_state = Some(taskmeta::MergeState {
                    main_head,
                    conflicts: attempt.conflicts.clone(),
                    started_at: now,
                });
            })?;
            Ok(ResolvePrep::Ready {
                conflicts: attempt.conflicts,
            })
        })
        .await
        .map_err(|e| format!("准备解决冲突失败：{e}"))?
    }
    .await;

    let prep = match prep_res {
        Ok(p) => p,
        Err(e) => {
            state.running.lock().unwrap().remove(&id);
            return Err(e);
        }
    };
    let conflicts = match prep {
        ResolvePrep::Done { message } => {
            state.running.lock().unwrap().remove(&id);
            return Ok(serde_json::json!({ "dispatched": false, "message": message }));
        }
        ResolvePrep::Ready { conflicts } => conflicts,
    };

    let mut prompt = resolve_conflict_prompt(&conflicts);
    // 没有历史会话可续时，新会话要带上任务目标，避免 Agent 不知道要保留什么改动
    if t.session_id.as_deref().map(str::trim).unwrap_or("").is_empty() {
        let goal = t.goal.trim();
        if !goal.is_empty() {
            prompt = format!(
                "任务「{}」的原任务说明：\n{}\n\n{}",
                t.title.trim(),
                goal,
                prompt
            );
        }
    }
    let res = task_dispatch_impl(
        app,
        state.inner(),
        root.clone(),
        id.clone(),
        ask_timeout,
        Some(Some(prompt)),
        None,
        false,
        true,
        None,
    )
    .await;
    // 派发在插入新取消令牌前就失败时，清掉占位令牌
    state.running.lock().unwrap().remove(&id);
    res
}

/// 任务冲突解决进度：已解决 x / y 与剩余未解决文件
#[tauri::command]
async fn task_resolve_state(root: String, id: String) -> Result<serde_json::Value, String> {
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        let meta = taskmeta::get(&root_p, &id);
        let Some(ms) = meta.merge_state else {
            return Ok(serde_json::json!({
                "in_progress": false,
                "conflicts": [],
                "unresolved": [],
                "main_head": "",
            }));
        };
        let unresolved = task::get_task(&root_p, &id)
            .and_then(|t| task_worktree_path(&root_p, &t))
            .map(|wt| unmerged_paths(&wt))
            .unwrap_or_else(|| ms.conflicts.clone());
        Ok(serde_json::json!({
            "in_progress": true,
            "conflicts": ms.conflicts,
            "unresolved": unresolved,
            "main_head": ms.main_head,
        }))
    })
    .await
    .map_err(|e| format!("读取冲突解决进度失败：{e}"))?
}

/// 放弃解决冲突：停止仍在运行的 Agent，执行 merge --abort 并清空 merge_state
#[tauri::command]
async fn task_abort_resolve(
    state: State<'_, AppState>,
    root: String,
    id: String,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let token = state.running.lock().unwrap().get(&id).cloned();
    if let Some(tok) = token {
        tok.cancel();
        state
            .gate
            .lock()
            .unwrap()
            .deny_key(&format!("task:{id}"), "已放弃解决冲突");
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(200)).await;
            if !state.running.lock().unwrap().contains_key(&id) {
                break;
            }
        }
        if state.running.lock().unwrap().contains_key(&id) {
            return Err("Agent 仍在停止中，请稍后重试".to_string());
        }
    }
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        if let Some(wt) = task_worktree_path(&root_p, &t) {
            if merge_head_exists(&wt) {
                abort_worktree_merge(&wt).map_err(|e| format!("放弃解决冲突失败：{e}"))?;
            }
        }
        taskmeta::update(&root_p, &id, |m| m.merge_state = None)?;
        Ok(serde_json::json!({ "message": "已放弃解决冲突，任务分支已恢复原状" }))
    })
    .await
    .map_err(|e| format!("放弃解决冲突失败：{e}"))?
}

/// 普通分支：在临时 worktree 里合并主分支留下冲突，供手动解决（不碰主工作区）
#[tauri::command]
async fn branch_resolve_open(root: String, branch: String) -> Result<serde_json::Value, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        if !is_git_repo(&root_p) {
            return Err("当前项目不是 Git 仓库".to_string());
        }
        if !branch_exists(&root_p, &branch) {
            return Err(format!("分支不存在：{branch}"));
        }
        if current_branch(&root_p) == branch {
            return Err("不能对当前所在分支打开临时解决 worktree".to_string());
        }
        if let Some(wt) = worktree_of(&root_p, &branch) {
            return Err(format!("分支 {branch} 已有 worktree：{}", wt.display()));
        }
        let pre = branch_precheck(&root_p, &branch);
        if pre.clean {
            return Err("与主分支无冲突，可直接合并".to_string());
        }
        let target = pre.target.clone();
        let dir = resolve_worktree_path(&root_p, &branch);
        if dir.exists() {
            return Err(format!("临时解决目录已存在：{}", dir.display()));
        }
        if let Some(p) = dir.parent() {
            std::fs::create_dir_all(p).map_err(|e| format!("创建临时解决目录失败：{e}"))?;
        }
        let dir_s = dir.to_string_lossy().to_string();
        worktree_add(&root_p, &dir, &branch)?;
        let attempt = worktree_merge_main(&dir, &target);
        if attempt.merged {
            return Ok(serde_json::json!({ "path": dir_s, "conflicts": [] }));
        }
        if attempt.conflicts.is_empty() {
            let _ = abort_worktree_merge(&dir);
            let _ = worktree_remove_force(&root_p, &dir);
            return Err(format!("合并主分支失败：{}", attempt.error));
        }
        Ok(serde_json::json!({
            "path": dir_s,
            "conflicts": attempt.conflicts,
        }))
    })
    .await
    .map_err(|e| format!("打开临时解决 worktree 失败：{e}"))?
}

/// 分支的冲突解决进度（实时读 worktree 的未解决路径）
#[tauri::command]
async fn branch_resolve_state(root: String, branch: String) -> Result<serde_json::Value, String> {
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        let Some(wt) = worktree_of(&root_p, &branch) else {
            return Ok(serde_json::json!({
                "in_progress": false,
                "path": "",
                "conflicts": [],
                "unresolved": [],
                "main_head": "",
            }));
        };
        let in_progress = merge_head_exists(&wt) || has_unmerged_conflicts(&wt);
        let unresolved = unmerged_paths(&wt);
        Ok(serde_json::json!({
            "in_progress": in_progress,
            "path": wt.to_string_lossy().to_string(),
            "conflicts": unresolved,
            "unresolved": unresolved,
            "main_head": "",
        }))
    })
    .await
    .map_err(|e| format!("读取冲突解决进度失败：{e}"))?
}

/// 关闭普通分支的临时解决 worktree：先放弃合并，再移除临时 worktree（不碰任务 worktree）
#[tauri::command]
async fn branch_resolve_close(root: String, branch: String) -> Result<serde_json::Value, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        let wt = worktree_of(&root_p, &branch).ok_or_else(|| "该分支没有 worktree".to_string())?;
        let resolve_root = isolation_root(&root_p).join("_resolve");
        let wt_cmp = wt.canonicalize().unwrap_or_else(|_| wt.clone());
        let res_cmp = resolve_root
            .canonicalize()
            .unwrap_or_else(|_| resolve_root.clone());
        if !wt_cmp.starts_with(&res_cmp) {
            return Err(format!(
                "分支 {branch} 的 worktree 不是临时解决目录，拒绝关闭：{}",
                wt.display()
            ));
        }
        if merge_head_exists(&wt) {
            abort_worktree_merge(&wt).map_err(|e| format!("放弃解决冲突失败：{e}"))?;
        }
        worktree_remove_force(&root_p, &wt)?;
        Ok(serde_json::json!({
            "message": format!("已关闭临时解决 worktree：{}", wt.display()),
        }))
    })
    .await
    .map_err(|e| format!("关闭临时解决 worktree 失败：{e}"))?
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
    let emit_root = root_out.clone();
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
            let _ = taskmeta::update(&root_p, &task.id, |meta| meta.merge_state = None);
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
    if let Some(task) = &res.task {
        emit_task_changed(&app, &emit_root, "task_terminated", Some(&task.id));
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
    let _ = gitmaint::cleanup_terminal_task_worktree(&root_p, &saved);
    let saved = task::get_task(&root_p, &saved.id).unwrap_or(saved);
    notify_cascaded(&app, &root_p, &cascaded);
    if let Some(tb) = taskbar_center(&app) {
        tb.confirm_remove(&app, &saved.id);
        for c in &cascaded {
            tb.confirm_remove(&app, &c.id);
        }
    }
    emit_task_changed(&app, &root_p, "task_completed", Some(&saved.id));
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

#[tauri::command]
async fn repo_refs(root: String) -> Result<serde_json::Value, String> {
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        Ok(serde_json::json!(gitops::repo_refs(&root_p)?))
    })
    .await
    .map_err(|e| format!("读取分支引用失败：{e}"))?
}

#[tauri::command]
async fn repo_state(root: String) -> Result<serde_json::Value, String> {
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        Ok(serde_json::json!(gitops::repo_state(&root_p)?))
    })
    .await
    .map_err(|e| format!("读取工作区状态失败：{e}"))?
}

#[tauri::command]
async fn commit_graph(
    root: String,
    rev_range: Option<String>,
    limit: Option<usize>,
) -> Result<serde_json::Value, String> {
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        let commits = gitops::commit_graph(
            &root_p,
            rev_range.as_deref().unwrap_or("HEAD"),
            limit.unwrap_or(80),
        )?;
        Ok(serde_json::json!(commits))
    })
    .await
    .map_err(|e| format!("读取提交图失败：{e}"))?
}

#[tauri::command]
async fn commit_detail(
    root: String,
    hash: String,
    file: Option<String>,
) -> Result<serde_json::Value, String> {
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        let detail = gitops::commit_detail(&root_p, &hash, file.as_deref())?;
        Ok(serde_json::json!(detail))
    })
    .await
    .map_err(|e| format!("读取提交详情失败：{e}"))?
}

#[tauri::command]
async fn file_diff(root: String, path: String, staged: Option<bool>) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::file_diff(&root_p, &path, staged.unwrap_or(false))
    })
    .await
    .map_err(|e| format!("读取文件差异失败：{e}"))?
}

#[tauri::command]
async fn stage_paths(root: String, paths: Vec<String>) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::stage_paths(&root_p, &paths)
    })
    .await
    .map_err(|e| format!("暂存失败：{e}"))?
}

#[tauri::command]
async fn unstage_paths(root: String, paths: Vec<String>) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::unstage_paths(&root_p, &paths)
    })
    .await
    .map_err(|e| format!("取消暂存失败：{e}"))?
}

#[tauri::command]
async fn discard_paths(root: String, paths: Vec<String>) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::discard_paths(&root_p, &paths)
    })
    .await
    .map_err(|e| format!("丢弃更改失败：{e}"))?
}

#[tauri::command]
async fn commit_staged(root: String, message: String) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::commit_staged(&root_p, &message)
    })
    .await
    .map_err(|e| format!("提交失败：{e}"))?
}

#[tauri::command]
async fn stash_push(root: String, message: Option<String>) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::stash_push(&root_p, message.as_deref())
    })
    .await
    .map_err(|e| format!("Stash 失败：{e}"))?
}

#[tauri::command]
async fn stash_pop(root: String, r#ref: Option<String>) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::stash_pop(&root_p, r#ref.as_deref())
    })
    .await
    .map_err(|e| format!("恢复 Stash 失败：{e}"))?
}

#[tauri::command]
async fn stash_drop(root: String, r#ref: Option<String>) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::stash_drop(&root_p, r#ref.as_deref())
    })
    .await
    .map_err(|e| format!("删除 Stash 失败：{e}"))?
}

#[tauri::command]
async fn tag_create(root: String, name: String, target: Option<String>) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::tag_create(&root_p, &name, target.as_deref().unwrap_or("HEAD"))
    })
    .await
    .map_err(|e| format!("创建标签失败：{e}"))?
}

#[tauri::command]
async fn tag_delete(root: String, name: String) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::tag_delete(&root_p, &name)
    })
    .await
    .map_err(|e| format!("删除标签失败：{e}"))?
}

#[tauri::command]
async fn branch_create(
    root: String,
    name: String,
    start: Option<String>,
    checkout: Option<bool>,
) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::branch_create(
            &root_p,
            &name,
            start.as_deref(),
            checkout.unwrap_or(false),
        )
    })
    .await
    .map_err(|e| format!("创建分支失败：{e}"))?
}

#[tauri::command]
async fn branch_switch(root: String, name: String) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::branch_switch(&root_p, &name)
    })
    .await
    .map_err(|e| format!("切换分支失败：{e}"))?
}

#[tauri::command]
async fn branch_rename(root: String, old_name: String, new_name: String) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::branch_rename(&root_p, &old_name, &new_name)
    })
    .await
    .map_err(|e| format!("重命名分支失败：{e}"))?
}

#[tauri::command]
async fn git_fetch(root: String, remote: Option<String>) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::git_fetch(&root_p, remote.as_deref())
    })
    .await
    .map_err(|e| format!("获取远端更新失败：{e}"))?
}

#[tauri::command]
async fn git_pull(root: String) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::git_pull(&root_p)
    })
    .await
    .map_err(|e| format!("拉取失败：{e}"))?
}

#[tauri::command]
async fn git_push(
    root: String,
    branch: Option<String>,
    set_upstream: Option<bool>,
) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::git_push(
            &root_p,
            branch.as_deref(),
            set_upstream.unwrap_or(false),
        )
    })
    .await
    .map_err(|e| format!("推送失败：{e}"))?
}

#[tauri::command]
async fn cherry_pick(root: String, hash: String) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::cherry_pick(&root_p, &hash)
    })
    .await
    .map_err(|e| format!("Cherry-pick 失败：{e}"))?
}

#[tauri::command]
async fn revert(root: String, hash: String) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::revert(&root_p, &hash)
    })
    .await
    .map_err(|e| format!("Revert 失败：{e}"))?
}

#[tauri::command]
async fn git_reset(
    root: String,
    hash: String,
    mode: Option<String>,
) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::git_reset(&root_p, &hash, mode.as_deref().unwrap_or("mixed"))
    })
    .await
    .map_err(|e| format!("Reset 失败：{e}"))?
}

// ---------------- 知识 ----------------

/// 共享 MCP / Skill 列表：默认返回启动时后台探测的缓存，force = true 时重新扫描本机所有 Agent 平台
#[tauri::command]
async fn integrations_shared(
    state: State<'_, AppState>,
    force: Option<bool>,
) -> Result<integrations::SharedIntegrations, String> {
    if !force.unwrap_or(false) {
        if let Ok(guard) = state.integrations.lock() {
            if let Some(hit) = guard.clone() {
                return Ok(hit);
            }
        }
    }
    let scanned = tauri::async_runtime::spawn_blocking(integrations::detect_shared)
        .await
        .map_err(|e| format!("探测本机 Agent 平台失败：{e}"))?;
    if let Ok(mut guard) = state.integrations.lock() {
        *guard = Some(scanned.clone());
    }
    Ok(scanned)
}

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
    app: AppHandle,
    root: String,
    id: String,
    kind: Option<String>,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let emit_root = root_p.clone();
    let emit_id = id.clone();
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
    let sector_id = t
        .sectors
        .first()
        .cloned()
        .or_else(|| t.sector.clone())
        .filter(|s| !s.trim().is_empty());
    knowledge::confirm_from_task_sector(&root_p, &t.id, &cand.text, &kind, sector_id)?;
    let saved = task::update_task(&root_p, &id, |cur| {
        cur.knowledge_candidate = None;
    })?
    .ok_or_else(|| format!("任务不存在或已被删除：{id}"))?;
    emit_task_changed(&app, &emit_root, "task_updated", Some(&emit_id));
    Ok(taskmeta::enrich_task(&root_p, &saved))
}

/// 在任务内忽略知识候选
#[tauri::command]
fn task_knowledge_dismiss(
    app: AppHandle,
    root: String,
    id: String,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let emit_root = root_p.clone();
    let emit_id = id.clone();
    let saved = task::update_task(&root_p, &id, |cur| {
        cur.knowledge_candidate = None;
    })?
    .ok_or_else(|| format!("任务不存在或已被删除：{id}"))?;
    emit_task_changed(&app, &emit_root, "task_updated", Some(&emit_id));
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
        .manage(AppState::default())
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
            list_agents,
            agent_models,
            last_check,
            run_check,
            cli_status,
            cli_override_save,
            cli_reset,
            cli_restart_processes,
            acp_catalog_list,
            acp_custom_save,
            acp_custom_delete,
            pick_cli_file,
            run_task,
            answer_permission,
            answer_elicitation,
            answer_scope_request,
            audit_sessions,
            audit_events,
            audit_stats,
            projects_list,
            project_open,
            project_forget,
            sector_config_get,
            sector_config_save,
            map_export,
            pick_project_folder,
            tasks_list,
            task_upsert,
            task_acceptance_generate,
            task_delete,
            task_archive,
            task_archive_finished,
            task_delete_many,
            task_recover_orphans,
            task_cancel,
            task_interject,
            task_connection_status,
            task_check_connection,
            task_resume,
            task_redispatch,
            gate_config_get,
            gate_config_generate,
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
            branch_merge_plan,
            task_resolve_conflict,
            task_resolve_state,
            task_abort_resolve,
            branch_resolve_open,
            branch_resolve_state,
            branch_resolve_close,
            branch_delete_run,
            branch_mark_complete,
            repo_refs,
            repo_state,
            commit_graph,
            commit_detail,
            file_diff,
            stage_paths,
            unstage_paths,
            discard_paths,
            commit_staged,
            stash_push,
            stash_pop,
            stash_drop,
            tag_create,
            tag_delete,
            branch_create,
            branch_switch,
            branch_rename,
            git_fetch,
            git_pull,
            git_push,
            cherry_pick,
            revert,
            git_reset,
            integrations_shared,
            contract_list,
            contract_generate,
            contract_save,
            contract_approve,
            contract_delete,
            contract_verify,
            contract_verify_get,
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
