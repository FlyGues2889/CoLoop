use super::state::{Host, NoticeKind, NoticeOp, PermGate};
use crate::session;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
// ---------- 守卫 ----------

/// 等待确认守卫：挂起请求结束（回答 / 拒绝 / 超时 / 任务取消 / future 丢弃）时
/// 自动从任务栏角标移除该来源，避免「待确认」残留
pub(crate) struct ConfirmGuard {
    pub(crate) host: Host,
    pub(crate) id: String,
}

impl ConfirmGuard {
    pub(crate) fn new(host: &Host, id: &str) -> Self {
        host.notify(NoticeOp::ConfirmAdd, NoticeKind::Confirm, Some(id), "", "");
        Self {
            host: host.clone(),
            id: id.to_string(),
        }
    }
}

impl Drop for ConfirmGuard {
    fn drop(&mut self) {
        self.host.notify(
            NoticeOp::ConfirmRemove,
            NoticeKind::Info,
            Some(&self.id),
            "",
            "",
        );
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
        self.host.notify(
            NoticeOp::RunningRemove,
            NoticeKind::Info,
            Some(&self.id),
            "",
            "",
        );
    }
}

/// 提问等待守卫：无论正常回答、超时、取消还是 future 被丢弃，都清理挂起项并通知前端关闭弹窗
pub(crate) struct ElicitGuard {
    pub(crate) host: Host,
    pub(crate) gate: Arc<Mutex<PermGate>>,
    pub(crate) id: String,
    pub(crate) task_id: Option<String>,
    pub(crate) action: String,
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
