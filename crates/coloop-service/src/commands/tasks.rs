//! 任务 CRUD、归档、孤儿回收、取消与插话命令。

use crate::commands::audit::check_running_connections;
use crate::*;
use coloop_core::journal;
// ---------------- 任务 ----------------

pub(crate) async fn tasks_list(
    root: String,
    limit: Option<u64>,
    offset: Option<u64>,
) -> Result<Vec<serde_json::Value>, String> {
    let root_p = clean_dir(&root);
    tokio::task::spawn_blocking(move || {
        let tasks = task::load_tasks_paged(
            &root_p,
            limit.map(|v| v as usize),
            offset.map(|v| v as usize),
        );
        taskmeta::enrich_tasks_slim(&root_p, &tasks)
    })
    .await
    .map_err(|e| format!("读取任务失败：{e}"))
}

/// 导出任务与元数据为 JSON 文件（默认 `.project-os/exports/tasks-export-<时间戳>.json`）。
pub(crate) async fn tasks_export_json(root: String) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let tasks = task::load_tasks(&root_p);
        let meta = taskmeta::load_all(&root_p);
        let dir = root_p.join(".project-os").join("exports");
        std::fs::create_dir_all(&dir).map_err(|e| format!("创建导出目录失败：{e}"))?;
        let ts = chrono::Utc::now().timestamp_millis();
        let path = dir.join(format!("tasks-export-{ts}.json"));
        let payload = serde_json::json!({
            "exported_at": ts,
            "tasks": tasks,
            "meta": meta,
        });
        let text = serde_json::to_string_pretty(&payload)
            .map_err(|e| format!("序列化导出数据失败：{e}"))?;
        std::fs::write(&path, text).map_err(|e| format!("写入导出文件失败：{e}"))?;
        Ok(serde_json::json!({ "path": path.to_string_lossy().into_owned(), "count": tasks.len() }))
    })
    .await
    .map_err(|e| format!("导出任务失败：{e}"))?
}

/// 按需拉取单个任务的完整详情：列表接口已剥离回复历史 / 最近回复 / 知识候选，
/// 详情页与弹窗需要时再调本命令；返回含 `last_reply` / `replies` / `knowledge_candidate`
/// 的完整 enrich 结果（含 checkpoint_turns / parent_title）。
pub(crate) async fn task_detail(root: String, id: String) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let detail = tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let task = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        Ok(taskmeta::enrich_task(&root_p, &task))
    })
    .await
    .map_err(|e| format!("读取任务详情失败：{e}"))??;
    Ok(detail)
}

pub(crate) async fn task_upsert(
    host: &Host,
    root: String,
    task: serde_json::Value,
) -> Result<Vec<serde_json::Value>, String> {
    let root_p = clean_dir(&root);
    let is_new = task
        .get("id")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().is_empty())
        .unwrap_or(true);
    let emit_root = root_p.clone();
    let (list, saved_id) = tokio::task::spawn_blocking(
        move || -> Result<(Vec<serde_json::Value>, Option<String>), String> {
            let mut t: Task =
                serde_json::from_value(task.clone()).map_err(|e| format!("任务数据无效：{e}"))?;
            // 分类与标题分开存：category 进 task-meta.json；旧调用方把分类塞在 title 里也兼容
            let mut category = task
                .get("category")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if category.is_empty() && taskmeta::is_legacy_category_title(&t.title) {
                category = if t.title.trim() == "增加功能" {
                    "新增".to_string()
                } else {
                    t.title.trim().to_string()
                };
            }
            // 标题允许留空：空标题 / 旧数据里的分类标题都存为空串，展示时回退为「分类#ID」
            t.title = taskmeta::clean_title(&t.title, &t.goal, &category);
            t.refs = task::normalize_refs(&t.refs, None);
            if taskmeta::is_inquiry_category(&category) {
                // 询问任务只读回答：不修改文件，也不涉及板块（清掉板块选择与评估结果）
                t.sectors.clear();
                t.sector = None;
                t.sector_mode = "fixed".to_string();
                t.sector_approved = false;
                t.proposal = None;
                if t.status == "awaiting_approval" {
                    t.status = "draft".to_string();
                }
            }
            let list = task::upsert_task(&root_p, &t)?;
            let saved_id = if is_new {
                list.first().map(|x| x.id.clone())
            } else {
                Some(t.id.clone())
            };
            if let Some(sid) = &saved_id {
                taskmeta::update(&root_p, sid, |m| m.category = category.clone())?;
            }
            Ok((taskmeta::enrich_tasks_slim(&root_p, &list), saved_id))
        },
    )
    .await
    .map_err(|e| format!("保存任务失败：{e}"))??;
    emit_task_changed(
        host,
        &emit_root,
        if is_new {
            "task_created"
        } else {
            "task_updated"
        },
        saved_id.as_deref(),
    );
    if let Some(sid) = &saved_id {
        // 任务不再处于待审批（或被删除/改回草稿）时同步移除待确认角标
        let still_pending = task::get_task(&emit_root, sid)
            .map(|t| t.status == "awaiting_approval")
            .unwrap_or(false);
        if !still_pending {
            host.notify(NoticeOp::ConfirmRemove, NoticeKind::Info, Some(sid), "", "");
        }
    }
    Ok(list)
}

pub(crate) async fn task_delete(
    host: &Host,
    root: String,
    id: String,
) -> Result<Vec<serde_json::Value>, String> {
    let root_p = clean_dir(&root);
    let emit_root = root_p.clone();
    let delete_id = id.clone();
    let list = tokio::task::spawn_blocking(move || -> Result<Vec<serde_json::Value>, String> {
        let list = task::delete_task(&root_p, &id)?;
        clear_unattended(&root_p, &id);
        let _ = taskmeta::remove(&root_p, &id);
        // 任务删除：结束其关联的内嵌终端
        commands::review::kill_task(root_p.to_string_lossy().as_ref(), &id);
        Ok(taskmeta::enrich_tasks_slim(&root_p, &list))
    })
    .await
    .map_err(|e| format!("删除任务失败：{e}"))??;
    host.notify(
        NoticeOp::ConfirmRemove,
        NoticeKind::Info,
        Some(&delete_id),
        "",
        "",
    );
    emit_task_changed(host, &emit_root, "task_deleted", Some(&delete_id));
    Ok(list)
}

pub(crate) async fn task_archive(
    host: &Host,
    root: String,
    ids: Vec<String>,
    archived: bool,
) -> Result<Vec<serde_json::Value>, String> {
    let root_p = clean_dir(&root);
    let emit_root = root_p.clone();
    let list = tokio::task::spawn_blocking(move || -> Result<Vec<serde_json::Value>, String> {
        let now = chrono::Utc::now().timestamp();
        taskmeta::update_many(&root_p, &ids, |m| {
            m.archived = archived;
            m.archived_at = if archived { now } else { 0 };
        })?;
        Ok(taskmeta::enrich_tasks_slim(
            &root_p,
            &task::load_tasks(&root_p),
        ))
    })
    .await
    .map_err(|e| format!("归档任务失败：{e}"))??;
    emit_task_changed(host, &emit_root, "task_archived", None);
    Ok(list)
}

/// 一键归档所有已结束的任务（已合并 / 已完成 / 已终止 / 执行失败）
pub(crate) async fn task_archive_finished(
    host: &Host,
    root: String,
) -> Result<Vec<serde_json::Value>, String> {
    let root_p = clean_dir(&root);
    let emit_root = root_p.clone();
    let (tasks, changed) =
        tokio::task::spawn_blocking(move || -> Result<(Vec<serde_json::Value>, bool), String> {
            let tasks = task::load_tasks(&root_p);
            let done: Vec<String> = tasks
                .iter()
                .filter(|t| {
                    matches!(
                        t.status.as_str(),
                        "merged" | "completed" | "terminated" | "failed"
                    )
                })
                .map(|t| t.id.clone())
                .collect();
            let changed = !done.is_empty();
            if changed {
                let now = chrono::Utc::now().timestamp();
                taskmeta::update_many(&root_p, &done, |m| {
                    if !m.archived {
                        m.archived = true;
                        m.archived_at = now;
                    }
                })?;
            }
            Ok((taskmeta::enrich_tasks_slim(&root_p, &tasks), changed))
        })
        .await
        .map_err(|e| format!("归档任务失败：{e}"))??;
    if changed {
        emit_task_changed(host, &emit_root, "task_archived", None);
    }
    Ok(tasks)
}

/// 批量清理任务：只允许删除已归档且未在执行中的任务
pub(crate) async fn task_delete_many(
    host: &Host,
    root: String,
    ids: Vec<String>,
) -> Result<Vec<serde_json::Value>, String> {
    let root_p = clean_dir(&root);
    let emit_root = root_p.clone();
    let active: Vec<String> = host.running().lock().unwrap().keys().cloned().collect();
    let (list, removed_ids) = tokio::task::spawn_blocking(
        move || -> Result<(Vec<serde_json::Value>, Vec<String>), String> {
            let mut list = task::load_tasks(&root_p);
            let mut removed = 0usize;
            let mut removed_ids: Vec<String> = Vec::new();
            for id in &ids {
                if active.contains(id) {
                    continue;
                }
                let Some(t) = list.iter().find(|t| &t.id == id) else {
                    continue;
                };
                let meta = taskmeta::get(&root_p, id);
                if !meta.archived || t.status == "running" {
                    continue;
                }
                list = task::delete_task(&root_p, id)?;
                clear_unattended(&root_p, id);
                let _ = taskmeta::remove(&root_p, id);
                commands::review::kill_task(root_p.to_string_lossy().as_ref(), id);
                removed += 1;
                removed_ids.push(id.clone());
            }
            if removed == 0 {
                return Err("没有可清理的任务：只能删除已归档且不在执行中的任务".to_string());
            }
            Ok((taskmeta::enrich_tasks_slim(&root_p, &list), removed_ids))
        },
    )
    .await
    .map_err(|e| format!("清理任务失败：{e}"))??;
    for id in &removed_ids {
        host.notify(NoticeOp::ConfirmRemove, NoticeKind::Info, Some(id), "", "");
    }
    emit_task_changed(host, &emit_root, "task_deleted_many", None);
    Ok(list)
}

/// 回收孤立任务：不在本进程执行却仍停在 running 的任务标为失败；
/// 若该任务已有会话 id，把断开信息写入原会话事件流（活动页仍能检测到这次会话）。
/// 本进程正在执行的任务不受影响。
pub(crate) fn recover_orphans(host: &Host, root_p: &Path) -> Vec<serde_json::Value> {
    let active: Vec<String> = host.running().lock().unwrap().keys().cloned().collect();
    let now = chrono::Utc::now().timestamp();
    let tasks = task::load_tasks(root_p);
    let store = AuditStore::open_default().ok();
    // 上一进程遗留的 outbox 收尾任务标为 interrupted（不自动重放副作用）
    let _ =
        journal::interrupt_pending_outbox(root_p, "应用退出或重启：上一进程未执行的收尾任务已中止");
    // 归档超过保留期的任务自动清除（连同任务行）
    let _ = taskmeta::purge_expired_archived(root_p);
    // 「回合已结束但收尾未完成」的任务：事件日志里能明确区分
    let unfinalized = journal::unfinalized_tasks(root_p).unwrap_or_default();
    for t in tasks.iter().filter(|t| t.status == "running") {
        if active.contains(&t.id) {
            continue;
        }
        let ended_ev = unfinalized.iter().find(|e| e.task_id == t.id);
        let had_turn_ended = ended_ev.is_some();
        let orphan_msg = if had_turn_ended {
            "模型回合已结束但收尾未完成（应用退出或重启），已回收（可继续会话）"
        } else {
            "应用退出或重启，执行被中断（可重新派发或继续会话）"
        };
        let changed = task::update_task(root_p, &t.id, |cur| {
            cur.status = "failed".to_string();
            cur.last_error = Some(orphan_msg.to_string());
        })
        .ok()
        .flatten();
        if changed.is_none() {
            continue;
        }
        let _ = journal::append(
            root_p,
            &journal::NewEvent {
                task_id: t.id.clone(),
                kind: journal::EV_ORPHAN_RECOVERED.into(),
                payload: serde_json::json!({
                    "reason": "app_restart",
                    "had_turn_ended": had_turn_ended,
                    "stop_reason": ended_ev.and_then(|e| e.payload.get("stop_reason").cloned()),
                    "journal_event_id": ended_ev.map(|e| e.id),
                }),
                outbox: vec![],
            },
        );
        let _ = taskmeta::update(root_p, &t.id, |m| m.ended_at = now);
        clear_unattended(root_p, &t.id);
        if let Some(cur) = task::get_task(root_p, &t.id) {
            let _ = gitmaint::cleanup_terminal_task_worktree(root_p, &cur);
            commands::review::kill_task(root_p.to_string_lossy().as_ref(), &t.id);
        }
        let Some(sid) = t
            .session_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let payload = serde_json::json!({
            "kind": "connection",
            "phase": "failed",
            "status": "failed",
            "message": "连接检测：应用退出或重启，原会话连接已断开（任务已标记失败，可继续会话）",
            "attempt": 0,
            "maxAttempts": session::RECONNECT_MAX_ATTEMPTS,
            "reason": "应用退出或重启",
            "sessionId": sid,
        })
        .to_string();
        if let Some(store) = &store {
            let agent = if t.agent.trim().is_empty() {
                "coloop"
            } else {
                t.agent.as_str()
            };
            store.record_event(sid, agent, "connection", &payload);
        }
        host.emit(
            "task-event",
            serde_json::json!({
                "taskId": t.id,
                "sessionId": sid,
                "kind": "connection",
                "payload": payload,
                "ts": chrono::Utc::now().to_rfc3339(),
            }),
        );
    }
    taskmeta::enrich_tasks_slim(root_p, &task::load_tasks(root_p))
}

/// 启动 / 打开项目时回收孤立任务：上次进程退出后仍停在 running 的任务标为失败；
/// 同时做一次运行中任务的连接检测（刷新任务页即可在活动 / 对话里看到是否已重新连接）
pub(crate) fn task_recover_orphans(
    host: &Host,
    root: String,
) -> Result<Vec<serde_json::Value>, String> {
    let root_p = clean_dir(&root);
    if !root_p.is_dir() {
        return Ok(vec![]);
    }
    let _ = check_running_connections(host, &host.connections(), true);
    Ok(recover_orphans(host, &root_p))
}

/// 取消正在执行的任务：向 Agent 发 session/cancel（由 session 执行器处理），
/// 若任务不在本进程执行（孤立 running）则直接按已终止回收
pub(crate) fn task_cancel(host: &Host, root: String, id: String) -> Result<String, String> {
    let root_p = clean_dir(&root);
    let token = host.running().lock().unwrap().get(&id).cloned();
    if let Some(tok) = token {
        tok.cancel();
        host.deny_key(&format!("task:{id}"), "任务已取消");
        emit_task_changed(host, &root_p, "task_cancel_requested", Some(&id));
        return Ok("已请求取消".to_string());
    }
    let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
    if t.status != "running" {
        return Err("任务没有在执行中".to_string());
    }
    let now = chrono::Utc::now().timestamp();
    task::update_task(&root_p, &id, |cur| {
        cur.status = "terminated".to_string();
        cur.last_error = None;
        cur.note = Some("任务不在执行中，已按孤立任务终止".to_string());
    })?;
    taskmeta::update(&root_p, &id, |m| m.ended_at = now)?;
    clear_unattended(&root_p, &id);
    if let Some(cur) = task::get_task(&root_p, &id) {
        let _ = gitmaint::cleanup_terminal_task_worktree(&root_p, &cur);
        commands::review::kill_task(root_p.to_string_lossy().as_ref(), &id);
    }
    host.notify(NoticeOp::RunningRemove, NoticeKind::Info, Some(&id), "", "");
    host.notify(NoticeOp::ConfirmRemove, NoticeKind::Info, Some(&id), "", "");
    emit_task_changed(host, &root_p, "task_terminated", Some(&id));
    Ok("已终止孤立任务".to_string())
}

/// 任务执行中插话：补充指令立即注入当前会话（打断当前回合，在同一上下文里继续完成）
pub(crate) fn task_interject(
    host: &Host,
    root: String,
    id: String,
    text: String,
) -> Result<String, String> {
    let root_p = clean_dir(&root);
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err("插话内容不能为空".to_string());
    }
    if text.chars().count() > 4000 {
        return Err("插话内容最多 4000 字".to_string());
    }
    let token = host.running().lock().unwrap().get(&id).cloned();
    let Some(tok) = token else {
        let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        if t.status == "running" {
            return Err("任务不在本进程执行，无法插话".to_string());
        }
        return Err("任务没有在执行中".to_string());
    };
    tok.interject(text);
    Ok("已发送插话".to_string())
}

#[cfg(test)]
mod tests {
    use coloop_core::task::{self, Task};

    #[tokio::test]
    async fn task_detail_missing_id_returns_error() {
        let dir =
            std::env::temp_dir().join(format!("coloop-detail-missing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let err = super::task_detail(dir.to_string_lossy().into(), "t-none".into())
            .await
            .unwrap_err();
        assert!(err.contains("任务不存在：t-none"), "错误信息不符：{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn tasks_export_writes_json_file() {
        let dir = std::env::temp_dir().join(format!("coloop-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let t = Task {
            id: "t-export".into(),
            title: "导出".into(),
            goal: "g".into(),
            ..Default::default()
        };
        task::upsert_task(&dir, &t).unwrap();

        let out = super::tasks_export_json(dir.to_string_lossy().into())
            .await
            .unwrap();
        let path: String = out["path"].as_str().unwrap().to_string();
        assert!(std::path::Path::new(&path).exists());
        assert_eq!(out["count"], 1);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("t-export"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
