use super::*;
use crate::*;

/// 提交任务相关改动：任务分支 worktree 里的改动 + 主工作区的项目状态文件（.project-os）
pub(crate) async fn task_commit(
    host: &Host,
    root: String,
    id: String,
) -> Result<serde_json::Value, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    let emit_root = clean_dir(&root);
    let emit_id = id.clone();
    let out = tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        if t.status == "running" {
            return Err("任务执行中，等执行结束再提交".to_string());
        }
        if !is_git_repo(&root_p) {
            return Err("当前项目不是 Git 仓库，无法提交".to_string());
        }
        let mut files: Vec<String> = Vec::new();
        let mut parts: Vec<String> = Vec::new();

        // 1) 任务分支 worktree：把 Agent 改动落到任务分支
        let mut branch_wt: Option<(String, PathBuf)> = None;
        if let (Some(branch), Some(wt)) = (t.branch.clone(), t.worktree.clone())
            && Path::new(&wt).is_dir()
        {
            let c = commit_task_worktree(
                &root_p,
                Path::new(&wt),
                &branch,
                &format!("task({}): {}", t.id, t.title),
            )?;
            files.extend(c.files.clone());
            parts.push(c.note);
            branch_wt = Some((branch, PathBuf::from(wt)));
        }

        // 2) 主工作区：只提交项目配置文件（运行态文件已忽略，不再产生自动提交）
        let dirty = dirty_paths(&root_p);
        let state_files: Vec<String> = dirty
            .iter()
            .filter(|p| p.starts_with(".project-os/") && !gitmaint::is_runtime_state_path(p))
            .cloned()
            .collect();
        if !state_files.is_empty() {
            let done = commit_paths(
                &root_p,
                &state_files,
                &format!("chore(coloop): 保存项目配置（{}）", t.id),
            )?;
            parts.push(format!("已提交 {} 个项目配置文件", done.len()));
        }

        // 3) 提交后自动并入最新主分支并刷新预检（冲突解决中不自动改分支）
        if let Some((branch, wt)) = &branch_wt
            && taskmeta::get(&root_p, &id).merge_state.is_none()
        {
            let out = gitmaint::sync_task_branch_with_main(&root_p, &t, branch, wt);
            if !out.note.is_empty() {
                parts.push(out.note);
            }
        }

        files.sort();
        files.dedup();
        let left = dirty_paths(&root_p);
        if !left.is_empty() {
            parts.push(format!(
                "主工作区仍有 {} 个未提交改动（{}）",
                left.len(),
                left.iter().take(3).cloned().collect::<Vec<_>>().join("、")
            ));
        }
        if parts.is_empty() {
            parts.push("没有需要提交的改动".to_string());
        }

        if files.is_empty() {
            files = t.changed_files.clone();
        }
        let note = parts.join("；");
        let saved = task::update_task(&root_p, &id, |cur| {
            if !files.is_empty() {
                cur.changed_files = files.clone();
            }
            cur.note = Some(append_note_text(cur.note.as_deref(), &note));
        })?
        .unwrap_or(t);
        Ok(serde_json::json!({
            "task": taskmeta::enrich_task(&root_p, &saved),
            "files": files,
            "note": note,
        }))
    })
    .await
    .map_err(|e| format!("提交失败：{e}"))??;
    emit_task_changed(host, &emit_root, "task_committed", Some(&emit_id));
    Ok(out)
}
