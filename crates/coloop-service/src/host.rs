//! 业务内核 Host：替代旧 Tauri 的 `AppHandle` / `State<AppState>`。
//!
//! - 持有权限门、运行表、连接表、维护记录与集成探测缓存等进程内状态；
//! - 经事件总线向所有已认证 WS 连接广播业务事件（事件名与 payload 与旧 `app.emit` 一致）；
//! - 任务栏 / 系统通知通过名为 `notice` 的事件推给壳，由壳调用原任务栏中心方法。

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::Duration;

use chrono::Utc;
use serde_json::Value;
use tokio::sync::{broadcast, oneshot};

use coloop_core::agent::AgentId;
use coloop_core::audit::AuditStore;
use coloop_core::check::{load_check_record, setup_env, CheckRecord};
use coloop_core::journal;
use coloop_core::policy::Policy;
use coloop_core::runner::{
    AskAnswer, AskHandler, AskPrompt, ElicitationAnswer, ElicitationAnswerKind,
    ElicitationHandler, ElicitationPrompt, EventHandler, RunOutcome, RunRequest,
};
use coloop_core::scope_mcp;
use coloop_core::task::{self, Task};

use crate::protocol::{HostEvent, RpcHost};
use crate::server::ServerHandle;
use crate::session;
use crate::taskmeta;

/// 通知类别：与旧壳 `taskbar::NoticeKind` 一一对应，经字符串在服务与壳之间传递。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeKind {
    Confirm,
    Failed,
    Done,
    Info,
}

impl NoticeKind {
    /// 线上字符串形式。
    pub fn as_str(&self) -> &'static str {
        match self {
            NoticeKind::Confirm => "confirm",
            NoticeKind::Failed => "failed",
            NoticeKind::Done => "done",
            NoticeKind::Info => "info",
        }
    }

    /// 解析线上字符串；未知值按普通信息处理。
    pub fn parse(s: &str) -> Self {
        match s {
            "confirm" => NoticeKind::Confirm,
            "failed" => NoticeKind::Failed,
            "done" => NoticeKind::Done,
            _ => NoticeKind::Info,
        }
    }
}

/// 通知操作（任务栏角标 / 进度增减，或弹 Toast）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeOp {
    ConfirmAdd,
    ConfirmRemove,
    RunningAdd,
    RunningRemove,
    Toast,
}

impl NoticeOp {
    /// 线上字符串形式。
    pub fn as_str(&self) -> &'static str {
        match self {
            NoticeOp::ConfirmAdd => "confirm_add",
            NoticeOp::ConfirmRemove => "confirm_remove",
            NoticeOp::RunningAdd => "running_add",
            NoticeOp::RunningRemove => "running_remove",
            NoticeOp::Toast => "toast",
        }
    }

    /// 解析线上字符串。
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "confirm_add" => NoticeOp::ConfirmAdd,
            "confirm_remove" => NoticeOp::ConfirmRemove,
            "running_add" => NoticeOp::RunningAdd,
            "running_remove" => NoticeOp::RunningRemove,
            "toast" => NoticeOp::Toast,
            _ => return None,
        })
    }
}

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
pub struct PermGate {
    pending: HashMap<String, PendingPerm>,
    scope_pending: HashMap<String, PendingScope>,
    elicit_pending: HashMap<String, PendingElicit>,
    /// 会话级自动放行：key → 审计理由（本会话无限制 / 无人值守模式）
    unlimited: HashMap<String, String>,
}

impl PermGate {
    /// 拒绝某个会话（任务 id / 工作区路径）下所有挂起的权限请求、范围申请与提问，并清掉它的批量放行标记
    pub fn deny_key(&mut self, key: &str, reason: &str) {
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

/// 进程内业务状态（替代旧 `AppState`）。
#[derive(Default)]
pub struct AppState {
    pub gate: Arc<Mutex<PermGate>>,
    /// 正在本进程执行的派发：任务 id → 取消令牌
    pub running: Arc<Mutex<HashMap<String, session::CancelToken>>>,
    /// 正在本进程执行的任务连接状态：任务 id → 连接句柄（刷新检测 / 活动页查看是否重连）
    pub connections: Arc<Mutex<HashMap<String, session::ConnectionHandle>>>,
    /// 本进程已做过一次重型维护（恢复孤立任务、清理 worktree、写快照）的项目根
    pub maintained: Arc<Mutex<HashSet<String>>>,
    /// 启动时后台探测到的各 Agent 平台共享 MCP / Skill 列表
    pub integrations: Arc<Mutex<Option<coloop_core::integrations::SharedIntegrations>>>,
}

impl AppState {
    fn new() -> Self {
        Self {
            gate: Arc::new(Mutex::new(PermGate::default())),
            running: Arc::new(Mutex::new(HashMap::new())),
            connections: Arc::new(Mutex::new(HashMap::new())),
            maintained: Arc::new(Mutex::new(HashSet::new())),
            integrations: Arc::new(Mutex::new(None)),
        }
    }
}

/// 内置 MCP 控制通道（仅监听 127.0.0.1，要求令牌）：MCP 子进程 → 桌面端弹窗审批
struct ScopeControlInfo {
    addr: String,
    token: String,
}

static SCOPE_CONTROL: OnceLock<ScopeControlInfo> = OnceLock::new();

/// 应用关闭中标记：避免重复拦截窗口关闭事件
pub static CLOSING: AtomicBool = AtomicBool::new(false);

/// 无人值守状态文件（.project-os/unattended.json）读写锁
pub static UNATTENDED_LOCK: Mutex<()> = Mutex::new(());

/// 主仓库 Git 写操作串行化：并行任务各自在自己的 worktree 里跑，
/// 但合并 / 提交状态文件 / 删除分支会写主仓库或 .git，必须排队执行。
pub static MAIN_GIT_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// 业务 Host 句柄（内部 Arc 共享，可克隆后放入异步闭包 / 线程）。
#[derive(Clone)]
pub struct Host {
    inner: Arc<HostInner>,
}

struct HostInner {
    state: AppState,
    events: broadcast::Sender<HostEvent>,
    service_id: String,
    data_dir: PathBuf,
    /// 服务启动后注入的句柄；远程接入命令经它查询 / 重绑监听、配对与设备表。
    server_handle: Arc<Mutex<Option<ServerHandle>>>,
}

impl Host {
    /// 构造 Host；`events` 为业务事件广播通道（由服务启动时传入）。
    pub fn new(
        data_dir: PathBuf,
        service_id: String,
        events: broadcast::Sender<HostEvent>,
    ) -> Self {
        Self {
            inner: Arc::new(HostInner {
                state: AppState::new(),
                events,
                service_id,
                data_dir,
                server_handle: Arc::new(Mutex::new(None)),
            }),
        }
    }

    /// 注入服务句柄（服务启动后由壳调用）。
    pub fn set_server_handle(&self, handle: ServerHandle) {
        *self.inner.server_handle.lock().unwrap() = Some(handle);
    }

    /// 读取服务句柄克隆；服务尚未就绪时返回 `None`。
    pub fn server_handle(&self) -> Option<ServerHandle> {
        self.inner.server_handle.lock().unwrap().clone()
    }

    /// 业务状态引用。
    pub fn state(&self) -> &AppState {
        &self.inner.state
    }

    /// 权限门句柄。
    pub fn gate(&self) -> Arc<Mutex<PermGate>> {
        self.inner.state.gate.clone()
    }

    /// 拒绝某个会话（任务 id / 工作区路径）下所有挂起的权限 / 范围 / 提问请求，
    /// 并清掉批量放行标记（等价旧 `gate.deny_key`）。
    pub fn deny_key(&self, key: &str, reason: &str) {
        self.inner.state.gate.lock().unwrap().deny_key(key, reason);
    }

    /// 运行表句柄。
    pub fn running(&self) -> Arc<Mutex<HashMap<String, session::CancelToken>>> {
        self.inner.state.running.clone()
    }

    /// 连接表句柄。
    pub fn connections(&self) -> Arc<Mutex<HashMap<String, session::ConnectionHandle>>> {
        self.inner.state.connections.clone()
    }

    /// 服务 id（与 `GET /v1/identity` 返回的 `serviceId` 一致）。
    pub fn service_id(&self) -> &str {
        &self.inner.service_id
    }

    /// 本机数据目录（`%LOCALAPPDATA%/CoLoop`）。
    pub fn data_dir(&self) -> &Path {
        &self.inner.data_dir
    }

    /// 广播一条业务事件（事件名与 payload 与旧 Tauri `app.emit` 完全一致）。
    pub fn emit(&self, name: &str, payload: Value) {
        let _ = self.inner.events.send(HostEvent {
            name: name.to_string(),
            payload,
        });
    }

    /// 启动进度提示（事件名 `boot-progress`，与旧壳一致）。
    pub fn emit_boot_progress(&self, text: &str) {
        self.emit(
            "boot-progress",
            serde_json::json!({ "text": text, "ts": Utc::now().timestamp_millis() }),
        );
    }

    /// 向壳发任务栏 / 系统通知事件。壳订阅后映射回原任务栏中心方法。
    pub fn notify(
        &self,
        op: NoticeOp,
        kind: NoticeKind,
        tag: Option<&str>,
        title: &str,
        body: &str,
    ) {
        let payload = serde_json::json!({
            "op": op.as_str(),
            "kind": kind.as_str(),
            "tag": tag,
            "title": title,
            "body": body,
        });
        self.emit("notice", payload);
    }

    /// 读取当前事件广播通道（供传输层订阅）。
    pub fn events_sender(&self) -> broadcast::Sender<HostEvent> {
        self.inner.events.clone()
    }
}

// ---------- 事件 / 通知辅助 ----------

/// 通知前端任务数据发生变化，用于即时刷新列表（前端做短防抖合并）
pub fn emit_task_changed(host: &Host, root: &Path, reason: &str, task_id: Option<&str>) {
    host.emit(
        "task-changed",
        serde_json::json!({
            "root": root.to_string_lossy(),
            "reason": reason,
            "taskId": task_id,
            "ts": Utc::now().timestamp_millis(),
        }),
    );
}

/// 发系统通知（失败静默，不阻断主流程）
pub fn taskbar_notify(
    host: &Host,
    kind: NoticeKind,
    tag: Option<&str>,
    title: &str,
    body: &str,
) {
    host.notify(NoticeOp::Toast, kind, tag, title, body);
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

fn settlement_label(state: &str) -> &'static str {
    match state {
        "partial" => "部分完成：有步骤失败",
        "interrupted" => "被中断：有未完成步骤",
        "uncertain" => "结果不明：外部操作可能已生效，需人工确认",
        _ => "已完成收尾",
    }
}

/// 发系统通知（失败静默，不阻断主流程）；正文带结算状态。
pub fn notify_status(host: &Host, root: &Path, t: &Task) {
    let display = taskmeta::display_title_with(t, &taskmeta::get(root, &t.id));
    let settlement = crate::settlement::derive(root, t);
    let settlement_body = settlement.as_ref().and_then(|s| {
        if s.state == "complete" {
            None
        } else {
            Some(settlement_label(&s.state).to_string())
        }
    });
    let base = status_notice(&t.status, &display, t.last_error.as_deref());
    let Some((title, mut body)) = base else {
        return;
    };
    if let Some(st) = settlement_body {
        // 取消只停调度、不撤销已发生动作；结果不明的步骤需人工确认后再决定是否重试
        body = format!("{body}（{st}）");
    }
    let kind = match t.status.as_str() {
        "awaiting_approval" => NoticeKind::Confirm,
        "failed" => NoticeKind::Failed,
        _ => NoticeKind::Done,
    };
    let short: String = body.chars().take(180).collect();
    taskbar_notify(host, kind, Some(&t.id), &title, &short);
}

/// 被引用并随本任务一并完成的任务：发系统通知
pub fn notify_cascaded(host: &Host, root: &Path, tasks: &[Task]) {
    let meta = taskmeta::load_all(root);
    for t in tasks {
        let m = meta.get(&t.id).cloned().unwrap_or_default();
        let body = format!("「{}」已随关联任务完成", taskmeta::display_title_with(t, &m));
        let short: String = body.chars().take(180).collect();
        taskbar_notify(
            host,
            NoticeKind::Done,
            Some(&t.id),
            "CoLoop · 关联任务完成",
            &short,
        );
    }
}

// ---------- 路径 / 自检辅助 ----------

/// 把根路径规范化为干净形式（去掉 Windows `\\?\` 前缀）
pub fn clean_dir(root: &str) -> PathBuf {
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
pub fn check_record_expired(rec: &CheckRecord) -> bool {
    match chrono::DateTime::parse_from_rfc3339(&rec.ts) {
        Ok(ts) => {
            let age = (Utc::now() - ts.with_timezone(&Utc)).num_seconds();
            age > CHECK_TTL_SECS
        }
        Err(_) => true,
    }
}

/// 派发硬门禁：自检未通过、从未自检或自检已过期一律拒绝
pub fn ensure_agent_ready(id: &AgentId) -> Result<(), String> {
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
pub fn workbuddy_guard(id: &AgentId, ws: &Path) -> Result<(), String> {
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

// ---------- 无人值守状态文件 ----------

fn unattended_path(root: &Path) -> PathBuf {
    root.join(".project-os").join("unattended.json")
}

pub fn load_unattended(root: &Path) -> Vec<String> {
    std::fs::read_to_string(unattended_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<String>>(&t).ok())
        .unwrap_or_default()
}

pub fn save_unattended(root: &Path, ids: &[String]) -> Result<(), String> {
    let p = unattended_path(root);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建 .project-os 失败：{e}"))?;
    }
    let text = serde_json::to_string_pretty(ids).map_err(|e| format!("序列化无人值守状态失败：{e}"))?;
    std::fs::write(&p, text).map_err(|e| format!("写入无人值守状态失败：{e}"))
}

pub fn clear_unattended(root: &Path, id: &str) {
    let _guard = UNATTENDED_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut ids = load_unattended(root);
    if ids.iter().any(|x| x == id) {
        ids.retain(|x| x != id);
        let _ = save_unattended(root, &ids);
    }
}

// ---------- 守卫 ----------

/// 等待确认守卫：挂起请求结束（回答 / 拒绝 / 超时 / 任务取消 / future 丢弃）时
/// 自动从任务栏角标移除该来源，避免「待确认」残留
struct ConfirmGuard {
    host: Host,
    id: String,
}

impl ConfirmGuard {
    fn new(host: &Host, id: &str) -> Self {
        host.notify(NoticeOp::ConfirmAdd, NoticeKind::Confirm, Some(id), "", "");
        Self {
            host: host.clone(),
            id: id.to_string(),
        }
    }
}

impl Drop for ConfirmGuard {
    fn drop(&mut self) {
        self.host
            .notify(NoticeOp::ConfirmRemove, NoticeKind::Info, Some(&self.id), "", "");
    }
}

/// 任务执行槽位守卫：任务收尾（含提前失败返回）时自动从运行表 / 连接表移除，
/// 避免提前写入 running 状态后残留「本进程执行中」标记
pub struct RunningGuard {
    host: Host,
    running: Arc<Mutex<HashMap<String, session::CancelToken>>>,
    connections: Arc<Mutex<HashMap<String, session::ConnectionHandle>>>,
    id: String,
}

impl RunningGuard {
    pub fn new(
        host: Host,
        running: Arc<Mutex<HashMap<String, session::CancelToken>>>,
        connections: Arc<Mutex<HashMap<String, session::ConnectionHandle>>>,
        id: String,
    ) -> Self {
        Self {
            host,
            running,
            connections,
            id,
        }
    }
}

impl Drop for RunningGuard {
    fn drop(&mut self) {
        self.running.lock().unwrap().remove(&self.id);
        self.connections.lock().unwrap().remove(&self.id);
        self.host
            .notify(NoticeOp::RunningRemove, NoticeKind::Info, Some(&self.id), "", "");
    }
}

/// 提问等待守卫：无论正常回答、超时、取消还是 future 被丢弃，都清理挂起项并通知前端关闭弹窗
struct ElicitGuard {
    host: Host,
    gate: Arc<Mutex<PermGate>>,
    id: String,
    task_id: Option<String>,
    action: String,
}

impl Drop for ElicitGuard {
    fn drop(&mut self) {
        self.gate.lock().unwrap().elicit_pending.remove(&self.id);
        self.host.emit(
            "elicitation-resolved",
            serde_json::json!({
                "id": self.id,
                "taskId": self.task_id,
                "action": self.action,
            }),
        );
    }
}

// ---------- 权限 / 提问回调 ----------

fn make_ask_handler(
    host: Host,
    gate: Arc<Mutex<PermGate>>,
    task_id: Option<String>,
    key: String,
) -> AskHandler {
    Arc::new(move |p: AskPrompt| {
        let host = host.clone();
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
                Utc::now()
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
            let _confirm_guard = ConfirmGuard::new(&host, &req_id);
            taskbar_notify(
                &host,
                NoticeKind::Confirm,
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
            host.emit("permission-request", payload);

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

/// 结构化提问处理回调：无论只读询问任务还是无人值守模式，都挂起等待人工回答，绝不自动代答。
/// 超时自动 cancel（不自动 accept），任务取消时立即 cancel。
fn make_elicitation_handler(
    host: Host,
    gate: Arc<Mutex<PermGate>>,
    task_id: Option<String>,
    key: String,
    cancel: Option<session::CancelToken>,
) -> ElicitationHandler {
    Arc::new(move |p: ElicitationPrompt| {
        let host = host.clone();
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
            let _confirm_guard = ConfirmGuard::new(&host, &req_id);
            taskbar_notify(
                &host,
                NoticeKind::Confirm,
                Some(&req_id),
                "CoLoop · 提问待回答",
                &short,
            );
            let mut payload =
                serde_json::to_value(&p).unwrap_or_else(|_| serde_json::json!({}));
            if let Some(obj) = payload.as_object_mut() {
                obj.insert("taskId".to_string(), serde_json::json!(task_id));
            }
            host.emit("elicitation-request", payload);

            let mut guard = ElicitGuard {
                host: host.clone(),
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
pub async fn dispatch_to_agent(
    host: Host,
    gate: Arc<Mutex<PermGate>>,
    key: String,
    unattended: bool,
    permission_preset: coloop_core::policy::PermissionPreset,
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

    let managed = coloop_core::gitops::isolation_dir(Some(policy_root), "_managed");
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
        make_ask_handler(host.clone(), gate.clone(), task_id.clone(), key.clone())
    };
    // 结构化提问：只读询问 / 无人值守同样等待人工回答，不自动代答
    let elicitation_handler: ElicitationHandler = make_elicitation_handler(
        host.clone(),
        gate.clone(),
        task_id.clone(),
        key.clone(),
        cancel.clone(),
    );

    // 执行过程实时推给前端：工具调用 / 思考 / 回复 / 用量 / 权限裁决
    let on_event: Option<EventHandler> = task_id.clone().map(|tid| {
        let host_ev = host.clone();
        Arc::new(move |sid: &str, kind: &str, payload: &str| {
            host_ev.emit(
                "task-event",
                serde_json::json!({
                    "taskId": tid,
                    "sessionId": sid,
                    "kind": kind,
                    "payload": payload,
                    "ts": Utc::now().to_rfc3339(),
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
        coloop_core::integrations::session_mcp_servers(policy_root)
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
            mode: coloop_core::runner::PermissionMode::Interactive {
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

// ---------- 回答挂起请求 ----------

/// 只读询问任务（旧 `run_task` 命令）：在指定工作区派发一次受限会话，返回会话结果。
pub async fn run_task(
    host: &Host,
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

    let gate = host.gate();
    let timeout = coloop_core::memory::resolve_ask_timeout(&ws, ask_timeout);
    let key = format!("ws:{}", ws.display());
    let outcome = dispatch_to_agent(
        host.clone(),
        gate,
        key,
        false,
        coloop_core::policy::PermissionPreset::Supervised,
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

/// 回答人工提问：返回是否成功投递；已回答 / 已超时 / 已取消时安全返回 false，不重复作答
pub fn answer_elicitation(
    host: &Host,
    id: String,
    action: String,
    content: Option<Value>,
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
    let Some(entry) = host.gate().lock().unwrap().elicit_pending.remove(&id) else {
        return false;
    };
    let ans = match kind {
        ElicitationAnswerKind::Accept => ElicitationAnswer::accept(accept_content),
        ElicitationAnswerKind::Decline => ElicitationAnswer::decline("用户无法回答"),
        ElicitationAnswerKind::Cancel => ElicitationAnswer::cancel("用户取消请求"),
    };
    entry.tx.send(ans).is_ok()
}

pub fn answer_scope_request(host: &Host, id: String, allow: bool) -> bool {
    let entry = host.gate().lock().unwrap().scope_pending.remove(&id);
    match entry {
        Some(e) => e.tx.send(allow).is_ok(),
        None => false,
    }
}

pub fn answer_permission(
    host: &Host,
    id: String,
    allow: bool,
    remember: Option<bool>,
) -> bool {
    let gate_arc = host.gate();
    let mut gate = gate_arc.lock().unwrap();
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

// ---------- 内置 MCP 控制通道 ----------

fn scope_control_reply(approved: bool, message: impl Into<String>, scopes: &[String]) -> Value {
    serde_json::json!({
        "approved": approved,
        "message": message.into(),
        "scopes": scopes,
    })
}

/// 启动内置 MCP 控制通道：AI 申请额外修改范围 / 委派子任务时经由本机回环通道回调桌面端弹窗审批。
pub fn start_scope_control(host: &Host) -> Result<(), String> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| format!("绑定控制通道失败：{e}"))?;
    let addr = listener
        .local_addr()
        .map_err(|e| format!("读取控制通道地址失败：{e}"))?
        .to_string();
    let token = format!(
        "{:016x}{:08x}",
        Utc::now().timestamp_nanos_opt().unwrap_or_default() as u64,
        std::process::id()
    );
    SCOPE_CONTROL
        .set(ScopeControlInfo {
            addr: addr.clone(),
            token: token.clone(),
        })
        .ok();
    let host = host.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { break };
            let host = host.clone();
            let token = token.clone();
            std::thread::spawn(move || {
                handle_scope_control_conn(stream, &host, &token);
            });
        }
    });
    Ok(())
}

fn handle_scope_control_conn(mut stream: TcpStream, host: &Host, token: &str) {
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
            scope_mcp::ScopeControlRequest::Scope(s) => handle_scope_request(host, s),
            scope_mcp::ScopeControlRequest::Delegate(d) => handle_delegate_request(host, d),
        },
        Ok(_) => scope_control_reply(false, "控制令牌无效", &[]),
        Err(e) => scope_control_reply(false, format!("请求格式错误：{e}"), &[]),
    };
    let mut out = serde_json::to_string(&reply).unwrap_or_default();
    out.push('\n');
    let _ = stream.write_all(out.as_bytes());
    let _ = stream.flush();
}

fn handle_scope_request(host: &Host, req: &scope_mcp::ScopeRequest) -> Value {
    let root = clean_dir(&req.project_root);
    if req.task_id.trim().is_empty() {
        return scope_control_reply(false, "缺少任务标识，无法申请额外修改范围", &[]);
    }
    let Some(task) = task::get_task(&root, &req.task_id) else {
        return scope_control_reply(false, "任务不存在或已被删除", &[]);
    };
    let Some(cancel) = host.running().lock().unwrap().get(&req.task_id).cloned() else {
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
        coloop_core::memory::load_memory(&root).default_permission_preset.as_deref(),
        load_unattended(&root).iter().any(|x| x == &req.task_id),
    )
    .0
        == taskmeta::PRESET_FULL;
    if let Some(reason) = host.gate().lock().unwrap().unlimited.get(&key).cloned() {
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
        Utc::now().timestamp_nanos_opt().unwrap_or_default()
    );
    let (tx, rx) = mpsc::channel::<bool>();
    host.gate().lock().unwrap().scope_pending.insert(
        req_id.clone(),
        PendingScope {
            tx,
            key: key.clone(),
        },
    );

    let reason = req.reason.trim().to_string();
    let conn = host.connections().lock().unwrap().get(&req.task_id).cloned();
    if let Some(c) = &conn {
        c.begin_wait_input();
    }
    let path_text = needed.join("、");
    let short: String = format!("{path_text}（{}）", if reason.is_empty() { "未说明原因" } else { &reason })
        .chars()
        .take(180)
        .collect();
    let _confirm_guard = ConfirmGuard::new(host, &req_id);
    taskbar_notify(
        host,
        NoticeKind::Confirm,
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
    host.emit("scope-request", payload);

    let decision = scope_mcp::await_scope_decision(&rx, Duration::from_secs(timeout_secs));
    if let Some(c) = &conn {
        c.end_wait_input();
    }
    host.gate().lock().unwrap().scope_pending.remove(&req_id);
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

fn handle_delegate_request(host: &Host, req: &scope_mcp::DelegateControlRequest) -> Value {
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
            emit_task_changed(host, &root, journal::EV_TASK_DELEGATED, Some(&child.id));
            let display = taskmeta::display_title(&child);
            taskbar_notify(
                host,
                NoticeKind::Done,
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
/// 不接触 Host，便于单测。
pub fn delegate_create(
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
            let contract = coloop_core::contract::get(root, cid)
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

/// 自检工作区隔离目录（派发 / 询问任务之外的探测复用）。
pub fn isolation_dir(workspace: Option<&Path>, name: &str) -> PathBuf {
    coloop_core::gitops::isolation_dir(workspace, name)
}

impl RpcHost for Host {
    fn dispatch(
        &self,
        method: &str,
        params: Value,
        _role: crate::protocol::Role,
    ) -> Result<Value, crate::protocol::RpcError> {
        crate::routes::dispatch(self, method, params)
    }

    fn subscribe(&self) -> broadcast::Receiver<HostEvent> {
        self.inner.events.subscribe()
    }

    fn local_only(&self, method: &str) -> bool {
        crate::routes::local_only(method)
    }
}
