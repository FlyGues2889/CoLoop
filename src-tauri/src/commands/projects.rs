//! 项目地图与项目登记命令。

use crate::*;
use crate::commands::tasks::recover_orphans;
// ---------------- 项目地图 ----------------

#[tauri::command]
pub(crate) fn projects_list() -> Vec<ProjectEntry> {
    load_projects()
}

/// 打开项目：扫描目录生成板块地图，并记入注册表；
/// 顺带回收上次进程退出后遗留的 running 任务，保证重启后任务可继续会话 / 关闭
#[tauri::command]
pub(crate) async fn project_open(
    app: AppHandle,
    state: State<'_, AppState>,
    root: String,
) -> Result<ProjectInfo, String> {
    let root = root.trim().to_string();
    if root.is_empty() {
        return Err("请输入项目目录".to_string());
    }
    let root_p = clean_dir(&root);
    if !root_p.is_dir() {
        return Err(format!("目录不存在：{root}"));
    }
    // 重型维护（回收孤立任务、整理运行态文件、清理终态/残留 worktree）每个项目根在本进程只做一次；
    // 后续打开项目或轮询刷新只扫描目录与任务，避免每次 project_open 周期性卡顿
    let first_time = {
        let mut maintained = state.maintained.lock().unwrap_or_else(|e| e.into_inner());
        maintained.insert(root_p.to_string_lossy().to_string())
    };
    if first_time {
        emit_boot_progress(&app, "正在回收上次中断的任务…");
        let _ = recover_orphans(&app, state.inner(), &root_p);
    }
    let dir_name = root_p
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| root_p.to_string_lossy().to_string());
    emit_boot_progress(&app, &format!("正在扫描项目「{dir_name}」的目录与板块…"));
    let active: Vec<String> = state.running.lock().unwrap().keys().cloned().collect();
    let app_scan = app.clone();
    tokio::task::spawn_blocking(move || {
        let p = root_p;
        let mut info = scan_project(&p);
        let info_root = std::path::PathBuf::from(&info.root);
        emit_boot_progress(&app_scan, "正在读取任务与会话记录…");
        let tasks = task::load_tasks(&info_root);
        if is_git_repo(&info_root) {
            if first_time {
                emit_boot_progress(&app_scan, "正在整理 Git 工作树与运行态文件…");
                // 旧仓库打开时自动把运行态文件移出版本控制并补齐 .gitignore 规则
                let _ = gitmaint::ensure_runtime_files_untracked(&info_root);
                // 终态任务遗留的 worktree 顺手清理（改动先落到任务分支，分支保留）
                for t in &tasks {
                    if matches!(
                        t.status.as_str(),
                        "merged" | "completed" | "terminated" | "failed"
                    ) {
                        let _ = gitmaint::cleanup_terminal_task_worktree(&info_root, t);
                        commands::review::kill_task(&info_root.to_string_lossy().to_string(), &t.id);
                    }
                }
                // 打开项目时顺手清掉 `<仓库>.worktrees` 下未登记在 git worktree list 的残留目录
                let mut keep = active;
                for t in &tasks {
                    if t.status == "running" && !keep.contains(&t.id) {
                        keep.push(t.id.clone());
                    }
                }
                let _ = prune_stale_worktrees(&info_root, &keep);
            }
        }
        emit_boot_progress(&app_scan, "正在汇总项目状态…");
        project::record_snapshot(&info_root, &mut info, &tasks);
        let _ = remember_project(&info_root);
        Ok(info)
    })
    .await
    .map_err(|e| format!("扫描任务失败：{e}"))?
}

#[tauri::command]
pub(crate) fn project_forget(root: String) -> Vec<ProjectEntry> {
    forget_project(&root)
}

/// 读取自定义板块配置（.project-os/sectors.json）
#[tauri::command]
pub(crate) fn sector_config_get(root: String) -> SectorConfig {
    project::load_sector_config(&clean_dir(&root))
}

/// 保存自定义板块配置，返回最新项目地图
#[tauri::command]
pub(crate) async fn sector_config_save(root: String, config: SectorConfig) -> Result<ProjectInfo, String> {
    let root_p = clean_dir(&root);
    project::save_sector_config(&root_p, &config)?;
    tokio::task::spawn_blocking(move || {
        let mut info = scan_project(&root_p);
        let tasks = task::load_tasks(&root_p);
        project::record_snapshot(&root_p, &mut info, &tasks);
        Ok(info)
    })
    .await
    .map_err(|e| format!("扫描任务失败：{e}"))?
}

/// 导出一份项目地图文本（markdown / svg）到 .project-os/exports/，返回写入路径
#[tauri::command]
pub(crate) fn map_export(root: String, kind: String, content: String) -> Result<String, String> {
    let root_p = clean_dir(&root);
    let ext = if kind == "svg" { "svg" } else { "md" };
    let dir = root_p.join(".project-os").join("exports");
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建导出目录失败：{e}"))?;
    let name = format!("map-{}.{}", chrono::Utc::now().format("%Y%m%d-%H%M%S"), ext);
    let path = dir.join(&name);
    std::fs::write(&path, content).map_err(|e| format!("写入导出文件失败：{e}"))?;
    Ok(path.to_string_lossy().to_string())
}

/// 弹出系统文件夹选择框，返回选中的本机文件夹路径；取消返回 None
#[tauri::command]
pub(crate) async fn pick_project_folder(window: tauri::WebviewWindow) -> Option<String> {
    tokio::task::spawn_blocking(move || {
        rfd::FileDialog::new()
            .set_title("选择项目文件夹")
            .set_parent(&window)
            .pick_folder()
            .map(|p| p.to_string_lossy().to_string())
    })
    .await
    .ok()
    .flatten()
}

