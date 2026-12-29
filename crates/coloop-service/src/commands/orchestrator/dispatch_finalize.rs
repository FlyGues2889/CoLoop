use crate::commands::gates::verify_acceptance_with_ai;
use crate::*;
use coloop_core::journal;
use coloop_core::project::ProjectInfo;
use coloop_core::task::{self, Task};
use std::path::Path;

/// 任务状态落盘后的耗时收尾（主分支同步、AI 验收、板块复核、引用级联、worktree 清理、outbox 兜底）。
/// 返回最终写入的任务快照。
#[allow(clippy::too_many_arguments)]
pub(crate) async fn finalize_side_effects(
    host: &Host,
    root_p: &Path,
    id: &str,
    branch: Option<String>,
    worktree: Option<PathBuf>,
    t: &Task,
    mut saved: Task,
    next_status: &str,
    committed_ok: bool,
    inquiry: bool,
    changed_files: &[String],
    verify_ws: PathBuf,
    verify_scopes: Vec<String>,
    verify_model: Option<String>,
    agent: AgentId,
    outcome: &RunOutcome,
    pending_jobs: &[journal::OutboxItem],
    finalized_event_id: i64,
    info: &ProjectInfo,
) -> Task {
    let mark_job = |kind: &str, ok: bool, msg: &str| {
        if let Some(j) = pending_jobs.iter().find(|o| o.kind == kind) {
            if !ok && journal::is_unclear_failure(kind, msg) {
                // 外部副作用结果不明：标 uncertain，绝不自动重试
                let _ = journal::mark_outbox_uncertain(root_p, j.id, msg);
            } else {
                let _ = journal::finish_outbox(root_p, j.id, ok, msg);
            }
        }
    };
    // ---- 以下为耗时的收尾增强：不再影响任务状态与通知的及时性 ----
    let mut extra_note_parts: Vec<String> = Vec::new();

    // 提交后自动并入最新主分支并刷新预检（冲突则记录 merge_state 等 Agent 解决）
    if next_status == "review"
        && committed_ok
        && let (Some(b), Some(wt)) = (&branch, &worktree)
    {
        let sync_res = {
            let _git_guard = MAIN_GIT_LOCK.lock().await;
            let root_s = root_p.to_path_buf();
            let b_s = b.clone();
            let wt_s = wt.clone();
            let t_s = t.clone();
            tokio::task::spawn_blocking(move || {
                gitmaint::sync_task_branch_with_main(&root_s, &t_s, &b_s, &wt_s)
            })
            .await
        };
        match sync_res {
            Ok(sync) if !sync.note.is_empty() => {
                mark_job("sync_main", true, &sync.note);
                extra_note_parts.push(sync.note);
            }
            Err(e) => {
                let msg = format!("自动同步主分支失败：{e}");
                mark_job("sync_main", false, &msg);
                extra_note_parts.push(msg);
            }
            _ => mark_job("sync_main", true, "无需同步"),
        }
    }

    // 验收标准逐条核验：任务进入待审查后，让 AI 只读检查实际改动并自行打勾（含手工填写的验收标准）
    let mut verified_acceptance: Option<Vec<task::AcceptanceItem>> = None;
    let mut acceptance_note: Option<String> = None;
    if next_status == "review" && !inquiry {
        let latest = task::get_task(root_p, id).unwrap_or_else(|| t.clone());
        if !latest.acceptance.is_empty() {
            let reply_for_verify = outcome.assistant_text.trim().to_string();
            match verify_acceptance_with_ai(
                root_p,
                agent.clone(),
                &verify_ws,
                verify_scopes,
                verify_model,
                &latest,
                changed_files,
                &reply_for_verify,
            )
            .await
            {
                Ok(items) => {
                    let total = items.len();
                    let passed = items.iter().filter(|a| a.done).count();
                    let failed: Vec<String> = items
                        .iter()
                        .filter(|a| !a.done)
                        .map(|a| a.text.clone())
                        .collect();
                    acceptance_note = Some(if failed.is_empty() {
                        format!("AI 已逐条验证验收标准：{passed}/{total} 条通过并打勾")
                    } else {
                        format!(
                            "AI 已逐条验证验收标准：{passed}/{total} 条通过；未通过：{}",
                            failed.join("、")
                        )
                    });
                    verified_acceptance = Some(items);
                    mark_job(
                        "verify_acceptance",
                        true,
                        acceptance_note.as_deref().unwrap_or("AI 验收验证完成"),
                    );
                }
                Err(e) => {
                    let msg = format!("AI 验收验证未完成：{e}");
                    mark_job("verify_acceptance", false, &msg);
                    acceptance_note = Some(msg);
                }
            }
        }
    }

    // 验收结果回写：只补充验收勾选与收尾说明，不改状态，也不再发系统通知
    if let Some(n) = &acceptance_note
        && !extra_note_parts.iter().any(|p| p == n)
    {
        extra_note_parts.push(n.clone());
    }
    if (!extra_note_parts.is_empty() || verified_acceptance.is_some())
        && let Ok(Some(updated)) = task::update_task(root_p, id, |cur| {
            let mut joined = cur.note.clone().unwrap_or_default();
            for p in &extra_note_parts {
                if !joined.contains(p.as_str()) {
                    if !joined.is_empty() {
                        joined.push('；');
                    }
                    joined.push_str(p);
                }
            }
            cur.note = if joined.is_empty() {
                None
            } else {
                Some(joined)
            };
            if let Some(items) = &verified_acceptance {
                cur.acceptance = items.clone();
            }
        })
    {
        saved = updated;
    }
    let saved = task::get_task(root_p, id).unwrap_or(saved);
    emit_task_changed(host, root_p, "task_settled", Some(id));
    // 板块大改：改动文件数 ≥ 5 或占板块文件数 30% 以上，旧约定标为待复核
    if !changed_files.is_empty() {
        let mut big: Vec<String> = vec![];
        for s in &info.sectors {
            let scopes = s.scope_dirs();
            let hits = changed_files
                .iter()
                .filter(|f| {
                    let f = f.replace('\\', "/");
                    scopes.iter().any(|d| {
                        if d == "." {
                            !f.contains('/')
                        } else {
                            f == *d || f.starts_with(&format!("{d}/"))
                        }
                    })
                })
                .count() as u64;
            if hits >= 5 || (hits > 0 && s.files > 0 && hits * 10 >= s.files * 3) {
                big.push(s.id.clone());
            }
        }
        if !big.is_empty() {
            let note = format!(
                "所属板块近期大改（任务 {} 改了 {} 个文件），请复核是否仍适用",
                id,
                changed_files.len()
            );
            let _ = knowledge::mark_sector_for_review(root_p, &big, &note);
        }
    }
    // 如果任务在执行期间被手动标记完成，结束后补做引用级联（询问任务只读，不改动其它任务）
    if !inquiry && task::is_done_status(&saved.status) {
        match task::cascade_referenced(root_p, id) {
            Ok(cascaded) => {
                for c in &cascaded {
                    clear_unattended(root_p, &c.id);
                }
                notify_cascaded(host, root_p, &cascaded);
                if !cascaded.is_empty() {
                    emit_task_changed(host, root_p, "task_cascade", Some(id));
                }
                mark_job(
                    "cascade_refs",
                    true,
                    &format!("级联 {} 个引用任务", cascaded.len()),
                );
            }
            Err(e) => mark_job("cascade_refs", false, &format!("级联引用任务失败：{e}")),
        }
    }
    // 终态任务顺手清理 worktree（改动先落到任务分支，分支保留；冲突解决中跳过）
    if !inquiry && matches!(saved.status.as_str(), "failed" | "terminated" | "completed") {
        match gitmaint::cleanup_terminal_task_worktree(root_p, &saved) {
            Some(note) => mark_job("cleanup_worktree", true, &note),
            None => mark_job("cleanup_worktree", true, "已检查终态 worktree"),
        }
        // worktree 清理：结束其关联的内嵌终端
        commands::review::kill_task(root_p.to_string_lossy().as_ref(), &saved.id);
    }
    // 兜底：仍未回写结果的 outbox 项标为未执行，避免永远停在 pending
    for j in journal::list_outbox(root_p, id)
        .unwrap_or_default()
        .into_iter()
        .filter(|o| o.event_id == finalized_event_id && o.status == "pending")
    {
        let _ = journal::finish_outbox(root_p, j.id, false, "收尾步骤未执行（条件已变化）");
    }
    saved
}
