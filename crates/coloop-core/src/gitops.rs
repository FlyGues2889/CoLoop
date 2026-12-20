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

pub fn is_clean(root: &Path) -> bool {
    git_run(root, &["status", "--porcelain"])
        .map(|s| s.trim().is_empty())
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

/// 解析 `git status --porcelain` 的行，得到相对路径
fn status_line_path(line: &str) -> Option<String> {
    if line.len() < 4 {
        return None;
    }
    let raw = &line[3..];
    let raw = raw.rsplit(" -> ").next().unwrap_or(raw);
    let p = raw.trim().trim_matches('"').replace('\\', "/");
    if p.is_empty() {
        None
    } else {
        Some(p)
    }
}

/// CoLoop 自己生成的临时文件：只给 Agent 阅读，不进版本库，也不算改动
pub const EPHEMERAL_PATHS: &[&str] = &[".project-os/knowledge.md"];

pub fn is_ephemeral(path: &str) -> bool {
    let n = path
        .trim()
        .trim_start_matches("./")
        .replace('\\', "/")
        .to_lowercase();
    EPHEMERAL_PATHS.iter().any(|e| n == *e)
}

fn status_paths(status: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for line in status.lines() {
        let Some(p) = status_line_path(line) else {
            continue;
        };
        if is_ephemeral(&p) || out.contains(&p) {
            continue;
        }
        out.push(p);
    }
    out
}

/// 工作区未提交改动（相对路径）
pub fn dirty_paths(root: &Path) -> Vec<String> {
    status_paths(&git_run(root, &["status", "--porcelain"]).unwrap_or_default())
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

pub fn commit_task_worktree(
    root: &Path,
    wt: &Path,
    branch: &str,
    message: &str,
) -> Result<CommitOutcome, String> {
    let wt = clean_root(wt);
    let root = clean_root(root);
    let status = git_run(&wt, &["status", "--porcelain", "-uall"]).unwrap_or_default();
    let mut files = status_paths(&status);
    let changed = status
        .lines()
        .filter(|l| status_line_path(l).is_some_and(|p| !is_ephemeral(&p)))
        .count() as u32;
    if changed > 0 {
        // 临时文件留在工作区给 Agent 读，不提交进任务分支
        let mut add: Vec<String> = vec!["add".into(), "-A".into(), "--".into(), ".".into()];
        for e in EPHEMERAL_PATHS {
            add.push(format!(":(exclude){e}"));
        }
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
            files = status_paths(
                &out.lines()
                    .map(|l| format!("?? {}", l.trim()))
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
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

/// 把任务分支合并进主分支：要求当前在主分支且工作区干净；有冲突则拒绝，不产生半合并状态
pub fn branch_merge(root: &Path, branch: &str, message: &str) -> Result<MergeResult, String> {
    let root = clean_root(root);
    let cur = current_branch(&root);
    let main = detect_main(&root, &cur);
    if cur != main {
        return Err(format!(
            "当前在 {cur}，请先切回主分支 {main} 再合并"
        ));
    }
    if !is_clean(&root) {
        return Err("主工作区有未提交改动，先提交或处理后再合并".to_string());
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
        let wt_s = path_string(wt);
        let _ = git_run(&root, &["worktree", "unlock", &wt_s]);
        let removed = git_run(&root, &["worktree", "remove", "--force", "--force", &wt_s]).is_ok();
        let _ = git_run(&root, &["worktree", "prune"]);
        if removed && !wt.exists() {
            notes.push(format!("已移除 worktree {}", wt.display()));
        } else if worktree_of(&root, branch).is_some() && wt.exists() {
            // 目录被占用删不掉时，把 worktree 从分支摘离，分支就不再被它占用
            if git_run(wt, &["checkout", "--quiet", "--detach", "HEAD"]).is_ok() {
                let _ = git_run(&root, &["worktree", "prune"]);
                notes.push("worktree 目录暂被占用，已摘离分支".to_string());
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

/// 删除分支：先移除它挂载的 worktree，再删分支。
/// `force=false` 时只删已合并分支（git 拒绝未合并分支），`force=true` 强制删除。
pub fn delete_branch(root: &Path, branch: &str, force: bool) -> Result<String, String> {
    let root = clean_root(root);
    if current_branch(&root) == branch {
        return Err(format!("{branch} 是当前所在分支，不能删除"));
    }
    let mut notes: Vec<String> = vec![];
    if let Some(wt) = worktree_of(&root, branch) {
        let wt_s = path_string(&wt);
        let _ = git_run(&root, &["worktree", "unlock", &wt_s]);
        let _ = git_run(&root, &["worktree", "remove", "--force", "--force", &wt_s]);
        let _ = git_run(&root, &["worktree", "prune"]);
        if worktree_of(&root, branch).is_some() && wt.exists() {
            // 目录被占用删不掉：把 HEAD 摘离分支，让分支至少可以删除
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
        // 派发时写给 Agent 的知识库文件：留在工作区，不进版本库
        std::fs::create_dir_all(wt_a.join(".project-os")).unwrap();
        std::fs::write(wt_a.join(".project-os/knowledge.md"), "# 项目知识库").unwrap();
        let c = commit_task_worktree(&repo, &wt_a, &branch_a, "task a").unwrap();
        assert!(c.committed);
        assert_eq!(c.changed_files, 1);
        assert_eq!(c.ahead, 1);
        assert!(!c.files.iter().any(|f| f.contains("knowledge.md")));
        assert!(wt_a.join(".project-os/knowledge.md").exists());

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
}
