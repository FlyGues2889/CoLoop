use super::*;
use crate::commands::gates::verify_acceptance_with_ai;
use crate::*;
use coloop_core::journal;

/// 继续会话：用 session/load 在原会话里续聊（失败 / 终止 / 待审查 / 已完成 / 已合并任务可用，可带补充说明）
/// 可同时覆盖 Agent 平台、模型与思考强度；切换平台时自动改为新会话并带入原任务上下文。
/// `reuse`：`previous`（默认，复用上轮上下文）| `fresh`（全新开始，不带旧回复 / 交接 / 旧分支上下文）。
pub(crate) async fn task_resume(
    host: &Host,
    root: String,
    id: String,
    ask_timeout: Option<u64>,
    note: Option<String>,
    overrides: Option<TaskRunOverrides>,
    reuse: Option<String>,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let out = task_dispatch_impl(
        host,
        root,
        id.clone(),
        ask_timeout,
        Some(note),
        None,
        false,
        false,
        overrides,
        reuse,
        false,
    )
    .await?;
    maybe_start_relay_continuation(host, &root_p, &id, ask_timeout);
    Ok(out)
}

/// 带补充说明重新派发：不支持 session/load 或缺少 session_id 的 Agent 降级路径。
/// 保留原任务书与上一次回复作为引用，带上用户补充说明开新会话；询问类只读任务同样适用并保持只读。
/// 同样支持覆盖 Agent 平台、模型与思考强度。
/// `reuse`：`previous`（默认）| `fresh`（全新开始，不带旧回复 / 交接 / 旧分支上下文）。
pub(crate) async fn task_redispatch(
    host: &Host,
    root: String,
    id: String,
    ask_timeout: Option<u64>,
    note: Option<String>,
    overrides: Option<TaskRunOverrides>,
    reuse: Option<String>,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let out = task_dispatch_impl(
        host,
        root,
        id.clone(),
        ask_timeout,
        None,
        Some(note.unwrap_or_default()),
        true,
        false,
        overrides,
        reuse,
        false,
    )
    .await?;
    maybe_start_relay_continuation(host, &root_p, &id, ask_timeout);
    Ok(out)
}

/// 手动标记任务完成：系统未识别到 Agent 完成时由人工兜底收尾，并级联完成引用的旧任务
pub(crate) async fn task_mark_complete(
    host: &Host,
    root: String,
    id: String,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let emit_root = root_p.clone();
    let tid = id.clone();
    let host_bg = host.clone();
    let enriched = tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let cur = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        if cur.status == "running" {
            return Err("任务正在执行中，请先取消执行或等待结束再标记完成".to_string());
        }
        if task::is_done_status(&cur.status) {
            return Err(format!(
                "任务已是「{}」，无需重复标记完成",
                task::status_label(&cur.status)
            ));
        }
        let (saved, cascaded) = task::complete_task(&root_p, &id, Some("已手动标记完成"))?;
        clear_unattended(&root_p, &saved.id);
        for c in &cascaded {
            clear_unattended(&root_p, &c.id);
        }
        let _ = gitmaint::cleanup_terminal_task_worktree(&root_p, &saved);
        commands::review::kill_task(root_p.to_string_lossy().as_ref(), &saved.id);
        if !cascaded.is_empty() {
            notify_cascaded(&host_bg, &root_p, &cascaded);
        }
        let saved = task::get_task(&root_p, &saved.id).unwrap_or(saved);
        Ok(taskmeta::enrich_task(&root_p, &saved))
    })
    .await
    .map_err(|e| format!("标记完成失败：{e}"))??;
    host.notify(
        NoticeOp::ConfirmRemove,
        NoticeKind::Info,
        Some(&tid),
        "",
        "",
    );
    emit_task_changed(host, &emit_root, "task_completed", Some(&tid));
    Ok(enriched)
}

/// 重放单个收尾 outbox 步骤（仅安全可重试集合内的 failed 步骤）。
async fn replay_outbox(
    root: &Path,
    task: &Task,
    job: &journal::OutboxItem,
) -> Result<String, String> {
    match job.kind.as_str() {
        "sync_main" => {
            let branch = task
                .branch
                .as_deref()
                .ok_or_else(|| "缺少任务分支，无法同步主分支".to_string())?;
            let wt = task
                .worktree
                .as_deref()
                .map(PathBuf::from)
                .ok_or_else(|| "缺少任务 worktree，无法同步主分支".to_string())?;
            let sync = gitmaint::sync_task_branch_with_main(root, task, branch, &wt);
            Ok(sync.note)
        }
        "verify_acceptance" => {
            let agent = AgentId::parse(&task.agent)
                .ok_or_else(|| format!("任务未指定有效 Agent：{}", task.agent))?;
            let ws = task
                .worktree
                .as_deref()
                .map(PathBuf::from)
                .unwrap_or_else(|| root.to_path_buf());
            let items = verify_acceptance_with_ai(
                root,
                agent,
                &ws,
                task.sectors.clone(),
                task.model.clone(),
                task,
                &task.changed_files,
                task.last_reply.as_deref().unwrap_or(""),
            )
            .await?;
            let total = items.len();
            let passed = items.iter().filter(|a| a.done).count();
            task::update_task(root, &task.id, |cur| cur.acceptance = items.clone())?;
            Ok(format!(
                "AI 已逐条验证验收标准：{passed}/{total} 条通过并打勾"
            ))
        }
        "cascade_refs" => {
            let cascaded = task::cascade_referenced(root, &task.id)?;
            Ok(format!("级联 {} 个引用任务", cascaded.len()))
        }
        "cleanup_worktree" => Ok(gitmaint::cleanup_terminal_task_worktree(root, task)
            .unwrap_or_else(|| "已检查终态 worktree".to_string())),
        other => Err(format!("步骤 {other} 不在安全可重试集合内")),
    }
}

/// 重试安全集合内的 failed 收尾步骤；uncertain / interrupted 步骤绝不自动重试。
pub(crate) async fn task_outbox_retry(
    _host: &Host,
    root: String,
    id: String,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let Some(task) = task::get_task(&root_p, &id) else {
        return Err(format!("任务不存在：{id}"));
    };
    if task.status == "running" {
        return Err("任务正在执行中".to_string());
    }
    let jobs: Vec<journal::OutboxItem> = journal::list_outbox(&root_p, &id)
        .unwrap_or_default()
        .into_iter()
        .filter(|o| o.status == "failed" && journal::is_retryable_kind(&o.kind))
        .collect();
    let mut retried: Vec<String> = Vec::new();
    for job in jobs {
        let outcome = replay_outbox(&root_p, &task, &job).await;
        let ok = outcome.is_ok();
        let msg = outcome.unwrap_or_else(|e| e);
        let _ = journal::finish_outbox(&root_p, job.id, ok, &msg);
        retried.push(job.kind.clone());
    }
    let saved = task::get_task(&root_p, &id).unwrap_or(task);
    let settlement = crate::settlement::derive(&root_p, &saved)
        .map(|s| serde_json::to_value(s).unwrap_or(serde_json::Value::Null))
        .unwrap_or(serde_json::Value::Null);
    Ok(serde_json::json!({ "retried": retried, "settlement": settlement }))
}

/// 人工确认外部副作用结果已生效：写 result_confirmed 事件，结算状态覆盖为 complete。
pub(crate) async fn task_result_confirm(
    _host: &Host,
    root: String,
    id: String,
    note: Option<String>,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let _ = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
    let note = note.unwrap_or_default().trim().to_string();
    journal::append(
        &root_p,
        &journal::NewEvent {
            task_id: id.clone(),
            kind: journal::EV_RESULT_CONFIRMED.into(),
            payload: serde_json::json!({ "note": note }),
            outbox: vec![],
        },
    )?;
    let saved = task::get_task(&root_p, &id).unwrap();
    let settlement = crate::settlement::derive(&root_p, &saved)
        .map(|s| serde_json::to_value(s).unwrap_or(serde_json::Value::Null))
        .unwrap_or(serde_json::Value::Null);
    Ok(serde_json::json!({ "settlement": settlement }))
}

/// 读取任务最近一条上下文清单（manifest）；没有则返回 null。
pub(crate) async fn task_context_manifest(
    root: String,
    id: String,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let _ = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
    Ok(crate::manifest::last_manifest(&root_p, &id).unwrap_or(serde_json::Value::Null))
}

/// 组装「上轮回复引用」prompt 片段。`reuse_fresh` 为 true 时不带上轮回复（返回空串）；
/// 旧回复仍保留在任务历史与 journal 中，只是不进入本次 prompt。
pub(crate) fn prev_reply_block(prev_reply: &str, reuse_fresh: bool) -> String {
    if reuse_fresh {
        return String::new();
    }
    let prev_reply = prev_reply.trim();
    if prev_reply.is_empty() {
        return String::new();
    }
    let excerpt: String = prev_reply.chars().take(4000).collect();
    let mut block = String::from(
        "\n\n此前已有一轮执行。上一次的回复如下（仅作背景引用，请在此基础上继续处理，不要简单重复）：\n",
    );
    block.push_str(&excerpt);
    if prev_reply.chars().count() > 4000 {
        block.push_str("\n…（以上引用已截断）");
    }
    block.push('\n');
    block
}

/// 合并备注：保留已有备注，追加新说明（已包含时不重复追加）
pub(crate) fn append_note_text(existing: Option<&str>, addition: &str) -> String {
    let addition = addition.trim();
    let old = existing.map(str::trim).filter(|s| !s.is_empty());
    match old {
        Some(old) if addition.is_empty() || old.contains(addition) => old.to_string(),
        Some(old) => format!("{old}；{addition}"),
        None => addition.to_string(),
    }
}
