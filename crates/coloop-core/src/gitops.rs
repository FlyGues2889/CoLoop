//! Git 操作：任务分支 worktree、冲突预检、合并与清理。
//!
//! 全部走原生 `git`（探针结论：worktrunk 不能作库依赖）。
//! 分支命名 `task/<板块 id>/<任务 id>`，与项目地图的板块 id 对齐。

use crate::project::{clean_root, detect_main, git_exe, hidden_command, path_string};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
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
/// 已有且仍挂在目标任务分支上则复用；worktree 已清理或分支已删除时自动重建。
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
    let wt_s = path_string(&wt);
    if let Some(p) = wt.parent() {
        std::fs::create_dir_all(p).map_err(|e| format!("创建 worktree 目录失败：{e}"))?;
    }
    let branch_exists = rev_parse(&root, &format!("refs/heads/{branch}")).is_some();
    if wt.join(".git").exists() {
        // 只有目录确实挂在目标任务分支上才复用；分支被清理或 worktree 已摘离（终态清理残留）时重建
        let on_branch = git_run(&wt, &["rev-parse", "--abbrev-ref", "HEAD"])
            .map(|s| s.trim() == branch)
            .unwrap_or(false);
        if branch_exists && on_branch {
            let _ = link_shared_node_modules(&root, &wt);
            return Ok((branch, wt));
        }
        let _ = remove_dir_link(&wt.join("node_modules"));
        let _ = git_run(&root, &["worktree", "unlock", &wt_s]);
        let _ = git_run(&root, &["worktree", "remove", "--force", "--force", &wt_s]);
        let _ = git_run(&root, &["worktree", "prune"]);
        if wt.exists() {
            let _ = purge_worktree_artifacts(&wt);
            let _ = std::fs::remove_dir_all(&wt);
        }
    } else if wt.exists() {
        // 非 worktree 的残留目录（如只剩构建产物）：清掉后重建
        let _ = remove_dir_link(&wt.join("node_modules"));
        let _ = purge_worktree_artifacts(&wt);
        let _ = std::fs::remove_dir_all(&wt);
        let _ = git_run(&root, &["worktree", "prune"]);
    } else {
        let _ = git_run(&root, &["worktree", "prune"]);
    }
    if wt.exists() {
        return Err(format!("重建任务 worktree 失败：目录未能清理（{}）", wt.display()));
    }
    // 目标分支若还挂在其它残留 worktree 上，先移除旧 worktree，避免 worktree add 失败
    if branch_exists {
        if let Some(old) = worktree_of(&root, &branch) {
            if clean_root(&old) != clean_root(&wt) {
                let old_s = path_string(&old);
                let _ = remove_dir_link(&old.join("node_modules"));
                let _ = git_run(&root, &["worktree", "unlock", &old_s]);
                let _ = git_run(&root, &["worktree", "remove", "--force", "--force", &old_s]);
                let _ = git_run(&root, &["worktree", "prune"]);
                if old.exists() {
                    let _ = purge_worktree_artifacts(&old);
                    let _ = std::fs::remove_dir_all(&old);
                }
            }
        }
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
pub const EPHEMERAL_PATHS: &[&str] = &[".project-os/knowledge.md", ".project-os/contract.md"];
/// 临时目录前缀：匹配前缀下的所有文件（复制的 Skill）
pub const EPHEMERAL_PREFIXES: &[&str] = &[".project-os/skills/"];

pub fn is_ephemeral(path: &str) -> bool {
    let n = norm_path(path).to_lowercase();
    EPHEMERAL_PATHS.iter().any(|e| n == *e)
        || EPHEMERAL_PREFIXES.iter().any(|p| n.starts_with(p))
}

/// 把 worktree 里除 CoLoop 临时文件外的改动全部暂存。
/// 不能把临时文件写成 `:(exclude)` pathspec 传给 `git add`：git 2.55 会把命中 .gitignore
/// 的 exclude 路径也当作「显式添加被忽略文件」报错，导致整个提交失败。
/// 因此先 `add -A .`（被忽略的文件本来就不会进暂存区），再把临时文件撤出暂存区。
fn stage_worktree_changes(wt: &Path) -> Result<(), String> {
    let wt = clean_root(wt);
    git_run(&wt, &["add", "-A", "--", "."])?;
    for p in EPHEMERAL_PATHS
        .iter()
        .copied()
        .chain(EPHEMERAL_PREFIXES.iter().copied())
    {
        // 未跟踪且未暂存的路径 reset 是空操作，不会报错
        let _ = git_run(&wt, &["reset", "-q", "--", p]);
    }
    Ok(())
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
        stage_worktree_changes(&wt)?;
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
    stage_worktree_changes(&wt)?;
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
    // 分支挂载的 worktree 里还有未提交改动时拒绝合并：后续清理会强制移除 worktree，
    // 不拦下来这些改动就会被静默丢弃（尤其是分支领先 0 个提交时会被当作「已合并」）。
    if let Some(wt) = worktree_of(&root, branch).filter(|p| p.is_dir()) {
        if has_unmerged_conflicts(&wt) {
            let un = unmerged_paths(&wt);
            return Err(format!(
                "分支 {branch} 的 worktree 仍有未解决冲突，未合并：{}",
                if un.is_empty() {
                    "请先解决冲突并提交".to_string()
                } else {
                    un.join("、")
                }
            ));
        }
        let pending = dirty_entries(&wt);
        if !pending.is_empty() {
            let mut names: Vec<String> =
                pending.iter().take(5).map(|e| e.path.clone()).collect();
            if pending.len() > names.len() {
                names.push(format!("等 {} 个文件", pending.len()));
            }
            return Err(format!(
                "分支 {branch} 的 worktree 仍有未提交改动，未合并：{}；请先提交改动再合并",
                names.join("、")
            ));
        }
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
        // 兜底：worktree 里还有未提交改动或未解决冲突时绝不强制移除，也不删分支
        if wt.is_dir() {
            if has_unmerged_conflicts(wt) {
                return format!(
                    "未能清理 worktree {}：仍有未解决冲突，已保留 worktree 与分支 {branch}",
                    wt.display()
                );
            }
            let pending = dirty_entries(wt);
            if !pending.is_empty() {
                let mut names: Vec<String> =
                    pending.iter().take(5).map(|e| e.path.clone()).collect();
                if pending.len() > names.len() {
                    names.push(format!("等 {} 个文件", pending.len()));
                }
                return format!(
                    "未能清理 worktree {}：仍有未提交改动（{}），已保留 worktree 与分支 {branch}",
                    wt.display(),
                    names.join("、")
                );
            }
        }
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

fn ensure_git_repo(root: &Path) -> Result<(), String> {
    if is_git_repo(root) {
        Ok(())
    } else {
        Err("当前项目不是 Git 仓库".to_string())
    }
}

fn validate_repo_paths(paths: &[String]) -> Result<(), String> {
    if paths.is_empty() {
        return Err("未指定文件路径".to_string());
    }
    for raw in paths {
        let p = raw.trim();
        if p.is_empty() {
            return Err("文件路径为空".to_string());
        }
        let path = Path::new(p);
        let bad = path.is_absolute()
            || path.components().any(|c| {
                matches!(
                    c,
                    std::path::Component::ParentDir
                        | std::path::Component::RootDir
                        | std::path::Component::Prefix(_)
                )
            });
        if bad {
            return Err(format!("非法文件路径：{p}"));
        }
    }
    Ok(())
}

fn validate_ref_name(root: &Path, category: &str, name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("名称不能为空".to_string());
    }
    if name.starts_with('-') || name.chars().any(|c| c.is_whitespace()) {
        return Err(format!("无效的名称：{name}"));
    }
    let full = format!("refs/{category}/{name}");
    if git_run(root, &["check-ref-format", &full]).is_err() {
        return Err(format!("无效的名称：{name}"));
    }
    Ok(())
}

fn short_oid(oid: &str) -> String {
    oid.chars().take(8).collect()
}

fn git_commit_cmd(root: &Path, args: &[&str]) -> Result<String, String> {
    let has_name = git_run(root, &["config", "--get", "user.name"])
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let has_email = git_run(root, &["config", "--get", "user.email"])
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if has_name && has_email {
        return git_run(root, args);
    }
    let mut full: Vec<&str> = vec!["-c", "user.name=CoLoop", "-c", "user.email=coloop@local"];
    full.extend_from_slice(args);
    git_run(root, &full)
}

fn resolve_commit(root: &Path, hash: &str) -> Result<String, String> {
    let h = hash.trim();
    if h.is_empty() {
        return Err("请指定提交".to_string());
    }
    if h.starts_with('-') || h.chars().any(|c| c.is_whitespace()) {
        return Err(format!("无效的提交：{h}"));
    }
    rev_parse(root, &format!("{h}^{{commit}}"))
        .ok_or_else(|| format!("提交不存在：{h}"))
}

fn rev_list_count(root: &Path, range: &str) -> Option<u64> {
    git_run(root, &["rev-list", "--count", range])
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
}

fn worktree_map(root: &Path) -> HashMap<String, String> {
    let out = git_run(root, &["worktree", "list", "--porcelain"]).unwrap_or_default();
    let mut map = HashMap::new();
    let mut cur = String::new();
    for line in out.lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            cur = p.trim().to_string();
        } else if let Some(b) = line.strip_prefix("branch ") {
            let name = b.trim().trim_start_matches("refs/heads/").to_string();
            if !name.is_empty() && !cur.is_empty() {
                map.insert(name, cur.clone());
            }
        } else if line.trim().is_empty() {
            cur.clear();
        }
    }
    map
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct FileChangeInfo {
    pub path: String,
    #[serde(default)]
    pub old_path: String,
    pub status: String,
    #[serde(default)]
    pub additions: Option<u64>,
    #[serde(default)]
    pub deletions: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GitRefInfo {
    pub kind: String,
    pub name: String,
    pub full_name: String,
    pub hash: String,
    pub current: bool,
    #[serde(default)]
    pub ahead: Option<u64>,
    #[serde(default)]
    pub behind: Option<u64>,
    pub ahead_base: String,
    pub upstream: String,
    pub subject: String,
    pub time: i64,
    pub author: String,
    pub worktree: String,
    #[serde(default)]
    pub changed: Option<u32>,
    #[serde(default)]
    pub files: Vec<FileChangeInfo>,
}

fn parse_name_status_z(out: &str) -> Vec<FileChangeInfo> {
    let records: Vec<&str> = out.split('\0').collect();
    let mut files = Vec::new();
    let mut i = 0;
    while i < records.len() {
        let status = records[i].trim();
        i += 1;
        if status.is_empty() {
            continue;
        }
        let letter = status.chars().next().unwrap_or('M').to_string();
        let (path, old_path) = if status.starts_with('R') || status.starts_with('C') {
            if i + 1 >= records.len() {
                break;
            }
            let old = norm_path(records[i]);
            let new = norm_path(records[i + 1]);
            i += 2;
            (new, old)
        } else {
            if i >= records.len() {
                break;
            }
            let p = norm_path(records[i]);
            i += 1;
            (p, String::new())
        };
        if path.is_empty() {
            continue;
        }
        files.push(FileChangeInfo {
            path,
            old_path,
            status: letter,
            additions: None,
            deletions: None,
        });
    }
    files
}

fn parse_numstat_z(out: &str) -> HashMap<String, (Option<u64>, Option<u64>)> {
    let records: Vec<&str> = out.split('\0').collect();
    let mut map = HashMap::new();
    let mut i = 0;
    while i < records.len() {
        let rec = records[i];
        i += 1;
        if rec.is_empty() {
            continue;
        }
        let mut parts = rec.splitn(3, '\t');
        let (Some(adds), Some(dels)) = (parts.next(), parts.next()) else {
            continue;
        };
        let raw_path = parts.next().unwrap_or("");
        let path = if raw_path.is_empty() {
            if i + 1 >= records.len() {
                break;
            }
            let new_path = records[i + 1];
            i += 2;
            norm_path(new_path)
        } else {
            norm_path(raw_path)
        };
        if path.is_empty() {
            continue;
        }
        let additions = if adds == "-" {
            None
        } else {
            adds.parse::<u64>().ok()
        };
        let deletions = if dels == "-" {
            None
        } else {
            dels.parse::<u64>().ok()
        };
        map.insert(path_key(&path), (additions, deletions));
    }
    map
}

fn apply_file_stats(
    files: &mut [FileChangeInfo],
    stats: &HashMap<String, (Option<u64>, Option<u64>)>,
) {
    for f in files.iter_mut() {
        if let Some((a, d)) = stats.get(&path_key(&f.path)) {
            f.additions = *a;
            f.deletions = *d;
        }
    }
}

fn diff_name_status(root: &Path, spec: &[&str]) -> Vec<FileChangeInfo> {
    let mut args = vec!["diff", "--name-status", "-z", "--find-renames"];
    args.extend_from_slice(spec);
    parse_name_status_z(&git_run(root, &args).unwrap_or_default())
}

fn diff_numstat(root: &Path, spec: &[&str]) -> HashMap<String, (Option<u64>, Option<u64>)> {
    let mut args = vec!["diff", "--numstat", "-z", "--find-renames"];
    args.extend_from_slice(spec);
    parse_numstat_z(&git_run(root, &args).unwrap_or_default())
}

fn commit_file_changes(
    root: &Path,
    parent: Option<&str>,
    oid: &str,
) -> (Vec<FileChangeInfo>, HashMap<String, (Option<u64>, Option<u64>)>) {
    if let Some(p) = parent {
        let files = diff_name_status(root, &[p, oid]);
        let stats = diff_numstat(root, &[p, oid]);
        (files, stats)
    } else {
        let ns_args = [
            "diff-tree",
            "--no-commit-id",
            "--root",
            "-r",
            "--name-status",
            "-z",
            oid,
        ];
        let files = parse_name_status_z(&git_run(root, &ns_args).unwrap_or_default());
        let num_args = [
            "diff-tree",
            "--no-commit-id",
            "--root",
            "-r",
            "--numstat",
            "-z",
            oid,
        ];
        let stats = parse_numstat_z(&git_run(root, &num_args).unwrap_or_default());
        (files, stats)
    }
}

pub fn repo_refs(root: &Path) -> Result<Vec<GitRefInfo>, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let cur = current_branch(&root);
    let main = detect_main(&root, &cur);
    let worktrees = worktree_map(&root);
    let format = "%(refname)%1f%(objectname)%1f%(*objectname)%1f%(subject)%1f%(*subject)%1f%(authorname)%1f%(authordate:unix)%1f%(upstream:short)";
    let out = git_run(
        &root,
        &[
            "for-each-ref",
            &format!("--format={format}"),
            "refs/heads",
            "refs/remotes",
            "refs/tags",
        ],
    )?;
    let mut refs = Vec::new();
    for line in out.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('\u{1f}').collect();
        if fields.len() < 8 {
            continue;
        }
        let full = fields[0].trim();
        let kind = if full.starts_with("refs/heads/") {
            "branch"
        } else if full.starts_with("refs/remotes/") {
            "remote"
        } else if full.starts_with("refs/tags/") {
            "tag"
        } else {
            continue;
        };
        let name = match kind {
            "branch" => full.trim_start_matches("refs/heads/").to_string(),
            "remote" => full.trim_start_matches("refs/remotes/").to_string(),
            _ => full.trim_start_matches("refs/tags/").to_string(),
        };
        if kind == "remote" && name.ends_with("/HEAD") {
            continue;
        }
        let object = fields[1].trim();
        let peeled = fields[2].trim();
        let hash = if !peeled.is_empty() && kind == "tag" {
            peeled.to_string()
        } else {
            object.to_string()
        };
        let subject = if !fields[4].trim().is_empty() && kind == "tag" {
            fields[4].trim().to_string()
        } else {
            fields[3].trim().to_string()
        };
        let author = fields[5].trim().to_string();
        let time = fields[6].trim().parse::<i64>().unwrap_or(0);
        let upstream = if kind == "branch" {
            fields[7].trim().to_string()
        } else {
            String::new()
        };
        let mut info = GitRefInfo {
            kind: kind.to_string(),
            name: name.clone(),
            full_name: full.to_string(),
            hash,
            current: kind == "branch" && name == cur,
            ahead: None,
            behind: None,
            ahead_base: main.clone(),
            upstream: upstream.clone(),
            subject,
            time,
            author,
            worktree: String::new(),
            changed: None,
            files: vec![],
        };
        if kind == "branch" {
            let ahead = if name == main {
                0
            } else {
                rev_list_count(&root, &format!("{main}..{name}")).unwrap_or(0)
            };
            info.ahead = Some(ahead);
            info.behind = if upstream.is_empty() {
                None
            } else if rev_parse(&root, &format!("{upstream}^{{commit}}")).is_some() {
                rev_list_count(&root, &format!("refs/heads/{name}..{upstream}"))
            } else {
                None
            };
            info.worktree = worktrees.get(&name).cloned().unwrap_or_default();
            let mut files = if name == main {
                vec![]
            } else {
                let range = format!("{main}...{name}");
                let mut f = diff_name_status(&root, &[&range]);
                let stats = diff_numstat(&root, &[&range]);
                apply_file_stats(&mut f, &stats);
                f
            };
            files.retain(|f| !is_ephemeral(&f.path));
            info.changed = Some(files.len() as u32);
            info.files = files;
        }
        refs.push(info);
    }
    Ok(refs)
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RepoChangeInfo {
    pub path: String,
    #[serde(default)]
    pub old_path: String,
    pub status: String,
    pub staged: bool,
    pub untracked: bool,
    #[serde(default)]
    pub additions: Option<u64>,
    #[serde(default)]
    pub deletions: Option<u64>,
    #[serde(default)]
    pub sector: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StashInfo {
    #[serde(rename = "ref")]
    pub ref_name: String,
    #[serde(default)]
    pub hash: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub time: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RepoState {
    pub current: String,
    pub detached: bool,
    pub head: String,
    pub merging: bool,
    pub rebasing: bool,
    pub cherry_picking: bool,
    pub changes: Vec<RepoChangeInfo>,
    pub dirty_total: u64,
    pub dirty_capped: bool,
    pub stashes: Vec<StashInfo>,
}

#[derive(Debug, Clone)]
struct StatusEntry {
    x: char,
    y: char,
    path: String,
    old_path: String,
}

fn parse_status_detailed(out: &str) -> Vec<StatusEntry> {
    let records: Vec<&str> = out.split('\0').collect();
    let mut entries = Vec::new();
    let mut i = 0;
    while i < records.len() {
        let rec = records[i];
        i += 1;
        if rec.len() < 4 {
            continue;
        }
        let bytes = rec.as_bytes();
        let x = bytes[0] as char;
        let y = bytes[1] as char;
        let path = norm_path(&rec[3..]);
        let mut old_path = String::new();
        if matches!(x, 'R' | 'C') || matches!(y, 'R' | 'C') {
            if i < records.len() {
                old_path = norm_path(records[i]);
                i += 1;
            }
        }
        if path.is_empty() || is_ephemeral(&path) {
            continue;
        }
        entries.push(StatusEntry {
            x,
            y,
            path,
            old_path,
        });
    }
    entries
}

fn stash_list(root: &Path) -> Vec<StashInfo> {
    let out = git_run(root, &["stash", "list", "--format=%gd%x1f%H%x1f%at%x1f%gs"])
        .unwrap_or_default();
    let mut list = Vec::new();
    for line in out.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.splitn(4, '\u{1f}').collect();
        if fields.len() < 2 {
            continue;
        }
        list.push(StashInfo {
            ref_name: fields[0].trim().to_string(),
            hash: fields[1].trim().to_string(),
            time: fields.get(2).and_then(|s| s.trim().parse::<i64>().ok()).unwrap_or(0),
            message: fields.get(3).map(|s| s.trim().to_string()).unwrap_or_default(),
        });
    }
    list
}

fn git_path(root: &Path, name: &str) -> Option<PathBuf> {
    let out = git_run(root, &["rev-parse", "--git-path", name]).ok()?;
    let p = PathBuf::from(out.trim());
    Some(if p.is_absolute() { p } else { root.join(p) })
}

pub fn repo_state(root: &Path) -> Result<RepoState, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let status_out = git_run(&root, &["status", "--porcelain=v1", "-z", "-uall"])?;
    let entries = parse_status_detailed(&status_out);
    let staged_stats = diff_numstat(&root, &["--cached"]);
    let unstaged_stats = diff_numstat(&root, &[]);
    let mut changes = Vec::new();
    for e in entries {
        if e.x == '?' && e.y == '?' {
            changes.push(RepoChangeInfo {
                path: e.path,
                old_path: String::new(),
                status: "??".to_string(),
                staged: false,
                untracked: true,
                additions: None,
                deletions: None,
                sector: String::new(),
            });
            continue;
        }
        if e.x != ' ' && e.x != '?' {
            let (additions, deletions) = staged_stats
                .get(&path_key(&e.path))
                .copied()
                .unwrap_or((None, None));
            changes.push(RepoChangeInfo {
                path: e.path.clone(),
                old_path: e.old_path.clone(),
                status: e.x.to_string(),
                staged: true,
                untracked: false,
                additions,
                deletions,
                sector: String::new(),
            });
        }
        if e.y != ' ' && e.y != '?' {
            let (additions, deletions) = unstaged_stats
                .get(&path_key(&e.path))
                .copied()
                .unwrap_or((None, None));
            changes.push(RepoChangeInfo {
                path: e.path,
                old_path: e.old_path,
                status: e.y.to_string(),
                staged: false,
                untracked: false,
                additions,
                deletions,
                sector: String::new(),
            });
        }
    }
    let symbolic = git_run(&root, &["symbolic-ref", "--short", "-q", "HEAD"])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let head = rev_parse(&root, "HEAD").unwrap_or_default();
    let detached = symbolic.is_none() && !head.is_empty();
    let rebasing = git_path(&root, "rebase-merge")
        .map(|p| p.exists())
        .unwrap_or(false)
        || git_path(&root, "rebase-apply")
            .map(|p| p.exists())
            .unwrap_or(false);
    let dirty_total = changes.len() as u64;
    Ok(RepoState {
        current: symbolic.unwrap_or_default(),
        detached,
        head,
        merging: merge_head_exists(&root),
        rebasing,
        cherry_picking: rev_parse(&root, "CHERRY_PICK_HEAD").is_some(),
        changes,
        dirty_total,
        dirty_capped: false,
        stashes: stash_list(&root),
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CommitGraphCommit {
    pub hash: String,
    pub parents: Vec<String>,
    pub refs: Vec<String>,
    pub author: String,
    pub email: String,
    pub time: i64,
    pub subject: String,
    pub message: String,
}

fn parse_decorations(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for piece in raw.split(',') {
        let mut item = piece.trim();
        if item.is_empty() {
            continue;
        }
        if let Some((_, right)) = item.split_once(" -> ") {
            item = right.trim();
        }
        if item == "HEAD" {
            continue;
        }
        if let Some(rest) = item.strip_prefix("tag: ") {
            item = rest.trim();
        }
        if let Some(rest) = item.strip_prefix("refs/heads/") {
            item = rest;
        }
        if item.is_empty() || out.iter().any(|x| x == item) {
            continue;
        }
        out.push(item.to_string());
    }
    out
}

pub fn commit_graph(
    root: &Path,
    rev_range: &str,
    limit: usize,
) -> Result<Vec<CommitGraphCommit>, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let rev = rev_range.trim();
    let rev = if rev.is_empty() { "HEAD" } else { rev };
    let limit = limit.clamp(1, 500);
    if rev == "HEAD" && rev_parse(&root, "HEAD").is_none() {
        return Ok(vec![]);
    }
    let count = format!("-n{limit}");
    let format = "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%s%x1f%D%x1f%B%x1e";
    let out = git_run(
        &root,
        &[
            "log",
            "--topo-order",
            "--decorate=short",
            &count,
            format,
            rev,
        ],
    )
    .map_err(|e| format!("读取提交历史失败：{e}"))?;
    let mut commits = Vec::new();
    for chunk in out.split('\u{1e}') {
        let rec = chunk.trim_start_matches(['\r', '\n']).trim_end_matches(['\r', '\n']);
        if rec.is_empty() {
            continue;
        }
        let fields: Vec<&str> = rec.splitn(8, '\u{1f}').collect();
        if fields.len() < 8 {
            continue;
        }
        let parents: Vec<String> = fields[1]
            .split_whitespace()
            .map(|s| s.to_string())
            .collect();
        commits.push(CommitGraphCommit {
            hash: fields[0].trim().to_string(),
            parents,
            refs: parse_decorations(fields[6]),
            author: fields[2].to_string(),
            email: fields[3].to_string(),
            time: fields[4].trim().parse::<i64>().unwrap_or(0),
            subject: fields[5].to_string(),
            message: fields[7].trim_end_matches(['\r', '\n']).to_string(),
        });
    }
    Ok(commits)
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CommitDetail {
    pub hash: String,
    pub subject: String,
    pub message: String,
    pub author: String,
    pub email: String,
    pub time: i64,
    pub parents: Vec<String>,
    pub files: Vec<FileChangeInfo>,
    pub file: String,
    pub diff: String,
    pub additions: u64,
    pub deletions: u64,
}

pub fn commit_detail(
    root: &Path,
    hash: &str,
    file: Option<&str>,
) -> Result<CommitDetail, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let oid = resolve_commit(&root, hash)?;
    let meta = git_run(
        &root,
        &[
            "show",
            "-s",
            "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%s%x1f%B",
            &oid,
        ],
    )?;
    let fields: Vec<&str> = meta.splitn(7, '\u{1f}').collect();
    if fields.len() < 7 {
        return Err(format!("无法读取提交信息：{hash}"));
    }
    let parents: Vec<String> = fields[1]
        .split_whitespace()
        .map(|s| s.to_string())
        .collect();
    let parent = parents.first().map(|s| s.as_str());
    let (mut files, stats) = commit_file_changes(&root, parent, &oid);
    apply_file_stats(&mut files, &stats);
    let additions: u64 = files.iter().map(|f| f.additions.unwrap_or(0)).sum();
    let deletions: u64 = files.iter().map(|f| f.deletions.unwrap_or(0)).sum();
    let selected_file = file.map(|s| s.trim()).filter(|s| !s.is_empty());
    if let Some(f) = selected_file {
        validate_repo_paths(&[f.to_string()])?;
    }
    let mut diff_args: Vec<&str> = if let Some(p) = parent {
        vec!["diff", "--no-color", "--patch", "--find-renames", p, &oid]
    } else {
        vec![
            "diff-tree",
            "--no-commit-id",
            "--root",
            "-r",
            "-p",
            "--no-color",
            "--find-renames",
            &oid,
        ]
    };
    if let Some(f) = selected_file {
        diff_args.push("--");
        diff_args.push(f);
    }
    let diff = git_run(&root, &diff_args).unwrap_or_default();
    Ok(CommitDetail {
        hash: oid,
        subject: fields[5].to_string(),
        message: fields[6].trim_end_matches(['\r', '\n']).to_string(),
        author: fields[2].to_string(),
        email: fields[3].to_string(),
        time: fields[4].trim().parse::<i64>().unwrap_or(0),
        parents,
        files,
        file: selected_file.unwrap_or("").to_string(),
        diff,
        additions,
        deletions,
    })
}

fn synth_untracked_diff(root: &Path, rel: &str) -> String {
    let full = root.join(rel);
    let Ok(bytes) = std::fs::read(&full) else {
        return String::new();
    };
    if bytes.contains(&0) {
        return format!("Binary file {rel} not shown\n");
    }
    let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
    let lines: Vec<&str> = if text.is_empty() {
        vec![]
    } else {
        text.strip_suffix('\n').unwrap_or(&text).split('\n').collect()
    };
    let mut out = format!(
        "diff --git a/{rel} b/{rel}\nnew file mode 100644\n--- /dev/null\n+++ b/{rel}\n"
    );
    if !lines.is_empty() {
        out.push_str(&format!("@@ -0,0 +1,{} @@\n", lines.len()));
        for line in lines {
            out.push('+');
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// 任务分支相对主分支合并基准的 diff（只读，供协作契约联合验收；不含注入文件，超长截断）
pub fn branch_diff(root: &Path, branch: &str, max_chars: usize) -> String {
    let main = detect_main(root, &current_branch(root));
    let Ok(raw) = git_run(
        root,
        &[
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--unified=2",
            &format!("{main}...{branch}"),
        ],
    ) else {
        return String::new();
    };
    let mut kept = String::new();
    for line in raw.lines() {
        if line.starts_with("diff --git ") {
            let p = line.split_once(" b/").map(|(_, b)| b).unwrap_or("");
            if p.starts_with(".project-os/") {
                continue;
            }
        }
        kept.push_str(line);
        kept.push('\n');
    }
    if kept.chars().count() > max_chars {
        let head: String = kept.chars().take(max_chars).collect();
        format!("{head}\n…（diff 已截断）")
    } else {
        kept
    }
}

pub fn file_diff(root: &Path, path: &str, staged: bool) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let p = path.trim();
    validate_repo_paths(&[p.to_string()])?;
    let mut args: Vec<&str> = vec!["diff", "--no-color", "--patch"];
    if staged {
        args.push("--cached");
    }
    args.push("--");
    args.push(p);
    let diff = git_run(&root, &args).unwrap_or_default();
    if diff.is_empty() && !staged {
        let tracked = git_run(&root, &["ls-files", "--error-unmatch", "--", p]).is_ok();
        if !tracked && root.join(p).is_file() {
            return Ok(synth_untracked_diff(&root, p));
        }
    }
    Ok(diff)
}

pub fn stage_paths(root: &Path, paths: &[String]) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    validate_repo_paths(paths)?;
    let mut args: Vec<&str> = vec!["add", "-A", "--"];
    args.extend(paths.iter().map(|s| s.trim()));
    git_run(&root, &args).map_err(|e| format!("暂存失败：{e}"))?;
    Ok(format!("已暂存 {} 个文件", paths.len()))
}

pub fn unstage_paths(root: &Path, paths: &[String]) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    validate_repo_paths(paths)?;
    let mut args: Vec<&str> = if rev_parse(&root, "HEAD").is_some() {
        vec!["reset", "-q", "HEAD", "--"]
    } else {
        vec!["rm", "--cached", "-r", "-q", "--"]
    };
    args.extend(paths.iter().map(|s| s.trim()));
    git_run(&root, &args).map_err(|e| format!("取消暂存失败：{e}"))?;
    Ok(format!("已取消暂存 {} 个文件", paths.len()))
}

pub fn discard_paths(root: &Path, paths: &[String]) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    validate_repo_paths(paths)?;
    let mut restored = 0usize;
    let mut removed = 0usize;
    for raw in paths {
        let p = raw.trim();
        let tracked = git_run(&root, &["ls-files", "--error-unmatch", "--", p]).is_ok();
        if tracked {
            git_run(&root, &["restore", "--worktree", "--", p])
                .map_err(|e| format!("丢弃 {p} 的改动失败：{e}"))?;
            restored += 1;
        } else {
            let full = root.join(p);
            if full.is_dir() {
                return Err(format!("只能丢弃文件改动：{p}"));
            }
            if full.exists() {
                std::fs::remove_file(&full)
                    .map_err(|e| format!("删除未跟踪文件失败（{p}）：{e}"))?;
                removed += 1;
            }
        }
    }
    if restored > 0 && removed > 0 {
        Ok(format!("已丢弃 {restored} 个文件的改动，删除 {removed} 个未跟踪文件"))
    } else if removed > 0 {
        Ok(format!("已删除 {removed} 个未跟踪文件"))
    } else {
        Ok(format!("已丢弃 {restored} 个文件的改动"))
    }
}

pub fn commit_staged(root: &Path, message: &str) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let msg = message.trim();
    if msg.is_empty() {
        return Err("请填写提交信息".to_string());
    }
    let status_out = git_run(&root, &["status", "--porcelain=v1", "-z", "-uall"])?;
    let staged = parse_status_detailed(&status_out)
        .into_iter()
        .filter(|e| e.x != ' ' && e.x != '?')
        .count();
    if staged == 0 {
        return Err("没有暂存的改动可提交".to_string());
    }
    git_commit_cmd(&root, &["commit", "-m", msg, "--quiet"])
        .map_err(|e| format!("提交失败：{e}"))?;
    let hash = rev_parse(&root, "HEAD").map(|h| short_oid(&h)).unwrap_or_default();
    let first = msg.lines().next().unwrap_or("").trim();
    Ok(format!("已提交 {hash}：{first}"))
}

pub fn stash_push(root: &Path, message: Option<&str>) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    if dirty_entries(&root).is_empty() {
        return Err("工作区没有可暂存的改动".to_string());
    }
    let msg = message.map(|s| s.trim()).filter(|s| !s.is_empty());
    let msg = match msg {
        Some(m) => m.to_string(),
        None => format!(
            "coloop: 暂存工作区改动 {}",
            chrono::Local::now().format("%Y-%m-%d %H:%M")
        ),
    };
    let oid = stash_dirty(&root, &msg)?;
    Ok(format!("已暂存到 Stash（{}）", short_oid(&oid)))
}

fn validate_stash_ref(stash_ref: Option<&str>) -> Result<String, String> {
    let s = stash_ref.map(|x| x.trim()).unwrap_or("");
    if s.is_empty() {
        return Ok("stash@{0}".to_string());
    }
    let inner = s
        .strip_prefix("stash@{")
        .and_then(|x| x.strip_suffix('}'))
        .ok_or_else(|| format!("无效的 Stash 引用：{s}"))?;
    if inner.is_empty() || !inner.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("无效的 Stash 引用：{s}"));
    }
    Ok(s.to_string())
}

pub fn stash_pop(root: &Path, stash_ref: Option<&str>) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let r = validate_stash_ref(stash_ref)?;
    match git_run(&root, &["stash", "pop", &r]) {
        Ok(_) => Ok(format!("已恢复 {r}")),
        Err(e) => {
            if has_unmerged_conflicts(&root) {
                let un = unmerged_paths(&root);
                Err(format!(
                    "恢复 {r} 发生冲突，请在工作区解决：{}",
                    if un.is_empty() {
                        "存在未解决冲突".to_string()
                    } else {
                        un.join("、")
                    }
                ))
            } else {
                Err(format!("恢复 Stash 失败：{e}"))
            }
        }
    }
}

pub fn stash_drop(root: &Path, stash_ref: Option<&str>) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let r = validate_stash_ref(stash_ref)?;
    git_run(&root, &["stash", "drop", &r]).map_err(|e| format!("删除 Stash 失败：{e}"))?;
    Ok(format!("已删除 {r}"))
}

pub fn tag_create(root: &Path, name: &str, target: &str) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let name = name.trim();
    validate_ref_name(&root, "tags", name)?;
    let t = target.trim();
    let t = if t.is_empty() { "HEAD" } else { t };
    if t.starts_with('-') || t.chars().any(|c| c.is_whitespace()) {
        return Err(format!("无效的标签目标：{t}"));
    }
    let oid = rev_parse(&root, &format!("{t}^{{commit}}"))
        .ok_or_else(|| format!("标签目标不存在：{t}"))?;
    git_run(&root, &["tag", name, &oid]).map_err(|e| format!("创建标签失败：{e}"))?;
    Ok(format!("已创建标签 {name}"))
}

pub fn tag_delete(root: &Path, name: &str) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let name = name.trim();
    if name.is_empty() || name.starts_with('-') {
        return Err(format!("无效的标签名：{name}"));
    }
    if rev_parse(&root, &format!("refs/tags/{name}")).is_none() {
        return Err(format!("标签不存在：{name}"));
    }
    git_run(&root, &["tag", "-d", name]).map_err(|e| format!("删除标签失败：{e}"))?;
    Ok(format!("已删除标签 {name}"))
}

pub fn branch_create(
    root: &Path,
    name: &str,
    start: Option<&str>,
    checkout: bool,
) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let name = name.trim();
    validate_ref_name(&root, "heads", name)?;
    if branch_exists(&root, name) {
        return Err(format!("同名本地分支已存在：{name}"));
    }
    let start = start.map(|s| s.trim()).filter(|s| !s.is_empty());
    if let Some(s) = start {
        if s.starts_with('-') || s.chars().any(|c| c.is_whitespace()) {
            return Err(format!("无效的起始引用：{s}"));
        }
        rev_parse(&root, &format!("{s}^{{commit}}"))
            .ok_or_else(|| format!("起始引用不存在：{s}"))?;
    }
    let mut args: Vec<&str> = if checkout {
        vec!["checkout", "-b", name]
    } else {
        vec!["branch", name]
    };
    if let Some(s) = start {
        args.push(s);
    }
    git_run(&root, &args).map_err(|e| format!("创建分支失败：{e}"))?;
    Ok(if checkout {
        format!("已创建并切换到 {name}")
    } else {
        format!("已创建分支 {name}")
    })
}

pub fn branch_switch(root: &Path, name: &str) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let name = name.trim();
    if name.is_empty() || name.starts_with('-') {
        return Err(format!("无效的分支名：{name}"));
    }
    if !branch_exists(&root, name) {
        return Err(format!("分支不存在：{name}"));
    }
    git_run(&root, &["switch", name]).map_err(|e| format!("切换分支失败：{e}"))?;
    Ok(format!("已切换到 {name}"))
}

pub fn branch_rename(root: &Path, old_name: &str, new_name: &str) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let old_name = old_name.trim();
    let new_name = new_name.trim();
    if old_name.is_empty() || old_name.starts_with('-') {
        return Err(format!("无效的分支名：{old_name}"));
    }
    validate_ref_name(&root, "heads", new_name)?;
    if !branch_exists(&root, old_name) {
        return Err(format!("分支不存在：{old_name}"));
    }
    if old_name != new_name && branch_exists(&root, new_name) {
        return Err(format!("同名本地分支已存在：{new_name}"));
    }
    git_run(&root, &["branch", "-m", old_name, new_name])
        .map_err(|e| format!("重命名分支失败：{e}"))?;
    Ok(format!("已重命名：{old_name} → {new_name}"))
}

fn git_remotes(root: &Path) -> Vec<String> {
    git_run(root, &["remote"])
        .unwrap_or_default()
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

pub fn git_fetch(root: &Path, remote: Option<&str>) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let remotes = git_remotes(&root);
    if let Some(r) = remote.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        if r.starts_with('-') {
            return Err(format!("无效的远端名：{r}"));
        }
        git_run(&root, &["fetch", r]).map_err(|e| format!("获取远端更新失败：{e}"))?;
        Ok(format!("已获取远端更新（{r}）"))
    } else {
        if remotes.is_empty() {
            return Err("没有配置远端仓库".to_string());
        }
        git_run(&root, &["fetch", "--all"]).map_err(|e| format!("获取远端更新失败：{e}"))?;
        Ok("已获取远端更新".to_string())
    }
}

pub fn git_pull(root: &Path) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    if current_branch(&root).is_empty() || rev_parse(&root, "HEAD").is_none() {
        return Err("当前不在任何分支上，无法拉取".to_string());
    }
    match git_commit_cmd(&root, &["pull", "--no-edit"]) {
        Ok(_) => Ok("已拉取远端更新".to_string()),
        Err(e) => {
            if has_unmerged_conflicts(&root) {
                let un = unmerged_paths(&root);
                Err(format!(
                    "拉取发生冲突，请在工作区解决：{}",
                    if un.is_empty() {
                        e.clone()
                    } else {
                        un.join("、")
                    }
                ))
            } else {
                Err(format!("拉取失败：{e}"))
            }
        }
    }
}

pub fn git_push(
    root: &Path,
    branch: Option<&str>,
    set_upstream: bool,
) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let cur = current_branch(&root);
    let branch = branch
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| cur.clone());
    if branch.is_empty() || (branch == "HEAD" && cur == "HEAD") {
        return Err("当前不在任何分支上，无法推送".to_string());
    }
    if branch.starts_with('-') {
        return Err(format!("无效的分支名：{branch}"));
    }
    if !branch_exists(&root, &branch) {
        return Err(format!("分支不存在：{branch}"));
    }
    let remotes = git_remotes(&root);
    if remotes.is_empty() {
        return Err("没有配置远端仓库".to_string());
    }
    let configured = git_run(&root, &["config", "--get", &format!("branch.{branch}.remote")])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s != ".");
    let remote = configured.unwrap_or_else(|| {
        if remotes.iter().any(|r| r == "origin") {
            "origin".to_string()
        } else {
            remotes[0].clone()
        }
    });
    if set_upstream {
        git_run(&root, &["push", "-u", &remote, &branch])
            .map_err(|e| format!("推送失败：{e}"))?;
        Ok(format!("已推送 {branch} 并设置上游 {remote}/{branch}"))
    } else {
        let merge = git_run(&root, &["config", "--get", &format!("branch.{branch}.merge")])
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("refs/heads/{branch}"));
        let refspec = format!("refs/heads/{branch}:{merge}");
        git_run(&root, &["push", &remote, &refspec]).map_err(|e| format!("推送失败：{e}"))?;
        Ok(format!("已推送 {branch} 到 {remote}"))
    }
}

pub fn cherry_pick(root: &Path, hash: &str) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let oid = resolve_commit(&root, hash)?;
    match git_commit_cmd(&root, &["cherry-pick", &oid]) {
        Ok(_) => {
            let subject = git_run(&root, &["show", "-s", "--format=%s", &oid])
                .unwrap_or_default()
                .trim()
                .to_string();
            Ok(format!("已 cherry-pick {}：{}", short_oid(&oid), subject))
        }
        Err(e) => {
            if has_unmerged_conflicts(&root) {
                let un = unmerged_paths(&root);
                Err(format!(
                    "Cherry-pick 存在冲突，请在当前分支解决：{}",
                    if un.is_empty() {
                        e.clone()
                    } else {
                        un.join("、")
                    }
                ))
            } else {
                Err(format!("Cherry-pick 失败：{e}"))
            }
        }
    }
}

pub fn revert(root: &Path, hash: &str) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let oid = resolve_commit(&root, hash)?;
    match git_commit_cmd(&root, &["revert", "--no-edit", &oid]) {
        Ok(_) => {
            let subject = git_run(&root, &["show", "-s", "--format=%s", &oid])
                .unwrap_or_default()
                .trim()
                .to_string();
            Ok(format!("已 revert {}：{}", short_oid(&oid), subject))
        }
        Err(e) => {
            if has_unmerged_conflicts(&root) {
                let un = unmerged_paths(&root);
                Err(format!(
                    "Revert 存在冲突，请在工作区解决：{}",
                    if un.is_empty() {
                        e.clone()
                    } else {
                        un.join("、")
                    }
                ))
            } else {
                Err(format!("Revert 失败：{e}"))
            }
        }
    }
}

pub fn git_reset(root: &Path, hash: &str, mode: &str) -> Result<String, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let mode = mode.trim().to_lowercase();
    if !matches!(mode.as_str(), "soft" | "mixed" | "hard") {
        return Err(format!("不支持的 reset 模式：{mode}"));
    }
    let oid = resolve_commit(&root, hash)?;
    let flag = format!("--{mode}");
    git_run(&root, &["reset", &flag, &oid]).map_err(|e| format!("Reset 失败：{e}"))?;
    Ok(format!("已 {mode} 重置到 {}", short_oid(&oid)))
}

// ---------------- 评审（项 7）：分支 diff / 工作区改动 / 远端解析 / PR 链接 ----------------

/// 评审文件条目：单文件的状态、增删行数与（工作区范围）暂存标记
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct ReviewFile {
    pub path: String,
    pub status: String,
    pub added: u64,
    pub deleted: u64,
    /// 仅工作区范围使用：是否已暂存；分支 diff 范围为 None
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staged: Option<bool>,
}

/// 一次评审 diff 的结果：基准 / 头指针、文件清单与 unified diff（超长截断）
#[derive(Debug, Clone, Serialize, Default)]
pub struct ReviewDiff {
    pub base: String,
    pub head: String,
    pub files: Vec<ReviewFile>,
    pub diff: String,
    pub note: String,
}

/// 工作区未提交改动，按暂存 / 未暂存分组
#[derive(Debug, Clone, Serialize, Default)]
pub struct WorktreeChanges {
    pub staged: Vec<ReviewFile>,
    pub unstaged: Vec<ReviewFile>,
}

/// 单文件 numstat（暂存区 / 工作区 / 未跟踪分别取行数）
fn review_file_stat(root: &Path, path: &str, staged: bool, untracked: bool) -> (u64, u64) {
    if untracked {
        if let Ok(bytes) = std::fs::read(root.join(path)) {
            if !bytes.contains(&0) {
                let lines = String::from_utf8_lossy(&bytes)
                    .lines()
                    .filter(|l| !l.is_empty())
                    .count();
                return (lines as u64, 0);
            }
        }
        return (0, 0);
    }
    let mut args = vec!["diff", "--numstat"];
    if staged {
        args.push("--cached");
    }
    args.push("--");
    args.push(path);
    let out = git_run(root, &args).unwrap_or_default();
    let first = out.lines().next().unwrap_or("");
    let parts: Vec<&str> = first.split('\t').collect();
    if parts.len() >= 2 {
        (
            parts[0].parse::<u64>().unwrap_or(0),
            parts[1].parse::<u64>().unwrap_or(0),
        )
    } else {
        (0, 0)
    }
}

/// 解析 `git diff --name-status` / `--numstat`，合成文件清单（跳过 CoLoop 临时文件）
fn diff_files(root: &Path, range: &str) -> Vec<ReviewFile> {
    let mut stats: HashMap<String, (u64, u64)> = HashMap::new();
    let numstat = git_run(root, &["diff", "--numstat", "-M", range]).unwrap_or_default();
    for line in numstat.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() >= 3 {
            let added = parts[0].parse::<u64>().unwrap_or(0);
            let deleted = parts[1].parse::<u64>().unwrap_or(0);
            stats.insert(norm_path(parts[2]), (added, deleted));
        }
    }
    let status_out = git_run(root, &["diff", "--name-status", "-M", range]).unwrap_or_default();
    let mut files = Vec::new();
    for line in status_out.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.is_empty() {
            continue;
        }
        let code = parts[0].chars().next().unwrap_or('M').to_string();
        let path = match parts.len() {
            2 => norm_path(parts[1]),
            3 => norm_path(parts[2]), // R/C：旧路径 → 新路径
            _ => continue,
        };
        if path.starts_with(".project-os/") || path.starts_with(".git/") {
            continue;
        }
        let (added, deleted) = stats.get(&path).copied().unwrap_or((0, 0));
        files.push(ReviewFile {
            path,
            status: code,
            added,
            deleted,
            staged: None,
        });
    }
    files
}

/// 截断 diff 文本到指定字符上限（按行切，避免半句截断）
fn truncate_diff(diff: String, max_chars: usize) -> String {
    if diff.chars().count() <= max_chars {
        return diff;
    }
    let mut kept = String::new();
    for line in diff.lines() {
        if kept.chars().count() + line.chars().count() + 1 > max_chars {
            break;
        }
        kept.push_str(line);
        kept.push('\n');
    }
    format!("{kept}…（diff 已截断）")
}

/// 分支相对主分支 merge-base 的整体改动：文件清单（状态 + 增删行数）+ unified diff。
/// `branch` 不存在时返回错误；主分支取 `detect_main`（origin/HEAD → main → master）。
pub fn branch_diff_range(root: &Path, branch: &str, max_chars: usize) -> Result<ReviewDiff, String> {
    let root = clean_root(root);
    ensure_git_repo(&root)?;
    let main = detect_main(&root, &current_branch(&root));
    if !branch_exists(&root, branch) {
        return Err(format!("分支不存在：{branch}"));
    }
    let head = rev_parse(&root, branch).unwrap_or_default();
    let base = git_run(&root, &["merge-base", &main, branch])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| main.clone());
    let range = format!("{main}...{branch}");
    let files = diff_files(&root, &range);
    let diff = git_run(
        &root,
        &[
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--unified=2",
            &range,
        ],
    )
    .unwrap_or_default();
    Ok(ReviewDiff {
        base,
        head,
        files,
        diff: truncate_diff(diff, max_chars),
        note: String::new(),
    })
}

/// 工作区未提交改动（暂存 / 未暂存分组，排除 CoLoop 临时文件）
pub fn worktree_changes(root: &Path) -> WorktreeChanges {
    let root = clean_root(root);
    let mut staged = Vec::new();
    let mut unstaged = Vec::new();
    for e in dirty_entries(&root) {
        let x = e.status.chars().next().unwrap_or(' ');
        let is_staged = x != ' ' && x != '?';
        let untracked = x == '?';
        let status = if untracked { "?" } else { e.status.trim() };
        let (added, deleted) = review_file_stat(&root, &e.path, is_staged, untracked);
        let f = ReviewFile {
            path: e.path,
            status: status.to_string(),
            added,
            deleted,
            staged: Some(is_staged),
        };
        if is_staged {
            staged.push(f);
        } else {
            unstaged.push(f);
        }
    }
    WorktreeChanges { staged, unstaged }
}

/// 远端名称列表（评审 / PR 准备用）
pub fn git_remotes_pub(root: &Path) -> Vec<String> {
    git_remotes(&clean_root(root))
}

/// 主分支探测（评审 / PR 准备用）
pub fn detect_main_pub(root: &Path, current: &str) -> String {
    detect_main(&clean_root(root), current)
}

/// 分支最近 n 条提交的一行日志（PR 正文摘要用）
pub fn git_log_oneline(root: &Path, branch: &str, limit: usize) -> String {
    git_run(
        &clean_root(root),
        &[
            "log",
            &format!("-{}", limit),
            "--format=%h %s",
            branch,
        ],
    )
    .unwrap_or_default()
}

/// 读取指定远端的 URL（未配置返回 None）
pub fn remote_url(root: &Path, remote: &str) -> Option<String> {
    git_run(&clean_root(root), &["config", "--get", &format!("remote.{remote}.url")])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// 远端 URL → 托管平台标识：`github` / `gitlab` / `other`
pub fn parse_remote_host(url: &str) -> &'static str {
    let u = url.trim();
    let host = if let Some(rest) = u.strip_prefix("git@") {
        rest.split(':').next().unwrap_or("")
    } else if let Some(i) = u.find("://") {
        u[i + 3..].split('/').next().unwrap_or("")
    } else {
        ""
    };
    match host.to_lowercase().as_str() {
        h if h.contains("github.com") => "github",
        h if h.contains("gitlab.com") => "gitlab",
        _ => "other",
    }
}

/// 把远端 URL 解析成仓库网页根地址（`https://host/owner/repo`，去掉 `.git` 后缀）
pub fn remote_web_base(url: &str) -> String {
    let u = url.trim().trim_end_matches('/');
    let (scheme_host, rel) = if let Some(rest) = u.strip_prefix("git@") {
        let host = rest.split(':').next().unwrap_or("");
        let rel = rest.split(':').nth(1).unwrap_or("");
        (format!("https://{host}"), rel.to_string())
    } else if let Some(i) = u.find("://") {
        let scheme = u[..i].to_string();
        let after = &u[i + 3..];
        let host = after.split('/').next().unwrap_or("");
        let rel = after.trim_start_matches('/')[host.len()..].trim_start_matches('/');
        (format!("{scheme}://{host}"), rel.to_string())
    } else {
        ("https".to_string(), u.to_string())
    };
    let rel = rel.strip_suffix(".git").unwrap_or(&rel);
    let parts: Vec<&str> = rel.split('/').filter(|p| !p.is_empty()).take(2).collect();
    if parts.is_empty() {
        scheme_host
    } else {
        format!("{scheme_host}/{}", parts.join("/"))
    }
}

/// 最小 query 百分号编码：保留未保留字符外的可打印 ASCII
fn url_query_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(*b as char),
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

/// 生成打开 PR / MR 创建页的链接。
/// - GitHub：`{web}/compare/{base}...{branch}?expand=1&title=&body=`
/// - GitLab：`{web}/-/merge_requests/new?merge_request[source_branch]=…&merge_request[target_branch]=…`
/// - 其它平台：只回远端网页根地址（前端不预填）
pub fn compare_url(
    remote: &str,
    host: &str,
    base: &str,
    branch: &str,
    title: &str,
    body: &str,
) -> String {
    let web = remote_web_base(remote);
    match host {
        "github" => format!(
            "{web}/compare/{base}...{branch}?expand=1&title={}&body={}",
            url_query_encode(title),
            url_query_encode(body)
        ),
        "gitlab" => format!(
            "{web}/-/merge_requests/new?merge_request[source_branch]={}&merge_request[target_branch]={}&merge_request[title]={}&merge_request[description]={}",
            url_query_encode(branch),
            url_query_encode(base),
            url_query_encode(title),
            url_query_encode(body)
        ),
        _ => web,
    }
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

    #[test]
    fn dirty_worktree_is_never_merged_or_discarded() {
        let repo = init_repo("gitops-dirty-wt");
        let wt_root = repo.parent().unwrap().join("wt");
        let _ = std::fs::remove_dir_all(&wt_root);

        // 场景 1：分支领先 0 个提交，worktree 里只有未提交改动（线上事故路径）
        let (branch, wt) = ensure_task_worktree(&repo, Some("docs"), "t-dirty", &wt_root).unwrap();
        std::fs::write(wt.join("docs/new.md"), "pending work\n").unwrap();
        assert_eq!(branch_ahead(&repo, &branch), 0);

        // 不能报「已包含在 main 中」放行，必须拒绝
        let err = branch_merge(&repo, &branch, "").unwrap_err();
        assert!(err.contains("未提交改动"), "err: {err}");
        assert!(wt.join("docs/new.md").exists());

        // 清理必须保留 worktree 与分支，文件不能被强制删除
        let note = cleanup_task_worktree(&repo, &branch, &wt);
        assert!(note.contains("已保留"), "note: {note}");
        assert!(wt.exists(), "有未提交改动的 worktree 不应被移除");
        assert!(wt.join("docs/new.md").exists());
        assert!(branch_exists(&repo, &branch));

        // 先补提交再合并清理：改动进入主分支且不丢
        let c = commit_task_worktree(&repo, &wt, &branch, "task dirty pending").unwrap();
        assert!(c.committed);
        assert_eq!(c.ahead, 1);
        assert!(c.files.iter().any(|f| f == "docs/new.md"), "{:?}", c.files);
        branch_merge(&repo, &branch, "merge dirty").unwrap();
        assert_eq!(
            read_text(repo.join("docs/new.md")),
            "pending work\n"
        );
        let note = cleanup_task_worktree(&repo, &branch, &wt);
        assert!(note.contains("已移除 worktree"), "note: {note}");
        assert!(!wt.exists());
        assert!(!branch_exists(&repo, &branch));

        // 场景 2：分支已有提交，worktree 里还有后续未提交改动 → 同样拒绝合并与清理
        let (branch2, wt2) =
            ensure_task_worktree(&repo, Some("docs"), "t-dirty2", &wt_root).unwrap();
        std::fs::write(wt2.join("docs/a.md"), "committed part\n").unwrap();
        commit_task_worktree(&repo, &wt2, &branch2, "task part").unwrap();
        std::fs::write(wt2.join("docs/b.md"), "uncommitted part\n").unwrap();
        assert!(branch_ahead(&repo, &branch2) >= 1);
        let err = branch_merge(&repo, &branch2, "").unwrap_err();
        assert!(err.contains("未提交改动"), "err: {err}");
        let note = cleanup_task_worktree(&repo, &branch2, &wt2);
        assert!(note.contains("已保留"), "note: {note}");
        assert!(wt2.join("docs/b.md").exists());
        assert!(branch_exists(&repo, &branch2));

        let _ = std::fs::remove_dir_all(&wt_root);
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn commit_skips_gitignored_ephemeral_files() {
        let repo = init_repo("gitops-ignored-ephemeral");
        std::fs::write(
            repo.join(".gitignore"),
            ".project-os/knowledge.md\n.project-os/skills/\n",
        )
        .unwrap();
        g(&repo, &["add", ".gitignore"]);
        g(&repo, &["commit", "-q", "-m", "ignore ephemeral"]);

        let wt_root = repo.parent().unwrap().join("wt");
        let _ = std::fs::remove_dir_all(&wt_root);
        let (branch, wt) =
            ensure_task_worktree(&repo, Some("docs"), "t-ign", &wt_root).unwrap();
        std::fs::write(wt.join("docs/a.md"), "a2\n").unwrap();
        std::fs::create_dir_all(wt.join(".project-os/skills/demo")).unwrap();
        std::fs::write(wt.join(".project-os/knowledge.md"), "# kb\n").unwrap();
        std::fs::write(wt.join(".project-os/skills/demo/SKILL.md"), "skill\n").unwrap();

        // 被 .gitignore 忽略的临时文件不进脏文件清单
        assert_eq!(dirty_paths(&wt), vec!["docs/a.md".to_string()]);

        // 关键：.gitignore 命中 CoLoop 临时文件时，提交仍必须成功（git 2.55 不接受把命中
        // 忽略规则的路径写进 :(exclude) pathspec）
        let c = commit_task_worktree(&repo, &wt, &branch, "task ignored ephemeral").unwrap();
        assert!(c.committed, "{}", c.note);
        assert_eq!(c.changed_files, 1);
        assert_eq!(c.ahead, 1);
        assert_eq!(c.files, vec!["docs/a.md".to_string()]);
        assert_eq!(
            git_run(&wt, &["show", &format!("{branch}:docs/a.md")])
                .unwrap()
                .trim(),
            "a2"
        );
        let tree = git_run(&wt, &["ls-tree", "-r", "--name-only", "HEAD"]).unwrap();
        assert!(!tree.contains("knowledge.md"), "tree: {tree}");
        assert!(!tree.contains("skills"), "tree: {tree}");
        // 临时文件保留在 worktree，不随提交进版本库
        assert!(wt.join(".project-os/knowledge.md").exists());
        assert!(wt.join(".project-os/skills/demo/SKILL.md").exists());
        // 提交后工作区干净（只剩被忽略的临时文件）
        assert!(is_clean(&wt));

        let _ = std::fs::remove_dir_all(&wt_root);
        let _ = std::fs::remove_dir_all(&repo);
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

    #[test]
    fn repo_overview_state_graph_and_detail() {
        let repo = init_repo("gitops-overview");
        branch_commit(&repo, "feat", &[("docs/a.md", "a2\n")], "feat a");
        std::fs::write(repo.join("README.md"), "init changed\n").unwrap();
        std::fs::write(repo.join("new.txt"), "hello\nworld\n").unwrap();
        std::fs::create_dir_all(repo.join(".project-os")).unwrap();
        std::fs::write(repo.join(".project-os/knowledge.md"), "# kb\n").unwrap();

        let refs = repo_refs(&repo).unwrap();
        let main_ref = refs.iter().find(|r| r.kind == "branch" && r.name == "main").unwrap();
        assert!(main_ref.current);
        let feat = refs.iter().find(|r| r.kind == "branch" && r.name == "feat").unwrap();
        assert!(!feat.current);
        assert_eq!(feat.ahead, Some(1));
        assert_eq!(feat.ahead_base, "main");
        assert_eq!(feat.changed, Some(1));
        assert_eq!(feat.files[0].path, "docs/a.md");
        assert!(!main_ref.worktree.is_empty());
        assert!(feat.worktree.is_empty());

        let state = repo_state(&repo).unwrap();
        assert_eq!(state.current, "main");
        assert!(!state.detached);
        assert!(state.changes.iter().any(|c| c.path == "README.md" && !c.staged && c.status == "M"));
        assert!(state.changes.iter().any(|c| c.path == "new.txt" && c.untracked));
        assert!(!state.changes.iter().any(|c| c.path.contains("knowledge.md")));
        assert!(state.stashes.is_empty());

        let untracked_diff = file_diff(&repo, "new.txt", false).unwrap();
        assert!(untracked_diff.contains("+hello"), "diff: {untracked_diff}");
        stage_paths(&repo, &["README.md".to_string()]).unwrap();
        let state = repo_state(&repo).unwrap();
        assert!(state.changes.iter().any(|c| c.path == "README.md" && c.staged));
        assert!(!state.changes.iter().any(|c| c.path == "README.md" && !c.staged));
        commit_staged(&repo, "update readme").unwrap();
        let head = head_of(&repo, "HEAD");

        let graph = commit_graph(&repo, "HEAD", 10).unwrap();
        assert_eq!(graph[0].hash, head);
        assert_eq!(graph[0].subject, "update readme");
        assert!(graph[0].refs.iter().any(|r| r == "main"));
        assert!(graph[0].parents.len() == 1);
        let all = commit_graph(&repo, "--all", 20).unwrap();
        assert!(all.iter().any(|c| c.subject == "feat a" && c.refs.iter().any(|r| r == "feat")));

        let detail = commit_detail(&repo, &head, None).unwrap();
        assert_eq!(detail.subject, "update readme");
        assert!(detail.files.iter().any(|f| f.path == "README.md"));
        assert!(detail.diff.contains("+init changed"), "diff: {}", detail.diff);
        let one = commit_detail(&repo, &head, Some("README.md")).unwrap();
        assert!(one.diff.contains("+init changed"));
        assert!(!one.diff.contains("new.txt"));

        std::fs::write(repo.join("README.md"), "again\n").unwrap();
        let unstaged = file_diff(&repo, "README.md", false).unwrap();
        assert!(unstaged.contains("+again"), "diff: {unstaged}");
        discard_paths(&repo, &["README.md".to_string()]).unwrap();
        assert_eq!(read_text(repo.join("README.md")), "init changed\n");
        discard_paths(&repo, &["new.txt".to_string()]).unwrap();
        assert!(!repo.join("new.txt").exists());

        std::fs::write(repo.join("README.md"), "stash me\n").unwrap();
        stash_push(&repo, Some("test stash")).unwrap();
        let state = repo_state(&repo).unwrap();
        assert_eq!(state.stashes.len(), 1);
        assert!(state.stashes[0].message.contains("test stash"));
        assert!(state.changes.iter().all(|c| c.path != "README.md"));
        stash_pop(&repo, Some("stash@{0}")).unwrap();
        assert_eq!(read_text(repo.join("README.md")), "stash me\n");
        stash_push(&repo, None).unwrap();
        let state = repo_state(&repo).unwrap();
        assert_eq!(state.stashes.len(), 1);
        stash_drop(&repo, Some("stash@{0}")).unwrap();
        assert!(repo_state(&repo).unwrap().stashes.is_empty());

        let staged_on_init = repo.join("docs/a.md");
        std::fs::write(&staged_on_init, "a staged\n").unwrap();
        stage_paths(&repo, &["docs/a.md".to_string()]).unwrap();
        unstage_paths(&repo, &["docs/a.md".to_string()]).unwrap();
        let state = repo_state(&repo).unwrap();
        assert!(state.changes.iter().any(|c| c.path == "docs/a.md" && !c.staged));

        let _ = std::fs::remove_dir_all(repo.parent().unwrap());
    }

    #[test]
    fn branch_tag_history_and_remote_ops() {
        let repo = init_repo("gitops-ops");
        branch_create(&repo, "feature/x", Some("main"), true).unwrap();
        assert_eq!(current_branch(&repo), "feature/x");
        branch_rename(&repo, "feature/x", "feature/y").unwrap();
        assert!(branch_exists(&repo, "feature/y"));
        assert!(!branch_exists(&repo, "feature/x"));
        branch_switch(&repo, "main").unwrap();
        branch_create(&repo, "feature/z", Some("main"), false).unwrap();
        assert!(branch_exists(&repo, "feature/z"));
        assert_eq!(current_branch(&repo), "main");

        tag_create(&repo, "v1", "HEAD").unwrap();
        assert!(repo_refs(&repo).unwrap().iter().any(|r| r.kind == "tag" && r.name == "v1"));
        tag_delete(&repo, "v1").unwrap();
        assert!(!repo_refs(&repo).unwrap().iter().any(|r| r.kind == "tag" && r.name == "v1"));

        branch_switch(&repo, "feature/z").unwrap();
        std::fs::write(repo.join("docs/a.md"), "from feat\n").unwrap();
        stage_paths(&repo, &["docs/a.md".to_string()]).unwrap();
        commit_staged(&repo, "feat change").unwrap();
        let feat_commit = head_of(&repo, "HEAD");
        branch_switch(&repo, "main").unwrap();
        cherry_pick(&repo, &feat_commit).unwrap();
        assert_eq!(read_text(repo.join("docs/a.md")), "from feat\n");
        let picked = head_of(&repo, "HEAD");
        revert(&repo, &picked).unwrap();
        assert_eq!(read_text(repo.join("docs/a.md")), "a1\n");

        let base = head_of(&repo, "HEAD");
        std::fs::write(repo.join("notes.txt"), "n2\n").unwrap();
        stage_paths(&repo, &["notes.txt".to_string()]).unwrap();
        commit_staged(&repo, "notes change").unwrap();
        git_reset(&repo, &base, "soft").unwrap();
        assert_eq!(head_of(&repo, "HEAD"), base);
        assert!(repo_state(&repo).unwrap().changes.iter().any(|c| c.path == "notes.txt" && c.staged));
        git_reset(&repo, &base, "hard").unwrap();
        assert_eq!(read_text(repo.join("notes.txt")), "n1\n");

        let parent = repo.parent().unwrap();
        let remote = parent.join("remote.git");
        g(parent, &["init", "--bare", "-q", "-b", "main", remote.to_string_lossy().as_ref()]);
        g(
            &repo,
            &[
                "remote",
                "add",
                "origin",
                remote.to_string_lossy().replace('\\', "/").as_str(),
            ],
        );
        git_push(&repo, Some("main"), true).unwrap();
        assert!(git_run(&remote, &["rev-parse", "--verify", "refs/heads/main"]).is_ok());

        let other = parent.join("other");
        g(parent, &["clone", "-q", remote.to_string_lossy().as_ref(), other.to_string_lossy().as_ref()]);
        g(&other, &["config", "user.email", "o@local"]);
        g(&other, &["config", "user.name", "o"]);
        std::fs::write(other.join("README.md"), "from remote\n").unwrap();
        g(&other, &["add", "-A"]);
        g(&other, &["commit", "-q", "-m", "remote change"]);
        g(&other, &["push", "-q", "origin", "main"]);

        git_fetch(&repo, None).unwrap();
        git_pull(&repo).unwrap();
        assert_eq!(read_text(repo.join("README.md")), "from remote\n");

        let _ = std::fs::remove_dir_all(parent);
    }

    #[test]
    fn cleaned_terminal_worktree_is_rebuilt_for_resume() {
        let repo = init_repo("gitops-rebuild-wt");
        let base = repo.parent().unwrap().to_path_buf();
        let wt_root = base.join("wt");
        let _ = std::fs::remove_dir_all(&wt_root);

        // 已完成：worktree 已清理但分支保留，重建后仍沿用原分支内容
        let (branch, wt) = ensure_task_worktree(&repo, Some("docs"), "t-done", &wt_root).unwrap();
        std::fs::write(wt.join("docs/done.md"), "done work\n").unwrap();
        commit_task_worktree(&repo, &wt, &branch, "done").unwrap();
        worktree_remove_force(&repo, &wt).unwrap();
        assert!(branch_exists(&repo, &branch));
        assert!(!wt.exists());
        let main_head = head_of(&repo, "main");
        let (b2, wt2) = ensure_task_worktree(&repo, Some("docs"), "t-done", &wt_root).unwrap();
        assert_eq!(b2, branch);
        assert!(wt2.exists());
        assert_eq!(read_text(wt2.join("docs/done.md")), "done work\n");
        assert_eq!(head_of(&repo, "main"), main_head);
        assert!(!repo.join("docs/done.md").exists());

        // 已合并：worktree 与分支都已清理，重建时从主分支切出且不改动主分支
        let (branch2, wt_b) =
            ensure_task_worktree(&repo, Some("docs"), "t-merged", &wt_root).unwrap();
        std::fs::write(wt_b.join("docs/merged.md"), "merged work\n").unwrap();
        commit_task_worktree(&repo, &wt_b, &branch2, "merged").unwrap();
        branch_merge(&repo, &branch2, "merge").unwrap();
        let note = cleanup_merged_branch(&repo, &branch2);
        assert!(note.contains("已删除分支"), "{note}");
        assert!(!branch_exists(&repo, &branch2));
        assert!(!wt_b.exists());
        let main_head = head_of(&repo, "main");
        let main_readme = read_text(repo.join("README.md"));
        let (b3, wt3) =
            ensure_task_worktree(&repo, Some("docs"), "t-merged", &wt_root).unwrap();
        assert_eq!(b3, branch2);
        assert!(wt3.exists());
        assert_eq!(head_of(&repo, &branch2), main_head);
        assert_eq!(read_text(repo.join("README.md")), main_readme);
        assert_eq!(current_branch(&repo), "main");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn compare_url_and_parse_host_cover_ssh_and_https() {
        let cases = [
            ("git@github.com:FlyGues/coloop.git", "github"),
            ("https://github.com/FlyGues/coloop.git", "github"),
            ("git@gitlab.com:team/coloop.git", "gitlab"),
            ("https://gitlab.com/team/coloop", "gitlab"),
            ("git@codeup.aliyun.com:team/coloop.git", "other"),
            ("https://example.com/team/coloop", "other"),
        ];
        for (url, host) in cases {
            assert_eq!(parse_remote_host(url), host, "url: {url}");
        }

        let gh = compare_url(
            "git@github.com:FlyGues/coloop.git",
            "github",
            "main",
            "task/x-1",
            "标题 A",
            "正文 1",
        );
        assert_eq!(gh, "https://github.com/FlyGues/coloop/compare/main...task/x-1?expand=1&title=%E6%A0%87%E9%A2%98%20A&body=%E6%AD%A3%E6%96%87%201");

        let gl = compare_url(
            "https://gitlab.com/team/coloop",
            "gitlab",
            "main",
            "feat/x",
            "T",
            "B",
        );
        assert!(gl.starts_with("https://gitlab.com/team/coloop/-/merge_requests/new?"));
        assert!(gl.contains("merge_request[source_branch]=feat%2Fx"));
        assert!(gl.contains("merge_request[target_branch]=main"));

        let other = compare_url("git@example.com:team/coloop.git", "other", "main", "x", "T", "B");
        assert_eq!(other, "https://example.com/team/coloop");
    }

    #[test]
    fn branch_diff_range_lists_files_uses_merge_base() {
        let repo = init_repo("gitops-review-range");
        let wt_root = repo.parent().unwrap().join("wt-review");
        let _ = std::fs::remove_dir_all(&wt_root);
        let (branch, wt) = ensure_task_worktree(&repo, Some("docs"), "t-range", &wt_root).unwrap();
        std::fs::write(wt.join("docs/a.md"), "a1\n a2\n").unwrap();
        std::fs::write(wt.join("docs/new.md"), "brand new\n").unwrap();
        commit_task_worktree(&repo, &wt, &branch, "review range").unwrap();

        let diff = branch_diff_range(&repo, &branch, 300_000).unwrap();
        let paths: Vec<&str> = diff.files.iter().map(|f| f.path.as_str()).collect();
        assert!(paths.contains(&"docs/a.md"), "{:?}", paths);
        assert!(paths.contains(&"docs/new.md"), "{:?}", paths);
        assert!(diff.files.iter().any(|f| f.status == "A"), "{:?}", diff.files);
        assert!(!diff.files.iter().any(|f| f.path.starts_with(".project-os/")));
        assert!(!diff.base.is_empty());
        assert!(!diff.diff.is_empty());
        assert!(diff.diff.contains("docs/new.md"));

        // 主分支本身相对自己没有改动
        let main_diff = branch_diff_range(&repo, "main", 300_000).unwrap();
        assert!(main_diff.files.is_empty());

        let _ = std::fs::remove_dir_all(&wt_root);
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn worktree_changes_groups_staged_unstaged_and_untracked() {
        let repo = init_repo("gitops-review-wt");
        std::fs::write(repo.join("docs/a.md"), "original\n").unwrap();
        g(&repo, &["add", "-A"]);
        g(&repo, &["commit", "-q", "-m", "base"]);

        // 暂存：改 docs/a.md 后 add
        std::fs::write(repo.join("docs/a.md"), "staged edit\n").unwrap();
        g(&repo, &["add", "docs/a.md"]);
        // 未暂存：改 notes.txt
        std::fs::write(repo.join("notes.txt"), "unstaged edit\n").unwrap();
        // 未跟踪：新文件
        std::fs::write(repo.join("docs/untracked.md"), "new file\n").unwrap();

        let changes = worktree_changes(&repo);
        let staged_paths: Vec<&str> = changes.staged.iter().map(|f| f.path.as_str()).collect();
        let unstaged_paths: Vec<&str> = changes.unstaged.iter().map(|f| f.path.as_str()).collect();
        assert!(staged_paths.contains(&"docs/a.md"), "{:?}", staged_paths);
        assert!(unstaged_paths.contains(&"notes.txt"), "{:?}", unstaged_paths);
        assert!(unstaged_paths.contains(&"docs/untracked.md"), "{:?}", unstaged_paths);
        assert!(changes.staged.iter().all(|f| f.staged == Some(true)));
        assert!(changes.unstaged.iter().all(|f| f.staged == Some(false)));

        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn remote_url_missing_returns_none() {
        let repo = init_repo("gitops-review-noremote");
        assert!(remote_url(&repo, "origin").is_none());
        let _ = std::fs::remove_dir_all(&repo);
    }
}
