use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
pub const CANCEL_GRACE_SECS: u64 = 10;
/// 跨出板块限制的请求在 `AskPrompt.danger_reason` 里带此前缀，
/// 由 Tauri 外壳识别后让前端弹出跨板块权限确认。
pub const SECTOR_REQUEST_PREFIX: &str = "跨出板块限制：";

#[derive(Default)]
struct CancelInner {
    flag: AtomicBool,
    notify: tokio::sync::Notify,
    /// 执行中插话：等待注入当前会话的补充指令（按发送顺序）
    interjects: Mutex<VecDeque<String>>,
    interject_seq: AtomicU64,
    interject_notify: tokio::sync::Notify,
    /// 当前任务允许访问的路径范围（含运行中经用户批准追加的额外范围）
    scopes: Mutex<Vec<String>>,
}

/// 取消令牌：同一任务在运行期间持有，`cancel()` 可重复调用；
/// `interject()` 用于执行中插话——取消当前回合，并让会话在同一上下文里继续处理补充指令；
/// `add_scopes()` 用于运行中批准额外修改范围，后续权限裁决立即生效。
#[derive(Clone, Default)]
pub struct CancelToken {
    inner: Arc<CancelInner>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_scopes(scopes: Vec<String>) -> Self {
        let t = Self::default();
        *t.inner.scopes.lock().unwrap() = scopes;
        t
    }

    pub fn scopes(&self) -> Vec<String> {
        self.inner.scopes.lock().unwrap().clone()
    }

    /// 追加允许范围（去重、忽略大小写），返回追加后的完整范围
    pub fn add_scopes(&self, paths: &[String]) -> Vec<String> {
        let mut g = self.inner.scopes.lock().unwrap();
        for p in paths {
            let p = p.trim();
            if !p.is_empty() && !g.iter().any(|x| x.eq_ignore_ascii_case(p)) {
                g.push(p.to_string());
            }
        }
        g.clone()
    }

    pub fn cancel(&self) {
        self.inner.flag.store(true, Ordering::SeqCst);
        self.inner.notify.notify_waiters();
    }

    pub fn is_cancelled(&self) -> bool {
        self.inner.flag.load(Ordering::SeqCst)
    }

    pub async fn cancelled(&self) {
        if self.is_cancelled() {
            return;
        }
        let notified = self.inner.notify.notified();
        tokio::pin!(notified);
        // 先登记 waiter 再复查标志，避免 cancel() 恰好落在检查与等待之间
        notified.as_mut().enable();
        if self.is_cancelled() {
            return;
        }
        notified.await;
    }

    /// 任务执行中插话：排队补充指令并唤醒会话执行器（已取消的任务不再接收插话）
    pub fn interject(&self, text: String) {
        if self.is_cancelled() {
            return;
        }
        let text = text.trim().to_string();
        if text.is_empty() {
            return;
        }
        self.inner.interjects.lock().unwrap().push_back(text);
        self.inner.interject_seq.fetch_add(1, Ordering::SeqCst);
        self.inner.interject_notify.notify_waiters();
    }

    pub(crate) fn take_interjects(&self) -> Vec<String> {
        let mut q = self.inner.interjects.lock().unwrap();
        q.drain(..).collect()
    }

    pub(crate) fn has_interject(&self) -> bool {
        !self.inner.interjects.lock().unwrap().is_empty()
    }

    pub(crate) fn interject_seq(&self) -> u64 {
        self.inner.interject_seq.load(Ordering::SeqCst)
    }

    /// 等待下一次插话入队（`seen` 为已处理过的序号，避免漏掉登记 waiter 之前的通知）
    pub(crate) async fn interject_after(&self, seen: &mut u64) {
        loop {
            let notified = self.inner.interject_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let cur = self.inner.interject_seq.load(Ordering::SeqCst);
            if cur != *seen {
                *seen = cur;
                return;
            }
            notified.await;
        }
    }
}

pub(crate) async fn wait_cancelled(tok: Option<&CancelToken>) {
    match tok {
        Some(t) => t.cancelled().await,
        None => std::future::pending::<()>().await,
    }
}
