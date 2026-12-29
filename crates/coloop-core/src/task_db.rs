//! 任务与任务元数据的共享 SQLite 存储（`.project-os/coloop.db`，WAL）。
//!
//! 同库两张业务表：
//! - `tasks`：任务主表（coloop-core 持有），整任务序列化为 JSON 存 `data` 列，
//!   `status / created_at / updated_at / contract_id / seq` 为索引列；
//! - `task_meta`：任务扩展元数据表（coloop-service 持有），`data` 存 JSON；
//! - `kv`：迁移标记等小型键值。
//!
//! 每个操作短连接打开、用完即关；并发由 SQLite WAL + busy_timeout 兜底，
//! 不再使用进程内全局互斥锁做全量读写。

use rusqlite::{Connection, params};
use std::path::{Path, PathBuf};

/// 任务 / 元数据 SQLite 库文件名
pub fn db_path(root: &Path) -> PathBuf {
    root.join(".project-os").join("coloop.db")
}

/// 迁移标记：任务主表已从旧 tasks.json 导入
pub const KV_TASKS_MIGRATED: &str = "tasks_migrated";
/// 迁移标记：元数据表已从旧 task-meta.json 导入
pub const KV_META_MIGRATED: &str = "meta_migrated";

/// 打开（必要时创建）存储库：WAL、busy_timeout、建表与索引。
pub fn open(root: &Path) -> Result<Connection, String> {
    let p = db_path(root);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建 .project-os 失败：{e}"))?;
    }
    let conn = Connection::open(&p).map_err(|e| format!("打开任务库失败：{e}"))?;
    conn.busy_timeout(std::time::Duration::from_millis(3000))
        .map_err(|e| format!("配置任务库失败：{e}"))?;
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")
        .map_err(|e| format!("配置任务库失败：{e}"))?;
    let schema_ready = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('tasks', 'task_meta', 'kv')",
            [],
            |r| r.get::<_, i64>(0),
        )
        .map(|n| n == 3)
        .unwrap_or(false);
    if !schema_ready {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS tasks (
            id TEXT PRIMARY KEY,
            status TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL DEFAULT 0,
            updated_at INTEGER NOT NULL DEFAULT 0,
            contract_id TEXT NOT NULL DEFAULT '',
            seq INTEGER NOT NULL DEFAULT 0,
            data TEXT NOT NULL DEFAULT '{}'
         );
         CREATE INDEX IF NOT EXISTS idx_tasks_status ON tasks(status);
         CREATE INDEX IF NOT EXISTS idx_tasks_updated_at ON tasks(updated_at);
         CREATE INDEX IF NOT EXISTS idx_tasks_contract ON tasks(contract_id);
         CREATE TABLE IF NOT EXISTS task_meta (
            id TEXT PRIMARY KEY,
            archived INTEGER NOT NULL DEFAULT 0,
            archived_at INTEGER NOT NULL DEFAULT 0,
            category TEXT NOT NULL DEFAULT '',
            data TEXT NOT NULL DEFAULT '{}'
         );
         CREATE INDEX IF NOT EXISTS idx_meta_archived ON task_meta(archived);
         CREATE TABLE IF NOT EXISTS kv (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL DEFAULT ''
         );",
        )
        .map_err(|e| format!("初始化任务库失败：{e}"))?;
    }
    Ok(conn)
}

/// 读取 kv 标记。
pub fn kv_get(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM kv WHERE key = ?1", params![key], |r| {
        r.get::<_, String>(0)
    })
    .ok()
}

/// 写入 kv 标记（普通连接内调用；事务内请用 [`kv_set_tx`]）。
pub fn kv_set(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO kv (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .map_err(|e| format!("写入迁移标记失败：{e}"))?;
    Ok(())
}

/// 事务内写入 kv 标记。
pub fn kv_set_tx(tx: &rusqlite::Transaction<'_>, key: &str, value: &str) -> Result<(), String> {
    tx.execute(
        "INSERT INTO kv (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .map_err(|e| format!("写入迁移标记失败：{e}"))?;
    Ok(())
}

/// 把错误转成 String（rusqlite / serde_json 等实现 Display 均可）。
pub fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
