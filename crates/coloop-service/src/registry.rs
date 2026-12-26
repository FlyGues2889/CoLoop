//! 活动连接登记表：按设备索引，便于撤销设备时踢下线。

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use tokio::sync::Notify;

/// 一条活动连接记录。
#[derive(Clone, Debug)]
pub(crate) struct ConnEntry {
    /// 通知后会话任务应当关闭 WebSocket。
    pub close: Arc<Notify>,
    /// 关联的设备 id（local 连接为 `None`）。
    pub device_id: Option<String>,
}

/// 活动连接注册表。
#[derive(Debug, Default)]
pub(crate) struct ConnRegistry {
    conns: RwLock<HashMap<u64, ConnEntry>>,
    by_device: RwLock<HashMap<String, Vec<u64>>>,
    next_id: AtomicU64,
}

impl ConnRegistry {
    /// 登记一条连接，返回连接 id。
    pub fn register(&self, device_id: Option<String>, close: Arc<Notify>) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let entry = ConnEntry { close, device_id: device_id.clone() };
        self.conns.write().unwrap().insert(id, entry);
        if let Some(device_id) = device_id {
            self.by_device
                .write()
                .unwrap()
                .entry(device_id)
                .or_default()
                .push(id);
        }
        id
    }

    /// 移除一条连接（正常断开或被踢后调用）。
    pub fn unregister(&self, id: u64) {
        let entry = self.conns.write().unwrap().remove(&id);
        if let Some(entry) = entry {
            if let Some(device_id) = entry.device_id {
                let mut by_device = self.by_device.write().unwrap();
                if let Some(list) = by_device.get_mut(&device_id) {
                    list.retain(|c| *c != id);
                    if list.is_empty() {
                        by_device.remove(&device_id);
                    }
                }
            }
        }
    }

    /// 踢掉某台设备的全部活动连接，返回需要通知的关闭句柄。
    pub fn kick_device(&self, device_id: &str) -> Vec<Arc<Notify>> {
        let ids: Vec<u64> = self
            .by_device
            .read()
            .unwrap()
            .get(device_id)
            .cloned()
            .unwrap_or_default();
        let mut handles = Vec::new();
        let mut conns = self.conns.write().unwrap();
        for id in ids {
            if let Some(entry) = conns.remove(&id) {
                handles.push(entry.close);
            }
        }
        self.by_device.write().unwrap().remove(device_id);
        handles
    }
}
