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

use rusqlite::{Connection, Transaction, TransactionBehavior, params};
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
    conn.busy_timeout(std::time::Duration::from_millis(5000))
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

/// 开启立即写事务（`BEGIN IMMEDIATE`）：先持写锁再读，避免 WAL 下并发 DEFERRED 读→写升级触发 SQLITE_BUSY 死锁。
pub fn write_tx(conn: &mut Connection) -> Result<Transaction<'_>, String> {
    conn.transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)
}

/// 把错误转成 String（rusqlite / serde_json 等实现 Display 均可）。
pub fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::{Task, load_tasks, load_tasks_paged, tasks_path, upsert_task};
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_root(tag: &str) -> PathBuf {
        let id = SEQ.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("coloop-taskdb-{tag}-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn open_initializes_schema_wal_and_indexes_idempotently() {
        let root = temp_root("schema");
        let conn = open(&root).unwrap();
        let mode: String = conn
            .query_row("PRAGMA journal_mode;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode.to_ascii_lowercase(), "wal");

        let table_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('tasks', 'task_meta', 'kv')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(table_count, 3);

        let idx_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name IN ('idx_tasks_status', 'idx_tasks_updated_at', 'idx_tasks_contract', 'idx_meta_archived')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(idx_count, 4);

        kv_set(&conn, "probe", "v1").unwrap();
        drop(conn);

        // 再次打开不得破坏既有数据与表结构
        let conn2 = open(&root).unwrap();
        assert_eq!(kv_get(&conn2, "probe").as_deref(), Some("v1"));
        drop(conn2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn kv_upsert_and_transaction_rollback() {
        let root = temp_root("kv");
        let mut conn = open(&root).unwrap();
        assert_eq!(kv_get(&conn, "k1"), None);
        kv_set(&conn, "k1", "a").unwrap();
        assert_eq!(kv_get(&conn, "k1").as_deref(), Some("a"));
        kv_set(&conn, "k1", "b").unwrap();
        assert_eq!(kv_get(&conn, "k1").as_deref(), Some("b"));

        // 未提交的事务必须回滚
        {
            let tx = conn.transaction().unwrap();
            kv_set_tx(&tx, "k1", "rolled_back").unwrap();
            kv_set_tx(&tx, "k2", "never").unwrap();
        }
        assert_eq!(kv_get(&conn, "k1").as_deref(), Some("b"));
        assert_eq!(kv_get(&conn, "k2"), None);

        // 已提交事务生效
        {
            let tx = conn.transaction().unwrap();
            kv_set_tx(&tx, "k2", "committed").unwrap();
            tx.commit().unwrap();
        }
        assert_eq!(kv_get(&conn, "k2").as_deref(), Some("committed"));
        drop(conn);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn wal_concurrent_writers_persist_all_tasks() {
        let root = temp_root("concurrent");
        // 先初始化库结构
        drop(open(&root).unwrap());

        let mut handles = Vec::new();
        for worker in 0..4 {
            let dir = root.clone();
            handles.push(std::thread::spawn(move || {
                for i in 0..8 {
                    let t = Task {
                        id: format!("t-w{worker}-{i}"),
                        title: format!("并发任务 {worker}-{i}"),
                        goal: "并发写入".into(),
                        agent: "opencode".into(),
                        status: "draft".into(),
                        ..Default::default()
                    };
                    upsert_task(&dir, &t).unwrap();
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }

        let all = load_tasks(&root);
        assert_eq!(all.len(), 32);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn legacy_tasks_json_migrates_once_and_supports_paging() {
        let root = temp_root("migrate");
        let legacy_path = tasks_path(&root);
        std::fs::create_dir_all(legacy_path.parent().unwrap()).unwrap();
        let legacy = vec![
            Task {
                id: "t-old-1".into(),
                title: "旧一".into(),
                status: "draft".into(),
                created_at: 0,
                updated_at: 100,
                refs: vec!["t-old-1".into(), "t-old-2".into()],
                ..Default::default()
            },
            Task {
                id: "t-old-2".into(),
                title: "旧二".into(),
                status: "completed".into(),
                created_at: 200,
                updated_at: 0,
                ..Default::default()
            },
            Task {
                id: "t-old-3".into(),
                title: "旧三".into(),
                status: "review".into(),
                created_at: 300,
                updated_at: 300,
                ..Default::default()
            },
        ];
        std::fs::write(&legacy_path, serde_json::to_string(&legacy).unwrap()).unwrap();

        let page1 = load_tasks_paged(&root, Some(2), Some(0));
        let page2 = load_tasks_paged(&root, Some(2), Some(2));
        assert_eq!(page1.len(), 2);
        assert_eq!(page2.len(), 1);

        // 验证时间戳补齐与自引用剔除
        let t1 = page1
            .iter()
            .chain(page2.iter())
            .find(|t| t.id == "t-old-1")
            .unwrap();
        assert_eq!(t1.created_at, 100);
        assert_eq!(t1.refs, vec!["t-old-2".to_string()]);
        let t2 = page1
            .iter()
            .chain(page2.iter())
            .find(|t| t.id == "t-old-2")
            .unwrap();
        assert_eq!(t2.updated_at, 200);

        // 标记已落盘，后续改写旧 JSON 不再重复导入
        let conn = open(&root).unwrap();
        assert_eq!(kv_get(&conn, KV_TASKS_MIGRATED).as_deref(), Some("1"));
        drop(conn);
        std::fs::write(&legacy_path, "[]").unwrap();
        assert_eq!(load_tasks(&root).len(), 3);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn corrupted_legacy_json_falls_back_to_empty_and_marks_migrated() {
        let root = temp_root("corrupt-json");
        let legacy_path = tasks_path(&root);
        std::fs::create_dir_all(legacy_path.parent().unwrap()).unwrap();
        std::fs::write(&legacy_path, "{ not valid json").unwrap();

        assert!(load_tasks(&root).is_empty());
        let conn = open(&root).unwrap();
        assert_eq!(kv_get(&conn, KV_TASKS_MIGRATED).as_deref(), Some("1"));
        drop(conn);
        let _ = std::fs::remove_dir_all(&root);
    }
}
