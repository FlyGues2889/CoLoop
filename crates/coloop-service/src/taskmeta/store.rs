use super::models::{ARCHIVE_RETENTION_DAYS, TaskMeta, meta_path};
use coloop_core::task_db;
use rusqlite::Connection;
use std::collections::HashMap;
use std::path::Path;
fn open_conn(root: &Path) -> Result<Connection, String> {
    let mut conn = task_db::open(root)?;
    migrate_meta_json(&mut conn, root)?;
    Ok(conn)
}

/// 首次打开：旧 task-meta.json 单事务导入 SQLite；已迁移或无旧文件时只落标记，幂等。
fn migrate_meta_json(conn: &mut Connection, root: &Path) -> Result<(), String> {
    if task_db::kv_get(conn, task_db::KV_META_MIGRATED).is_some() {
        return Ok(());
    }
    let legacy: HashMap<String, TaskMeta> = std::fs::read_to_string(meta_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<HashMap<String, TaskMeta>>(&t).ok())
        .unwrap_or_default();
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    for (id, meta) in &legacy {
        let data = serde_json::to_string(meta).map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT OR REPLACE INTO task_meta (id, archived, archived_at, category, data)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![
                id,
                meta.archived as i64,
                meta.archived_at,
                meta.category,
                data
            ],
        )
        .map_err(|e| e.to_string())?;
    }
    task_db::kv_set_tx(&tx, task_db::KV_META_MIGRATED, "1")?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

fn legacy_json(root: &Path) -> HashMap<String, TaskMeta> {
    std::fs::read_to_string(meta_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<HashMap<String, TaskMeta>>(&t).ok())
        .unwrap_or_default()
}

fn row_to_meta(row: &rusqlite::Row) -> rusqlite::Result<(String, TaskMeta)> {
    let id: String = row.get("id")?;
    let data: String = row.get("data")?;
    let meta: TaskMeta = serde_json::from_str(&data).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok((id, meta))
}

pub fn load_all(root: &Path) -> HashMap<String, TaskMeta> {
    let conn = match open_conn(root) {
        Ok(c) => c,
        Err(_) => return legacy_json(root),
    };
    let mut stmt = match conn.prepare("SELECT id, data FROM task_meta") {
        Ok(s) => s,
        Err(_) => return legacy_json(root),
    };
    let rows = stmt.query_map([], row_to_meta);
    let rows = match rows {
        Ok(r) => r,
        Err(_) => return legacy_json(root),
    };
    rows.filter_map(|r| r.ok()).collect()
}

/// 全量写回（保留旧签名；内部走 SQLite 事务整表替换）。
pub fn save_all(root: &Path, map: &HashMap<String, TaskMeta>) -> Result<(), String> {
    let mut conn = open_conn(root)?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM task_meta", [])
        .map_err(|e| e.to_string())?;
    for (id, meta) in map {
        let data = serde_json::to_string(meta).map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO task_meta (id, archived, archived_at, category, data)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![
                id,
                meta.archived as i64,
                meta.archived_at,
                meta.category,
                data
            ],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

pub fn get(root: &Path, id: &str) -> TaskMeta {
    let Ok(conn) = open_conn(root) else {
        return legacy_json(root).remove(id).unwrap_or_default();
    };
    conn.query_row(
        "SELECT data FROM task_meta WHERE id = ?1",
        rusqlite::params![id],
        |r| {
            let data: String = r.get(0)?;
            serde_json::from_str(&data).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    0,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })
        },
    )
    .unwrap_or_default()
}

fn upsert_meta_tx(tx: &rusqlite::Transaction<'_>, id: &str, meta: &TaskMeta) -> Result<(), String> {
    let data = serde_json::to_string(meta).map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO task_meta (id, archived, archived_at, category, data)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(id) DO UPDATE SET
            archived = excluded.archived,
            archived_at = excluded.archived_at,
            category = excluded.category,
            data = excluded.data",
        rusqlite::params![
            id,
            meta.archived as i64,
            meta.archived_at,
            meta.category,
            data
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn update(
    root: &Path,
    id: &str,
    patch: impl FnOnce(&mut TaskMeta),
) -> Result<TaskMeta, String> {
    let mut conn = open_conn(root)?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let existing: String = tx
        .query_row(
            "SELECT data FROM task_meta WHERE id = ?1",
            rusqlite::params![id],
            |r| r.get::<_, String>(0),
        )
        .unwrap_or_else(|_| "{}".to_string());
    let mut meta: TaskMeta = serde_json::from_str(&existing).unwrap_or_default();
    patch(&mut meta);
    let out = meta.clone();
    upsert_meta_tx(&tx, id, &meta)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(out)
}

pub fn update_many(
    root: &Path,
    ids: &[String],
    mut patch: impl FnMut(&mut TaskMeta),
) -> Result<(), String> {
    let mut conn = open_conn(root)?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    for id in ids {
        let existing: String = tx
            .query_row(
                "SELECT data FROM task_meta WHERE id = ?1",
                rusqlite::params![id],
                |r| r.get::<_, String>(0),
            )
            .unwrap_or_else(|_| "{}".to_string());
        let mut meta: TaskMeta = serde_json::from_str(&existing).unwrap_or_default();
        patch(&mut meta);
        upsert_meta_tx(&tx, id, &meta)?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

pub fn remove(root: &Path, id: &str) -> Result<(), String> {
    let conn = open_conn(root)?;
    conn.execute("DELETE FROM task_meta WHERE id = ?1", rusqlite::params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// 清除归档超过保留期的任务（连同任务行）。返回清除的任务 id 列表。
/// 未归档任务、归档时间缺失（archived_at = 0）的任务不参与清理。
pub fn purge_expired_archived(root: &Path) -> Result<Vec<String>, String> {
    purge_expired_archived_before(
        root,
        chrono::Utc::now().timestamp() - ARCHIVE_RETENTION_DAYS * 24 * 3600,
    )
}

/// 可指定截止时间的清理入口（测试用）：删除 `archived_at < cutoff` 的归档任务。
pub fn purge_expired_archived_before(root: &Path, cutoff: i64) -> Result<Vec<String>, String> {
    let mut conn = open_conn(root)?;
    let ids: Vec<String> = {
        let mut stmt = conn
            .prepare(
                "SELECT id FROM task_meta WHERE archived = 1 AND archived_at > 0 AND archived_at < ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(rusqlite::params![cutoff], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        rows.filter_map(|r| r.ok()).collect()
    };
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    for id in &ids {
        tx.execute("DELETE FROM task_meta WHERE id = ?1", rusqlite::params![id])
            .map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM tasks WHERE id = ?1", rusqlite::params![id])
            .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(ids)
}
