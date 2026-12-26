//! 分支与仓库操作命令：预检、解冲突、提交图、暂存、撤销等。

use crate::*;
use crate::commands::orchestrator::{apply_merge_opt, contract_check, task_dispatch_impl, MergeErr, MergeOpt};
#[derive(Serialize)]
pub(crate) struct BranchOpResult {
    message: String,
    branch: String,
    task: Option<Task>,
    #[serde(default)]
    cascaded: Vec<Task>,
}

/// 合并/删除前把 CoLoop 自己的项目配置提交掉（运行态文件不在此列），返回仍然脏着的文件
pub(crate) fn commit_state_files(root: &Path, label: &str) -> Result<Vec<String>, String> {
    let dirty = dirty_paths(root);
    let state_files: Vec<String> = dirty
        .iter()
        .filter(|p| p.starts_with(".project-os/") && !gitmaint::is_runtime_state_path(p))
        .cloned()
        .collect();
    if !state_files.is_empty() {
        commit_paths(
            root,
            &state_files,
            &format!("chore(coloop): 保存项目配置（{label}）"),
        )?;
    }
    Ok(dirty_paths(root))
}

pub(crate) fn task_of_branch(root: &Path, branch: &str) -> Option<Task> {
    task::load_tasks(root)
        .into_iter()
        .find(|t| t.branch.as_deref() == Some(branch))
}

pub(crate) fn branch_op_json(root: &Path, res: BranchOpResult) -> serde_json::Value {
    serde_json::json!({
        "message": res.message,
        "branch": res.branch,
        "task": res.task.as_ref().map(|t| taskmeta::enrich_task(root, t)),
        "cascaded": taskmeta::enrich_tasks(root, &res.cascaded),
    })
}

/// 合并前计划：提交状态文件后计算分支改动、脏文件、重叠与冲突（只读，不改主工作区文件）
#[tauri::command]
pub(crate) async fn branch_merge_plan(root: String, branch: String) -> Result<serde_json::Value, String> {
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
            return Err("不能合并当前所在分支".to_string());
        }
        // 任务分支：先把 worktree 中未提交的改动补提交到分支，让计划里的领先数、改动与冲突预检
        // 和实际合并保持一致；冲突解决中或任务执行中不补提交，避免把半成品提前落盘
        if let Some(mut task) = task_of_branch(&root_p, &branch) {
            let meta = taskmeta::get(&root_p, &task.id);
            if meta.merge_state.is_none() && task.status != "running" {
                if gitmaint::commit_pending_task_worktree(&root_p, &mut task, &branch)?.is_some() {
                    let _ = task::upsert_task(&root_p, &task);
                }
            }
        }
        let _ = commit_state_files(&root_p, &branch)?;
        let plan = merge_plan(&root_p, &branch);
        Ok(serde_json::json!(plan))
    })
    .await
    .map_err(|e| format!("读取合并计划失败：{e}"))?
}

/// 合并任意分支到主分支：按合并计划处理脏改动，冲突预检不通过则拒绝
#[tauri::command]
pub(crate) async fn branch_merge_run(
    app: AppHandle,
    state: State<'_, AppState>,
    root: String,
    branch: String,
    opt: Option<MergeOpt>,
) -> Result<serde_json::Value, MergeErr> {
    let root_out = clean_dir(&root);
    let opt = opt.unwrap_or_default();
    let running = state.running.clone();
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    let res = tokio::task::spawn_blocking(move || -> Result<BranchOpResult, MergeErr> {
        let root_p = clean_dir(&root);
        if !is_git_repo(&root_p) {
            return Err("当前项目不是 Git 仓库".to_string().into());
        }
        let mut branch_task = task_of_branch(&root_p, &branch);
        if let Some(task) = &branch_task {
            // 任务执行中（含解决冲突）不允许合并半成品
            if task.status == "running" || running.lock().unwrap().contains_key(&task.id) {
                return Err("任务正在执行中，等执行结束再合并".to_string().into());
            }
            if taskmeta::get(&root_p, &task.id).merge_state.is_some() {
                return Err("任务正在解决合并冲突，请先完成或放弃冲突解决".to_string().into());
            }
            // 前置任务校验：引用的任务必须全部已合并或已完成
            let all_tasks = task::load_tasks(&root_p);
            if let Some(reason) = taskmeta::refs_block_reason(&all_tasks, task) {
                return Err(reason.into());
            }
            contract_check(&root_p, task)?;
            if let Some(reason) = contract_verify::block_reason(&root_p, task) {
                return Err(reason.into());
            }
        }
        // 合并前兜底：任务 worktree 里未提交的改动先落到任务分支（补提交后再校验测试门禁）
        let mut pending_note: Option<String> = None;
        let mut branch_files: Vec<String> = Vec::new();
        if let Some(task) = branch_task.as_mut() {
            if let Some(note) = gitmaint::commit_pending_task_worktree(&root_p, task, &branch)? {
                let _ = task::upsert_task(&root_p, task);
                pending_note = Some(note);
            }
            if task.changed_files.is_empty() {
                branch_files = gitmaint::branch_changed_files(&root_p, &branch);
            }
        }
        if let Some(task) = &branch_task {
            // 测试门禁：未配置时须前端确认（allow_unconfigured_gate）后才放行；已配置时未运行、未通过或过期一律拒绝
            if let Some(reason) = taskmeta::gate_block_reason(
                &root_p,
                task,
                &branch,
                opt.allow_unconfigured_gate,
            ) {
                return Err(reason.into());
            }
        }
        let skipped_gate =
            branch_task.is_some() && !gate::load_config(&root_p).is_configured();
        let _left = commit_state_files(&root_p, &branch)?;
        let mut m = apply_merge_opt(&root_p, &branch, &format!("merge {branch}"), &opt)?;

        // 任务分支合并后清理 worktree 与分支；普通分支只在不领先（没有新提交可合并）时顺手清理
        let is_task_branch = branch_task.is_some();
        let cleanup_note = if is_task_branch || m.already_merged {
            cleanup_merged_branch(&root_p, &branch)
        } else {
            String::new()
        };
        if (m.already_merged || cleanup_note.contains("未能")) && !cleanup_note.is_empty() {
            m.message = format!("{}；{}", m.message, cleanup_note);
        }
        if skipped_gate {
            m.message = format!("{}（测试门禁未配置，已确认跳过）", m.message);
        }
        if let Some(n) = pending_note {
            m.message = format!("{n}；{}", m.message);
        }

        let mut t = branch_task;
        let mut cascaded = Vec::new();
        if let Some(task) = t.as_mut() {
            gitmaint::record_task_changed_files(task, branch_files);
            task.status = "merged".to_string();
            task.worktree = None;
            task.note = Some(m.message.clone());
            task.updated_at = chrono::Utc::now().timestamp();
            let _ = task::upsert_task(&root_p, task);
            let _ = taskmeta::update(&root_p, &task.id, |meta| meta.merge_state = None);
            clear_unattended(&root_p, &task.id);
            cascaded = task::cascade_referenced(&root_p, &task.id).unwrap_or_default();
            for c in &cascaded {
                clear_unattended(&root_p, &c.id);
            }
        }
        Ok(BranchOpResult {
            message: m.message,
            branch,
            task: t,
            cascaded,
        })
    })
    .await
    .map_err(|e| MergeErr::Text(format!("合并失败：{e}")))??;
    notify_cascaded(&app, &root_out, &res.cascaded);
    Ok(branch_op_json(&root_out, res))
}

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
    if let Some(b) = t.branch.as_deref() {
        if let Some(w) = worktree_of(root, b) {
            return Some(w);
        }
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
#[tauri::command]
pub(crate) async fn task_resolve_conflict(
    app: AppHandle,
    state: State<'_, AppState>,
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
    let agent = AgentId::parse(&t.agent).ok_or_else(|| format!("任务未指定有效 Agent：{}", t.agent))?;
    ensure_agent_ready(&agent)?;
    workbuddy_guard(&agent, &root_p)?;

    // 先占位，避免重复点击并发进入准备流程
    let placeholder = session::CancelToken::new();
    {
        let mut running = state.running.lock().unwrap();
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
                return Err(format!("任务 worktree 分支不一致：期望 {branch_c}，实际 {b}"));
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
            state.running.lock().unwrap().remove(&id);
            return Err(e);
        }
    };
    let conflicts = match prep {
        ResolvePrep::Done { message } => {
            state.running.lock().unwrap().remove(&id);
            return Ok(serde_json::json!({ "dispatched": false, "message": message }));
        }
        ResolvePrep::Ready { conflicts } => conflicts,
    };

    let mut prompt = resolve_conflict_prompt(&conflicts);
    // 没有历史会话可续时，新会话要带上任务目标，避免 Agent 不知道要保留什么改动
    if t.session_id.as_deref().map(str::trim).unwrap_or("").is_empty() {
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
    let res = task_dispatch_impl(
        app,
        state.inner(),
        root.clone(),
        id.clone(),
        ask_timeout,
        Some(Some(prompt)),
        None,
        false,
        true,
        None,
    )
    .await;
    // 派发在插入新取消令牌前就失败时，清掉占位令牌
    state.running.lock().unwrap().remove(&id);
    res
}

/// 任务冲突解决进度：已解决 x / y 与剩余未解决文件
#[tauri::command]
pub(crate) async fn task_resolve_state(root: String, id: String) -> Result<serde_json::Value, String> {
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
#[tauri::command]
pub(crate) async fn task_abort_resolve(
    state: State<'_, AppState>,
    root: String,
    id: String,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let token = state.running.lock().unwrap().get(&id).cloned();
    if let Some(tok) = token {
        tok.cancel();
        state
            .gate
            .lock()
            .unwrap()
            .deny_key(&format!("task:{id}"), "已放弃解决冲突");
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(200)).await;
            if !state.running.lock().unwrap().contains_key(&id) {
                break;
            }
        }
        if state.running.lock().unwrap().contains_key(&id) {
            return Err("Agent 仍在停止中，请稍后重试".to_string());
        }
    }
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        if let Some(wt) = task_worktree_path(&root_p, &t) {
            if merge_head_exists(&wt) {
                abort_worktree_merge(&wt).map_err(|e| format!("放弃解决冲突失败：{e}"))?;
            }
        }
        taskmeta::update(&root_p, &id, |m| m.merge_state = None)?;
        Ok(serde_json::json!({ "message": "已放弃解决冲突，任务分支已恢复原状" }))
    })
    .await
    .map_err(|e| format!("放弃解决冲突失败：{e}"))?
}

/// 普通分支：在临时 worktree 里合并主分支留下冲突，供手动解决（不碰主工作区）
#[tauri::command]
pub(crate) async fn branch_resolve_open(root: String, branch: String) -> Result<serde_json::Value, String> {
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
#[tauri::command]
pub(crate) async fn branch_resolve_state(root: String, branch: String) -> Result<serde_json::Value, String> {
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
#[tauri::command]
pub(crate) async fn branch_resolve_close(root: String, branch: String) -> Result<serde_json::Value, String> {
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
#[tauri::command]
pub(crate) async fn branch_delete_run(
    app: AppHandle,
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
        emit_task_changed(&app, &emit_root, "task_terminated", Some(&task.id));
    }
    Ok(branch_op_json(&root_out, res))
}

/// 手动标记分支完成：把分支关联的任务置为已完成，并级联完成它引用的旧任务
#[tauri::command]
pub(crate) fn branch_mark_complete(
    app: AppHandle,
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
    notify_cascaded(&app, &root_p, &cascaded);
    if let Some(tb) = taskbar_center(&app) {
        tb.confirm_remove(&app, &saved.id);
        for c in &cascaded {
            tb.confirm_remove(&app, &c.id);
        }
    }
    emit_task_changed(&app, &root_p, "task_completed", Some(&saved.id));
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

#[tauri::command]
pub(crate) async fn branch_check(root: String, branch: String) -> Result<PrecheckResult, String> {
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        if !is_git_repo(&root_p) {
            return Err("当前项目不是 Git 仓库".to_string());
        }
        Ok(branch_precheck(&root_p, &branch))
    })
    .await
    .map_err(|e| format!("预检失败：{e}"))?
}

#[tauri::command]
pub(crate) async fn repo_refs(root: String) -> Result<serde_json::Value, String> {
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        Ok(serde_json::json!(gitops::repo_refs(&root_p)?))
    })
    .await
    .map_err(|e| format!("读取分支引用失败：{e}"))?
}

#[tauri::command]
pub(crate) async fn repo_state(root: String) -> Result<serde_json::Value, String> {
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        Ok(serde_json::json!(gitops::repo_state(&root_p)?))
    })
    .await
    .map_err(|e| format!("读取工作区状态失败：{e}"))?
}

#[tauri::command]
pub(crate) async fn commit_graph(
    root: String,
    rev_range: Option<String>,
    limit: Option<usize>,
) -> Result<serde_json::Value, String> {
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        let commits = gitops::commit_graph(
            &root_p,
            rev_range.as_deref().unwrap_or("HEAD"),
            limit.unwrap_or(80),
        )?;
        Ok(serde_json::json!(commits))
    })
    .await
    .map_err(|e| format!("读取提交图失败：{e}"))?
}

#[tauri::command]
pub(crate) async fn commit_detail(
    root: String,
    hash: String,
    file: Option<String>,
) -> Result<serde_json::Value, String> {
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        let detail = gitops::commit_detail(&root_p, &hash, file.as_deref())?;
        Ok(serde_json::json!(detail))
    })
    .await
    .map_err(|e| format!("读取提交详情失败：{e}"))?
}

#[tauri::command]
pub(crate) async fn file_diff(root: String, path: String, staged: Option<bool>) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::file_diff(&root_p, &path, staged.unwrap_or(false))
    })
    .await
    .map_err(|e| format!("读取文件差异失败：{e}"))?
}

#[tauri::command]
pub(crate) async fn stage_paths(root: String, paths: Vec<String>) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::stage_paths(&root_p, &paths)
    })
    .await
    .map_err(|e| format!("暂存失败：{e}"))?
}

#[tauri::command]
pub(crate) async fn unstage_paths(root: String, paths: Vec<String>) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::unstage_paths(&root_p, &paths)
    })
    .await
    .map_err(|e| format!("取消暂存失败：{e}"))?
}

#[tauri::command]
pub(crate) async fn discard_paths(root: String, paths: Vec<String>) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::discard_paths(&root_p, &paths)
    })
    .await
    .map_err(|e| format!("丢弃更改失败：{e}"))?
}

#[tauri::command]
pub(crate) async fn commit_staged(root: String, message: String) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::commit_staged(&root_p, &message)
    })
    .await
    .map_err(|e| format!("提交失败：{e}"))?
}

#[tauri::command]
pub(crate) async fn stash_push(root: String, message: Option<String>) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::stash_push(&root_p, message.as_deref())
    })
    .await
    .map_err(|e| format!("Stash 失败：{e}"))?
}

#[tauri::command]
pub(crate) async fn stash_pop(root: String, r#ref: Option<String>) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::stash_pop(&root_p, r#ref.as_deref())
    })
    .await
    .map_err(|e| format!("恢复 Stash 失败：{e}"))?
}

#[tauri::command]
pub(crate) async fn stash_drop(root: String, r#ref: Option<String>) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::stash_drop(&root_p, r#ref.as_deref())
    })
    .await
    .map_err(|e| format!("删除 Stash 失败：{e}"))?
}

#[tauri::command]
pub(crate) async fn tag_create(root: String, name: String, target: Option<String>) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::tag_create(&root_p, &name, target.as_deref().unwrap_or("HEAD"))
    })
    .await
    .map_err(|e| format!("创建标签失败：{e}"))?
}

#[tauri::command]
pub(crate) async fn tag_delete(root: String, name: String) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::tag_delete(&root_p, &name)
    })
    .await
    .map_err(|e| format!("删除标签失败：{e}"))?
}

#[tauri::command]
pub(crate) async fn branch_create(
    root: String,
    name: String,
    start: Option<String>,
    checkout: Option<bool>,
) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::branch_create(
            &root_p,
            &name,
            start.as_deref(),
            checkout.unwrap_or(false),
        )
    })
    .await
    .map_err(|e| format!("创建分支失败：{e}"))?
}

#[tauri::command]
pub(crate) async fn branch_switch(root: String, name: String) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::branch_switch(&root_p, &name)
    })
    .await
    .map_err(|e| format!("切换分支失败：{e}"))?
}

#[tauri::command]
pub(crate) async fn branch_rename(root: String, old_name: String, new_name: String) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::branch_rename(&root_p, &old_name, &new_name)
    })
    .await
    .map_err(|e| format!("重命名分支失败：{e}"))?
}

#[tauri::command]
pub(crate) async fn git_fetch(root: String, remote: Option<String>) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::git_fetch(&root_p, remote.as_deref())
    })
    .await
    .map_err(|e| format!("获取远端更新失败：{e}"))?
}

#[tauri::command]
pub(crate) async fn git_pull(root: String) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::git_pull(&root_p)
    })
    .await
    .map_err(|e| format!("拉取失败：{e}"))?
}

#[tauri::command]
pub(crate) async fn git_push(
    root: String,
    branch: Option<String>,
    set_upstream: Option<bool>,
) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::git_push(
            &root_p,
            branch.as_deref(),
            set_upstream.unwrap_or(false),
        )
    })
    .await
    .map_err(|e| format!("推送失败：{e}"))?
}

#[tauri::command]
pub(crate) async fn cherry_pick(root: String, hash: String) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::cherry_pick(&root_p, &hash)
    })
    .await
    .map_err(|e| format!("Cherry-pick 失败：{e}"))?
}

#[tauri::command]
pub(crate) async fn revert(root: String, hash: String) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::revert(&root_p, &hash)
    })
    .await
    .map_err(|e| format!("Revert 失败：{e}"))?
}

#[tauri::command]
pub(crate) async fn git_reset(
    root: String,
    hash: String,
    mode: Option<String>,
) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::git_reset(&root_p, &hash, mode.as_deref().unwrap_or("mixed"))
    })
    .await
    .map_err(|e| format!("Reset 失败：{e}"))?
}

/// 分支提交历史
#[tauri::command]
pub(crate) fn branch_log(root: String, branch: String, limit: Option<usize>) -> Vec<CommitInfo> {
    let root_p = clean_dir(&root);
    project::branch_log(&root_p, &branch, limit.unwrap_or(30))
}
