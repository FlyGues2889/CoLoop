//! 分层审计：全量事件进本地 SQLite，裁决摘要进仓库 `.project-os/audit/<session>.json`。

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub fn default_audit_db_path() -> PathBuf {
    if let Ok(p) = std::env::var("COLOOP_AUDIT_DB") {
        return PathBuf::from(p);
    }
    if let Ok(la) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(la).join("CoLoop").join("audit.db");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".local/share/CoLoop/audit.db");
    }
    std::env::temp_dir().join("coloop-audit.db")
}

pub struct AuditStore {
    conn: Mutex<Connection>,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerdictRow {
    pub ts: String,
    pub session_id: String,
    pub agent: String,
    pub tool: Option<String>,
    pub kind: String,
    pub target: String,
    pub decision: String,
    pub reason: String,
}

impl AuditStore {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let conn = Connection::open(path).map_err(|e| format!("打开审计库失败: {e}"))?;
        // 执行中 Agent 可能正在并发写事件；建索引 / 查询前留一点等锁时间
        let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
        let store = AuditStore {
            conn: Mutex::new(conn),
            path: path.to_path_buf(),
        };
        store.init()?;
        Ok(store)
    }

    pub fn open_default() -> Result<Self, String> {
        Self::open(&default_audit_db_path())
    }

    fn init(&self) -> Result<(), String> {
        self.conn
            .lock()
            .unwrap()
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS events (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    ts TEXT NOT NULL,
                    session_id TEXT NOT NULL,
                    agent TEXT NOT NULL,
                    kind TEXT NOT NULL,
                    payload TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_events_session ON events(session_id);
                CREATE TABLE IF NOT EXISTS verdicts (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    ts TEXT NOT NULL,
                    session_id TEXT NOT NULL,
                    agent TEXT NOT NULL,
                    tool TEXT,
                    kind TEXT NOT NULL,
                    target TEXT NOT NULL,
                    decision TEXT NOT NULL,
                    reason TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_verdicts_session ON verdicts(session_id);",
            )
            .map_err(|e| format!("初始化审计表失败: {e}"))
    }

    pub fn record_event(&self, session_id: &str, agent: &str, kind: &str, payload: &str) {
        let ts = chrono::Utc::now().to_rfc3339();
        let r = self.conn.lock().unwrap().execute(
            "INSERT INTO events (ts, session_id, agent, kind, payload) VALUES (?1,?2,?3,?4,?5)",
            params![ts, session_id, agent, kind, payload],
        );
        if let Err(e) = r {
            crate::log_error!("[audit] 写入事件失败: {e}");
        }
    }

    pub fn record_verdict(&self, row: &VerdictRow) {
        let r = self.conn.lock().unwrap().execute(
            "INSERT INTO verdicts (ts, session_id, agent, tool, kind, target, decision, reason)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                row.ts,
                row.session_id,
                row.agent,
                row.tool,
                row.kind,
                row.target,
                row.decision,
                row.reason
            ],
        );
        if let Err(e) = r {
            crate::log_error!("[audit] 写入裁决失败: {e}");
        }
    }

    pub fn event_count(&self, session_id: &str) -> i64 {
        self.conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM events WHERE session_id=?1",
                params![session_id],
                |r| r.get(0),
            )
            .unwrap_or(0)
    }

    pub fn verdicts(&self, session_id: &str) -> Vec<VerdictRow> {
        let conn = self.conn.lock().unwrap();
        let mut st = match conn.prepare(
            "SELECT ts, session_id, agent, tool, kind, target, decision, reason
             FROM verdicts WHERE session_id=?1 ORDER BY id",
        ) {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        let rows = st.query_map(params![session_id], |r| {
            Ok(VerdictRow {
                ts: r.get(0)?,
                session_id: r.get(1)?,
                agent: r.get(2)?,
                tool: r.get(3)?,
                kind: r.get(4)?,
                target: r.get(5)?,
                decision: r.get(6)?,
                reason: r.get(7)?,
            })
        });
        match rows {
            Ok(it) => it.filter_map(|x| x.ok()).collect(),
            Err(_) => vec![],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionAuditSummary {
    pub session_id: String,
    pub agent: String,
    pub started_at: String,
    pub ended_at: String,
    pub stop_reason: String,
    pub verdicts: Vec<VerdictRow>,
}

/// 写 `.project-os/audit/<session>.json`（裁决摘要，随 Git 版本化）
pub fn write_verdict_summary(
    workspace: &Path,
    summary: &SessionAuditSummary,
) -> std::io::Result<PathBuf> {
    let dir = workspace.join(".project-os").join("audit");
    std::fs::create_dir_all(&dir)?;
    let safe: String = summary
        .session_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let path = dir.join(format!("{safe}.json"));
    let text = serde_json::to_string_pretty(summary).unwrap_or_else(|_| "{}".to_string());
    std::fs::write(&path, text)?;
    Ok(path)
}

/// 供 UI 展示的会话摘要
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSummary {
    pub session_id: String,
    pub agent: String,
    pub started_at: String,
    pub last_at: String,
    pub event_count: i64,
    pub verdict_count: i64,
    pub verdicts: Vec<VerdictRow>,
}

impl AuditStore {
    /// 最近会话（按最后事件时间倒序）
    pub fn recent_sessions(&self, limit: usize) -> Vec<SessionSummary> {
        let rows: Vec<(String, String, String, String, i64)> = {
            let conn = self.conn.lock().unwrap();
            // 覆盖索引让聚合只扫索引、不读 600MB+ 的 events payload；按需创建避免拖慢启动
            let has_covering: bool = conn
                .query_row(
                    "SELECT 1 FROM sqlite_master WHERE type='index' AND name='idx_events_session_agent_ts'",
                    [],
                    |_| Ok(true),
                )
                .unwrap_or(false);
            if !has_covering {
                let _ = conn.execute(
                    "CREATE INDEX IF NOT EXISTS idx_events_session_agent_ts ON events(session_id, agent, ts)",
                    [],
                );
            }
            let mut st = match conn.prepare(
                "SELECT session_id, agent, MIN(ts), MAX(ts), COUNT(*) FROM events
                 GROUP BY session_id ORDER BY MAX(ts) DESC LIMIT ?1",
            ) {
                Ok(s) => s,
                Err(_) => return vec![],
            };
            let mapped = st.query_map(params![limit as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            });
            match mapped {
                Ok(it) => it.filter_map(|x| x.ok()).collect(),
                Err(_) => vec![],
            }
        };
        rows.into_iter()
            .map(|(session_id, agent, started_at, last_at, event_count)| {
                let verdicts = self.verdicts(&session_id);
                let verdict_count = verdicts.len() as i64;
                SessionSummary {
                    session_id,
                    agent,
                    started_at,
                    last_at,
                    event_count,
                    verdict_count,
                    verdicts,
                }
            })
            .collect()
    }
}

/// 事件流单条记录
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventRow {
    pub ts: String,
    pub kind: String,
    pub payload: String,
}

/// 全库裁决统计
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct VerdictStats {
    pub allow: i64,
    pub deny: i64,
    pub total: i64,
}

impl AuditStore {
    /// 某会话的事件流（按时间正序，最多 limit 条）
    pub fn session_events(&self, session_id: &str, limit: usize) -> Vec<EventRow> {
        let conn = self.conn.lock().unwrap();
        let mut st = match conn.prepare(
            "SELECT ts, kind, payload FROM events WHERE session_id=?1 ORDER BY id LIMIT ?2",
        ) {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        let rows = st.query_map(params![session_id, limit as i64], |r| {
            Ok(EventRow {
                ts: r.get(0)?,
                kind: r.get(1)?,
                payload: r.get(2)?,
            })
        });
        match rows {
            Ok(it) => it.filter_map(|x| x.ok()).collect(),
            Err(_) => vec![],
        }
    }

    /// 全库裁决统计（allow / deny / total）
    pub fn verdict_stats(&self) -> VerdictStats {
        let conn = self.conn.lock().unwrap();
        let mut out = VerdictStats::default();
        let mut st = match conn.prepare("SELECT decision, COUNT(*) FROM verdicts GROUP BY decision")
        {
            Ok(s) => s,
            Err(_) => return out,
        };
        if let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))) {
            for (decision, n) in rows.flatten() {
                match decision.as_str() {
                    "allow" => out.allow += n,
                    "deny" => out.deny += n,
                    _ => {}
                }
                out.total += n;
            }
        }
        out
    }

    pub fn total_events(&self) -> i64 {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))
            .unwrap_or(0)
    }
}
