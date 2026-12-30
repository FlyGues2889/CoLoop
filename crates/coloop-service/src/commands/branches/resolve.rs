use super::merge::{BranchOpResult, branch_op_json, task_of_branch};
use crate::commands::orchestrator::task_dispatch_impl;
use crate::*;
pub(crate) enum ResolvePrep {
    Ready { conflicts: Vec<String> },
    Done { message: String },
}

pub(crate) fn task_worktree_path(root: &Path, t: &Task) -> Option<PathBuf> {
    if let Some(w) = t
        .worktree
        .as_ref()
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
    {
        return Some(w);
    }
    if let Some(b) = t.branch.as_deref()
        && let Some(w) = worktree_of(root, b)
    {
        return Some(w);
    }
    let fallback = isolation_root(root).join(&t.id);
    if fallback.is_dir() {
        Some(fallback)
    } else {
        None
    }
}

pub(crate) fn resolve_conflict_prompt(conflicts: &[String]) -> String {
    let list: Vec<String> = conflicts.iter().map(|c| format!("- {c}")).collect();
    format!(
        "主分支已更新，当前任务分支与主分支存在冲突。冲突文件：\n{}\n\n请先读冲突文件（含 <<<<<<< / ======= / >>>>>>> 标记），结合原任务目标保留双方有效改动并解决冲突；\n不要执行 git merge --abort，不要修改主工作区；完成后运行相关验证并把结果提交到当前任务分支。",
        list.join("\n")
    )
}

/// 让任务原来的 Agent 在任务 worktree 里解决与主分支的合并冲突（沿用原会话续聊）
pub(crate) async fn task_resolve_conflict(
    host: &Host,
    root: String,
    id: String,
    ask_timeout: Option<u64>,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    if !is_git_repo(&root_p) {
        return Err("当前项目不是 Git 仓库".to_string());
    }
    let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
    let branch = t
        .branch
        .clone()
        .filter(|b| !b.trim().is_empty())
        .ok_or_else(|| "这个任务没有任务分支（未在 Git 仓库中执行）".to_string())?;
    if !matches!(t.status.as_str(), "review" | "failed" | "terminated") {
        return Err(format!(
            "只有待审查、失败或已终止的任务可以让 Agent 解决冲突（当前：{}）",
            task::status_label(&t.status)
        ));
    }
    let agent =
        AgentId::parse(&t.agent).ok_or_else(|| format!("任务未指定有效 Agent：{}", t.agent))?;
    ensure_agent_ready(&agent)?;
    workbuddy_guard(&agent, &root_p)?;

    // 先占位，避免重复点击并发进入准备流程
    let placeholder = session::CancelToken::new();
    {
        let running_arc = host.running();
        let mut running = running_arc.lock().unwrap();
        if running.contains_key(&id) {
            return Err("任务正在执行中".to_string());
        }
        running.insert(id.clone(), placeholder);
    }

    let prep_res = async {
        let _git_guard = MAIN_GIT_LOCK.lock().await;
        let root_c = root_p.clone();
        let id_c = id.clone();
        let branch_c = branch.clone();
        let t_c = t.clone();
        tokio::task::spawn_blocking(move || -> Result<ResolvePrep, String> {
            if !branch_exists(&root_c, &branch_c) {
                return Err(format!("任务分支不存在：{branch_c}"));
            }
            let wt_root = isolation_root(&root_c);
            let (b, wt) = ensure_task_worktree(&root_c, t_c.sector.as_deref(), &t_c.id, &wt_root)?;
            if b != branch_c {
                return Err(format!(
                    "任务 worktree 分支不一致：期望 {branch_c}，实际 {b}"
                ));
            }
            let msg = format!("task({}): {}", t_c.id, t_c.title);
            if merge_head_exists(&wt) {
                // 上次解决被中断：不重新 merge，直接读当前冲突继续
                let unresolved = unmerged_paths(&wt);
                if !unresolved.is_empty() {
                    let existing = taskmeta::get(&root_c, &id_c).merge_state;
                    let main_head = existing
                        .as_ref()
                        .map(|m| m.main_head.clone())
                        .filter(|h| !h.is_empty())
                        .unwrap_or_default();
                    let started_at = existing.map(|m| m.started_at).unwrap_or(0);
                    taskmeta::update(&root_c, &id_c, |m| {
                        m.merge_state = Some(taskmeta::MergeState {
                            main_head: main_head.clone(),
                            conflicts: unresolved.clone(),
                            started_at: if started_at > 0 {
                                started_at
                            } else {
                                chrono::Utc::now().timestamp()
                            },
                        });
                    })?;
                    return Ok(ResolvePrep::Ready {
                        conflicts: unresolved,
                    });
                }
                // 冲突已解决但没提交：补合并提交
                commit_task_worktree(&root_c, &wt, &branch_c, &msg)?;
                if merge_head_exists(&wt) {
                    finalize_worktree_merge(&wt)?;
                }
                taskmeta::update(&root_c, &id_c, |m| m.merge_state = None)?;
                return Ok(ResolvePrep::Done {
                    message: "主分支已并入，无冲突，重新预检即可".to_string(),
                });
            }

            // 工作区还有未提交改动：先落到任务分支
            commit_task_worktree(&root_c, &wt, &branch_c, &msg)?;
            let pre = branch_precheck(&root_c, &branch_c);
            if pre.clean {
                taskmeta::update(&root_c, &id_c, |m| m.merge_state = None)?;
                return Ok(ResolvePrep::Done {
                    message: "无冲突，可直接合并".to_string(),
                });
            }
            let target = pre.target.clone();
            let main_head = rev_parse(&root_c, &target).unwrap_or_default();
            let attempt = worktree_merge_main(&wt, &target);
            if attempt.merged {
                taskmeta::update(&root_c, &id_c, |m| m.merge_state = None)?;
                return Ok(ResolvePrep::Done {
                    message: "主分支已并入，无冲突，重新预检即可".to_string(),
                });
            }
            if attempt.conflicts.is_empty() {
                let _ = abort_worktree_merge(&wt);
                return Err(format!("合并主分支失败：{}", attempt.error));
            }
            let now = chrono::Utc::now().timestamp();
            taskmeta::update(&root_c, &id_c, |m| {
                m.merge_state = Some(taskmeta::MergeState {
                    main_head,
                    conflicts: attempt.conflicts.clone(),
                    started_at: now,
                });
            })?;
            Ok(ResolvePrep::Ready {
                conflicts: attempt.conflicts,
            })
        })
        .await
        .map_err(|e| format!("准备解决冲突失败：{e}"))?
    }
    .await;

    let prep = match prep_res {
        Ok(p) => p,
        Err(e) => {
            host.running().lock().unwrap().remove(&id);
            return Err(e);
        }
    };
    let conflicts = match prep {
        ResolvePrep::Done { message } => {
            host.running().lock().unwrap().remove(&id);
            return Ok(serde_json::json!({ "dispatched": false, "message": message }));
        }
        ResolvePrep::Ready { conflicts } => conflicts,
    };

    let mut prompt = resolve_conflict_prompt(&conflicts);
    let can_resume = agent.supports_session_resume()
        && !t
            .session_id
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty();
    // 不支持续聊或没有历史会话可续时，新会话要带上任务目标，避免 Agent 不知道要保留什么改动
    if !can_resume {
        let goal = t.goal.trim();
        if !goal.is_empty() {
            prompt = format!(
                "任务「{}」的原任务说明：\n{}\n\n{}",
                t.title.trim(),
                goal,
                prompt
            );
        }
    }
    let res = if can_resume {
        task_dispatch_impl(
            host,
            root.clone(),
            id.clone(),
            ask_timeout,
            Some(Some(prompt)),
            None,
            false,
            true,
            None,
            None,
            false,
        )
        .await
    } else {
        task_dispatch_impl(
            host,
            root.clone(),
            id.clone(),
            ask_timeout,
            None,
            Some(prompt),
            true,
            true,
            None,
            None,
            false,
        )
        .await
    };
    // 派发在插入新取消令牌前就失败时，清掉占位令牌
    host.running().lock().unwrap().remove(&id);
    res
}

/// 任务冲突解决进度：已解决 x / y 与剩余未解决文件
pub(crate) async fn task_resolve_state(
    root: String,
    id: String,
) -> Result<serde_json::Value, String> {
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        let meta = taskmeta::get(&root_p, &id);
        let Some(ms) = meta.merge_state else {
            return Ok(serde_json::json!({
                "in_progress": false,
                "conflicts": [],
                "unresolved": [],
                "main_head": "",
            }));
        };
        let unresolved = task::get_task(&root_p, &id)
            .and_then(|t| task_worktree_path(&root_p, &t))
            .map(|wt| unmerged_paths(&wt))
            .unwrap_or_else(|| ms.conflicts.clone());
        Ok(serde_json::json!({
            "in_progress": true,
            "conflicts": ms.conflicts,
            "unresolved": unresolved,
            "main_head": ms.main_head,
        }))
    })
    .await
    .map_err(|e| format!("读取冲突解决进度失败：{e}"))?
}

/// 放弃解决冲突：停止仍在运行的 Agent，执行 merge --abort 并清空 merge_state
pub(crate) async fn task_abort_resolve(
    host: &Host,
    root: String,
    id: String,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let token = host.running().lock().unwrap().get(&id).cloned();
    if let Some(tok) = token {
        tok.cancel();
        host.deny_key(&format!("task:{id}"), "已放弃解决冲突");
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(200)).await;
            if !host.running().lock().unwrap().contains_key(&id) {
                break;
            }
        }
        if host.running().lock().unwrap().contains_key(&id) {
            return Err("Agent 仍在停止中，请稍后重试".to_string());
        }
    }
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        if let Some(wt) = task_worktree_path(&root_p, &t)
            && merge_head_exists(&wt)
        {
            abort_worktree_merge(&wt).map_err(|e| format!("放弃解决冲突失败：{e}"))?;
        }
        taskmeta::update(&root_p, &id, |m| m.merge_state = None)?;
        Ok(serde_json::json!({ "message": "已放弃解决冲突，任务分支已恢复原状" }))
    })
    .await
    .map_err(|e| format!("放弃解决冲突失败：{e}"))?
}

/// 普通分支：在临时 worktree 里合并主分支留下冲突，供手动解决（不碰主工作区）
pub(crate) async fn branch_resolve_open(
    root: String,
    branch: String,
) -> Result<serde_json::Value, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        if !is_git_repo(&root_p) {
            return Err("当前项目不是 Git 仓库".to_string());
        }
        if !branch_exists(&root_p, &branch) {
            return Err(format!("分支不存在：{branch}"));
        }
        if current_branch(&root_p) == branch {
            return Err("不能对当前所在分支打开临时解决 worktree".to_string());
        }
        if let Some(wt) = worktree_of(&root_p, &branch) {
            return Err(format!("分支 {branch} 已有 worktree：{}", wt.display()));
        }
        let pre = branch_precheck(&root_p, &branch);
        if pre.clean {
            return Err("与主分支无冲突，可直接合并".to_string());
        }
        let target = pre.target.clone();
        let dir = resolve_worktree_path(&root_p, &branch);
        if dir.exists() {
            return Err(format!("临时解决目录已存在：{}", dir.display()));
        }
        if let Some(p) = dir.parent() {
            std::fs::create_dir_all(p).map_err(|e| format!("创建临时解决目录失败：{e}"))?;
        }
        let dir_s = dir.to_string_lossy().to_string();
        worktree_add(&root_p, &dir, &branch)?;
        let attempt = worktree_merge_main(&dir, &target);
        if attempt.merged {
            return Ok(serde_json::json!({ "path": dir_s, "conflicts": [] }));
        }
        if attempt.conflicts.is_empty() {
            let _ = abort_worktree_merge(&dir);
            let _ = worktree_remove_force(&root_p, &dir);
            return Err(format!("合并主分支失败：{}", attempt.error));
        }
        Ok(serde_json::json!({
            "path": dir_s,
            "conflicts": attempt.conflicts,
        }))
    })
    .await
    .map_err(|e| format!("打开临时解决 worktree 失败：{e}"))?
}

/// 分支的冲突解决进度（实时读 worktree 的未解决路径）
pub(crate) async fn branch_resolve_state(
    root: String,
    branch: String,
) -> Result<serde_json::Value, String> {
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        let Some(wt) = worktree_of(&root_p, &branch) else {
            return Ok(serde_json::json!({
                "in_progress": false,
                "path": "",
                "conflicts": [],
                "unresolved": [],
                "main_head": "",
            }));
        };
        let in_progress = merge_head_exists(&wt) || has_unmerged_conflicts(&wt);
        let unresolved = unmerged_paths(&wt);
        Ok(serde_json::json!({
            "in_progress": in_progress,
            "path": wt.to_string_lossy().to_string(),
            "conflicts": unresolved,
            "unresolved": unresolved,
            "main_head": "",
        }))
    })
    .await
    .map_err(|e| format!("读取冲突解决进度失败：{e}"))?
}

/// 关闭普通分支的临时解决 worktree：先放弃合并，再移除临时 worktree（不碰任务 worktree）
pub(crate) async fn branch_resolve_close(
    root: String,
    branch: String,
) -> Result<serde_json::Value, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        let wt = worktree_of(&root_p, &branch).ok_or_else(|| "该分支没有 worktree".to_string())?;
        let resolve_root = isolation_root(&root_p).join("_resolve");
        let wt_cmp = wt.canonicalize().unwrap_or_else(|_| wt.clone());
        let res_cmp = resolve_root
            .canonicalize()
            .unwrap_or_else(|_| resolve_root.clone());
        if !wt_cmp.starts_with(&res_cmp) {
            return Err(format!(
                "分支 {branch} 的 worktree 不是临时解决目录，拒绝关闭：{}",
                wt.display()
            ));
        }
        if merge_head_exists(&wt) {
            abort_worktree_merge(&wt).map_err(|e| format!("放弃解决冲突失败：{e}"))?;
        }
        worktree_remove_force(&root_p, &wt)?;
        Ok(serde_json::json!({
            "message": format!("已关闭临时解决 worktree：{}", wt.display()),
        }))
    })
    .await
    .map_err(|e| format!("关闭临时解决 worktree 失败：{e}"))?
}

/// 删除分支（先移除它的 worktree）；关联任务置为已终止
pub(crate) async fn branch_delete_run(
    host: &Host,
    root: String,
    branch: String,
    force: Option<bool>,
) -> Result<serde_json::Value, String> {
    let root_out = clean_dir(&root);
    let emit_root = root_out.clone();
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    let res = tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        if !is_git_repo(&root_p) {
            return Err("当前项目不是 Git 仓库".to_string());
        }
        let msg = delete_branch(&root_p, &branch, force.unwrap_or(false))?;

        let mut t = task_of_branch(&root_p, &branch);
        if let Some(task) = t.as_mut() {
            task.status = "terminated".to_string();
            task.worktree = None;
            task.note = Some(msg.clone());
            task.updated_at = chrono::Utc::now().timestamp();
            let _ = task::upsert_task(&root_p, task);
            let _ = taskmeta::update(&root_p, &task.id, |meta| meta.merge_state = None);
            clear_unattended(&root_p, &task.id);
        }
        Ok(BranchOpResult {
            message: msg,
            branch,
            task: t,
            cascaded: Vec::new(),
        })
    })
    .await
    .map_err(|e| format!("删除分支失败：{e}"))??;
    if let Some(task) = &res.task {
        emit_task_changed(host, &emit_root, "task_terminated", Some(&task.id));
    }
    Ok(branch_op_json(&root_out, res))
}

/// 手动标记分支完成：把分支关联的任务置为已完成，并级联完成它引用的旧任务
pub(crate) fn branch_mark_complete(
    host: &Host,
    root: String,
    branch: String,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let t = task_of_branch(&root_p, &branch)
        .ok_or_else(|| format!("该分支未关联任务，无法标记完成：{branch}"))?;
    if t.status == "running" {
        return Err("任务正在执行中，请先取消执行或等待结束再标记完成".to_string());
    }
    if task::is_done_status(&t.status) {
        return Err(format!(
            "任务已是「{}」，无需重复标记完成",
            task::status_label(&t.status)
        ));
    }
    let (saved, cascaded) = task::complete_task(&root_p, &t.id, Some("分支已手动标记完成"))?;
    clear_unattended(&root_p, &t.id);
    for c in &cascaded {
        clear_unattended(&root_p, &c.id);
    }
    let _ = gitmaint::cleanup_terminal_task_worktree(&root_p, &saved);
    let saved = task::get_task(&root_p, &saved.id).unwrap_or(saved);
    notify_cascaded(host, &root_p, &cascaded);
    host.notify(
        NoticeOp::ConfirmRemove,
        NoticeKind::Info,
        Some(&saved.id),
        "",
        "",
    );
    for c in &cascaded {
        host.notify(
            NoticeOp::ConfirmRemove,
            NoticeKind::Info,
            Some(&c.id),
            "",
            "",
        );
    }
    emit_task_changed(host, &root_p, "task_completed", Some(&saved.id));
    Ok(branch_op_json(
        &root_p,
        BranchOpResult {
            message: format!("已标记完成：{branch}"),
            branch,
            task: Some(saved),
            cascaded,
        },
    ))
}
