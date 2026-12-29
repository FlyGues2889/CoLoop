use super::*;
use crate::commands::branches::commit_state_files;
use crate::*;

#[derive(Debug, Clone, serde::Deserialize, Default)]
pub(crate) struct MergeOpt {
    /// "commit" | "stash" | "abort"（默认 abort）
    #[serde(default)]
    pub(crate) dirty_action: Option<String>,
    #[serde(default)]
    pub(crate) commit_message: Option<String>,
    /// 未配置测试门禁时，用户已在警告弹窗确认“仍然合并”
    #[serde(default)]
    pub(crate) allow_unconfigured_gate: bool,
}

/// 主工作区脏改动与分支改动重叠时的结构化阻断信息
#[derive(Debug, Clone, Serialize, serde::Deserialize, Default)]
pub(crate) struct DirtyBlock {
    overlap: Vec<String>,
    other_dirty: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum MergeErr {
    Text(String),
    Dirty(DirtyBlock),
}

impl From<String> for MergeErr {
    fn from(s: String) -> Self {
        MergeErr::Text(s)
    }
}

impl std::fmt::Display for MergeErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MergeErr::Text(s) => write!(f, "{s}"),
            MergeErr::Dirty(b) => {
                write!(f, "存在与主分支重叠的未提交改动：{}", b.overlap.join("、"))
            }
        }
    }
}

pub(crate) fn dirty_block_of(plan: &MergePlan) -> DirtyBlock {
    let overlap_keys: Vec<String> = plan.overlap.iter().map(|p| path_key(p)).collect();
    let mut other: Vec<String> = Vec::new();
    for e in &plan.dirty {
        let k = path_key(&e.path);
        if !overlap_keys.contains(&k) && !other.iter().any(|p| path_key(p) == k) {
            other.push(e.path.clone());
        }
    }
    DirtyBlock {
        overlap: plan.overlap.clone(),
        other_dirty: other,
    }
}

/// 按合并计划执行合并：不重叠的脏改动直接放行；重叠时按 opt 提交 / 暂存 / 阻断（默认）
pub(crate) fn apply_merge_opt(
    root: &Path,
    branch: &str,
    message: &str,
    opt: &MergeOpt,
) -> Result<MergeResult, MergeErr> {
    let plan = merge_plan(root, branch);
    let action = opt.dirty_action.as_deref().unwrap_or("abort").trim();
    let mut stash_oid: Option<String> = None;
    if !plan.overlap.is_empty() {
        match action {
            "commit" => {
                let msg = opt.commit_message.as_deref().unwrap_or("").trim();
                if msg.is_empty() {
                    return Err(MergeErr::Dirty(dirty_block_of(&plan)));
                }
                commit_paths_as_user(root, &plan.overlap, msg)?;
            }
            "stash" => {
                stash_oid = Some(stash_dirty(root, &format!("coloop pre-merge {branch}"))?);
            }
            _ => return Err(MergeErr::Dirty(dirty_block_of(&plan))),
        }
    }
    match branch_merge(root, branch, message) {
        Ok(mut m) => {
            if let Some(oid) = stash_oid {
                match restore_stash(root, &oid) {
                    Ok(out) if out.conflict => {
                        m.message = format!(
                            "{}；已合并，本地改动保留在 stash@{{0}}，请在主工作区解决",
                            m.message
                        );
                        m.stash = Some(out);
                    }
                    Ok(out) => {
                        m.message = format!("{}；已恢复暂存的本地改动", m.message);
                        m.stash = Some(out);
                    }
                    Err(e) => {
                        m.message = format!("{}；合并成功但恢复本地改动失败：{}", m.message, e);
                        m.stash = Some(StashOutcome {
                            oid,
                            restored: false,
                            conflict: false,
                        });
                    }
                }
            }
            Ok(m)
        }
        Err(e) => {
            if let Some(oid) = stash_oid {
                match restore_stash(root, &oid) {
                    Ok(out) if out.conflict => Err(MergeErr::Text(format!(
                        "合并失败，已回滚：{e}；恢复暂存改动发生冲突，本地改动保留在 stash（oid {oid}）"
                    ))),
                    Ok(_) => Err(MergeErr::Text(format!("合并失败，已回滚：{e}"))),
                    Err(re) => Err(MergeErr::Text(format!(
                        "合并失败，已回滚：{e}；恢复暂存改动失败：{re}；暂存 oid {oid}"
                    ))),
                }
            } else {
                Err(MergeErr::Text(e))
            }
        }
    }
}

#[derive(Serialize)]
pub(crate) struct TaskMergeResult {
    task: Task,
    merge: MergeResult,
    #[serde(default)]
    cascaded: Vec<Task>,
}

/// 合并任务分支到主分支（要求测试门禁通过；本地脏改动按重叠情况处理）；成功后清理 worktree 与分支
pub(crate) async fn task_merge(
    host: &Host,
    root: String,
    id: String,
    opt: Option<MergeOpt>,
) -> Result<serde_json::Value, MergeErr> {
    let root_out = clean_dir(&root);
    let opt = opt.unwrap_or_default();
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    let res = tokio::task::spawn_blocking(move || -> Result<TaskMergeResult, MergeErr> {
        let root_p = clean_dir(&root);
        let mut t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        let branch = t
            .branch
            .clone()
            .ok_or_else(|| "这个任务没有任务分支（未在 Git 仓库中执行）".to_string())?;
        if t.status != "review" {
            return Err(format!("只有「待审查」的任务可以合并（当前：{}）", t.status).into());
        }
        if taskmeta::get(&root_p, &id).merge_state.is_some() {
            return Err("任务正在解决合并冲突，请先完成或放弃冲突解决"
                .to_string()
                .into());
        }
        // 前置任务校验：引用的任务必须全部已合并或已完成
        let all_tasks = task::load_tasks(&root_p);
        if let Some(reason) = taskmeta::refs_block_reason(&all_tasks, &t) {
            return Err(reason.into());
        }
        contract_check(&root_p, &t)?;
        if let Some(reason) = contract_verify::block_reason(&root_p, &t) {
            return Err(reason.into());
        }
        // worktree 里未提交的改动先落到任务分支：否则分支领先 0 提交会被当作「已合并」，
        // 随后清理 worktree 时强制移除，改动全部丢失。补提交后再做测试门禁校验（HEAD 变了门禁需重跑）
        let pending_note = gitmaint::commit_pending_task_worktree(&root_p, &mut t, &branch)?;
        if pending_note.is_some() {
            let _ = task::upsert_task(&root_p, &t);
        }
        // 测试门禁：未配置时须前端确认（allow_unconfigured_gate）后才放行；已配置时未运行、未通过或过期一律拒绝
        if let Some(reason) =
            taskmeta::gate_block_reason(&root_p, &t, &branch, opt.allow_unconfigured_gate)
        {
            return Err(reason.into());
        }
        let skipped_gate = !gate::load_config(&root_p).is_configured();
        let branch_files = if t.changed_files.is_empty() {
            gitmaint::branch_changed_files(&root_p, &branch)
        } else {
            Vec::new()
        };

        // 合并前先把 CoLoop 自己的状态文件提交掉
        let _left = commit_state_files(&root_p, &t.id)?;

        let mut m = apply_merge_opt(
            &root_p,
            &branch,
            &format!("merge task({}): {}", t.id, t.title),
            &opt,
        )?;
        let cleanup_note = cleanup_merged_branch(&root_p, &branch);
        if (m.already_merged || cleanup_note.contains("未能")) && !cleanup_note.is_empty() {
            m.message = format!("{}；{}", m.message, cleanup_note);
        }
        if skipped_gate {
            m.message = format!("{}（测试门禁未配置，已确认跳过）", m.message);
        }
        if let Some(n) = pending_note {
            m.message = format!("{n}；{}", m.message);
        }
        gitmaint::record_task_changed_files(&mut t, branch_files);
        t.status = "merged".to_string();
        t.worktree = None;
        t.note = Some(append_note_text(t.note.as_deref(), &m.message));
        t.updated_at = chrono::Utc::now().timestamp();
        let _ = task::upsert_task(&root_p, &t);
        let _ = taskmeta::update(&root_p, &t.id, |meta| meta.merge_state = None);
        clear_unattended(&root_p, &t.id);
        let cascaded = task::cascade_referenced(&root_p, &t.id).unwrap_or_default();
        for c in &cascaded {
            clear_unattended(&root_p, &c.id);
        }
        Ok(TaskMergeResult {
            task: t,
            merge: m,
            cascaded,
        })
    })
    .await
    .map_err(|e| MergeErr::Text(format!("合并任务失败：{e}")))??;
    notify_cascaded(host, &root_out, &res.cascaded);
    host.notify(
        NoticeOp::ConfirmRemove,
        NoticeKind::Info,
        Some(&res.task.id),
        "",
        "",
    );
    for c in &res.cascaded {
        host.notify(
            NoticeOp::ConfirmRemove,
            NoticeKind::Info,
            Some(&c.id),
            "",
            "",
        );
    }
    emit_task_changed(host, &root_out, "task_merged", Some(&res.task.id));
    Ok(serde_json::json!({
        "task": taskmeta::enrich_task(&root_out, &res.task),
        "merge": res.merge,
        "cascaded": taskmeta::enrich_tasks_slim(&root_out, &res.cascaded),
    }))
}
