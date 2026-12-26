//! `service.json` 写入：服务启动后落盘，重绑 / 关闭时同步更新端口。

use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde::Serialize;

/// 磁盘上的 `service.json` 结构。
#[derive(Debug, Clone, Serialize)]
struct ServiceFileJson {
    port: u16,
    token: String,
    pid: u32,
    protocol: u32,
    #[serde(rename = "startedAt")]
    started_at: String,
}

/// 管理 `data_dir/service.json`。
#[derive(Debug, Clone)]
pub struct ServiceFile {
    path: PathBuf,
    started_at: DateTime<Utc>,
}

impl ServiceFile {
    /// 绑定数据目录，记录启动时间（不落盘，待 [`Self::write`]）。
    pub fn new(data_dir: &PathBuf) -> Self {
        Self {
            path: data_dir.join("service.json"),
            started_at: Utc::now(),
        }
    }

    /// 首次写入完整内容。
    pub fn write(&self, port: u16, token: &str) -> Result<(), String> {
        self.ensure_dir()?;
        let body = ServiceFileJson {
            port,
            token: token.to_string(),
            pid: std::process::id(),
            protocol: 1,
            started_at: self.started_at.to_rfc3339(),
        };
        let text = serde_json::to_string_pretty(&body)
            .map_err(|e| format!("序列化 service.json 失败：{e}"))?;
        std::fs::write(&self.path, text)
            .map_err(|e| format!("写入 service.json 失败：{e}"))
    }

    /// 仅更新端口（重绑后调用），其余字段保持不变。
    pub fn update_port(&self, port: u16, token: &str) -> Result<(), String> {
        self.write(port, token)
    }

    fn ensure_dir(&self) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("创建数据目录失败：{e}"))?;
        }
        Ok(())
    }
}
