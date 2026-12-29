use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(crate) const IGNORED_DIRS: &[&str] = &[
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    "coverage",
    "vendor",
    ".git",
    ".svn",
    ".hg",
    ".venv",
    "venv",
    "__pycache__",
    ".next",
    ".nuxt",
    ".cache",
    ".turbo",
    ".idea",
    ".vscode",
];

/// 会向下展开一层的容器目录
pub(crate) const CONTAINER_DIRS: &[&str] = &[
    "src", "crates", "packages", "apps", "modules", "lib", "services",
];

/// 单次扫描最多统计的文件数
pub(crate) const SCAN_FILE_BUDGET: u32 = 20_000;
/// 每个板块明细里最多保留的未提交文件数
pub(crate) const DIRTY_CAP: usize = 30;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LangShare {
    pub name: String,
    pub files: u64,
    pub bytes: u64,
    pub share: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SectorTask {
    pub branch: String,
    pub ahead: u64,
    pub subject: String,
    pub time: i64,
    pub worktree: Option<String>,
    /// 该分支在本板块内改到的文件（最多 20 个）
    pub files: Vec<String>,
}

/// 板块下的子目录统计（用于地图逐层下钻）
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SubDir {
    pub name: String,
    /// 相对项目根目录的路径
    pub path: String,
    pub files: u64,
    pub bytes: u64,
    #[serde(default)]
    pub children: Vec<SubDir>,
}

/// 板块内最近一次提交（板块时间线）
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SectorCommit {
    pub hash: String,
    pub author: String,
    pub time: i64,
    pub subject: String,
    #[serde(default)]
    pub files: Vec<String>,
}

/// 板块间共同变更频次（同一次提交同时改到两个板块）
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Coupling {
    pub a: String,
    pub b: String,
    pub count: u32,
    #[serde(default)]
    pub last: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Sector {
    pub id: String,
    pub name: String,
    /// 相对根目录的代表目录；`"."` 表示根目录本身
    pub dir: String,
    /// 绑定的路径 glob
    pub paths: Vec<String>,
    pub files: u64,
    pub bytes: u64,
    pub langs: Vec<LangShare>,
    pub dirty: Vec<String>,
    pub tasks: Vec<SectorTask>,
    /// 是否为自动推断（被 sectors.json 覆盖或自定义的板块为 false）
    pub inferred: bool,
    /// 板块覆盖的目录列表（虚拟板块可跨多个目录；普通板块就是 [dir]）
    #[serde(default)]
    pub dirs: Vec<String>,
    /// 职责 / 边界 / 禁区（sectors.json 里配置）
    #[serde(default)]
    pub desc: String,
    #[serde(default)]
    pub boundary: String,
    #[serde(default)]
    pub forbidden: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub pinned: bool,
    /// 是否用户自定义（虚拟板块）
    #[serde(default)]
    pub custom: bool,
    /// 子目录树（下钻用）
    #[serde(default)]
    pub children: Vec<SubDir>,
    /// 最近一次触碰时间（该板块内最后一次提交）
    #[serde(default)]
    pub last_touched: i64,
    #[serde(default)]
    pub commits7: u32,
    #[serde(default)]
    pub commits30: u32,
    /// 最近提交（时间线）
    #[serde(default)]
    pub commits: Vec<SectorCommit>,
}

impl Sector {
    /// 板块覆盖的全部目录（旧缓存没有 dirs 字段时退回 dir）
    pub fn scope_dirs(&self) -> Vec<String> {
        if self.dirs.is_empty() {
            vec![self.dir.clone()]
        } else {
            self.dirs.clone()
        }
    }
}

/// sectors.json：用户对板块的覆盖配置
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SectorOverride {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub pinned: Option<bool>,
    #[serde(default)]
    pub desc: Option<String>,
    #[serde(default)]
    pub boundary: Option<String>,
    #[serde(default)]
    pub forbidden: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CustomSector {
    pub id: String,
    pub name: String,
    /// 纳入该虚拟板块的目录（可跨目录、可合并多个推断板块）
    #[serde(default)]
    pub dirs: Vec<String>,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub desc: String,
    #[serde(default)]
    pub boundary: String,
    #[serde(default)]
    pub forbidden: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SectorConfig {
    #[serde(default = "default_cfg_version")]
    pub version: u32,
    /// 被忽略的推断板块（板块 id 或目录）
    #[serde(default)]
    pub ignore: Vec<String>,
    /// 按板块 id 覆盖名称 / 图标 / 颜色 / 置顶 / 职责卡
    #[serde(default)]
    pub overrides: BTreeMap<String, SectorOverride>,
    /// 跨目录虚拟板块（也可以用来合并多个目录）
    #[serde(default)]
    pub custom: Vec<CustomSector>,
}

pub(crate) fn default_cfg_version() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SnapshotSector {
    pub id: String,
    pub name: String,
    pub dir: String,
    pub files: u64,
    pub bytes: u64,
    /// 经手过该板块的 AI
    #[serde(default)]
    pub agents: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MapSnapshot {
    pub at: i64,
    #[serde(default)]
    pub head: String,
    pub sectors: Vec<SnapshotSector>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BranchRef {
    pub name: String,
    pub ahead: u64,
    pub subject: String,
    pub time: i64,
    pub worktree: Option<String>,
    /// 相对主分支的改动文件数
    pub changed: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProjectInfo {
    pub root: String,
    pub name: String,
    pub is_git: bool,
    pub branch: String,
    pub main_branch: String,
    pub remote: String,
    pub head_subject: String,
    pub head_author: String,
    pub head_time: i64,
    pub sectors: Vec<Sector>,
    pub branches: Vec<BranchRef>,
    pub total_files: u64,
    pub total_bytes: u64,
    pub dirty_total: u64,
    pub generated_at: i64,
    pub note: String,
    /// 板块间的共同变更频次（关联层）
    #[serde(default)]
    pub couplings: Vec<Coupling>,
    /// 历史扫描快照（最近若干次变化）
    #[serde(default)]
    pub snapshots: Vec<MapSnapshot>,
    /// 项目当前 HEAD 短哈希
    #[serde(default)]
    pub head: String,
}
