//! Git 操作：任务分支 worktree、冲突预检、合并与清理。
//!
//! 全部走原生 `git`（探针结论：worktrunk 不能作库依赖）。
//! 分支命名 `task/<板块 id>/<任务 id>`，与项目地图的板块 id 对齐。

use crate::project::{clean_root, detect_main, git_exe, hidden_command, path_string};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::process::Command;

fn git_raw(root: &Path, args: &[&str]) -> Result<(String, String), String> {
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
        .map_err(|e| format!("无法运行 git：{e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if out.status.success() {
        Ok((stdout, stderr))
    } else {
        let msg = if stderr.trim().is_empty() {
            format!("git {} 失败：{}", args.join(" "), stdout.trim())
        } else {
            stderr.trim().to_string()
        };
        Err(msg)
    }
}

fn git_run(root: &Path, args: &[&str]) -> Result<String, String> {
    git_raw(root, args).map(|(o, _)| o)
}

pub fn is_git_repo(root: &Path) -> bool {
    git_run(root, &["rev-parse", "--is-inside-work-tree"])
        .map(|s| s.trim() == "true")
        .unwrap_or(false)
}

pub fn current_branch(root: &Path) -> String {
    git_run(root, &["rev-parse", "--abbrev-ref", "HEAD"])
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// 统一成 `/` 分隔、去掉开头的 `./`
pub fn norm_path(p: &str) -> String {
    p.trim().trim_start_matches("./").replace('\\', "/")
}

/// 路径比较用的 key：Windows 不区分大小写
pub fn path_key(p: &str) -> String {
    let n = norm_path(p);
    if cfg!(windows) {
        n.to_lowercase()
    } else {
        n
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct DirtyEntry {
    /// porcelain v1 的两位状态码，例如 `" M"`、`"??"`、`"R "`
    pub status: String,
    pub path: String,
}

/// 解析 `git status --porcelain=v1 -z -uall` 的 NUL 分隔输出
fn parse_status_z(out: &str) -> Vec<DirtyEntry> {
    let mut entries: Vec<DirtyEntry> = Vec::new();
    let records: Vec<&str> = out.split('\0').collect();
    let mut i = 0;
    while i < records.len() {
        let rec = records[i];
        i += 1;
        if rec.len() < 4 {
            continue;
        }
        let status = rec[..2].to_string();
        let path = norm_path(&rec[3..]);
        // 改名 / 复制：下一条记录是没有状态前缀的旧路径
        if status.contains('R') || status.contains('C') {
            i += 1;
        }
        if path.is_empty() || is_ephemeral(&path) {
            continue;
        }
        if entries.iter().any(|e| e.path == path) {
            continue;
        }
        entries.push(DirtyEntry { status, path });
    }
    entries
}

/// 工作区未提交改动（统一的脏文件清单，排除 CoLoop 临时文件）
pub fn dirty_entries(root: &Path) -> Vec<DirtyEntry> {
    git_run(root, &["status", "--porcelain=v1", "-z", "-uall"])
        .map(|s| parse_status_z(&s))
        .unwrap_or_default()
}

pub fn is_clean(root: &Path) -> bool {
    git_run(root, &["status", "--porcelain=v1", "-z", "-uall"])
        .map(|s| parse_status_z(&s).is_empty())
        .unwrap_or(false)
}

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

/// Windows 下目录联接 / 符号链接带 REPARSE_POINT 属性；Unix 下看 is_symlink
fn path_is_link(p: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(p) else {
        return false;
    };
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// 只删目录联接 / 符号链接本身，不进入目标目录（避免误删主仓库 node_modules）
fn remove_dir_link(path: &Path) -> bool {
    if !path_is_link(path) {
        return false;
    }
    #[cfg(windows)]
    {
        let target = path_string(path);
        let ok = hidden_command("cmd")
            .args(["/D", "/S", "/C", "rmdir", &target])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if ok {
            return true;
        }
    }
    std::fs::remove_dir(path).is_ok()
}

/// 建目录联接：Windows 用 mklink /J（不需要管理员），其它平台用 symlink
fn dir_link(target: &Path, link: &Path) -> bool {
    #[cfg(windows)]
    {
        let target_s = path_string(target);
        let link_s = path_string(link);
        hidden_command("cmd")
            .args(["/D", "/S", "/C", "mklink", "/J", &link_s, &target_s])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        std::os::unix::fs::symlink(target, link).is_ok()
    }
}

/// 文本内容比较：忽略换行差异（Windows 检出时 LF 可能被转成 CRLF）
fn same_text(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        std::fs::read_to_string(p)
            .map(|s| s.replace("\r\n", "\n"))
            .ok()
    };
    match (norm(a), norm(b)) {
        (Some(x), Some(y)) => x == y,
        _ => std::fs::read(a).ok() == std::fs::read(b).ok(),
    }
}

/// worktree 里没有 node_modules 时，如果依赖清单（package.json / pnpm-lock.yaml）与主工作区一致，
/// 建一个指向主仓库 node_modules 的目录联接，前端依赖不复制、不占额外磁盘
fn link_shared_node_modules(root: &Path, wt: &Path) -> bool {
    let src = root.join("node_modules");
    let dst = wt.join("node_modules");
    if !src.is_dir() || std::fs::symlink_metadata(&dst).is_ok() {
        return false;
    }
    for f in ["package.json", "pnpm-lock.yaml"] {
        let main_f = root.join(f);
        if !main_f.is_file() {
            continue;
        }
        let wt_f = wt.join(f);
        if !wt_f.is_file() || !same_text(&wt_f, &main_f) {
            return false;
        }
    }
    dir_link(&src, &dst)
}

fn collect_target_dirs(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if depth > 3 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if !p.is_dir() || path_is_link(&p) {
            continue;
        }
        let name = e.file_name().to_string_lossy().to_string();
        if matches!(name.as_str(), ".git" | "node_modules" | "dist" | ".project-os") {
            continue;
        }
        if name == "target" {
            out.push(p);
            continue;
        }
        collect_target_dirs(&p, depth + 1, out);
    }
}

/// 清掉 worktree 里可再生的构建产物（本地 target 目录与 node_modules 联接）和任务临时文件，目录本身保留
pub fn purge_worktree_artifacts(wt: &Path) -> bool {
    let mut changed = false;
    let nm = wt.join("node_modules");
    if path_is_link(&nm) {
        changed |= remove_dir_link(&nm);
    } else if nm.is_dir() {
        changed |= std::fs::remove_dir_all(&nm).is_ok();
    }
    let mut targets = Vec::new();
    collect_target_dirs(wt, 1, &mut targets);
    for t in targets {
        changed |= std::fs::remove_dir_all(&t).is_ok();
    }
    for rel in EPHEMERAL_PATHS {
        let p = wt.join(rel);
        if p.is_file() {
            changed |= std::fs::remove_file(&p).is_ok();
        }
    }
    for rel in EPHEMERAL_PREFIXES {
        let p = wt.join(rel.trim_end_matches('/'));
        if p.is_dir() {
            changed |= std::fs::remove_dir_all(&p).is_ok();
        }
    }
    changed
}

/// 为任务准备独立分支与 worktree：分支 `task/<sector|general>/<task_id>`，从主分支切出。
/// 已存在（重试场景）则复用。
pub fn ensure_task_worktree(
    root: &Path,
    sector: Option<&str>,
    task_id: &str,
    worktree_root: &Path,
) -> Result<(String, PathBuf), String> {
    let root = clean_root(root);
    if !is_git_repo(&root) {
        return Err("当前项目不是 Git 仓库".to_string());
    }
    let main = detect_main(&root, &current_branch(&root));
    let sec = sector
        .map(|s| s.trim().trim_matches('/').replace('/', "-"))
        .filter(|s| !s.is_empty() && s != "root")
        .unwrap_or_else(|| "general".to_string());
    let branch = format!("task/{sec}/{task_id}");
    let wt = worktree_root.join(task_id);
    if let Some(p) = wt.parent() {
        std::fs::create_dir_all(p).map_err(|e| format!("创建 worktree 目录失败：{e}"))?;
    }
    if wt.join(".git").exists() {
        let _ = link_shared_node_modules(&root, &wt);
        return Ok((branch, wt));
    }
    let wt_s = path_string(&wt);
    let exists = git_run(
        &root,
        &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")],
    )
    .is_ok();
    if exists {
        git_run(&root, &["worktree", "add", &wt_s, &branch])?;
    } else {
        git_run(&root, &["worktree", "add", "-b", &branch, &wt_s, &main])?;
    }
    let _ = link_shared_node_modules(&root, &wt);
    Ok((branch, wt))
}

/// 任务执行后：把 worktree 内的改动提交到任务分支，返回领先主分支的提交数
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CommitOutcome {
    pub committed: bool,
    pub changed_files: u32,
    pub ahead: u64,
    pub note: String,
    /// 本次涉及的文件（相对仓库根目录，最多 200 个）
    pub files: Vec<String>,
}

/// CoLoop 自己生成的临时文件：只给 Agent 阅读，不进版本库，也不算改动
pub const EPHEMERAL_PATHS: &[&str] = &[".project-os/knowledge.md"];
/// 临时目录前缀：匹配前缀下的所有文件（复制的 Skill）
pub const EPHEMERAL_PREFIXES: &[&str] = &[".project-os/skills/"];

pub fn is_ephemeral(path: &str) -> bool {
    let n = norm_path(path).to_lowercase();
    EPHEMERAL_PATHS.iter().any(|e| n == *e)
        || EPHEMERAL_PREFIXES.iter().any(|p| n.starts_with(p))
}

fn ephemeral_excludes() -> Vec<String> {
    let mut out = Vec::new();
    for e in EPHEMERAL_PATHS {
        out.push(format!(":(exclude){e}"));
    }
    for p in EPHEMERAL_PREFIXES {
        out.push(format!(":(exclude){}**", p));
    }
    out
}

/// 工作区未提交改动（相对路径）
pub fn dirty_paths(root: &Path) -> Vec<String> {
    dirty_entries(root).into_iter().map(|e| e.path).collect()
}

/// 只提交指定的相对路径（其余暂存/未暂存改动保持不变）
pub fn commit_paths(root: &Path, paths: &[String], message: &str) -> Result<Vec<String>, String> {
    let root = clean_root(root);
    if paths.is_empty() {
        return Ok(vec![]);
    }
    let mut args: Vec<String> = vec!["add".into(), "-A".into(), "--".into()];
    args.extend(paths.iter().cloned());
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    git_run(&root, &refs)?;

    let mut cargs: Vec<String> = vec![
        "-c".into(),
        "user.name=CoLoop".into(),
        "-c".into(),
        "user.email=coloop@local".into(),
        "commit".into(),
        "-m".into(),
        message.to_string(),
        "--quiet".into(),
        "--".into(),
    ];
    cargs.extend(paths.iter().cloned());
    let crefs: Vec<&str> = cargs.iter().map(|s| s.as_str()).collect();
    git_run(&root, &crefs)?;
    Ok(paths.to_vec())
}

/// 用用户仓库配置的 git 身份提交指定路径（不混入合并提交，也不改动其他暂存内容）
pub fn commit_paths_as_user(
    root: &Path,
    paths: &[String],
    message: &str,
) -> Result<Vec<String>, String> {
    let root = clean_root(root);
    let msg = message.trim();
    if paths.is_empty() {
        return Ok(vec![]);
    }
    if msg.is_empty() {
        return Err("请填写提交说明".to_string());
    }
    let mut args: Vec<String> = vec!["add".into(), "-A".into(), "--".into()];
    args.extend(paths.iter().cloned());
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    git_run(&root, &refs)?;

    let mut cargs: Vec<String> = vec![
        "commit".into(),
        "-m".into(),
        msg.to_string(),
        "--quiet".into(),
        "--".into(),
    ];
    cargs.extend(paths.iter().cloned());
    let crefs: Vec<&str> = cargs.iter().map(|s| s.as_str()).collect();
    git_run(&root, &crefs).map_err(|e| format!("提交失败：{e}"))?;
    Ok(paths.to_vec())
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct StashOutcome {
    pub oid: String,
    pub restored: bool,
    pub conflict: bool,
}

/// 暂存主工作区的全部脏改动（含未跟踪文件，不含 ignored），返回 `refs/stash` 的 oid
pub fn stash_dirty(root: &Path, message: &str) -> Result<String, String> {
    let root = clean_root(root);
    let before = rev_parse(&root, "refs/stash");
    let _ = git_run(&root, &["stash", "push", "-u", "-m", message])?;
    // 用 stash 引用的变化判断是否真的生成了新条目（不依赖本地化的提示文案）
    let after = rev_parse(&root, "refs/stash");
    match after {
        Some(oid) if Some(&oid) != before.as_ref() => Ok(oid),
        _ => Err("主工作区没有可暂存的改动".to_string()),
    }
}

/// 在 `git stash list` 中按 oid 定位序号（stash@{n} 的 n）
pub fn locate_stash(root: &Path, oid: &str) -> Option<usize> {
    let root = clean_root(root);
    let out = git_run(&root, &["stash", "list", "--format=%gd%x1f%H"]).ok()?;
    for line in out.lines() {
        let (gd, hash) = line.split_once('\u{1f}')?;
        if hash.trim() != oid {
            continue;
        }
        let n = gd
            .trim()
            .strip_prefix("stash@{")
            .and_then(|s| s.strip_suffix('}'))
            .and_then(|s| s.parse::<usize>().ok());
        if n.is_some() {
            return n;
        }
    }
    None
}

/// 按 oid 恢复 stash：冲突时 stash 条目保留，返回 `conflict: true`
pub fn restore_stash(root: &Path, oid: &str) -> Result<StashOutcome, String> {
    let root = clean_root(root);
    let n = locate_stash(&root, oid)
        .ok_or_else(|| format!("找不到暂存记录（oid {oid}）"))?;
    let spec = format!("stash@{{{n}}}");
    match git_run(&root, &["stash", "pop", &spec]) {
        Ok(_) => Ok(StashOutcome {
            oid: oid.to_string(),
            restored: true,
            conflict: false,
        }),
        Err(e) => {
            if has_unmerged_conflicts(&root) {
                Ok(StashOutcome {
                    oid: oid.to_string(),
                    restored: false,
                    conflict: true,
                })
            } else {
                Err(format!("恢复暂存改动失败（{spec}，oid {oid}）：{e}"))
            }
        }
    }
}

/// 仓库里仍有未解决的冲突条目（`git ls-files -u`）
pub fn has_unmerged_conflicts(root: &Path) -> bool {
    git_run(root, &["ls-files", "-u"])
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false)
}

/// 当前未解决的冲突文件（`git diff --name-only --diff-filter=U`）
pub fn unmerged_paths(root: &Path) -> Vec<String> {
    let out = git_run(root, &["diff", "--name-only", "--diff-filter=U"]).unwrap_or_default();
    let mut v: Vec<String> = out
        .lines()
        .map(norm_path)
        .filter(|p| !p.is_empty())
        .collect();
    v.sort();
    v.dedup();
    v
}

pub fn rev_parse(root: &Path, rev: &str) -> Option<String> {
    git_run(root, &["rev-parse", "--verify", "--quiet", rev])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}
    pub fn commit_task_worktree(
    root: &Path,
    wt: &Path,
    branch: &str,
    message: &str,
) -> Result<CommitOutcome, String> {
    let wt = clean_root(wt);
    let root = clean_root(root);
    // 未解决的冲突不能靠 add -A 当作已解决提交
    if has_unmerged_conflicts(&wt) {
        let un = unmerged_paths(&wt);
        return Err(if un.is_empty() {
            "仍有未解决冲突，请先解决后再提交".to_string()
        } else {
            format!("仍有未解决冲突：{}", un.join("、"))
        });
    }
    let entries = dirty_entries(&wt);
    let mut files: Vec<String> = entries.iter().map(|e| e.path.clone()).collect();
    let changed = files.len() as u32;
    if changed > 0 {
        // 临时文件留在工作区给 Agent 读，不提交进任务分支
        let mut add: Vec<String> = vec!["add".into(), "-A".into(), "--".into(), ".".into()];
        add.extend(ephemeral_excludes());
        let add_refs: Vec<&str> = add.iter().map(|s| s.as_str()).collect();
        git_run(&wt, &add_refs)?;
        git_run(
            &wt,
            &[
                "-c",
                "user.name=CoLoop",
                "-c",
                "user.email=coloop@local",
                "commit",
                "-m",
                message,
                "--quiet",
            ],
        )?;
    }
    let main = detect_main(&root, &current_branch(&root));
    let ahead = git_run(&root, &["rev-list", "--count", &format!("{main}..{branch}")])
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);
    if files.is_empty() && ahead > 0 {
        // Agent 自己提交过：用分支相对主分支的差异补全文件清单
        if let Ok(out) = git_run(
            &root,
            &["diff", "--name-only", &format!("{main}...{branch}")],
        ) {
            files = out
                .lines()
                .map(norm_path)
                .filter(|p| !p.is_empty() && !is_ephemeral(p))
                .collect();
        }
    }
    files.retain(|f| !f.is_empty());
    files.truncate(200);
    let note = if changed > 0 {
        format!("已提交 {changed} 个改动文件到 {branch}")
    } else if ahead > 0 {
        format!("Agent 已在 {branch} 上自行提交（领先 {ahead} 个提交）")
    } else {
        "本次执行没有产生文件改动".to_string()
    };
    Ok(CommitOutcome {
        committed: changed > 0,
        changed_files: changed,
        ahead,
        note,
        files,
    })
}

/// 普通分支的临时解决 worktree 路径：`<仓库名>.worktrees/_resolve/<分支名转义>`
pub fn resolve_worktree_path(root: &Path, branch: &str) -> PathBuf {
    isolation_root(root)
        .join("_resolve")
        .join(escape_branch_name(branch))
}

pub fn escape_branch_name(branch: &str) -> String {
    branch
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>| ".contains(c) {
                '-'
            } else {
                c
            }
        })
        .collect()
}

/// 为已有分支新建一个 worktree
pub fn worktree_add(root: &Path, wt: &Path, branch: &str) -> Result<(), String> {
    let root = clean_root(root);
    let wt_s = path_string(wt);
    git_run(&root, &["worktree", "add", &wt_s, branch])?;
    let _ = link_shared_node_modules(&root, wt);
    Ok(())
}

/// 强制移除 worktree（先解锁并摘掉 node_modules 联接，避免误删主仓库依赖）并清理登记
pub fn worktree_remove_force(root: &Path, wt: &Path) -> Result<(), String> {
    let root = clean_root(root);
    let wt_s = path_string(wt);
    let _ = remove_dir_link(&wt.join("node_modules"));
    let _ = git_run(&root, &["worktree", "unlock", &wt_s]);
    git_run(&root, &["worktree", "remove", "--force", &wt_s])?;
    if wt.exists() {
        let _ = purge_worktree_artifacts(wt);
    }
    let _ = git_run(&root, &["worktree", "prune"]);
    Ok(())
}

/// worktree 里是否处于合并中（存在 MERGE_HEAD）
pub fn merge_head_exists(wt: &Path) -> bool {
    rev_parse(wt, "MERGE_HEAD").is_some()
}

/// 在 worktree 里合并 target，保留冲突标记供解决
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WorktreeMergeOutcome {
    pub merged: bool,
    pub conflicts: Vec<String>,
    pub error: String,
}

pub fn worktree_merge_main(wt: &Path, target: &str) -> WorktreeMergeOutcome {
    let wt = clean_root(wt);
    match git_raw(&wt, &["merge", target, "--no-edit"]) {
        Ok(_) => WorktreeMergeOutcome {
            merged: true,
            ..Default::default()
        },
        Err(error) => WorktreeMergeOutcome {
            merged: false,
            conflicts: unmerged_paths(&wt),
            error,
        },
    }
}

/// 放弃 worktree 里进行中的合并（没有 MERGE_HEAD 时什么也不做）
pub fn abort_worktree_merge(wt: &Path) -> Result<(), String> {
    let wt = clean_root(wt);
    if merge_head_exists(&wt) {
        git_run(&wt, &["merge", "--abort"])?;
    }
    Ok(())
}

/// Agent 解决冲突后没有提交：补一个合并提交（`MERGE_HEAD` 仍在时）
pub fn finalize_worktree_merge(wt: &Path) -> Result<(), String> {
    let wt = clean_root(wt);
    let mut add: Vec<String> = vec!["add".into(), "-A".into(), "--".into(), ".".into()];
    add.extend(ephemeral_excludes());
    let add_refs: Vec<&str> = add.iter().map(|s| s.as_str()).collect();
    git_run(&wt, &add_refs)?;
    git_run(
        &wt,
        &[
            "-c",
            "user.name=CoLoop",
            "-c",
            "user.email=coloop@local",
            "commit",
            "--no-edit",
            "--quiet",
        ],
    )?;
    Ok(())
}

/// 合并计划（只读预计算）：分支改动、脏文件、重叠与冲突
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MergePlan {
    pub branch: String,
    pub target: String,
    pub ahead: u64,
    #[serde(default)]
    pub changed: Vec<String>,
    #[serde(default)]
    pub dirty: Vec<DirtyEntry>,
    #[serde(default)]
    pub overlap: Vec<String>,
    #[serde(default)]
    pub conflicts: Vec<String>,
    #[serde(default)]
    pub conflict_message: String,
}

/// 分支改动（merge-base 到分支末端）与当前脏文件里重叠的路径
pub fn merge_overlap(root: &Path, target: &str, branch: &str) -> Vec<String> {
    let root = clean_root(root);
    let changed: Vec<String> = git_run(
        &root,
        &["diff", "--name-only", &format!("{target}...{branch}")],
    )
    .unwrap_or_default()
    .lines()
    .map(norm_path)
    .filter(|p| !p.is_empty())
    .collect();
    let changed_keys: Vec<String> = changed.iter().map(|p| path_key(p)).collect();
    let mut seen: Vec<String> = Vec::new();
    let mut overlap: Vec<String> = Vec::new();
    for e in dirty_entries(&root) {
        let key = path_key(&e.path);
        if changed_keys.contains(&key) && !seen.contains(&key) {
            seen.push(key);
            let disp = changed
                .iter()
                .find(|c| path_key(c) == path_key(&e.path))
                .cloned()
                .unwrap_or(e.path);
            overlap.push(disp);
        }
    }
    overlap
}

pub fn merge_plan(root: &Path, branch: &str) -> MergePlan {
    let root = clean_root(root);
    let target = detect_main(&root, &current_branch(&root));
    let ahead = branch_ahead(&root, branch);
    let changed: Vec<String> = git_run(
        &root,
        &["diff", "--name-only", &format!("{target}...{branch}")],
    )
    .unwrap_or_default()
    .lines()
    .map(norm_path)
    .filter(|p| !p.is_empty())
    .collect();
    let dirty = dirty_entries(&root);
    let overlap = merge_overlap(&root, &target, branch);
    let pre = branch_precheck(&root, branch);
    let conflicts = pre.conflicts.clone();
    let conflict_message = if pre.clean {
        String::new()
    } else {
        pre.message.clone()
    };
    MergePlan {
        branch: branch.to_string(),
        target,
        ahead,
        changed,
        dirty,
        overlap,
        conflicts,
        conflict_message,
    }
}

/// 合并前冲突预检（`git merge-tree --write-tree --name-only`）
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PrecheckResult {
    pub branch: String,
    pub target: String,
    pub clean: bool,
    pub conflicts: Vec<String>,
    pub message: String,
}

pub fn branch_precheck(root: &Path, branch: &str) -> PrecheckResult {
    let root = clean_root(root);
    let target = detect_main(&root, &current_branch(&root));
    let mut res = PrecheckResult {
        branch: branch.to_string(),
        target: target.clone(),
        clean: false,
        conflicts: vec![],
        message: String::new(),
    };
    let out = hidden_command(&git_exe())
        .current_dir(&root)
        .args([
            "-c",
            "core.quotepath=false",
            "-c",
            "i18n.logOutputEncoding=UTF-8",
            "merge-tree",
            "--write-tree",
            "--name-only",
            &target,
            branch,
        ])
        .output();
    let out = match out {
        Ok(o) => o,
        Err(e) => {
            res.message = format!("无法运行 git：{e}");
            return res;
        }
    };
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if out.status.success() {
        res.clean = true;
        res.message = format!("与 {target} 无冲突，可合并");
        return res;
    }
    // 冲突：stdout 首行是 tree oid，其余为冲突文件名
    let mut conflicts: Vec<String> = stdout
        .lines()
        .skip(1)
        .map(|l| l.trim().to_string())
        .filter(|l| {
            !l.is_empty()
                && !l.starts_with("CONFLICT")
                && !l.starts_with("Auto-merging")
                && !l.contains("Merge conflict")
        })
        .collect();
    if conflicts.is_empty() {
        // 退化：从 stderr 的 "Merge conflict in <file>" 提取
        for line in stderr.lines() {
            if let Some((_, f)) = line.split_once("Merge conflict in ") {
                conflicts.push(f.trim().to_string());
            }
        }
    }
    conflicts.sort();
    conflicts.dedup();
    res.clean = conflicts.is_empty() && stdout.trim().is_empty();
    if conflicts.is_empty() {
        res.message = format!("预检失败：{}", stderr.trim());
    } else {
        res.message = format!("与 {target} 有 {} 个文件冲突", conflicts.len());
    }
    res.conflicts = conflicts;
    res
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MergeResult {
    pub branch: String,
    pub merged: bool,
    pub commit: String,
    pub message: String,
    /// 分支没有任何领先主分支的提交（已包含在主分支里），合并即清理
    #[serde(default)]
    pub already_merged: bool,
    /// 合并时暂存本地改动的恢复结果
    #[serde(default)]
    pub stash: Option<StashOutcome>,
}

/// 分支领先主分支的提交数（0 表示已包含在主分支中）
pub fn branch_ahead(root: &Path, branch: &str) -> u64 {
    let root = clean_root(root);
    let main = detect_main(&root, &current_branch(&root));
    git_run(&root, &["rev-list", "--count", &format!("{main}..{branch}")])
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0)
}

/// 分支是否还存在
pub fn branch_exists(root: &Path, branch: &str) -> bool {
    let root = clean_root(root);
    git_run(
        &root,
        &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")],
    )
    .is_ok()
}

/// 把分支合并进主分支：要求当前在主分支；本地脏改动与分支改动重叠时拒绝；
/// 有冲突则拒绝，不产生半合并状态。与分支改动不重叠的本地改动保留不动。
pub fn branch_merge(root: &Path, branch: &str, message: &str) -> Result<MergeResult, String> {
    let root = clean_root(root);
    let cur = current_branch(&root);
    let main = detect_main(&root, &cur);
    if cur != main {
        return Err(format!(
            "当前在 {cur}，请先切回主分支 {main} 再合并"
        ));
    }
    let overlap = merge_overlap(&root, &main, branch);
    if !overlap.is_empty() {
        return Err(format!(
            "主工作区有未提交改动与分支改动重叠，未合并：{}",
            overlap.join("、")
        ));
    }
    let pre = branch_precheck(&root, branch);
    if !pre.clean {
        return Err(format!(
            "存在冲突，未合并：{}",
            if pre.conflicts.is_empty() {
                pre.message.clone()
            } else {
                pre.conflicts.join("、")
            }
        ));
    }
    let ahead = branch_ahead(&root, branch);
    if ahead == 0 {
        let hash = git_run(&root, &["rev-parse", "--short", "HEAD"])
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        return Ok(MergeResult {
            branch: branch.to_string(),
            merged: true,
            commit: hash.clone(),
            message: format!("{branch} 已包含在 {main} 中，没有新提交可合并（{hash}）"),
            already_merged: true,
            stash: None,
        });
    }
    let msg = if message.trim().is_empty() {
        format!("merge {branch}")
    } else {
        message.trim().to_string()
    };
    match git_run(
        &root,
        &[
            "-c",
            "user.name=CoLoop",
            "-c",
            "user.email=coloop@local",
            "merge",
            "--no-ff",
            "--no-edit",
            "-m",
            &msg,
            branch,
        ],
    ) {
        Ok(_) => {
            let hash = git_run(&root, &["rev-parse", "--short", "HEAD"])
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            Ok(MergeResult {
                branch: branch.to_string(),
                merged: true,
                commit: hash.clone(),
                message: format!("已合并 {branch} 到 {main}（{hash}）"),
                already_merged: false,
                stash: None,
            })
        }
        Err(e) => {
            let _ = git_run(&root, &["merge", "--abort"]);
            Err(format!("合并失败，已回滚：{e}"))
        }
    }
}

/// 合并后清理任务 worktree 与分支。
///
/// Windows 上 worktree 目录可能被仍在运行的进程占用而删不掉：这时让 git 清掉 worktree 登记、
/// 必要时把残留 worktree 的 HEAD 摘离分支（detached），保证已合并的分支一定能删掉，
/// 清理结果如实写进返回值（有失败项会带「未能」）。
pub fn cleanup_task_worktree(root: &Path, branch: &str, worktree: &Path) -> String {
    let root = clean_root(root);
    let mut notes: Vec<String> = vec![];
    let target = worktree_of(&root, branch)
        .filter(|p| p.exists())
        .or_else(|| {
            let p = PathBuf::from(worktree);
            if p.exists() { Some(p) } else { None }
        })
        .or_else(|| worktree_of(&root, branch));

    if let Some(wt) = &target {
        // 先摘掉 node_modules 联接，git 递归删除 worktree 时不会进入主仓库的依赖目录
        let _ = remove_dir_link(&wt.join("node_modules"));
        let wt_s = path_string(wt);
        let _ = git_run(&root, &["worktree", "unlock", &wt_s]);
        let removed = git_run(&root, &["worktree", "remove", "--force", "--force", &wt_s]).is_ok();
        let _ = git_run(&root, &["worktree", "prune"]);
        if removed && !wt.exists() {
            notes.push(format!("已移除 worktree {}", wt.display()));
        } else if worktree_of(&root, branch).is_some() && wt.exists() {
            // 目录被占用删不掉时，清掉里面的构建产物，再把 worktree 从分支摘离
            let purged = purge_worktree_artifacts(wt);
            if git_run(wt, &["checkout", "--quiet", "--detach", "HEAD"]).is_ok() {
                let _ = git_run(&root, &["worktree", "prune"]);
                notes.push(if purged {
                    "worktree 目录暂被占用，已清掉构建产物并摘离分支".to_string()
                } else {
                    "worktree 目录暂被占用，已摘离分支".to_string()
                });
            }
        }
    } else {
        let _ = git_run(&root, &["worktree", "prune"]);
    }

    if branch_exists(&root, branch) {
        let del = git_run(&root, &["branch", "-d", branch])
            .or_else(|_| git_run(&root, &["branch", "-D", branch]));
        match del {
            Ok(_) => notes.push(format!("已删除分支 {branch}")),
            Err(e) => notes.push(format!("分支 {branch} 未能删除：{}", e.trim())),
        }
    }
    if notes.is_empty() {
        "已清理任务 worktree 与分支".to_string()
    } else {
        notes.join("；")
    }
}

/// 清理已合并且不再领先主分支的分支：挂有 worktree 时一并移除，再安全删除分支
pub fn cleanup_merged_branch(root: &Path, branch: &str) -> String {
    let root = clean_root(root);
    if !branch_exists(&root, branch) {
        return String::new();
    }
    if current_branch(&root) == branch {
        return format!("{branch} 是当前所在分支，未删除");
    }
    if let Some(wt) = worktree_of(&root, branch) {
        return cleanup_task_worktree(&root, branch, &wt);
    }
    match git_run(&root, &["branch", "-d", branch])
        .or_else(|_| git_run(&root, &["branch", "-D", branch]))
    {
        Ok(_) => format!("已删除分支 {branch}"),
        Err(e) => format!("分支 {branch} 未能删除：{}", e.trim()),
    }
}

/// 找到某个分支挂载的 worktree 路径（没有则 None）
pub fn worktree_of(root: &Path, branch: &str) -> Option<PathBuf> {
    let root = clean_root(root);
    let out = git_run(&root, &["worktree", "list", "--porcelain"]).ok()?;
    let mut cur: Option<PathBuf> = None;
    for line in out.lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            cur = Some(PathBuf::from(p.trim()));
        } else if let Some(b) = line.strip_prefix("branch ") {
            let name = b.trim().trim_start_matches("refs/heads/");
            if name == branch {
                return cur.clone();
            }
        } else if line.trim().is_empty() {
            cur = None;
        }
    }
    None
}

/// 已登记在 `git worktree list` 的路径（规范化后用于比较）
fn registered_worktrees(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(text) = git_run(root, &["worktree", "list", "--porcelain"]) else {
        return out;
    };
    for line in text.lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            let p = clean_root(Path::new(p.trim()));
            out.push(path_key(&p.to_string_lossy()));
        }
    }
    out
}

fn prune_worktree_dir(p: &Path, registered: &[String], keep_ids: &[String], notes: &mut Vec<String>) {
    let meta = std::fs::symlink_metadata(p);
    let Ok(meta) = meta else { return };
    if !meta.is_dir() {
        return;
    }
    let key = path_key(&clean_root(p).to_string_lossy());
    if registered.contains(&key) {
        return;
    }
    let name = p
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    if keep_ids.iter().any(|k| k == &name) {
        return;
    }
    let _ = remove_dir_link(&p.join("node_modules"));
    if std::fs::remove_dir_all(p).is_err() {
        let _ = purge_worktree_artifacts(p);
        if std::fs::remove_dir_all(p).is_err() {
            notes.push(format!("残留目录 {} 未能删除", p.display()));
            return;
        }
    }
    notes.push(format!("已清理残留 worktree {}", p.display()));
}

/// 清理 `<仓库>.worktrees` 下未登记在 `git worktree list` 的残留目录（含只剩 node_modules 联接的空壳）。
/// `_managed` / `_probe` / `_check` 不动；`keep_ids` 里的任务 id（仍在执行）一律跳过。
pub fn prune_stale_worktrees(root: &Path, keep_ids: &[String]) -> Vec<String> {
    let root = clean_root(root);
    let iso = clean_root(&isolation_root(&root));
    if !iso.is_dir() {
        return vec![];
    }
    let registered = registered_worktrees(&root);
    let mut notes = Vec::new();
    let Ok(entries) = std::fs::read_dir(&iso) else {
        return notes;
    };
    for e in entries.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if matches!(name.as_str(), "_managed" | "_probe" | "_check") {
            continue;
        }
        if name == "_resolve" {
            if let Ok(subs) = std::fs::read_dir(&p) {
                for sub in subs.flatten() {
                    prune_worktree_dir(&sub.path(), &registered, keep_ids, &mut notes);
                }
            }
            let _ = std::fs::remove_dir(&p);
            continue;
        }
        prune_worktree_dir(&p, &registered, keep_ids, &mut notes);
    }
    notes
}

/// 删除分支：先移除它挂载的 worktree，再删分支。
/// `force=false` 时只删已合并分支（git 拒绝未合并分支），`force=true` 强制删除。
pub fn delete_branch(root: &Path, branch: &str, force: bool) -> Result<String, String> {
    let root = clean_root(root);
    if current_branch(&root) == branch {
        return Err(format!("{branch} 是当前所在分支，不能删除"));
    }
    let mut notes: Vec<String> = vec![];
    if let Some(wt) = worktree_of(&root, branch) {
        let _ = remove_dir_link(&wt.join("node_modules"));
        let wt_s = path_string(&wt);
        let _ = git_run(&root, &["worktree", "unlock", &wt_s]);
        let _ = git_run(&root, &["worktree", "remove", "--force", "--force", &wt_s]);
        let _ = git_run(&root, &["worktree", "prune"]);
        if worktree_of(&root, branch).is_some() && wt.exists() {
            // 目录被占用删不掉：清掉构建产物并把 HEAD 摘离分支，让分支至少可以删除
            let _ = purge_worktree_artifacts(&wt);
            let _ = git_run(&wt, &["checkout", "--quiet", "--detach", "HEAD"]);
            let _ = git_run(&root, &["worktree", "prune"]);
            notes.push(format!("worktree 目录暂被占用，已摘离分支 {}", wt.display()));
        } else {
            notes.push(format!("已移除 worktree {}", wt.display()));
        }
    }
    let flag = if force { "-D" } else { "-d" };
    git_run(&root, &["branch", flag, branch]).map_err(|e| {
        if force {
            e
        } else {
            format!("分支尚未合并，git 拒绝安全删除（可改用强制删除）：{e}")
        }
    })?;
    notes.push(format!("已删除分支 {branch}"));
    Ok(notes.join("；"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(dir: &Path, args: &[&str]) {
        let ok = Command::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        assert!(ok, "git {args:?} failed in {}", dir.display());
    }

    #[test]
    fn worktree_commit_precheck_merge_cleanup() {
        let base = std::env::temp_dir().join(format!("coloop-gitops-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let repo = base.join("repo");
        std::fs::create_dir_all(repo.join("src/web")).unwrap();
        std::fs::create_dir_all(repo.join("docs")).unwrap();
        std::fs::write(repo.join("README.md"), "init").unwrap();
        std::fs::write(repo.join("src/web/app.js"), "v1").unwrap();
        std::fs::write(repo.join("docs/guide.md"), "g1").unwrap();
        g(&repo, &["init", "-q", "-b", "main"]);
        g(&repo, &["config", "user.email", "t@local"]);
        g(&repo, &["config", "user.name", "t"]);
        g(&repo, &["add", "-A"]);
        g(&repo, &["commit", "-q", "-m", "init"]);

        let wt_root = base.join("wt");
        // 任务 A：改 src/web
        let (branch_a, wt_a) =
            ensure_task_worktree(&repo, Some("src-web"), "t-aaaa", &wt_root).unwrap();
        assert_eq!(branch_a, "task/src-web/t-aaaa");
        assert!(wt_a.exists());
        std::fs::write(wt_a.join("src/web/app.js"), "v2 by task a").unwrap();
        // 派发时写给 Agent 的知识库文件与复制的 Skill：留在工作区，不进版本库
        std::fs::create_dir_all(wt_a.join(".project-os")).unwrap();
        std::fs::write(wt_a.join(".project-os/knowledge.md"), "# 项目知识库").unwrap();
        std::fs::create_dir_all(wt_a.join(".project-os/skills/demo")).unwrap();
        std::fs::write(wt_a.join(".project-os/skills/demo/SKILL.md"), "demo skill").unwrap();
        let c = commit_task_worktree(&repo, &wt_a, &branch_a, "task a").unwrap();
        assert!(c.committed);
        assert_eq!(c.changed_files, 1);
        assert_eq!(c.ahead, 1);
        assert!(!c.files.iter().any(|f| f.contains("knowledge.md")));
        assert!(!c.files.iter().any(|f| f.contains(".project-os/skills")));
        assert!(wt_a.join(".project-os/knowledge.md").exists());
        assert!(wt_a.join(".project-os/skills/demo/SKILL.md").exists());

        // 任务 B：改 docs（与 A 不冲突）
        let (branch_b, wt_b) =
            ensure_task_worktree(&repo, Some("docs"), "t-bbbb", &wt_root).unwrap();
        std::fs::write(wt_b.join("docs/guide.md"), "g2 by task b").unwrap();
        commit_task_worktree(&repo, &wt_b, &branch_b, "task b").unwrap();

        // 预检、合并 A
        let pre = branch_precheck(&repo, &branch_a);
        assert!(pre.clean, "precheck: {}", pre.message);
        let m = branch_merge(&repo, &branch_a, "merge task a").unwrap();
        assert!(m.merged);
        assert_eq!(
            std::fs::read_to_string(repo.join("src/web/app.js")).unwrap(),
            "v2 by task a"
        );
        assert!(
            !repo.join(".project-os/knowledge.md").exists(),
            "知识库临时文件不应合进主分支"
        );
        cleanup_task_worktree(&repo, &branch_a, &wt_a);
        assert!(!branch_exists(&repo, &branch_a));

        // 合并 B（主分支已前进，但仍无冲突）
        let m2 = branch_merge(&repo, &branch_b, "merge task b").unwrap();
        assert!(m2.merged);
        // 已合并的分支（不领先主分支）再次合并应直接成功，便于清理残留分支
        let again = branch_merge(&repo, &branch_b, "").unwrap();
        assert!(again.merged);
        assert!(again.already_merged);
        assert!(again.message.contains("已包含"), "msg: {}", again.message);
        let note = cleanup_merged_branch(&repo, &branch_b);
        assert!(note.contains("已删除分支"), "note: {note}");
        assert!(!branch_exists(&repo, &branch_b));
        assert!(!wt_b.exists(), "worktree 目录应被移除");

        // 普通分支（没有关联任务）不领先主分支：合并不产生新提交，清理能删掉分支
        g(&repo, &["branch", "feature/noop", "main"]);
        let noop = branch_merge(&repo, "feature/noop", "").unwrap();
        assert!(noop.merged && noop.already_merged);
        let note = cleanup_merged_branch(&repo, "feature/noop");
        assert!(note.contains("已删除分支"), "note: {note}");
        assert!(!branch_exists(&repo, "feature/noop"));

        // 任务 C、D 改同一行 → 冲突
        let (branch_c, wt_c) =
            ensure_task_worktree(&repo, Some("src-web"), "t-cccc", &wt_root).unwrap();
        std::fs::write(wt_c.join("src/web/app.js"), "v3 by c").unwrap();
        commit_task_worktree(&repo, &wt_c, &branch_c, "task c").unwrap();
        let (branch_d, wt_d) =
            ensure_task_worktree(&repo, Some("src-web"), "t-dddd", &wt_root).unwrap();
        std::fs::write(wt_d.join("src/web/app.js"), "v4 by d").unwrap();
        commit_task_worktree(&repo, &wt_d, &branch_d, "task d").unwrap();

        branch_merge(&repo, &branch_c, "merge task c").unwrap();
        let pre_d = branch_precheck(&repo, &branch_d);
        assert!(!pre_d.clean, "应检测到冲突");
        assert!(
            pre_d.conflicts.iter().any(|f| f.contains("src/web/app.js")),
            "conflicts: {:?}",
            pre_d.conflicts
        );
        let err = branch_merge(&repo, &branch_d, "").unwrap_err();
        assert!(err.contains("冲突"), "err: {err}");
        // 冲突拒绝后不应留下半合并状态
        assert!(is_clean(&repo), "主工作区应保持干净");

        // 删除分支：未合并时安全删除被拒绝，强制删除会连同 worktree 一起清掉
        let found = worktree_of(&repo, &branch_d).expect("应能找到分支的 worktree");
        assert!(found.exists(), "worktree 路径应存在：{}", found.display());
        assert_eq!(found.file_name(), wt_d.file_name());
        let err = delete_branch(&repo, &branch_d, false).unwrap_err();
        assert!(err.contains("强制删除"), "err: {err}");
        assert!(branch_exists(&repo, &branch_d));
        let msg = delete_branch(&repo, &branch_d, true).unwrap();
        assert!(msg.contains("已删除分支"), "msg: {msg}");
        assert!(!branch_exists(&repo, &branch_d));
        assert!(!wt_d.exists(), "worktree 目录应被移除");
        assert!(is_clean(&repo), "主工作区应保持干净");
        // 当前分支不能删
        assert!(delete_branch(&repo, "main", true).is_err());

        let _ = std::fs::remove_dir_all(&base);
    }

    // ---------- 脏文件 / 合并计划 / 冲突解决 辅助 ----------

    fn init_repo(name: &str) -> PathBuf {
        let base = std::env::temp_dir().join(format!("coloop-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let repo = base.join("repo");
        std::fs::create_dir_all(repo.join("docs")).unwrap();
        std::fs::write(repo.join("README.md"), "init\n").unwrap();
        std::fs::write(repo.join("docs/a.md"), "a1\n").unwrap();
        std::fs::write(repo.join("docs/b.md"), "l1\nl2\nl3\nl4\nl5\n").unwrap();
        std::fs::write(repo.join("notes.txt"), "n1\n").unwrap();
        g(&repo, &["init", "-q", "-b", "main"]);
        g(&repo, &["config", "user.email", "t@local"]);
        g(&repo, &["config", "user.name", "t"]);
        g(&repo, &["add", "-A"]);
        g(&repo, &["commit", "-q", "-m", "init"]);
        repo
    }

    fn branch_commit(repo: &Path, branch: &str, edits: &[(&str, &str)], msg: &str) {
        g(repo, &["checkout", "-q", "-b", branch]);
        for (p, c) in edits {
            if let Some(parent) = repo.join(p).parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(repo.join(p), c).unwrap();
        }
        g(repo, &["add", "-A"]);
        g(repo, &["commit", "-q", "-m", msg]);
        g(repo, &["checkout", "-q", "main"]);
    }

    fn head_of(dir: &Path, rev: &str) -> String {
        rev_parse(dir, rev).unwrap_or_default()
    }

    fn read_text(p: impl AsRef<Path>) -> String {
        std::fs::read_to_string(p)
            .unwrap()
            .replace("\r\n", "\n")
    }

    #[test]
    fn dirty_entries_parse_and_ephemeral() {
        let repo = init_repo("gitops-dirty");
        // 改名（暂存区）+ 未跟踪目录里的文件 + CoLoop 临时文件
        g(&repo, &["mv", "docs/b.md", "docs/c.md"]);
        std::fs::create_dir_all(repo.join("newdir/sub")).unwrap();
        std::fs::write(repo.join("newdir/sub/x.txt"), "x").unwrap();
        std::fs::create_dir_all(repo.join(".project-os")).unwrap();
        std::fs::write(repo.join(".project-os/knowledge.md"), "# 知识库").unwrap();
        std::fs::create_dir_all(repo.join(".project-os/skills/demo")).unwrap();
        std::fs::write(repo.join(".project-os/skills/demo/SKILL.md"), "demo").unwrap();

        let mut entries = dirty_entries(&repo);
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        assert_eq!(
            entries,
            vec![
                DirtyEntry { status: "R ".into(), path: "docs/c.md".into() },
                DirtyEntry { status: "??".into(), path: "newdir/sub/x.txt".into() },
            ]
        );
        assert_eq!(
            dirty_paths(&repo),
            vec!["docs/c.md".to_string(), "newdir/sub/x.txt".to_string()]
        );
        assert!(!is_clean(&repo));

        // 只有临时文件时视为干净
        g(&repo, &["reset", "--hard", "-q", "HEAD"]);
        let _ = std::fs::remove_dir_all(repo.join("newdir"));
        assert!(dirty_entries(&repo).is_empty(), "entries: {:?}", dirty_entries(&repo));
        assert!(dirty_paths(&repo).is_empty());
        assert!(is_clean(&repo));

        assert!(!is_ephemeral(".project-os/skills"));
        assert!(!is_ephemeral(".project-os/skills-evil/a.md"));
        assert!(!is_ephemeral(".project-os/integrations.json"));
        assert!(is_ephemeral(".project-os/skills/demo/SKILL.md"));
        assert!(is_ephemeral(".project-os\\skills\\demo\\SKILL.md"));

        // 清理 worktree 时一并移除临时文件，但保留 .project-os 其它文件
        std::fs::write(repo.join(".project-os/policy.json"), "{}").unwrap();
        assert!(purge_worktree_artifacts(&repo));
        assert!(!repo.join(".project-os/knowledge.md").exists());
        assert!(!repo.join(".project-os/skills").exists());
        assert!(repo.join(".project-os/policy.json").exists());

        let _ = std::fs::remove_dir_all(repo.parent().unwrap());
    }

    #[test]
    fn dirty_non_overlap_merge_and_overlap_commit() {
        let repo = init_repo("gitops-overlap");
        branch_commit(&repo, "feat", &[("docs/a.md", "a2\n")], "feat a");

        // 不重叠的本地改动：直接放行且保留
        std::fs::write(repo.join("notes.txt"), "n2 local\n").unwrap();
        let plan = merge_plan(&repo, "feat");
        assert_eq!(plan.branch, "feat");
        assert_eq!(plan.target, "main");
        assert_eq!(plan.ahead, 1);
        assert_eq!(plan.changed, vec!["docs/a.md".to_string()]);
        assert!(plan.dirty.iter().any(|e| e.path == "notes.txt"));
        assert!(plan.overlap.is_empty(), "overlap: {:?}", plan.overlap);
        assert!(plan.conflicts.is_empty());
        assert!(plan.conflict_message.is_empty());
        let m = branch_merge(&repo, "feat", "merge feat").unwrap();
        assert!(m.merged);
        assert_eq!(read_text(repo.join("docs/a.md")), "a2\n");
        assert_eq!(read_text(repo.join("notes.txt")), "n2 local\n");
        assert!(dirty_paths(&repo).contains(&"notes.txt".to_string()));

        // 重叠的本地改动：默认拒绝；提交重叠文件后放行，其他脏文件保持未提交
        let repo2 = init_repo("gitops-overlap2");
        branch_commit(&repo2, "feat", &[("docs/b.md", "l1\nl2\nl3\nl4\nl5-branch\n")], "feat b");
        std::fs::write(repo2.join("docs/b.md"), "l1-local\nl2\nl3\nl4\nl5\n").unwrap();
        std::fs::write(repo2.join("notes.txt"), "n2 local\n").unwrap();
        let before = head_of(&repo2, "main");
        let plan = merge_plan(&repo2, "feat");
        assert_eq!(plan.overlap, vec!["docs/b.md".to_string()]);
        assert!(plan.conflicts.is_empty());
        let err = branch_merge(&repo2, "feat", "merge feat").unwrap_err();
        assert!(err.contains("重叠") || err.contains("未提交改动"), "err: {err}");
        assert_eq!(head_of(&repo2, "main"), before, "被拒绝时不应改动主分支");
        assert!(!merge_head_exists(&repo2));
        assert!(!has_unmerged_conflicts(&repo2));

        let committed = commit_paths_as_user(&repo2, &plan.overlap, "保存本地改动").unwrap();
        assert_eq!(committed, vec!["docs/b.md".to_string()]);
        let last_files = git_run(&repo2, &["show", "--name-only", "--format=", "HEAD"]).unwrap();
        assert!(last_files.contains("docs/b.md"));
        assert!(!last_files.contains("notes.txt"));
        assert_eq!(dirty_paths(&repo2), vec!["notes.txt".to_string()]);
        assert_eq!(read_text(repo2.join("notes.txt")), "n2 local\n");

        let m = branch_merge(&repo2, "feat", "merge feat").unwrap();
        assert!(m.merged);
        assert_eq!(read_text(repo2.join("docs/b.md")), "l1-local\nl2\nl3\nl4\nl5-branch\n");
        assert_eq!(read_text(repo2.join("notes.txt")), "n2 local\n");
        assert_eq!(dirty_paths(&repo2), vec!["notes.txt".to_string()]);

        let _ = std::fs::remove_dir_all(repo.parent().unwrap());
        let _ = std::fs::remove_dir_all(repo2.parent().unwrap());
    }

    #[test]
    fn stash_merge_restore_and_conflict_keeps_entry() {
        // 恢复成功
        let repo = init_repo("gitops-stash-ok");
        branch_commit(&repo, "feat", &[("docs/a.md", "a2\n")], "feat a");
        std::fs::write(repo.join("notes.txt"), "n2 local\n").unwrap();
        std::fs::create_dir_all(repo.join("scratch")).unwrap();
        std::fs::write(repo.join("scratch/new.txt"), "new\n").unwrap();
        std::fs::create_dir_all(repo.join(".project-os")).unwrap();
        std::fs::write(repo.join(".project-os/knowledge.md"), "# kb\n").unwrap();

        let oid = stash_dirty(&repo, "coloop pre-merge feat").unwrap();
        assert!(locate_stash(&repo, &oid).is_some());
        assert!(dirty_entries(&repo).is_empty(), "entry: {:?}", dirty_entries(&repo));
        assert!(branch_merge(&repo, "feat", "merge feat").unwrap().merged);
        let out = restore_stash(&repo, &oid).unwrap();
        assert!(out.restored && !out.conflict);
        assert_eq!(read_text(repo.join("notes.txt")), "n2 local\n");
        assert!(repo.join("scratch/new.txt").exists());
        assert!(repo.join(".project-os/knowledge.md").exists());
        assert!(locate_stash(&repo, &oid).is_none());

        // 恢复冲突：stash 条目保留，工作区出现未解决路径
        let repo2 = init_repo("gitops-stash-conflict");
        branch_commit(&repo2, "feat", &[("docs/b.md", "b2 by branch\n")], "feat b");
        std::fs::write(repo2.join("docs/b.md"), "b1 local\n").unwrap();
        let oid2 = stash_dirty(&repo2, "coloop pre-merge feat").unwrap();
        let m = branch_merge(&repo2, "feat", "merge feat").unwrap();
        assert!(m.merged);
        assert_eq!(read_text(repo2.join("docs/b.md")), "b2 by branch\n");
        let out2 = restore_stash(&repo2, &oid2).unwrap();
        assert!(!out2.restored && out2.conflict);
        assert!(locate_stash(&repo2, &oid2).is_some(), "冲突时 stash 条目必须保留");
        assert!(has_unmerged_conflicts(&repo2));
        assert_eq!(unmerged_paths(&repo2), vec!["docs/b.md".to_string()]);

        let _ = std::fs::remove_dir_all(repo.parent().unwrap());
        let _ = std::fs::remove_dir_all(repo2.parent().unwrap());
    }

    #[test]
    fn worktree_conflict_resolve_and_abort() {
        let repo = init_repo("gitops-resolve");
        let branch = "task/docs/t-cccc";
        g(&repo, &["checkout", "-q", "-b", branch]);
        std::fs::write(repo.join("docs/a.md"), "a by task\n").unwrap();
        g(&repo, &["add", "-A"]);
        g(&repo, &["commit", "-q", "-m", "task change"]);
        g(&repo, &["checkout", "-q", "main"]);
        std::fs::write(repo.join("docs/a.md"), "a by main\n").unwrap();
        g(&repo, &["add", "-A"]);
        g(&repo, &["commit", "-q", "-m", "main change"]);

        let plan = merge_plan(&repo, branch);
        assert!(plan.conflicts.iter().any(|f| f.contains("docs/a.md")), "{:?}", plan.conflicts);
        assert!(!plan.conflict_message.is_empty());

        let wt_root = repo.parent().unwrap().join("wt");
        let (b, wt) = ensure_task_worktree(&repo, Some("docs"), "t-cccc", &wt_root).unwrap();
        assert_eq!(b, branch);
        let tip_before = head_of(&repo, branch);

        // 合并留下冲突
        let out = worktree_merge_main(&wt, "main");
        assert!(!out.merged);
        assert!(out.conflicts.iter().any(|f| f.contains("docs/a.md")), "{:?}", out.conflicts);
        assert!(merge_head_exists(&wt));
        // 未解决冲突时不能盲提交
        let err = commit_task_worktree(&repo, &wt, &b, "task c").unwrap_err();
        assert!(err.contains("未解决冲突"), "err: {err}");
        assert!(merge_head_exists(&wt));
        assert_eq!(head_of(&repo, branch), tip_before);

        // 放弃：回到合并前
        abort_worktree_merge(&wt).unwrap();
        assert!(!merge_head_exists(&wt));
        assert!(unmerged_paths(&wt).is_empty());
        assert!(is_clean(&wt));
        assert_eq!(head_of(&repo, branch), tip_before);

        // 再合并并解决：手动 add 后不提交，finalize 生成合并提交
        let out2 = worktree_merge_main(&wt, "main");
        assert!(!out2.merged && !out2.conflicts.is_empty());
        std::fs::write(wt.join("docs/a.md"), "a resolved\n").unwrap();
        g(&wt, &["add", "docs/a.md"]);
        assert!(unmerged_paths(&wt).is_empty());
        assert!(merge_head_exists(&wt));
        finalize_worktree_merge(&wt).unwrap();
        assert!(!merge_head_exists(&wt));
        assert!(is_clean(&wt));
        assert_ne!(head_of(&repo, branch), tip_before);
        assert!(branch_precheck(&repo, branch).clean);
        assert!(branch_merge(&repo, branch, "merge task c").unwrap().merged);
        assert_eq!(read_text(repo.join("docs/a.md")), "a resolved\n");

        // 临时解决 worktree 路径转义
        assert_eq!(escape_branch_name("feature/x:y"), "feature-x-y");
        assert!(resolve_worktree_path(&repo, "feature/x")
            .to_string_lossy()
            .replace('\\', "/")
            .ends_with("_resolve/feature-x"));

        let _ = std::fs::remove_dir_all(repo.parent().unwrap());
    }

    #[test]
    fn worktree_shares_node_modules_and_prunes_stale_dirs() {
        let repo = init_repo("gitops-nm");
        std::fs::write(repo.join("package.json"), "{\"name\":\"x\"}\n").unwrap();
        std::fs::write(repo.join("pnpm-lock.yaml"), "lockfileVersion: 1\n").unwrap();
        std::fs::write(repo.join(".gitignore"), "node_modules\n").unwrap();
        g(&repo, &["add", "-A"]);
        g(&repo, &["commit", "-q", "-m", "deps"]);
        std::fs::create_dir_all(repo.join("node_modules/vue")).unwrap();
        std::fs::write(repo.join("node_modules/vue/index.js"), "main dep").unwrap();

        let base = repo.parent().unwrap();
        let wt_root = isolation_root(&repo);
        let (branch_a, wt_a) =
            ensure_task_worktree(&repo, Some("docs"), "t-aaaa", &wt_root).unwrap();
        // 依赖清单一致：worktree 里的 node_modules 是指向主仓库的目录联接，不复制文件
        assert!(path_is_link(&wt_a.join("node_modules")), "应创建 node_modules 联接");
        assert_eq!(
            read_text(wt_a.join("node_modules/vue/index.js")),
            "main dep"
        );

        // 清理 worktree 时只删联接本身，主仓库依赖保持完整
        cleanup_task_worktree(&repo, &branch_a, &wt_a);
        assert!(!wt_a.exists());
        assert!(!branch_exists(&repo, &branch_a));
        assert_eq!(read_text(repo.join("node_modules/vue/index.js")), "main dep");

        // 第二个已登记 worktree：清理残留目录时不能误删
        let (_branch_b, wt_b) =
            ensure_task_worktree(&repo, Some("docs"), "t-bbbb", &wt_root).unwrap();
        // 依赖清单不一致（主工作区 package.json 改过）时不建联接
        std::fs::write(repo.join("package.json"), "{\"name\":\"changed\"}\n").unwrap();
        let (_branch_c, wt_c) =
            ensure_task_worktree(&repo, Some("docs"), "t-cccc", &wt_root).unwrap();
        assert!(
            !path_is_link(&wt_c.join("node_modules")),
            "依赖清单不一致时不应建联接"
        );
        // 残留目录：空壳、带联接的旧目录、只有联接的空目录
        let stale = wt_root.join("t-stale");
        std::fs::create_dir_all(stale.join("src-tauri/target")).unwrap();
        std::fs::write(stale.join("src-tauri/target/old.o"), "bin").unwrap();
        assert!(dir_link(&repo.join("node_modules"), &stale.join("node_modules")));
        let stale2 = wt_root.join("t-stale2");
        std::fs::create_dir_all(&stale2).unwrap();
        let running = wt_root.join("t-running");
        std::fs::create_dir_all(&running).unwrap();

        // 删不掉的目录里可再生的构建产物能单独清掉
        let target_dir = wt_b.join("src-tauri/target");
        std::fs::create_dir_all(&target_dir).unwrap();
        std::fs::write(target_dir.join("artifact.o"), "bin").unwrap();
        assert!(purge_worktree_artifacts(&wt_b));
        assert!(!target_dir.exists());
        assert!(wt_b.join("docs/b.md").exists());
        assert!(!wt_b.join("node_modules").exists());
        assert_eq!(read_text(repo.join("node_modules/vue/index.js")), "main dep");

        let keep = vec!["t-running".to_string()];
        let notes = prune_stale_worktrees(&repo, &keep);
        assert!(notes.iter().any(|n| n.contains("t-stale")), "notes: {notes:?}");
        assert!(!stale.exists(), "残留目录应被清理");
        assert!(!stale2.exists(), "空残留目录应被清理");
        assert!(running.exists(), "keep_ids 里的执行中目录不能删");
        assert!(wt_b.exists(), "已登记的 worktree 不能删");
        assert_eq!(read_text(repo.join("node_modules/vue/index.js")), "main dep");

        let _ = prune_stale_worktrees(&repo, &[]);
        assert!(!running.exists());
        let _ = std::fs::remove_dir_all(base);
    }
}
