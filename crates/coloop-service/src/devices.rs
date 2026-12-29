//! 已配对设备记录：内存表 + `devices.json` 持久化，只存令牌哈希。

use std::path::PathBuf;

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::config::DeviceInfo;
use crate::crypto::{random_hex, sha256_hex};

/// 持久化的单条设备记录（磁盘格式）。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct DeviceRecord {
    id: String,
    name: String,
    /// 令牌 SHA-256 哈希；磁盘上不落明文令牌。
    token_hash: String,
    created_at: String,
    last_seen_at: String,
    last_ip: String,
}

/// 设备表。
#[derive(Debug, Default)]
pub struct DeviceStore {
    data_dir: PathBuf,
    records: Vec<DeviceRecord>,
}

impl DeviceStore {
    /// 从 `data_dir/devices.json` 加载；文件缺失或损坏时按空表处理。
    pub fn load(data_dir: PathBuf) -> Self {
        let path = data_dir.join("devices.json");
        let records = match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<Vec<DeviceRecord>>(&text) {
                Ok(records) => records,
                Err(err) => {
                    coloop_core::log_warn!("[service] devices.json 解析失败，按空表处理：{err}");
                    Vec::new()
                }
            },
            Err(_) => Vec::new(),
        };
        Self { data_dir, records }
    }

    /// 持久化到磁盘。
    fn persist(&self) -> Result<(), String> {
        if let Some(parent) = self.data_dir.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("创建数据目录失败：{e}"))?;
        }
        std::fs::create_dir_all(&self.data_dir).map_err(|e| format!("创建数据目录失败：{e}"))?;
        let path = self.data_dir.join("devices.json");
        let text = serde_json::to_string_pretty(&self.records)
            .map_err(|e| format!("序列化设备表失败：{e}"))?;
        std::fs::write(&path, text).map_err(|e| format!("写入 devices.json 失败：{e}"))
    }

    /// 登记一台新设备，返回对外信息。
    pub fn add(&mut self, name: &str, token: &str, ip: &str) -> Result<DeviceInfo, String> {
        let now = Utc::now().to_rfc3339();
        let record = DeviceRecord {
            id: random_hex(8),
            name: name.to_string(),
            token_hash: sha256_hex(token),
            created_at: now.clone(),
            last_seen_at: now,
            last_ip: ip.to_string(),
        };
        let info = DeviceInfo {
            id: record.id.clone(),
            name: record.name.clone(),
            created_at: record.created_at.clone(),
            last_seen_at: record.last_seen_at.clone(),
            last_ip: record.last_ip.clone(),
        };
        self.records.push(record);
        self.persist()?;
        Ok(info)
    }

    /// 按明文令牌查找设备（比对哈希）。
    pub fn find_by_token(&self, token: &str) -> Option<DeviceInfo> {
        let hash = sha256_hex(token);
        self.records
            .iter()
            .find(|r| r.token_hash == hash)
            .map(to_info)
    }

    /// 更新最近连接时间与来源 IP。
    pub fn touch(&mut self, id: &str, ip: &str) -> Result<(), String> {
        let now = Utc::now().to_rfc3339();
        let Some(record) = self.records.iter_mut().find(|r| r.id == id) else {
            return Err("设备不存在".to_string());
        };
        record.last_seen_at = now;
        record.last_ip = ip.to_string();
        self.persist()
    }

    /// 列出全部设备（对外信息，不含哈希）。
    pub fn list(&self) -> Vec<DeviceInfo> {
        self.records.iter().map(to_info).collect()
    }

    /// 撤销一台设备；返回是否真的删除了记录。
    pub fn remove(&mut self, id: &str) -> Result<bool, String> {
        let before = self.records.len();
        self.records.retain(|r| r.id != id);
        let removed = self.records.len() != before;
        if removed {
            self.persist()?;
        }
        Ok(removed)
    }
}

fn to_info(record: &DeviceRecord) -> DeviceInfo {
    DeviceInfo {
        id: record.id.clone(),
        name: record.name.clone(),
        created_at: record.created_at.clone(),
        last_seen_at: record.last_seen_at.clone(),
        last_ip: record.last_ip.clone(),
    }
}
