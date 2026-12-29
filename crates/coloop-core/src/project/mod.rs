//! 项目地图：把仓库扫成「板块」（目录 → 路径 glob 绑定），并叠加 Git 改动与任务分支。
//!
//! 约定：
//! - 板块默认由顶层目录推断；`src` / `crates` / `packages` 等容器目录向下展开一层，
//!   容器内直接放的文件单独成板块。
//! - 板块 id 用作分支名 `task/<板块 id>/<任务>` 与内部标识（斜杠替换为 `-`）。
//! - 目录扫描有文件预算上限，避免超大仓库卡住界面。

mod git;
mod model;
mod registry;
mod scan;
mod scan_project;
mod sector;
mod snapshot;
#[cfg(test)]
mod tests;

pub use git::{CommitInfo, branch_log};
pub(crate) use git::{clean_root, detect_main, git_exe, hidden_command, path_string};
pub use model::{
    BranchRef, Coupling, CustomSector, LangShare, MapSnapshot, ProjectInfo, Sector, SectorCommit,
    SectorConfig, SectorOverride, SectorTask, SnapshotSector, SubDir,
};
pub use registry::{ProjectEntry, forget_project, load_projects, registry_path, remember_project};
pub use scan_project::scan_project;
pub use sector::{load_sector_config, save_sector_config, sector_config_path};
pub use snapshot::{load_snapshots, record_snapshot, snapshots_path};
