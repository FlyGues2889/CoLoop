use crate::commands::orchestrator::{MergeErr, MergeOpt, apply_merge_opt, contract_check};
use crate::*;
#[derive(Serialize)]
pub(crate) struct BranchOpResult {
    pub(crate) message: String,
    pub(crate) branch: String,
    pub(crate) task: Option<Task>,
    #[serde(default)]
    pub(crate) cascaded: Vec<Task>,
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
        "cascaded": taskmeta::enrich_tasks_slim(root, &res.cascaded),
    })
}

/// 合并前计划：提交状态文件后计算分支改动、脏文件、重叠与冲突（只读，不改主工作区文件）
pub(crate) async fn branch_merge_plan(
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
            return Err("不能合并当前所在分支".to_string());
        }
        // 任务分支：先把 worktree 中未提交的改动补提交到分支，让计划里的领先数、改动与冲突预检
        // 和实际合并保持一致；冲突解决中或任务执行中不补提交，避免把半成品提前落盘
        if let Some(mut task) = task_of_branch(&root_p, &branch) {
            let meta = taskmeta::get(&root_p, &task.id);
            if meta.merge_state.is_none()
                && task.status != "running"
                && gitmaint::commit_pending_task_worktree(&root_p, &mut task, &branch)?.is_some()
            {
                let _ = task::upsert_task(&root_p, &task);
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
pub(crate) async fn branch_merge_run(
    host: &Host,
    root: String,
    branch: String,
    opt: Option<MergeOpt>,
) -> Result<serde_json::Value, MergeErr> {
    let root_out = clean_dir(&root);
    let opt = opt.unwrap_or_default();
    let running = host.running();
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
                return Err("任务正在解决合并冲突，请先完成或放弃冲突解决"
                    .to_string()
                    .into());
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
            if let Some(reason) =
                taskmeta::gate_block_reason(&root_p, task, &branch, opt.allow_unconfigured_gate)
            {
                return Err(reason.into());
            }
        }
        let skipped_gate = branch_task.is_some() && !gate::load_config(&root_p).is_configured();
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
    notify_cascaded(host, &root_out, &res.cascaded);
    Ok(branch_op_json(&root_out, res))
}
