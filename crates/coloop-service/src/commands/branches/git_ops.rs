use crate::*;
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

pub(crate) async fn repo_refs(root: String) -> Result<serde_json::Value, String> {
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        Ok(serde_json::json!(gitops::repo_refs(&root_p)?))
    })
    .await
    .map_err(|e| format!("读取分支引用失败：{e}"))?
}

pub(crate) async fn repo_state(root: String) -> Result<serde_json::Value, String> {
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        Ok(serde_json::json!(gitops::repo_state(&root_p)?))
    })
    .await
    .map_err(|e| format!("读取工作区状态失败：{e}"))?
}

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

pub(crate) async fn file_diff(
    root: String,
    path: String,
    staged: Option<bool>,
) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::file_diff(&root_p, &path, staged.unwrap_or(false))
    })
    .await
    .map_err(|e| format!("读取文件差异失败：{e}"))?
}

pub(crate) async fn stage_paths(root: String, paths: Vec<String>) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::stage_paths(&root_p, &paths)
    })
    .await
    .map_err(|e| format!("暂存失败：{e}"))?
}

pub(crate) async fn unstage_paths(root: String, paths: Vec<String>) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::unstage_paths(&root_p, &paths)
    })
    .await
    .map_err(|e| format!("取消暂存失败：{e}"))?
}

pub(crate) async fn discard_paths(root: String, paths: Vec<String>) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::discard_paths(&root_p, &paths)
    })
    .await
    .map_err(|e| format!("丢弃更改失败：{e}"))?
}

pub(crate) async fn commit_staged(root: String, message: String) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::commit_staged(&root_p, &message)
    })
    .await
    .map_err(|e| format!("提交失败：{e}"))?
}

pub(crate) async fn stash_push(root: String, message: Option<String>) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::stash_push(&root_p, message.as_deref())
    })
    .await
    .map_err(|e| format!("Stash 失败：{e}"))?
}

pub(crate) async fn stash_pop(root: String, r#ref: Option<String>) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::stash_pop(&root_p, r#ref.as_deref())
    })
    .await
    .map_err(|e| format!("恢复 Stash 失败：{e}"))?
}

pub(crate) async fn stash_drop(root: String, r#ref: Option<String>) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::stash_drop(&root_p, r#ref.as_deref())
    })
    .await
    .map_err(|e| format!("删除 Stash 失败：{e}"))?
}

pub(crate) async fn tag_create(
    root: String,
    name: String,
    target: Option<String>,
) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::tag_create(&root_p, &name, target.as_deref().unwrap_or("HEAD"))
    })
    .await
    .map_err(|e| format!("创建标签失败：{e}"))?
}

pub(crate) async fn tag_delete(root: String, name: String) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::tag_delete(&root_p, &name)
    })
    .await
    .map_err(|e| format!("删除标签失败：{e}"))?
}

pub(crate) async fn branch_create(
    root: String,
    name: String,
    start: Option<String>,
    checkout: Option<bool>,
) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::branch_create(&root_p, &name, start.as_deref(), checkout.unwrap_or(false))
    })
    .await
    .map_err(|e| format!("创建分支失败：{e}"))?
}

pub(crate) async fn branch_switch(root: String, name: String) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::branch_switch(&root_p, &name)
    })
    .await
    .map_err(|e| format!("切换分支失败：{e}"))?
}

pub(crate) async fn branch_rename(
    root: String,
    old_name: String,
    new_name: String,
) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::branch_rename(&root_p, &old_name, &new_name)
    })
    .await
    .map_err(|e| format!("重命名分支失败：{e}"))?
}

pub(crate) async fn git_fetch(root: String, remote: Option<String>) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::git_fetch(&root_p, remote.as_deref())
    })
    .await
    .map_err(|e| format!("获取远端更新失败：{e}"))?
}

pub(crate) async fn git_pull(root: String) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::git_pull(&root_p)
    })
    .await
    .map_err(|e| format!("拉取失败：{e}"))?
}

pub(crate) async fn git_push(
    root: String,
    branch: Option<String>,
    set_upstream: Option<bool>,
) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::git_push(&root_p, branch.as_deref(), set_upstream.unwrap_or(false))
    })
    .await
    .map_err(|e| format!("推送失败：{e}"))?
}

pub(crate) async fn cherry_pick(root: String, hash: String) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::cherry_pick(&root_p, &hash)
    })
    .await
    .map_err(|e| format!("Cherry-pick 失败：{e}"))?
}

pub(crate) async fn revert(root: String, hash: String) -> Result<String, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        gitops::revert(&root_p, &hash)
    })
    .await
    .map_err(|e| format!("Revert 失败：{e}"))?
}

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
pub(crate) fn branch_log(root: String, branch: String, limit: Option<usize>) -> Vec<CommitInfo> {
    let root_p = clean_dir(&root);
    project::branch_log(&root_p, &branch, limit.unwrap_or(30))
}
