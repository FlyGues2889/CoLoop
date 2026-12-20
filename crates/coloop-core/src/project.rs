//! 项目地图：把仓库扫成「板块」（目录 → 路径 glob 绑定），并叠加 Git 改动与任务分支。
//!
//! 约定：
//! - 板块默认由顶层目录推断；`src` / `crates` / `packages` 等容器目录向下展开一层，
//!   容器内直接放的文件单独成板块。
//! - 板块 id 用作分支名 `task/<板块 id>/<任务>` 与内部标识（斜杠替换为 `-`）。
//! - 目录扫描有文件预算上限，避免超大仓库卡住界面。

use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

const IGNORED_DIRS: &[&str] = &[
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
const CONTAINER_DIRS: &[&str] = &[
    "src", "crates", "packages", "apps", "modules", "lib", "services",
];

/// 单次扫描最多统计的文件数
const SCAN_FILE_BUDGET: u32 = 20_000;
/// 每个板块明细里最多保留的未提交文件数
const DIRTY_CAP: usize = 30;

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

fn default_cfg_version() -> u32 {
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

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct Acc {
    files: u64,
    bytes: u64,
    exts: BTreeMap<String, (u64, u64)>,
}

impl Acc {
    fn langs(&self) -> Vec<LangShare> {
        let mut v: Vec<LangShare> = self
            .exts
            .iter()
            .map(|(name, (files, bytes))| LangShare {
                name: name.clone(),
                files: *files,
                bytes: *bytes,
                share: if self.bytes > 0 {
                    (*bytes as f64) / (self.bytes as f64)
                } else {
                    0.0
                },
            })
            .collect();
        v.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.name.cmp(&b.name)));
        v.truncate(5);
        v
    }
}

fn lang_of(ext: &str) -> String {
    match ext {
        "rs" => "Rust",
        "vue" => "Vue",
        "js" | "mjs" | "cjs" | "jsx" => "JavaScript",
        "ts" | "tsx" | "mts" | "cts" => "TypeScript",
        "json" | "jsonc" => "JSON",
        "css" | "scss" | "less" => "CSS",
        "html" | "htm" => "HTML",
        "md" | "mdx" => "Markdown",
        "py" => "Python",
        "toml" => "TOML",
        "yml" | "yaml" => "YAML",
        "sh" | "bash" | "zsh" => "Shell",
        "ps1" => "PowerShell",
        "sql" => "SQL",
        "svg" | "png" | "jpg" | "jpeg" | "gif" | "webp" | "ico" | "bmp" => "图像",
        "lock" => "Lock",
        "txt" => "文本",
        "" => "其他",
        other => {
            let up = other.to_ascii_uppercase();
            return up;
        }
    }
    .to_string()
}

fn walk_acc(dir: &Path, acc: &mut Acc, budget: &mut u32) {
    if *budget == 0 {
        return;
    }
    let rd = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return,
    };
    for e in rd.flatten() {
        if *budget == 0 {
            return;
        }
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let ft = match e.file_type() {
            Ok(t) => t,
            Err(_) => continue,
        };
        if ft.is_dir() {
            if IGNORED_DIRS.contains(&name.to_lowercase().as_str()) {
                continue;
            }
            walk_acc(&e.path(), acc, budget);
        } else if ft.is_file() {
            let len = e.metadata().map(|m| m.len()).unwrap_or(0);
            acc.files += 1;
            acc.bytes += len;
            let ext = Path::new(&name)
                .extension()
                .map(|x| x.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            let ent = acc.exts.entry(lang_of(&ext)).or_insert((0, 0));
            ent.0 += 1;
            ent.1 += len;
            *budget = budget.saturating_sub(1);
        }
    }
}

fn slug(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| if c == '/' || c == '\\' || c == ' ' { '-' } else { c })
        .collect()
}

fn has_subdir(dir: &Path) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return false;
    };
    rd.flatten().any(|e| {
        let n = e.file_name().to_string_lossy().to_string();
        !n.starts_with('.')
            && !IGNORED_DIRS.contains(&n.to_lowercase().as_str())
            && e.file_type().map(|t| t.is_dir()).unwrap_or(false)
    })
}

fn make_sector(root: &Path, rel: &str, name: &str, whole_dir: bool, budget: &mut u32) -> Sector {
    let abs = if rel == "." {
        root.to_path_buf()
    } else {
        root.join(rel)
    };
    let mut acc = Acc::default();
    if rel == "." {
        // 根目录只统计根层文件，不递归
        if let Ok(rd) = std::fs::read_dir(&abs) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if n.starts_with('.') {
                    continue;
                }
                if e.file_type().map(|t| t.is_file()).unwrap_or(false) {
                    let len = e.metadata().map(|m| m.len()).unwrap_or(0);
                    acc.files += 1;
                    acc.bytes += len;
                    let ext = Path::new(&n)
                        .extension()
                        .map(|x| x.to_string_lossy().to_lowercase())
                        .unwrap_or_default();
                    let ent = acc.exts.entry(lang_of(&ext)).or_insert((0, 0));
                    ent.0 += 1;
                    ent.1 += len;
                }
            }
        }
    } else if whole_dir {
        walk_acc(&abs, &mut acc, budget);
    } else {
        // 容器内的直属文件
        if let Ok(rd) = std::fs::read_dir(&abs) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if n.starts_with('.') {
                    continue;
                }
                if e.file_type().map(|t| t.is_file()).unwrap_or(false) {
                    let len = e.metadata().map(|m| m.len()).unwrap_or(0);
                    acc.files += 1;
                    acc.bytes += len;
                    let ext = Path::new(&n)
                        .extension()
                        .map(|x| x.to_string_lossy().to_lowercase())
                        .unwrap_or_default();
                    let ent = acc.exts.entry(lang_of(&ext)).or_insert((0, 0));
                    ent.0 += 1;
                    ent.1 += len;
                }
            }
        }
    }
    let paths = if rel == "." {
        vec!["*".to_string()]
    } else if whole_dir {
        vec![format!("{rel}/**")]
    } else {
        vec![format!("{rel}/*")]
    };
    Sector {
        id: if rel == "." {
            "root".to_string()
        } else {
            slug(rel)
        },
        name: name.to_string(),
        dir: rel.to_string(),
        paths,
        files: acc.files,
        bytes: acc.bytes,
        langs: acc.langs(),
        dirty: Vec::new(),
        tasks: Vec::new(),
        inferred: true,
        dirs: vec![rel.to_string()],
        ..Default::default()
    }
}

fn count_tree(dir: &Path, budget: &mut u32) -> (u64, u64) {
    let mut acc = Acc::default();
    walk_acc(dir, &mut acc, budget);
    (acc.files, acc.bytes)
}

fn build_subdirs(abs: &Path, rel: &str, depth: u32, budget: &mut u32) -> Vec<SubDir> {
    if depth == 0 || *budget == 0 {
        return vec![];
    }
    let Ok(rd) = std::fs::read_dir(abs) else {
        return vec![];
    };
    let mut names: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with('.') || IGNORED_DIRS.contains(&n.to_lowercase().as_str()) {
                return None;
            }
            if !e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                return None;
            }
            Some((n, e.path()))
        })
        .collect();
    names.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = vec![];
    for (n, p) in names {
        if out.len() >= 40 || *budget == 0 {
            break;
        }
        let (files, bytes) = count_tree(&p, budget);
        let child_rel = if rel.is_empty() || rel == "." {
            n.clone()
        } else {
            format!("{rel}/{n}")
        };
        let children = if depth > 1 && files > 0 {
            build_subdirs(&p, &child_rel, depth - 1, budget)
        } else {
            vec![]
        };
        out.push(SubDir {
            name: n,
            path: child_rel,
            files,
            bytes,
            children,
        });
    }
    out
}

// ---------------- 自定义板块配置（.project-os/sectors.json） ----------------

pub fn sector_config_path(root: &Path) -> PathBuf {
    root.join(".project-os").join("sectors.json")
}

pub fn load_sector_config(root: &Path) -> SectorConfig {
    let mut cfg: SectorConfig = std::fs::read_to_string(sector_config_path(root))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    cfg.version = default_cfg_version();
    for c in &mut cfg.custom {
        c.id = c.id.trim().to_lowercase();
        c.dirs = c
            .dirs
            .iter()
            .map(|d| d.trim().trim_matches('/').replace('\\', "/"))
            .filter(|d| !d.is_empty())
            .collect();
    }
    cfg.custom.retain(|c| !c.id.is_empty() && !c.dirs.is_empty());
    cfg
}

pub fn save_sector_config(root: &Path, cfg: &SectorConfig) -> Result<(), String> {
    let p = sector_config_path(root);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建 .project-os 失败：{e}"))?;
    }
    let text =
        serde_json::to_string_pretty(cfg).map_err(|e| format!("序列化板块配置失败：{e}"))?;
    std::fs::write(&p, text).map_err(|e| format!("写入板块配置失败：{e}"))
}

fn apply_sector_config(root: &Path, sectors: &mut Vec<Sector>, cfg: &SectorConfig, budget: &mut u32) {
    // 忽略：按 id 或目录匹配
    let ignored = |s: &Sector| -> bool {
        cfg.ignore.iter().any(|g| {
            let g = g.trim().trim_matches('/');
            !g.is_empty() && (g.eq_ignore_ascii_case(&s.id) || g.eq_ignore_ascii_case(s.dir.trim_matches('/')))
        })
    };
    sectors.retain(|s| !ignored(s));

    // 覆盖：重命名 / 图标 / 颜色 / 置顶 / 职责卡
    for s in sectors.iter_mut() {
        if let Some(ov) = cfg.overrides.get(&s.id) {
            if let Some(n) = ov.name.as_ref().map(|x| x.trim()).filter(|x| !x.is_empty()) {
                s.name = n.to_string();
            }
            if let Some(v) = &ov.icon {
                s.icon = v.trim().to_string();
            }
            if let Some(v) = &ov.color {
                s.color = v.trim().to_string();
            }
            if let Some(v) = ov.pinned {
                s.pinned = v;
            }
            if let Some(v) = &ov.desc {
                s.desc = v.trim().to_string();
            }
            if let Some(v) = &ov.boundary {
                s.boundary = v.trim().to_string();
            }
            if let Some(v) = &ov.forbidden {
                s.forbidden = v.trim().to_string();
            }
            if s.icon.is_empty() && s.color.is_empty() && !s.pinned && s.name == s.dir {
                // 没有实际覆盖时保持 inferred
            } else if ov.name.is_some() || ov.icon.is_some() || ov.color.is_some()
                || ov.pinned.is_some() || ov.desc.is_some() || ov.boundary.is_some() || ov.forbidden.is_some()
            {
                s.inferred = false;
            }
        }
    }

    // 跨目录虚拟板块 / 合并：占用列出的目录，移除被覆盖的推断板块
    for c in &cfg.custom {
        let mut covered: Vec<String> = vec![];
        let mut inferred_paths: Vec<String> = vec![];
        let mut acc = Acc::default();
        for d in &c.dirs {
            let abs = root.join(d);
            if !abs.is_dir() {
                continue;
            }
            walk_acc(&abs, &mut acc, budget);
            covered.push(d.clone());
            inferred_paths.push(format!("{d}/**"));
        }
        if covered.is_empty() {
            continue;
        }
        // 已经被其他虚拟板块占用的目录不重复纳入（先声明的优先）
        let already = sectors
            .iter()
            .any(|s| s.custom && s.dirs.iter().any(|d| covered.contains(d)));
        if already {
            continue;
        }
        let inside_any = |s: &Sector| -> bool {
            if s.dir == "." {
                return covered.iter().any(|d| d == ".");
            }
            covered
                .iter()
                .any(|d| s.dir == *d || s.dir.starts_with(&format!("{d}/")))
        };
        sectors.retain(|s| !inside_any(s));
        let main_dir = covered
            .iter()
            .find(|d| root.join(d).is_dir())
            .cloned()
            .unwrap_or_else(|| covered[0].clone());
        let mut children = vec![];
        if covered.len() == 1 {
            let abs = root.join(&main_dir);
            children = build_subdirs(&abs, &main_dir, 3, budget);
        }
        sectors.push(Sector {
            id: if c.id.is_empty() { slug(&main_dir) } else { c.id.clone() },
            name: if c.name.trim().is_empty() { main_dir.clone() } else { c.name.trim().to_string() },
            dir: main_dir,
            paths: inferred_paths,
            files: acc.files,
            bytes: acc.bytes,
            langs: acc.langs(),
            dirty: Vec::new(),
            tasks: Vec::new(),
            inferred: false,
            dirs: covered,
            desc: c.desc.trim().to_string(),
            boundary: c.boundary.trim().to_string(),
            forbidden: c.forbidden.trim().to_string(),
            icon: c.icon.trim().to_string(),
            color: c.color.trim().to_string(),
            pinned: c.pinned,
            custom: true,
            children,
            ..Default::default()
        });
    }
}

/// 把一段 git log 输出解析成（时间, 改动文件集合）
fn parse_log_commits(out: &str) -> Vec<(String, String, i64, String, Vec<String>)> {
    let mut list = vec![];
    for rec in out.split('\x1e') {
        let rec = rec.trim_start_matches('\n');
        if rec.trim().is_empty() {
            continue;
        }
        let mut lines = rec.lines();
        let Some(head) = lines.next() else { continue };
        let p: Vec<&str> = head.split('\x1f').collect();
        if p.len() < 4 {
            continue;
        }
        let hash = p[0].trim().to_string();
        let time: i64 = p[1].trim().parse().unwrap_or(0);
        let author = p[2].to_string();
        let subject = p[3].to_string();
        let files: Vec<String> = lines
            .map(|l| l.trim().replace('\\', "/"))
            .filter(|l| !l.is_empty())
            .collect();
        list.push((hash, author, time, subject, files));
    }
    list
}

pub(crate) fn clean_root(p: &Path) -> PathBuf {
    let c = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let s = c.to_string_lossy().to_string();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        c
    }
}

pub(crate) fn path_string(p: &Path) -> String {
    p.display().to_string()
}

fn same_path(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

// ---------------- Git ----------------

pub(crate) fn git_exe() -> String {
    if let Ok(g) = std::env::var("COLOOP_GIT") {
        if !g.trim().is_empty() {
            return g;
        }
    }
    for cand in [
        r"C:\Program Files\Git\cmd\git.exe",
        r"C:\Program Files (x86)\Git\cmd\git.exe",
    ] {
        if Path::new(cand).is_file() {
            return cand.to_string();
        }
    }
    "git".to_string()
}

/// 创建不弹控制台窗口的子进程命令（Windows 下 GUI 程序启动 git/reg 等控制台程序必须带 CREATE_NO_WINDOW）
pub(crate) fn hidden_command(program: &str) -> Command {
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

pub(crate) fn git_cmd(root: &Path, args: &[&str]) -> Option<String> {
    let out = hidden_command(&git_exe())
        .current_dir(root)
        .args([
            "-c",
            "core.quotepath=false",
            "-c",
            "i18n.logOutputEncoding=UTF-8",
        ])
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

/// 分支提交历史条目（给分支页展示）
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CommitInfo {
    pub hash: String,
    pub author: String,
    pub time: i64,
    pub subject: String,
}

/// 读取某分支最近 limit 条提交历史（refs/heads/<branch>；空 branch = HEAD）
pub fn branch_log(root: &Path, branch: &str, limit: usize) -> Vec<CommitInfo> {
    let limit = limit.clamp(1, 200);
    let r = if branch.trim().is_empty() {
        "HEAD".to_string()
    } else {
        format!("refs/heads/{}", branch.trim())
    };
    let n = format!("-n{}", limit);
    let Some(out) = git_cmd(root, &["log", &n, "--format=%h%x1f%an%x1f%at%x1f%s", &r]) else {
        return vec![];
    };
    out.lines()
        .filter_map(|line| {
            let mut it = line.split('\u{1f}');
            let hash = it.next()?.to_string();
            let author = it.next()?.to_string();
            let time = it.next()?.parse::<i64>().ok()?;
            let subject = it.next().unwrap_or("").to_string();
            Some(CommitInfo { hash, author, time, subject })
        })
        .collect()
}

pub(crate) fn detect_main(root: &Path, current: &str) -> String {
    if let Some(s) = git_cmd(root, &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]) {
        let s = s.trim();
        if let Some(n) = s.strip_prefix("origin/") {
            if !n.is_empty() {
                return n.to_string();
            }
        }
    }
    for cand in ["main", "master"] {
        if git_cmd(
            root,
            &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{cand}")],
        )
        .is_some()
        {
            return cand.to_string();
        }
    }
    if current.is_empty() || current == "HEAD" {
        "main".to_string()
    } else {
        current.to_string()
    }
}

fn unquote(s: &str) -> String {
    let t = s.trim();
    let t = t.strip_prefix('"').and_then(|x| x.strip_suffix('"')).unwrap_or(t);
    t.replace("\\\"", "\"").replace("\\\\", "\\")
}

/// 将相对路径归到所属板块（目录最长匹配优先；`"."` 板块只认根层文件）
fn owner_of(rel: &str, dirs: &[(String, usize)]) -> Option<usize> {
    let rel = rel.trim_start_matches("./").replace('\\', "/");
    for (d, idx) in dirs {
        if d == "." {
            if !rel.contains('/') {
                return Some(*idx);
            }
        } else if rel == *d || rel.starts_with(&format!("{d}/")) {
            return Some(*idx);
        }
    }
    None
}

// ---------------- 扫描主入口 ----------------

pub fn scan_project(root: &Path) -> ProjectInfo {
    let root = clean_root(root);
    let mut sectors: Vec<Sector> = Vec::new();
    let mut budget = SCAN_FILE_BUDGET;

    if let Ok(rd) = std::fs::read_dir(&root) {
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        let mut root_file_count = 0u64;
        for e in entries {
            let fname = e.file_name().to_string_lossy().to_string();
            if fname.starts_with('.') {
                continue;
            }
            let ft = match e.file_type() {
                Ok(t) => t,
                Err(_) => continue,
            };
            if ft.is_dir() {
                let lower = fname.to_lowercase();
                if IGNORED_DIRS.contains(&lower.as_str()) {
                    continue;
                }
                let dir = e.path();
                let is_container = CONTAINER_DIRS.contains(&lower.as_str()) && has_subdir(&dir);
                if is_container {
                    // 容器：子目录各自成板块；容器内直属文件单独成板块
                    if let Ok(sub) = std::fs::read_dir(&dir) {
                        let mut subdirs: Vec<_> = sub
                            .flatten()
                            .filter(|s| {
                                let n = s.file_name().to_string_lossy().to_string();
                                !n.starts_with('.')
                                    && !IGNORED_DIRS.contains(&n.to_lowercase().as_str())
                                    && s.file_type().map(|t| t.is_dir()).unwrap_or(false)
                            })
                            .collect();
                        subdirs.sort_by_key(|s| s.file_name());
                        for s in subdirs {
                            let child = s.file_name().to_string_lossy().to_string();
                            let rel = format!("{fname}/{child}");
                            sectors.push(make_sector(&root, &rel, &child, true, &mut budget));
                        }
                    }
                    let loose = make_sector(&root, &fname, ".\\", false, &mut budget);
                    if loose.files > 0 {
                        sectors.push(loose);
                    }
                } else {
                    sectors.push(make_sector(&root, &fname, &fname, true, &mut budget));
                }
            } else if ft.is_file() {
                root_file_count += 1;
            }
        }
        if root_file_count > 0 {
            sectors.push(make_sector(&root, ".", ".\\", false, &mut budget));
        }
    }

    // 子目录树（逐层下钻）：推断板块与容器直属文件组
    for s in sectors.iter_mut() {
        if s.children.is_empty() && s.dir != "." {
            let abs = root.join(&s.dir);
            s.children = build_subdirs(&abs, &s.dir, 3, &mut budget);
        }
    }

    // 用户自定义板块配置：忽略 / 覆盖 / 跨目录虚拟板块
    let cfg = load_sector_config(&root);
    apply_sector_config(&root, &mut sectors, &cfg, &mut budget);
    // 固定顺序：置顶优先，其次自定义/推断；前端再按文件夹与名称分组
    sectors.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then(a.custom.cmp(&b.custom))
            .then(a.dir.cmp(&b.dir))
            .then(a.id.cmp(&b.id))
    });

    // 目录匹配表：dir 越长越优先；根目录 "." 放最后；虚拟板块登记它的全部目录
    let mut dirs: Vec<(String, usize)> = Vec::new();
    for (i, s) in sectors.iter().enumerate() {
        for d in s.scope_dirs() {
            dirs.push((d, i));
        }
    }
    dirs.sort_by(|a, b| {
        let ka = if a.0 == "." { 0 } else { a.0.len() + 1 };
        let kb = if b.0 == "." { 0 } else { b.0.len() + 1 };
        kb.cmp(&ka)
    });

    // ---- Git 信息 ----
    let mut is_git = false;
    let mut branch = String::new();
    let mut main_branch = String::new();
    let mut remote = String::new();
    let mut head_subject = String::new();
    let mut head_author = String::new();
    let mut head_time = 0i64;
    let mut branches: Vec<BranchRef> = Vec::new();
    let mut dirty_total = 0u64;
    let mut note = String::new();
    let mut couplings: Vec<Coupling> = Vec::new();
    let mut head = String::new();

    let inside = git_cmd(&root, &["rev-parse", "--is-inside-work-tree"])
        .map(|s| s.trim() == "true")
        .unwrap_or(false);

    if inside {
        is_git = true;
        branch = git_cmd(&root, &["rev-parse", "--abbrev-ref", "HEAD"])
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if branch == "HEAD" {
            branch.clear(); // 分离头指针或无提交
        }
        remote = git_cmd(&root, &["remote", "get-url", "origin"])
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if let Some(line) = git_cmd(&root, &["log", "-1", "--format=%h%x1f%s%x1f%an%x1f%at"]) {
            let p: Vec<&str> = line.trim_end().split('\x1f').collect();
            if p.len() >= 4 {
                head_subject = p[1].to_string();
                head_author = p[2].to_string();
                head_time = p[3].trim().parse().unwrap_or(0);
            }
        }
        main_branch = detect_main(&root, &branch);
        head = git_cmd(&root, &["rev-parse", "--short", "HEAD"])
            .map(|s| s.trim().to_string())
            .unwrap_or_default();

        // 提交历史：板块活跃度、时间线、共同变更频次
        if let Some(log) = git_cmd(
            &root,
            &[
                "log",
                "-n",
                "300",
                "--format=%x1e%H%x1f%at%x1f%an%x1f%s",
                "--name-only",
            ],
        ) {
            let now = Utc::now().timestamp();
            let commits = parse_log_commits(&log);
            let mut pair: BTreeMap<(usize, usize), (u32, i64)> = BTreeMap::new();
            for (hash, author, time, subject, files) in commits {
                let mut touched: Vec<usize> = vec![];
                let mut per: BTreeMap<usize, Vec<String>> = BTreeMap::new();
                for f in files {
                    if let Some(idx) = owner_of(&f, &dirs) {
                        per.entry(idx).or_default().push(f);
                        if !touched.contains(&idx) {
                            touched.push(idx);
                        }
                    }
                }
                for idx in &touched {
                    let s = &mut sectors[*idx];
                    if time > s.last_touched {
                        s.last_touched = time;
                    }
                    if time > 0 && now - time <= 7 * 86400 {
                        s.commits7 += 1;
                    }
                    if time > 0 && now - time <= 30 * 86400 {
                        s.commits30 += 1;
                    }
                    if s.commits.len() < 25 {
                        let mut fl = per.get(idx).cloned().unwrap_or_default();
                        fl.truncate(12);
                        s.commits.push(SectorCommit {
                            hash: hash.chars().take(8).collect(),
                            author: author.clone(),
                            time,
                            subject: subject.clone(),
                            files: fl,
                        });
                    }
                }
                touched.sort();
                for i in 0..touched.len() {
                    for j in (i + 1)..touched.len() {
                        let e = pair.entry((touched[i], touched[j])).or_insert((0, 0));
                        e.0 += 1;
                        if time > e.1 {
                            e.1 = time;
                        }
                    }
                }
            }
            let mut list: Vec<Coupling> = pair
                .into_iter()
                .filter(|(_, (c, _))| *c >= 2)
                .map(|((i, j), (c, last))| Coupling {
                    a: sectors[i].id.clone(),
                    b: sectors[j].id.clone(),
                    count: c,
                    last,
                })
                .collect();
            list.sort_by(|x, y| y.count.cmp(&x.count).then(y.last.cmp(&x.last)));
            list.truncate(80);
            couplings = list;
        }

        // 工作区未提交改动
        if let Some(st) = git_cmd(&root, &["status", "--porcelain"]) {
            let mut per_sector: BTreeMap<usize, Vec<String>> = BTreeMap::new();
            for line in st.lines() {
                if line.len() < 4 {
                    continue;
                }
                let raw = &line[3..];
                let raw = raw.rsplit(" -> ").next().unwrap_or(raw);
                let path = unquote(raw).replace('\\', "/");
                if path.is_empty() {
                    continue;
                }
                dirty_total += 1;
                if let Some(idx) = owner_of(&path, &dirs) {
                    per_sector.entry(idx).or_default().push(path);
                }
            }
            for (idx, mut files) in per_sector {
                files.sort();
                files.dedup();
                files.truncate(DIRTY_CAP);
                sectors[idx].dirty = files;
            }
        }

        // 本地分支
        if let Some(out) = git_cmd(
            &root,
            &[
                "for-each-ref",
                "--format=%(refname:short)%1f%(subject)%1f%(committerdate:unix)",
                "refs/heads",
            ],
        ) {
            for line in out.lines() {
                let p: Vec<&str> = line.split('\x1f').collect();
                if p.len() < 3 {
                    continue;
                }
                let name = p[0].to_string();
                let subject = p[1].to_string();
                let time: i64 = p[2].trim().parse().unwrap_or(0);
                let ahead = if name == main_branch {
                    0
                } else {
                    git_cmd(
                        &root,
                        &["rev-list", "--count", &format!("{main_branch}..{name}")],
                    )
                    .and_then(|s| s.trim().parse::<u64>().ok())
                    .unwrap_or(0)
                };
                branches.push(BranchRef {
                    name,
                    ahead,
                    subject,
                    time,
                    worktree: None,
                    changed: 0,
                });
            }
        }

        // worktree 归属
        if let Some(wt) = git_cmd(&root, &["worktree", "list", "--porcelain"]) {
            let mut cur_path = String::new();
            for line in wt.lines() {
                if let Some(p) = line.strip_prefix("worktree ") {
                    cur_path = p.trim().to_string();
                } else if let Some(b) = line.strip_prefix("branch refs/heads/") {
                    let b = b.trim();
                    if let Some(br) = branches.iter_mut().find(|x| x.name == b) {
                        br.worktree = Some(cur_path.clone());
                    }
                }
            }
        }

        // 任务分支 → 板块归属
        let task_branches: Vec<(String, String, String, i64, u64, Option<String>)> = branches
            .iter()
            .filter(|b| b.name.starts_with("task/"))
            .map(|b| {
                (
                    b.name.clone(),
                    b.subject.clone(),
                    b.name.clone(),
                    b.time,
                    b.ahead,
                    b.worktree.clone(),
                )
            })
            .collect();
        for (bname, subject, _n, time, ahead, worktree) in task_branches {
            let spec = format!("{main_branch}...{bname}");
            let Some(files) = git_cmd(&root, &["diff", "--name-only", &spec]) else {
                continue;
            };
            let list: Vec<String> = files
                .lines()
                .map(|l| l.trim().replace('\\', "/"))
                .filter(|l| !l.is_empty())
                .collect();
            if let Some(br) = branches.iter_mut().find(|x| x.name == bname) {
                br.changed = list.len() as u32;
            }
            let mut per_sector: BTreeMap<usize, Vec<String>> = BTreeMap::new();
            for f in list {
                if let Some(idx) = owner_of(&f, &dirs) {
                    per_sector.entry(idx).or_default().push(f);
                }
            }
            for (idx, mut files) in per_sector {
                files.sort();
                files.truncate(20);
                sectors[idx].tasks.push(SectorTask {
                    branch: bname.clone(),
                    ahead,
                    subject: subject.clone(),
                    time,
                    worktree: worktree.clone(),
                    files,
                });
            }
        }

        branches.sort_by(|a, b| {
            // 当前分支优先，其次主分支，再按领先提交数与时间
            let ka = (a.name != branch && a.name != main_branch, a.name == main_branch);
            let kb = (b.name != branch && b.name != main_branch, b.name == main_branch);
            ka.cmp(&kb)
                .then(b.ahead.cmp(&a.ahead))
                .then(b.time.cmp(&a.time))
                .then(a.name.cmp(&b.name))
        });

        if branch.is_empty() {
            note = "仓库尚无提交：分支与提交历史暂不可用".to_string();
        }
    } else {
        note = "未检测到 Git 仓库：只生成目录板块，改动与分支信息不可用".to_string();
    }

    let total_files = sectors.iter().map(|s| s.files).sum();
    let total_bytes = sectors.iter().map(|s| s.bytes).sum();

    let name = root
        .file_name()
        .map(|x| x.to_string_lossy().to_string())
        .unwrap_or_else(|| path_string(&root));

    ProjectInfo {
        root: path_string(&root),
        name,
        is_git,
        branch,
        main_branch,
        remote,
        head_subject,
        head_author,
        head_time,
        sectors,
        branches,
        total_files,
        total_bytes,
        dirty_total,
        generated_at: Utc::now().timestamp(),
        note,
        couplings,
        snapshots: load_snapshots(&root),
        head,
    }
}

// ---------------- 地图快照（每次扫描有变化时记录一份） ----------------

const MAX_SNAPSHOTS: usize = 12;

pub fn snapshots_path(root: &Path) -> PathBuf {
    root.join(".project-os").join("map-snapshots.json")
}

pub fn load_snapshots(root: &Path) -> Vec<MapSnapshot> {
    std::fs::read_to_string(snapshots_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<MapSnapshot>>(&t).ok())
        .unwrap_or_default()
}

fn save_snapshots(root: &Path, list: &[MapSnapshot]) -> Result<(), String> {
    let p = snapshots_path(root);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建 .project-os 失败：{e}"))?;
    }
    let text = serde_json::to_string_pretty(list).map_err(|e| format!("序列化快照失败：{e}"))?;
    std::fs::write(&p, text).map_err(|e| format!("写入快照失败：{e}"))
}

/// 记录一次快照（板块没有变化时不新增），并回填到 info.snapshots
pub fn record_snapshot(root: &Path, info: &mut ProjectInfo, tasks: &[crate::task::Task]) {
    let mut agents_by_sector: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for t in tasks {
        if t.agent.trim().is_empty() {
            continue;
        }
        if t.status == "draft" && t.branch.is_none() && t.session_id.is_none() && t.changed_files.is_empty() {
            continue;
        }
        let mut ids: Vec<String> = vec![];
        if !t.sectors.is_empty() {
            ids.extend(t.sectors.iter().cloned());
        } else if let Some(s) = &t.sector {
            if !s.trim().is_empty() {
                ids.push(s.clone());
            }
        }
        for f in &t.changed_files {
            let f = f.replace('\\', "/");
            if let Some(idx) = owner_of(&f, &info.sector_dirs()) {
                if let Some(s) = info.sectors.get(idx) {
                    if !ids.contains(&s.id) {
                        ids.push(s.id.clone());
                    }
                }
            }
        }
        if ids.is_empty() && matches!(t.status.as_str(), "running" | "awaiting_approval" | "review" | "failed") {
            ids = info.sectors.iter().map(|s| s.id.clone()).collect();
        }
        for sid in ids {
            let e = agents_by_sector.entry(sid).or_default();
            if !e.iter().any(|x| x == &t.agent) {
                e.push(t.agent.clone());
            }
        }
    }
    let snap = MapSnapshot {
        at: Utc::now().timestamp(),
        head: info.head.clone(),
        sectors: info
            .sectors
            .iter()
            .map(|s| SnapshotSector {
                id: s.id.clone(),
                name: s.name.clone(),
                dir: s.dir.clone(),
                files: s.files,
                bytes: s.bytes,
                agents: agents_by_sector.get(&s.id).cloned().unwrap_or_default(),
            })
            .collect(),
    };
    let mut list = load_snapshots(root);
    let same = |a: &MapSnapshot, b: &MapSnapshot| -> bool {
        a.sectors.len() == b.sectors.len()
            && a.sectors.iter().zip(b.sectors.iter()).all(|(x, y)| {
                x.id == y.id && x.name == y.name && x.dir == y.dir && x.files == y.files && x.bytes == y.bytes && x.agents == y.agents
            })
    };
    if list.last().map(|last| same(last, &snap)).unwrap_or(false) {
        info.snapshots = list;
        return;
    }
    list.push(snap);
    if list.len() > MAX_SNAPSHOTS {
        let drop = list.len() - MAX_SNAPSHOTS;
        list.drain(0..drop);
    }
    if save_snapshots(root, &list).is_ok() {
        info.snapshots = list;
    }
}

impl ProjectInfo {
    fn sector_dirs(&self) -> Vec<(String, usize)> {
        let mut dirs: Vec<(String, usize)> = Vec::new();
        for (i, s) in self.sectors.iter().enumerate() {
            for d in s.scope_dirs() {
                dirs.push((d, i));
            }
        }
        dirs.sort_by(|a, b| {
            let ka = if a.0 == "." { 0 } else { a.0.len() + 1 };
            let kb = if b.0 == "." { 0 } else { b.0.len() + 1 };
            kb.cmp(&ka)
        });
        dirs
    }
}

// ---------------- 项目注册表 ----------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectEntry {
    pub root: String,
    pub name: String,
    pub added_at: i64,
}

pub fn registry_path() -> PathBuf {
    crate::check::data_dir().join("projects.json")
}

pub fn load_projects() -> Vec<ProjectEntry> {
    std::fs::read_to_string(registry_path())
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<ProjectEntry>>(&t).ok())
        .unwrap_or_default()
}

fn save_projects(list: &[ProjectEntry]) {
    let p = registry_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(t) = serde_json::to_string_pretty(list) {
        let _ = std::fs::write(p, t);
    }
}

/// 记入注册表并置顶，返回最新列表
pub fn remember_project(root: &Path) -> Vec<ProjectEntry> {
    let root_c = clean_root(root);
    let root_s = path_string(&root_c);
    let name = root_c
        .file_name()
        .map(|x| x.to_string_lossy().to_string())
        .unwrap_or_else(|| root_s.clone());
    let mut list = load_projects();
    let now = Utc::now().timestamp();
    if let Some(e) = list.iter_mut().find(|e| same_path(&e.root, &root_s)) {
        e.added_at = now;
        e.name = name;
    } else {
        list.push(ProjectEntry {
            root: root_s,
            name,
            added_at: now,
        });
    }
    list.sort_by(|a, b| b.added_at.cmp(&a.added_at));
    save_projects(&list);
    list
}

pub fn forget_project(root: &str) -> Vec<ProjectEntry> {
    let mut list = load_projects();
    list.retain(|e| !same_path(&e.root, root));
    save_projects(&list);
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owner_prefers_longest_dir_and_root_only_top_level() {
        let dirs = vec![
            ("src/components".to_string(), 0usize),
            ("src".to_string(), 3usize),
            ("crates".to_string(), 1usize),
            (".".to_string(), 2usize),
        ];
        assert_eq!(owner_of("src/components/App.vue", &dirs), Some(0));
        assert_eq!(owner_of("src/main.js", &dirs), Some(3));
        assert_eq!(owner_of("crates/x/lib.rs", &dirs), Some(1));
        assert_eq!(owner_of("README.md", &dirs), Some(2));
    }

    #[test]
    fn lang_mapping_basics() {
        assert_eq!(lang_of("rs"), "Rust");
        assert_eq!(lang_of("vue"), "Vue");
        assert_eq!(lang_of("xyz"), "XYZ");
    }

    fn git_ok(dir: &Path, args: &[&str]) {
        let ok = Command::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        assert!(ok, "git {args:?} failed");
    }

    #[test]
    fn scan_container_sectors_and_task_branch_overlay() {
        let base = std::env::temp_dir().join(format!("coloop-scan-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("src/web")).unwrap();
        std::fs::create_dir_all(base.join("src/shared")).unwrap();
        std::fs::create_dir_all(base.join("docs")).unwrap();
        std::fs::write(base.join("README.md"), "hi").unwrap();
        std::fs::write(base.join("src/main.js"), "console.log(1)").unwrap();
        std::fs::write(base.join("src/web/app.js"), "app").unwrap();
        std::fs::write(base.join("src/shared/util.js"), "u").unwrap();
        std::fs::write(base.join("docs/guide.md"), "g").unwrap();

        git_ok(&base, &["init", "-q", "-b", "main"]);
        git_ok(&base, &["config", "user.email", "t@local"]);
        git_ok(&base, &["config", "user.name", "t"]);
        git_ok(&base, &["add", "-A"]);
        git_ok(&base, &["commit", "-q", "-m", "init"]);
        git_ok(&base, &["checkout", "-q", "-b", "task/src-web/t1"]);
        std::fs::write(base.join("src/web/app.js"), "app v2").unwrap();
        git_ok(&base, &["add", "-A"]);
        git_ok(&base, &["commit", "-q", "-m", "web: change app"]);
        git_ok(&base, &["checkout", "-q", "main"]);
        // 未提交改动落在 docs
        std::fs::write(base.join("docs/guide.md"), "g v2").unwrap();

        let info = scan_project(&base);
        assert!(info.is_git, "should detect git");
        assert_eq!(info.main_branch, "main");
        assert_eq!(info.branch, "main");
        assert_eq!(info.dirty_total, 1);

        let ids: Vec<&str> = info.sectors.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["root", "docs", "src", "src-shared", "src-web"],
            "sectors: {ids:?}"
        );

        let web = info.sectors.iter().find(|s| s.id == "src-web").unwrap();
        assert_eq!(web.files, 1);
        assert_eq!(web.tasks.len(), 1);
        assert_eq!(web.tasks[0].branch, "task/src-web/t1");
        assert_eq!(web.tasks[0].files, vec!["src/web/app.js".to_string()]);

        let loose = info.sectors.iter().find(|s| s.id == "src").unwrap();
        assert_eq!(loose.name, ".\\");

        let docs = info.sectors.iter().find(|s| s.id == "docs").unwrap();
        assert_eq!(docs.dirty, vec!["docs/guide.md".to_string()]);

        let task_branch = info
            .branches
            .iter()
            .find(|b| b.name == "task/src-web/t1")
            .unwrap();
        assert_eq!(task_branch.ahead, 1);
        assert_eq!(task_branch.changed, 1);

        // 子目录树下钻数据
        let web_children = &info.sectors.iter().find(|s| s.id == "docs").unwrap().children;
        assert!(web_children.is_empty() || web_children.iter().all(|c| !c.name.is_empty()));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn coupling_activity_custom_sectors_and_snapshot() {
        let base = std::env::temp_dir().join(format!("coloop-scan2-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("src/web/sub")).unwrap();
        std::fs::create_dir_all(base.join("src/ui/parts")).unwrap();
        std::fs::create_dir_all(base.join("legacy")).unwrap();
        std::fs::create_dir_all(base.join("docs")).unwrap();
        std::fs::write(base.join("src/web/app.js"), "app").unwrap();
        std::fs::write(base.join("src/web/sub/x.js"), "x").unwrap();
        std::fs::write(base.join("src/ui/panel.vue"), "p").unwrap();
        std::fs::write(base.join("src/ui/parts/btn.vue"), "b").unwrap();
        std::fs::write(base.join("legacy/old.js"), "o").unwrap();
        std::fs::write(base.join("docs/a.md"), "d").unwrap();

        git_ok(&base, &["init", "-q", "-b", "main"]);
        git_ok(&base, &["config", "user.email", "t@local"]);
        git_ok(&base, &["config", "user.name", "t"]);
        git_ok(&base, &["add", "-A"]);
        git_ok(&base, &["commit", "-q", "-m", "init"]);
        for i in 0..2 {
            std::fs::write(base.join("src/web/app.js"), format!("app {i}")).unwrap();
            std::fs::write(base.join("src/ui/panel.vue"), format!("p {i}")).unwrap();
            git_ok(&base, &["add", "-A"]);
            git_ok(&base, &["commit", "-q", "-m", &format!("both {i}")]);
        }

        // 自定义配置：忽略 legacy，重命名 src-web，合并 src-ui + docs 为虚拟板块
        let mut cfg = SectorConfig::default();
        cfg.ignore = vec!["legacy".into()];
        cfg.overrides.insert(
            "src-web".into(),
            SectorOverride {
                name: Some("Web 前端".into()),
                icon: Some("web".into()),
                pinned: Some(true),
                desc: Some("负责界面".into()),
                ..Default::default()
            },
        );
        cfg.custom.push(CustomSector {
            id: "infra".into(),
            name: "工程基建".into(),
            dirs: vec!["src/ui".into(), "docs".into()],
            ..Default::default()
        });
        save_sector_config(&base, &cfg).unwrap();

        let info = scan_project(&base);
        let ids: Vec<&str> = info.sectors.iter().map(|s| s.id.as_str()).collect();
        assert!(!ids.contains(&"legacy"), "ignored sector should be removed: {ids:?}");
        assert!(!ids.contains(&"src-ui"), "merged dir should be replaced: {ids:?}");
        assert!(!ids.contains(&"docs"), "merged dir should be replaced: {ids:?}");
        assert!(ids.contains(&"infra"), "virtual sector missing: {ids:?}");

        let web = info.sectors.iter().find(|s| s.id == "src-web").unwrap();
        assert_eq!(web.name, "Web 前端");
        assert_eq!(web.icon, "web");
        assert!(web.pinned);
        assert!(!web.inferred);
        assert_eq!(web.desc, "负责界面");
        assert!(web.commits30 >= 3, "activity should count recent commits");
        assert!(web.last_touched > 0);
        assert!(!web.commits.is_empty());
        assert_eq!(web.children[0].name, "sub");
        assert_eq!(web.children[0].files, 1);

        let infra = info.sectors.iter().find(|s| s.id == "infra").unwrap();
        assert!(infra.custom);
        assert_eq!(infra.dirs, vec!["src/ui".to_string(), "docs".to_string()]);
        assert_eq!(infra.files, 3);
        assert!(infra.paths.contains(&"src/ui/**".to_string()));

        // 同次提交共同变更：src-web 与 src-ui 共现（合并成 infra 后仍按目录归属统计到 infra）
        assert!(
            info.couplings.iter().any(|c| c.count >= 2 && ((c.a == "src-web" && c.b == "infra") || (c.b == "src-web" && c.a == "infra"))),
            "couplings: {:?}",
            info.couplings
        );

        // 快照：首次记录一份，无变化不重复，变化后追加
        let mut info = info;
        record_snapshot(&base, &mut info, &[]);
        assert_eq!(info.snapshots.len(), 1);
        record_snapshot(&base, &mut info, &[]);
        assert_eq!(info.snapshots.len(), 1);
        std::fs::write(base.join("src/web/new.js"), "n").unwrap();
        let mut info2 = scan_project(&base);
        record_snapshot(&base, &mut info2, &[]);
        assert_eq!(info2.snapshots.len(), 2);

        let _ = std::fs::remove_dir_all(&base);
    }
}
