//! 审计与连接检测命令：会话、事件、连接状态与判定统计。

use crate::*;
#[tauri::command]
pub(crate) async fn audit_sessions(
    app: AppHandle,
    limit: Option<usize>,
) -> Vec<SessionSummary> {
    let connections = app.state::<AppState>().connections.clone();
    let limit = limit.unwrap_or(30);
    // 审计库可能很大（命中旧库时还要补覆盖索引），放到阻塞线程池，避免卡住主线程 / 界面
    tokio::task::spawn_blocking(move || {
        // 刷新活动 / 对话页时顺带检测一次运行中任务的连接，检测事件会被随后的 audit_events 读到
        let _ = check_connections(&app, &connections, false);
        match AuditStore::open_default() {
            Ok(store) => store.recent_sessions(limit),
            Err(_) => vec![],
        }
    })
    .await
    .unwrap_or_default()
}

/// 读取会话最近 limit 条事件（按时间正序返回），保证长会话刷新后也能看到最新的连接 / 重连记录
pub(crate) fn recent_session_events(session_id: &str, limit: usize) -> Vec<EventRow> {
    let path = coloop_core::audit::default_audit_db_path();
    let Ok(conn) = rusqlite::Connection::open(&path) else {
        return vec![];
    };
    // 执行中 Agent 可能正在并发写事件，给读连接留一点等锁时间，避免偶发读到空列表
    let _ = conn.busy_timeout(std::time::Duration::from_secs(3));
    let Ok(mut st) = conn.prepare(
        "SELECT ts, kind, payload FROM events WHERE session_id=?1 ORDER BY id DESC LIMIT ?2",
    ) else {
        return vec![];
    };
    let rows = st.query_map(rusqlite::params![session_id, limit as i64], |r| {
        Ok(EventRow {
            ts: r.get(0)?,
            kind: r.get(1)?,
            payload: r.get(2)?,
        })
    });
    let Ok(it) = rows else {
        return vec![];
    };
    let mut events: Vec<EventRow> = it.filter_map(|x| x.ok()).collect();
    events.reverse();
    events
}

#[tauri::command]
pub(crate) fn audit_events(session_id: String, limit: Option<usize>) -> Vec<EventRow> {
    recent_session_events(&session_id, limit.unwrap_or(600))
}

/// 刷新时检测运行中任务的 Agent 连接：把检测结果写入会话事件流（活动 / 对话可见）；
/// 连接已中断、正在重连或长时间无响应的，立即触发一次重连，不等退避计时。
pub(crate) fn check_running_connections(
    app: &AppHandle,
    state: &AppState,
    emit_live: bool,
) -> Vec<serde_json::Value> {
    check_connections(app, &state.connections, emit_live)
}

pub(crate) fn check_connections(
    app: &AppHandle,
    connections: &Arc<Mutex<HashMap<String, session::ConnectionHandle>>>,
    emit_live: bool,
) -> Vec<serde_json::Value> {
    let handles: Vec<(String, session::ConnectionHandle)> = connections
        .lock()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let mut out = Vec::new();
    let store = AuditStore::open_default().ok();
    for (task_id, handle) in handles {
        let snap = handle.snapshot();
        let stale = snap.status == "connected"
            && snap.last_activity_secs > session::STALE_ACTIVITY_SECS
            && snap.waiting_input == 0;
        let (phase, message) = match snap.status.as_str() {
            "reconnecting" => ("reconnecting", format!("连接检测：{}", snap.message)),
            "lost" => ("lost", format!("连接检测：{}，已请求立即重连", snap.message)),
            "failed" => ("failed", format!("连接检测：{}", snap.message)),
            "connecting" => ("connecting", "连接检测：正在建立连接".to_string()),
            _ if snap.waiting_input > 0 => (
                "ok",
                "连接检测：连接正常（正在等待权限确认）".to_string(),
            ),
            _ if stale => (
                "stale",
                format!(
                    "连接检测：已 {} 秒无响应，正在尝试重新连接",
                    snap.last_activity_secs
                ),
            ),
            _ => (
                "ok",
                format!(
                    "连接检测：连接正常（最近活动 {} 秒前）",
                    snap.last_activity_secs
                ),
            ),
        };
        let need_reconnect =
            snap.status == "reconnecting" || snap.status == "lost" || phase == "stale";
        if need_reconnect {
            let why = if phase == "stale" {
                "刷新检测：会话长时间无响应"
            } else if snap.status == "lost" {
                "刷新检测：连接已中断，立即重连"
            } else {
                "刷新检测：立即继续重连"
            };
            handle.request_reconnect(why);
        }
        let payload = serde_json::json!({
            "kind": "connection",
            "phase": phase,
            "status": snap.status,
            "message": message,
            "attempt": snap.attempt,
            "maxAttempts": session::RECONNECT_MAX_ATTEMPTS,
            "reason": snap.last_error,
            "sessionId": snap.session_id,
        });
        let payload_str = payload.to_string();
        if !snap.session_id.trim().is_empty() {
            if let Some(store) = &store {
                let agent = if snap.agent.trim().is_empty() {
                    "coloop"
                } else {
                    snap.agent.as_str()
                };
                store.record_event(&snap.session_id, agent, "connection", &payload_str);
            }
        }
        if emit_live {
            let _ = app.emit(
                "task-event",
                serde_json::json!({
                    "taskId": task_id,
                    "sessionId": snap.session_id,
                    "kind": "connection",
                    "payload": payload_str,
                    "ts": chrono::Utc::now().to_rfc3339(),
                }),
            );
        }
        out.push(serde_json::json!({
            "taskId": task_id,
            "agent": snap.agent,
            "status": snap.status,
            "phase": phase,
            "message": message,
            "attempt": snap.attempt,
            "sessionId": snap.session_id,
            "lastError": snap.last_error,
            "lastActivitySecs": snap.last_activity_secs,
        }));
    }
    out
}

/// 仅读取当前运行中任务的连接状态（不写事件）
#[tauri::command]
pub(crate) fn task_connection_status(state: State<'_, AppState>) -> Vec<serde_json::Value> {
    let handles: Vec<(String, session::ConnectionHandle)> = state
        .connections
        .lock()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    handles
        .into_iter()
        .map(|(task_id, handle)| {
            let snap = handle.snapshot();
            serde_json::json!({
                "taskId": task_id,
                "agent": snap.agent,
                "status": snap.status,
                "message": snap.message,
                "attempt": snap.attempt,
                "sessionId": snap.session_id,
                "lastError": snap.last_error,
                "lastActivitySecs": snap.last_activity_secs,
                "updatedAt": snap.updated_at,
            })
        })
        .collect()
}

/// 主动检测运行中任务的 Agent 连接：返回状态并把检测事件写入会话事件流
#[tauri::command]
pub(crate) fn task_check_connection(app: AppHandle, state: State<'_, AppState>) -> Vec<serde_json::Value> {
    check_running_connections(&app, state.inner(), true)
}

#[tauri::command]
pub(crate) fn audit_stats() -> VerdictStats {
    match AuditStore::open_default() {
        Ok(store) => store.verdict_stats(),
        Err(_) => VerdictStats::default(),
    }
}
