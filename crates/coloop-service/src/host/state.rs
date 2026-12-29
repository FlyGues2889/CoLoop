use crate::protocol::HostEvent;
use crate::server::ServerHandle;
use crate::session;
use chrono::Utc;
use coloop_core::runner::{AskAnswer, ElicitationAnswer};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use tokio::sync::{broadcast, oneshot};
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

pub(crate) struct PendingPerm {
    pub(crate) tx: oneshot::Sender<AskAnswer>,
    /// 会话标识：任务 id 或工作区路径
    pub(crate) key: String,
}

/// 挂起的「申请额外修改范围」请求（由 AI 通过内置 MCP 工具发起，等待用户在弹窗中决定）
pub(crate) struct PendingScope {
    pub(crate) tx: mpsc::Sender<bool>,
    /// 会话标识：task:<任务 id>
    pub(crate) key: String,
}

/// 挂起的人工提问（elicitation/create）：等待用户在提问弹窗中提交 / 拒绝 / 取消
pub(crate) struct PendingElicit {
    pub(crate) tx: oneshot::Sender<ElicitationAnswer>,
    /// 会话标识：task:<任务 id>
    pub(crate) key: String,
}

#[derive(Default)]
pub struct PermGate {
    pub(crate) pending: HashMap<String, PendingPerm>,
    pub(crate) scope_pending: HashMap<String, PendingScope>,
    pub(crate) elicit_pending: HashMap<String, PendingElicit>,
    /// 会话级自动放行：key → 审计理由（本会话无限制 / 无人值守模式）
    pub(crate) unlimited: HashMap<String, String>,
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
pub(crate) struct ScopeControlInfo {
    pub(crate) addr: String,
    pub(crate) token: String,
}

pub(crate) static SCOPE_CONTROL: OnceLock<ScopeControlInfo> = OnceLock::new();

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
    pub(crate) inner: Arc<HostInner>,
}

pub(crate) struct HostInner {
    pub(crate) state: AppState,
    pub(crate) events: broadcast::Sender<HostEvent>,
    pub(crate) service_id: String,
    pub(crate) data_dir: PathBuf,
    /// 服务启动后注入的句柄；远程接入命令经它查询 / 重绑监听、配对与设备表。
    pub(crate) server_handle: Arc<Mutex<Option<ServerHandle>>>,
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
