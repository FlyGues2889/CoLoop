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
    /// 是否为自动推断（未来可被 .project-os/sectors.json 覆盖）
    pub inferred: bool,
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
    }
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

    // 目录匹配表：dir 越长越优先；根目录 "." 放最后
    let mut dirs: Vec<(String, usize)> = sectors
        .iter()
        .enumerate()
        .map(|(i, s)| (s.dir.clone(), i))
        .collect();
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
            vec!["docs", "src-shared", "src-web", "src", "root"],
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

        let _ = std::fs::remove_dir_all(&base);
    }
}
