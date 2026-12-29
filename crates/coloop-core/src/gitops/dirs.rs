use crate::project::clean_root;
use std::path::{Path, PathBuf};

/// 任务隔离根目录：与主仓库并行（同级）的 `<仓库名>.worktrees`。
///
/// 放在仓库外，主仓库不会把它当成未跟踪内容；跟着项目所在磁盘走，不再占用系统盘。
/// 仓库在盘符根目录等没有父目录的位置时，退回应用数据目录。
pub fn isolation_root(repo_root: &Path) -> PathBuf {
    let root = clean_root(repo_root);
    let name = root
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "repo".to_string());
    match root.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(format!("{name}.worktrees")),
        _ => crate::check::data_dir().join("worktrees").join(name),
    }
}

/// 项目隔离根下的具名目录：所有 AI 工作区都跟着项目走。
///
/// - 任务 worktree：`<仓库名>.worktrees/<task_id>`
/// - 受管配置：`<仓库名>.worktrees/_managed`
/// - 模型/思考强度探测：`<仓库名>.worktrees/_probe`
/// - 自检：`<仓库名>.worktrees/_check/<agent>-<pid>`
///
/// 没有项目（尚未选择仓库）时退回应用数据目录，保持旧行为可用。
pub fn isolation_dir(repo_root: Option<&Path>, name: &str) -> PathBuf {
    match repo_root {
        Some(r) if !r.as_os_str().is_empty() => isolation_root(r).join(name),
        _ => crate::check::data_dir().join(name),
    }
}
