//! 一键诊断包：收集版本 / 系统 / 监听地址 / WS 事件 / 失败 outbox / Agent 摘要 / 日志尾部，
//! 统一脱敏后写单个 JSON 文件。

use crate::*;
use serde_json::{Value, json};

/// WS 事件环形缓冲容量（连接 / 断开 / 重连）。
const WS_EVENT_CAP: usize = 64;
/// 诊断包内失败 outbox 条数上限。
const FAILED_OUTBOX_CAP: usize = 20;

static WS_EVENTS: Mutex<Vec<WsEvent>> = Mutex::new(Vec::new());

#[derive(Clone, Serialize)]
struct WsEvent {
    ts: i64,
    event: String,
    peer: String,
}

/// 记录一条 WS 连接 / 断开 / 重连事件（内存环形缓冲，供诊断包读取）。
pub fn record_ws_event(event: &str, peer: &str) {
    let ev = WsEvent {
        ts: chrono::Utc::now().timestamp(),
        event: event.to_string(),
        peer: peer.to_string(),
    };
    let mut g = WS_EVENTS.lock().unwrap_or_else(|e| e.into_inner());
    g.push(ev);
    if g.len() > WS_EVENT_CAP {
        let excess = g.len() - WS_EVENT_CAP;
        g.drain(0..excess);
    }
}

// ---------------- 脱敏 ----------------

/// 键名包含这些片段时，值整体打码。
const SENSITIVE_KEYS: &[&str] = &[
    "token",
    "secret",
    "password",
    "passwd",
    "api_key",
    "apikey",
    "authorization",
    "cookie",
    "credential",
    "device_token",
    "pairing_code",
];

/// 递归脱敏：敏感键值打码；字符串值内的 Bearer / sk- / 长 hex 串打码。
pub fn sanitize_value(v: &mut Value) {
    match v {
        Value::Object(map) => {
            for (k, val) in map.iter_mut() {
                let lk = k.to_ascii_lowercase();
                if SENSITIVE_KEYS.iter().any(|s| lk.contains(s)) {
                    *val = Value::String("***".into());
                } else {
                    sanitize_value(val);
                }
            }
        }
        Value::Array(arr) => {
            for val in arr.iter_mut() {
                sanitize_value(val);
            }
        }
        Value::String(s) => {
            *s = sanitize_string(s);
        }
        _ => {}
    }
}

/// 字符串级脱敏：`Bearer xxx`、`sk-xxx`、≥32 位连续 hex 串打码，并兜底抹掉本机用户目录路径。
pub fn sanitize_string(input: &str) -> String {
    let bearer = redact_bearer(input);
    let mut out = String::with_capacity(bearer.len());
    let mut token = String::new();
    for c in bearer.chars() {
        if c.is_whitespace() || matches!(c, ',' | ';' | '"' | '{' | '}' | '[' | ']' | ':' | '\'') {
            out.push_str(&redact_token(&token));
            out.push(c);
            token.clear();
        } else {
            token.push(c);
        }
    }
    out.push_str(&redact_token(&token));
    coloop_core::log::redact_home_paths(&out)
}

fn redact_bearer(s: &str) -> String {
    let lower = s.to_ascii_lowercase();
    let sb = s.as_bytes();
    let lb = lower.as_bytes();
    let mut out = String::new();
    let mut i = 0usize;
    while i < sb.len() {
        if i + 7 <= sb.len() && &lb[i..i + 7] == b"bearer " {
            let mut j = i + 7;
            while j < sb.len() && !sb[j].is_ascii_whitespace() && sb[j] != b',' && sb[j] != b';' {
                j += 1;
            }
            out.push_str("Bearer ***");
            i = j;
        } else {
            out.push(sb[i] as char);
            i += 1;
        }
    }
    out
}

fn redact_token(token: &str) -> String {
    if token.is_empty() {
        return String::new();
    }
    if let Some(rest) = token.strip_prefix("sk-")
        && !rest.is_empty()
    {
        return "sk-***".into();
    }
    if token.len() >= 32 && token.chars().all(|c| c.is_ascii_hexdigit()) {
        return "***".into();
    }
    token.to_string()
}

// ---------------- 诊断包 ----------------

#[derive(Serialize)]
pub(crate) struct DiagnosticsResult {
    path: String,
    size: u64,
    #[serde(rename = "createdAt")]
    created_at: i64,
}

/// 生成脱敏诊断包；`root` 可选，不传时汇总已记住项目。
pub(crate) fn diagnostics_export(
    host: &Host,
    root: Option<String>,
) -> Result<DiagnosticsResult, String> {
    let dir = host.data_dir().join("diagnostics");
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建诊断目录失败：{e}"))?;
    let ts = chrono::Utc::now().timestamp();
    let mut package = build_package(host, root.as_deref(), ts);
    sanitize_value(&mut package);

    let text =
        serde_json::to_string_pretty(&package).map_err(|e| format!("序列化诊断包失败：{e}"))?;
    let path = dir.join(format!("coloop-diagnostics-{ts}.json"));
    std::fs::write(&path, &text).map_err(|e| format!("写入诊断包失败：{e}"))?;
    let size = std::fs::metadata(&path)
        .map(|m| m.len())
        .unwrap_or(text.len() as u64);
    Ok(DiagnosticsResult {
        path: path.to_string_lossy().to_string(),
        size,
        created_at: ts,
    })
}

fn build_package(host: &Host, root: Option<&str>, ts: i64) -> Value {
    let version = host
        .server_handle()
        .map(|h| h.identity().version)
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());

    let listen = match host.server_handle() {
        Some(h) => json!({
            "addr": h.bind_addr_string(),
            "remoteEnabled": h.remote_enabled(),
        }),
        None => json!({}),
    };

    let roots: Vec<PathBuf> = match root {
        Some(r) if !r.trim().is_empty() => vec![clean_dir(r)],
        _ => project::load_projects()
            .into_iter()
            .map(|p| PathBuf::from(p.root))
            .collect(),
    };
    let mut failed_outbox: Vec<Value> = Vec::new();
    for r in roots {
        if let Ok(items) = failed_outbox_for(&r) {
            failed_outbox.extend(items);
        }
        if failed_outbox.len() >= FAILED_OUTBOX_CAP {
            failed_outbox.truncate(FAILED_OUTBOX_CAP);
            break;
        }
    }

    json!({
        "version": version,
        "system": {
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "family": std::env::consts::FAMILY,
        },
        "listen": listen,
        "wsEvents": ws_events_snapshot(),
        "failedOutbox": failed_outbox,
        "agents": agent_summaries(),
        "logTail": coloop_core::log::tail_lines(coloop_core::log::TAIL_LINES),
        "createdAt": ts,
    })
}

/// 读取某项目 journal 中 failed / uncertain 的 outbox 条目（只读，限制条数）。
fn failed_outbox_for(root: &Path) -> Result<Vec<Value>, String> {
    let db = journal::db_path(root);
    if !db.is_file() {
        return Ok(Vec::new());
    }
    let conn = rusqlite::Connection::open(&db).map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT task_id, kind, status, payload, result, created_at
             FROM outbox WHERE status IN ('failed', 'uncertain')
             ORDER BY id DESC LIMIT ?1",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params![FAILED_OUTBOX_CAP], |row| {
            let payload: String = row.get(3).unwrap_or_default();
            let payload: Value = serde_json::from_str(&payload).unwrap_or(Value::Null);
            Ok(json!({
                "root": root.to_string_lossy(),
                "taskId": row.get::<_, String>(0)?,
                "kind": row.get::<_, String>(1)?,
                "status": row.get::<_, String>(2)?,
                "payload": payload,
                "result": row.get::<_, String>(4)?,
                "createdAt": row.get::<_, i64>(5)?,
            }))
        })
        .map_err(|e| e.to_string())?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

/// Agent 摘要：自包含读取检查记录与模型缓存，不复用第 9 项检查点函数。
fn agent_summaries() -> Vec<Value> {
    AgentId::all()
        .iter()
        .map(|a| {
            let rec = load_check_record(a.clone());
            let cached = models::load_cached_model(a.clone());
            json!({
                "id": a.id(),
                "display": a.display(),
                "exists": a.exists(),
                "ok": rec.as_ref().map(|r| r.check.ok && !check_record_expired(r)),
                "checkedAt": rec.map(|r| r.ts),
                "model": cached
                    .as_ref()
                    .and_then(|c| c.label.clone().or_else(|| c.model.clone())),
            })
        })
        .collect()
}

fn ws_events_snapshot() -> Vec<Value> {
    let g = WS_EVENTS.lock().unwrap_or_else(|e| e.into_inner());
    g.iter()
        .map(|e| json!({ "ts": e.ts, "event": e.event, "peer": e.peer }))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use coloop_core::journal::{NewEvent, NewOutbox};
    use serde_json::json;

    #[test]
    fn sanitize_masks_sensitive_keys_and_secrets() {
        let mut v = json!({
            "token": "abc123",
            "api_key": "sk-1234567890abcdef",
            "nested": { "password": "p@ss", "name": "keep" },
            "devices": [{ "cookie": "c=1", "id": "d1" }],
            "note": "Authorization: Bearer 9f8e7d6c5b4a39281706f5e4d3c2b1a",
            "hash": "9f8e7d6c5b4a39281706f5e4d3c2b1a9f8e7d6c",
            "plain": "hello world",
        });
        sanitize_value(&mut v);
        assert_eq!(v["token"], json!("***"));
        assert_eq!(v["api_key"], json!("***"));
        assert_eq!(v["nested"]["password"], json!("***"));
        assert_eq!(v["nested"]["name"], json!("keep"));
        assert_eq!(v["devices"][0]["cookie"], json!("***"));
        assert_eq!(v["devices"][0]["id"], json!("d1"));
        let note = v["note"].as_str().unwrap();
        assert!(note.contains("Bearer ***"), "{note}");
        assert!(!note.contains("9f8e7d6c"));
        assert_eq!(v["hash"], json!("***"));
        assert_eq!(v["plain"], json!("hello world"));
    }

    #[test]
    fn sanitize_string_redacts_sk_and_long_hex() {
        assert_eq!(sanitize_string("sk-abcdef123456"), "sk-***");
        assert_eq!(
            sanitize_string("id 0123456789abcdef0123456789abcdef end"),
            "id *** end"
        );
        assert_eq!(sanitize_string("short abc123"), "short abc123");
    }

    #[test]
    fn sanitize_string_redacts_home_paths() {
        let bs = "\\";
        let s = sanitize_string(&format!(
            "失败于 C:{bs}Users{bs}alice{bs}proj 与 /home/fly/proj"
        ));
        assert!(!s.contains("alice"), "{s}");
        assert!(s.contains("%USERPROFILE%\\proj"), "{s}");
        assert!(s.contains("~/proj"), "{s}");
    }

    #[test]
    fn failed_outbox_collects_failed_and_uncertain() {
        let root = std::env::temp_dir().join(format!("coloop-diag-outbox-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        journal::append(
            &root,
            &NewEvent {
                task_id: "t-1".into(),
                kind: journal::EV_FINALIZED.into(),
                payload: json!({}),
                outbox: vec![
                    NewOutbox {
                        kind: "sync_main".into(),
                        payload: json!({ "token": "should-stay-in-db" }),
                    },
                    NewOutbox {
                        kind: "cleanup_worktree".into(),
                        payload: json!({}),
                    },
                    NewOutbox {
                        kind: "verify_acceptance".into(),
                        payload: json!({}),
                    },
                ],
            },
        )
        .unwrap();
        // 第一条 done，后两条 failed / uncertain。
        journal::finish_outbox(&root, 1, true, "ok").unwrap();
        journal::finish_outbox(&root, 2, false, "推送失败").unwrap();
        journal::mark_outbox_uncertain(&root, 3, "结果不明").unwrap();

        let items = failed_outbox_for(&root).unwrap();
        assert_eq!(items.len(), 2);
        let statuses: Vec<&str> = items
            .iter()
            .map(|i| i["status"].as_str().unwrap())
            .collect();
        assert!(statuses.contains(&"failed"));
        assert!(statuses.contains(&"uncertain"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn package_contains_expected_sections_and_tail_limit() {
        let dir = std::env::temp_dir().join(format!("coloop-diag-pkg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, _rx) = tokio::sync::broadcast::channel::<crate::protocol::HostEvent>(16);
        let host = Host::new(dir.clone(), "test".to_string(), tx);

        record_ws_event("connect", "127.0.0.1");
        record_ws_event("disconnect", "127.0.0.1");

        let package = build_package(&host, None, 1700000000);
        assert!(package["version"].is_string());
        assert!(package["system"]["os"].is_string());
        assert!(package["system"]["arch"].is_string());
        assert!(package["wsEvents"].is_array());
        assert_eq!(package["wsEvents"].as_array().unwrap().len(), 2);
        assert!(package["agents"].is_array());
        assert!(package["logTail"].as_array().unwrap().len() <= coloop_core::log::TAIL_LINES);
        assert!(package["failedOutbox"].is_array());

        // 打包后整体脱敏：构造一条带 token 的副本再校验。
        let mut with_secret = package.clone();
        with_secret["devices"] = json!([{ "token": "9f8e7d6c5b4a39281706f5e4d3c2b1a" }]);
        sanitize_value(&mut with_secret);
        assert_eq!(with_secret["devices"][0]["token"], json!("***"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
