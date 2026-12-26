//! 策略与路径信息命令。

use crate::*;
// ---------------- 策略与路径 ----------------

#[derive(Serialize)]
pub(crate) struct PolicyInfo {
    source: String,
    policy: Policy,
    path: String,
    exists: bool,
}

#[tauri::command]
pub(crate) fn policy_info(root: String) -> PolicyInfo {
    let root_p = clean_dir(&root);
    let path = policy::policy_path(&root_p);
    PolicyInfo {
        source: policy::policy_source(&root_p).to_string(),
        policy: Policy::load_for_workspace(&root_p),
        exists: path.exists(),
        path: path.to_string_lossy().to_string(),
    }
}

#[tauri::command]
pub(crate) fn policy_init(root: String) -> Result<String, String> {
    let root_p = clean_dir(&root);
    policy::write_policy_template(&root_p).map(|p| p.to_string_lossy().to_string())
}

#[tauri::command]
pub(crate) fn app_paths(root: Option<String>) -> serde_json::Value {
    // 隔离目录全部跟随主仓库：与仓库同级的 `<仓库名>.worktrees`
    let repo = root
        .map(|r| clean_dir(&r))
        .filter(|p| !p.as_os_str().is_empty());
    let dir = |name: &str| {
        isolation_dir(repo.as_deref(), name)
            .to_string_lossy()
            .to_string()
    };
    // 探测 / 自检工作区固定在应用数据目录，不落进项目 worktrees，避免污染项目与 Agent 历史
    let sandbox_dir = |name: &str| {
        isolation_dir(None, name)
            .to_string_lossy()
            .to_string()
    };
    serde_json::json!({
        "audit_db": coloop_core::audit::default_audit_db_path(),
        "checks_dir": data_dir().join("checks"),
        "projects_file": project::registry_path(),
        "worktrees_dir": repo
            .as_deref()
            .map(isolation_root)
            .map(|p| p.to_string_lossy().to_string()),
        "managed_dir": dir("_managed"),
        "probe_dir": sandbox_dir("_probe"),
        "check_dir": sandbox_dir("_check"),
    })
}

