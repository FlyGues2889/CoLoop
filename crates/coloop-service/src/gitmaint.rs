//! 仓库维护：运行态文件自动移出版本控制、任务分支自动同步主分支并刷新预检、终态任务 worktree 清理。

use crate::gate;
use crate::taskmeta;
use coloop_core::gitops::{
    abort_worktree_merge, branch_exists, branch_precheck, commit_task_worktree, current_branch,
    dirty_entries, has_unmerged_conflicts, is_ephemeral, is_git_repo, isolation_root, merge_plan,
    purge_worktree_artifacts, rev_parse, worktree_merge_main, worktree_of, worktree_remove_force,
};
use coloop_core::task::{self, Task};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Command;

/// CoLoop 运行态文件：由应用自身反复改写，只留本地，不进版本库
const RUNTIME_IGNORE_RULES: &[&str] = &[
    ".project-os/tasks.json",
    ".project-os/memory.json",
    ".project-os/knowledge.json",
    ".project-os/knowledge.md",
    ".project-os/contract.md",
    ".project-os/task-meta.json",
    ".project-os/contract-verify.json",
    ".project-os/gates.json",
    ".project-os/unattended.json",
    ".project-os/map-snapshots.json",
    ".project-os/skills/",
    ".project-os/exports/",
    ".project-os/audit/",
    ".project-os/checkpoints.json",
    ".project-os/journal.db",
    ".project-os/journal.db-wal",
    ".project-os/journal.db-shm",
    ".project-os/coloop.db",
    ".project-os/coloop.db-wal",
    ".project-os/coloop.db-shm",
];

const RUNTIME_IGNORE_HEADER: &str = "# CoLoop 运行态文件（只留本地，不入库）";

pub fn is_runtime_state_path(path: &str) -> bool {
    let p = path
        .replace('\\', "/")
        .trim_start_matches("./")
        .to_lowercase();
    if RUNTIME_IGNORE_RULES.iter().any(|r| {
        if let Some(dir) = r.strip_suffix('/') {
            p == dir || p.starts_with(&format!("{dir}/"))
        } else {
            p == *r
        }
    }) {
        return true;
    }
    p.starts_with(".project-os/audit/")
}

fn hidden_git(root: &Path, args: &[&str]) -> Result<String, String> {
    let mut c = Command::new("git");
    c.current_dir(root)
        .args(["-c", "core.quotepath=false"])
        .args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    let out = c.output().map_err(|e| format!("无法运行 git：{e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

fn git_is_ancestor(root: &Path, ancestor: &str, descendant: &str) -> bool {
    let mut c = Command::new("git");
    c.current_dir(root)
        .args(["merge-base", "--is-ancestor", ancestor, descendant]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c.status().map(|s| s.success()).unwrap_or(false)
}

/// 打开项目时调用：旧仓库里被跟踪的运行态文件自动 `git rm --cached`，并把忽略规则补进 `.gitignore` 后提交。
/// 工作区里的文件本身保留；已有其他暂存改动时不做迁移，避免把用户暂存内容一起提交。
pub fn ensure_runtime_files_untracked(root: &Path) -> Result<Vec<String>, String> {
    if !is_git_repo(root) {
        return Ok(vec![]);
    }
    let tracked_all = hidden_git(root, &["ls-files", "--", ".project-os"])?;
    let tracked: Vec<String> = tracked_all
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty() && is_runtime_state_path(l))
        .collect();

    let gitignore = root.join(".gitignore");
    let existing = std::fs::read_to_string(&gitignore).unwrap_or_default();
    let present: Vec<&str> = existing
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    let missing: Vec<&str> = RUNTIME_IGNORE_RULES
        .iter()
        .copied()
        .filter(|r| !present.contains(r))
        .collect();

    if tracked.is_empty() && missing.is_empty() {
        return Ok(vec![]);
    }

    let staged_before = hidden_git(root, &["diff", "--cached", "--name-only"]).unwrap_or_default();
    if !staged_before.trim().is_empty() {
        return Ok(vec![format!(
            "暂存区已有其它改动，跳过运行态文件自动迁移：{}",
            staged_before.lines().count()
        )]);
    }

    let mut notes: Vec<String> = Vec::new();
    if !missing.is_empty() {
        let mut text = existing.clone();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        if !text.contains(RUNTIME_IGNORE_HEADER) {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(RUNTIME_IGNORE_HEADER);
            text.push('\n');
        } else if !text.ends_with('\n') {
            text.push('\n');
        }
        for r in &missing {
            text.push_str(r);
            text.push('\n');
        }
        std::fs::write(&gitignore, text).map_err(|e| format!("更新 .gitignore 失败：{e}"))?;
        hidden_git(root, &["add", "--", ".gitignore"])?;
        notes.push(format!("已补充 {} 条 .gitignore 规则", missing.len()));
    }
    if !tracked.is_empty() {
        let mut args: Vec<&str> = vec!["rm", "--cached", "-q", "--ignore-unmatch", "--"];
        args.extend(tracked.iter().map(|s| s.as_str()));
        hidden_git(root, &args)?;
        notes.push(format!(
            "已取消跟踪 {} 个运行态文件：{}",
            tracked.len(),
            tracked.join("、")
        ));
    }
    hidden_git(
        root,
        &[
            "-c",
            "user.name=CoLoop",
            "-c",
            "user.email=coloop@local",
            "commit",
            "-m",
            "chore(coloop): 运行态文件移出版本控制",
            "--quiet",
        ],
    )?;
    Ok(notes)
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct SyncOutcome {
    pub synced: bool,
    pub up_to_date: bool,
    pub conflicts: Vec<String>,
    pub gate_ran: bool,
    pub gate_passed: Option<bool>,
    pub precheck_clean: Option<bool>,
    pub note: String,
}

/// 任务提交后：把最新主分支并入任务分支；成功（或本来就最新）时刷新冲突预检与测试门禁，
/// 有冲突则放弃合并、记录 `merge_state`，交给「让 Agent 解决冲突」流程。
pub fn sync_task_branch_with_main(
    root: &Path,
    task: &Task,
    branch: &str,
    wt: &Path,
) -> SyncOutcome {
    let mut out = SyncOutcome::default();
    if !is_git_repo(root) || !branch_exists(root, branch) || !wt.is_dir() {
        out.note = "未找到任务分支或 worktree，跳过自动同步主分支".to_string();
        return out;
    }
    let pre = branch_precheck(root, branch);
    let target = pre.target.clone();
    let mut notes: Vec<String> = Vec::new();

    let up_to_date = git_is_ancestor(root, &target, branch);
    if up_to_date {
        out.up_to_date = true;
    } else {
        let attempt = worktree_merge_main(wt, &target);
        if attempt.merged {
            out.synced = true;
            notes.push(format!("已自动并入最新 {target}"));
        } else if !attempt.conflicts.is_empty() {
            let _ = abort_worktree_merge(wt);
            let main_head = rev_parse(root, &target).unwrap_or_default();
            let _ = taskmeta::update(root, &task.id, |m| {
                m.merge_state = Some(taskmeta::MergeState {
                    main_head: main_head.clone(),
                    conflicts: attempt.conflicts.clone(),
                    started_at: chrono::Utc::now().timestamp(),
                });
            });
            out.conflicts = attempt.conflicts.clone();
            out.note = format!(
                "自动并入 {target} 出现 {} 个文件冲突（{}），已保留任务改动，请让 Agent 解决冲突",
                attempt.conflicts.len(),
                attempt.conflicts.join("、")
            );
            return out;
        } else {
            let _ = abort_worktree_merge(wt);
            out.note = format!("自动并入 {target} 失败：{}", attempt.error.trim());
            return out;
        }
    }

    let post = branch_precheck(root, branch);
    let clean = post.clean;
    out.precheck_clean = Some(clean);
    notes.push(if clean {
        format!("预检通过：与 {target} 无冲突")
    } else {
        format!("预检未通过：{}", post.message)
    });
    let _ = taskmeta::update(root, &task.id, |m| {
        m.merge_state = None;
        m.precheck = Some(post.into());
    });

    let cfg = gate::load_config(root);
    if cfg.is_configured() {
        let head = rev_parse(root, branch).unwrap_or_default();
        let prev = taskmeta::get(root, &task.id).gate_result;
        let need_run = out.synced
            || prev.is_none()
            || prev
                .as_ref()
                .map(|r| !r.passed || r.head.is_empty() || r.head != head)
                .unwrap_or(true);
        if need_run {
            let res = gate::run_gates(wt, &cfg, &head);
            out.gate_ran = true;
            out.gate_passed = Some(res.passed);
            notes.push(if res.passed {
                format!("已自动重跑测试门禁并通过（{}）", res.note)
            } else {
                format!("已自动重跑测试门禁但未通过（{}）", res.note)
            });
            let _ = taskmeta::update(root, &task.id, |m| m.gate_result = Some(res));
        }
    }

    out.note = notes.join("；");
    out
}

/// 合并前兜底：把任务 worktree 里尚未提交的改动先落到任务分支，避免分支领先 0 个提交时
/// 被当成「已合并」把 worktree 连同改动强制清掉。成功补提交时返回说明，并把改动文件并入任务。
/// 有未解决冲突时返回 Err，由调用方中止合并。
pub fn commit_pending_task_worktree(
    root: &Path,
    task: &mut Task,
    branch: &str,
) -> Result<Option<String>, String> {
    let Some(wt) = worktree_of(root, branch)
        .filter(|p| p.is_dir())
        .or_else(|| {
            task.worktree
                .as_ref()
                .map(PathBuf::from)
                .filter(|p| p.is_dir() && current_branch(p) == branch)
        })
    else {
        return Ok(None);
    };
    if has_unmerged_conflicts(&wt) {
        return Err(format!(
            "任务 worktree 仍有未解决冲突，不能合并：{}",
            wt.display()
        ));
    }
    let pending = dirty_entries(&wt);
    if pending.is_empty() {
        return Ok(None);
    }
    let outcome = commit_task_worktree(
        root,
        &wt,
        branch,
        &format!("task({}): {}（合并前补提交）", task.id, task.title),
    )
    .map_err(|e| {
        format!(
            "任务 worktree 有 {} 个未提交改动，但补提交到 {branch} 失败，已中止合并：{e}",
            pending.len()
        )
    })?;
    for f in &outcome.files {
        if !task.changed_files.iter().any(|x| x == f) {
            task.changed_files.push(f.clone());
        }
    }
    Ok(Some(format!(
        "合并前已把 worktree 中 {} 个未提交改动补提交到 {branch}",
        outcome.changed_files
    )))
}

/// 任务分支相对主分支的改动文件（过滤 CoLoop 临时文件与运行态文件），用于合并后补齐任务的改动记录
pub fn branch_changed_files(root: &Path, branch: &str) -> Vec<String> {
    let mut files: Vec<String> = merge_plan(root, branch)
        .changed
        .into_iter()
        .filter(|p| !is_ephemeral(p) && !is_runtime_state_path(p))
        .collect();
    files.truncate(200);
    files
}

/// 合并成功后补齐任务的改动文件清单：已有记录优先，为空时用分支差异回填
pub fn record_task_changed_files(task: &mut Task, files: Vec<String>) {
    if task.changed_files.is_empty() && !files.is_empty() {
        task.changed_files = files;
    }
}

fn append_note(cur: &mut Task, note: &str) {
    let note = note.trim();
    if note.is_empty() {
        return;
    }
    cur.note = Some(match cur.note.take() {
        Some(n) if !n.trim().is_empty() => {
            if n.contains(note) {
                n
            } else {
                format!("{n}；{note}")
            }
        }
        _ => note.to_string(),
    });
}

fn terminal_worktree_path(root: &Path, t: &Task) -> Option<PathBuf> {
    if let Some(w) = t
        .worktree
        .as_ref()
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
    {
        return Some(w);
    }
    if let Some(b) = t.branch.as_deref()
        && let Some(w) = worktree_of(root, b).filter(|p| p.is_dir())
    {
        return Some(w);
    }
    let fallback = isolation_root(root).join(&t.id);
    if fallback.is_dir() {
        Some(fallback)
    } else {
        None
    }
}

/// 终态任务（已合并 / 已完成 / 已终止 / 失败）的 worktree 清理：未提交改动先落到任务分支，
/// 再移除 worktree（保留分支，便于查看或继续会话）。冲突解决中的任务不清理。
pub fn cleanup_terminal_task_worktree(root: &Path, t: &Task) -> Option<String> {
    if !matches!(
        t.status.as_str(),
        "merged" | "completed" | "terminated" | "failed"
    ) {
        return None;
    }
    if !is_git_repo(root) {
        return None;
    }
    if taskmeta::get(root, &t.id).merge_state.is_some() {
        return None;
    }
    let Some(wt) = terminal_worktree_path(root, t) else {
        if t.worktree.is_some() {
            let _ = task::update_task(root, &t.id, |cur| cur.worktree = None);
        }
        return None;
    };
    if has_unmerged_conflicts(&wt) {
        return Some(format!(
            "worktree 仍有未解决冲突，暂不清理：{}",
            wt.display()
        ));
    }
    if let Some(branch) = t.branch.as_deref().filter(|b| !b.trim().is_empty())
        && let Err(e) = commit_task_worktree(
            root,
            &wt,
            branch,
            &format!("task({}): {}（终态快照）", t.id, t.title),
        )
    {
        return Some(format!("worktree 改动提交失败，未清理：{e}"));
    }
    let note = match worktree_remove_force(root, &wt) {
        Ok(()) if !wt.exists() => format!("已清理终态任务 worktree {}", wt.display()),
        _ => {
            let purged = purge_worktree_artifacts(&wt);
            let detached = hidden_git(&wt, &["checkout", "--quiet", "--detach", "HEAD"]).is_ok();
            let _ = hidden_git(root, &["worktree", "prune"]);
            if detached {
                format!(
                    "worktree 目录暂被占用，已{}并摘离分支 {}",
                    if purged {
                        "清掉构建产物"
                    } else {
                        "保留目录"
                    },
                    wt.display()
                )
            } else {
                return Some(format!("终态任务 worktree 未能清理：{}", wt.display()));
            }
        }
    };
    let _ = task::update_task(root, &t.id, |cur| {
        cur.worktree = None;
        append_note(cur, &note);
    });
    Some(note)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(root: &Path, args: &[&str]) -> String {
        hidden_git(root, args).unwrap_or_else(|e| panic!("git {args:?} failed: {e}"))
    }

    fn init_repo(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("coloop-maint-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "-q", "-b", "main"]);
        git(&root, &["config", "user.name", "tester"]);
        git(&root, &["config", "user.email", "tester@local"]);
        std::fs::write(root.join("README.md"), "hello\n").unwrap();
        std::fs::create_dir_all(root.join(".project-os")).unwrap();
        std::fs::write(root.join(".project-os/tasks.json"), "[]\n").unwrap();
        std::fs::write(root.join(".project-os/memory.json"), "{}\n").unwrap();
        std::fs::write(root.join(".project-os/knowledge.json"), "[]\n").unwrap();
        std::fs::write(root.join(".project-os/policy.json"), "{}\n").unwrap();
        git(&root, &["add", "-A"]);
        git(&root, &["commit", "-qm", "init"]);
        root
    }

    #[test]
    fn runtime_files_are_untracked_and_migration_keeps_working_files() {
        let root = init_repo("migrate");
        std::fs::write(root.join(".project-os/tasks.json"), "[{\"id\":\"t-1\"}]\n").unwrap();
        assert!(
            hidden_git(&root, &["ls-files", "--", ".project-os/tasks.json"])
                .unwrap()
                .contains("tasks.json")
        );

        let notes = ensure_runtime_files_untracked(&root).unwrap();
        assert!(!notes.is_empty());
        let tracked = hidden_git(&root, &["ls-files", "--", ".project-os"]).unwrap();
        assert!(!tracked.contains("tasks.json"), "tracked: {tracked}");
        assert!(!tracked.contains("memory.json"), "tracked: {tracked}");
        assert!(!tracked.contains("knowledge.json"), "tracked: {tracked}");
        assert!(tracked.contains("policy.json"), "tracked: {tracked}");
        assert!(root.join(".project-os/tasks.json").exists());
        assert_eq!(
            std::fs::read_to_string(root.join(".project-os/tasks.json")).unwrap(),
            "[{\"id\":\"t-1\"}]\n"
        );
        assert!(
            std::fs::read_to_string(root.join(".gitignore"))
                .unwrap()
                .contains(".project-os/tasks.json")
        );
        assert!(
            hidden_git(&root, &["status", "--porcelain"])
                .unwrap()
                .is_empty()
        );

        // 第二次打开不再产生提交
        let before = git(&root, &["rev-parse", "HEAD"]);
        assert!(ensure_runtime_files_untracked(&root).unwrap().is_empty());
        assert_eq!(git(&root, &["rev-parse", "HEAD"]), before);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sync_merges_main_and_refreshes_gate_for_unconfigured_or_configured() {
        let root = init_repo("sync");
        let wt_root = root
            .parent()
            .unwrap()
            .join(format!("coloop-maint-sync-wt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wt_root);
        let wt = wt_root.join("t-sync");
        let wt_s = wt.to_string_lossy().to_string();
        git(
            &root,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "task/general/t-sync",
                &wt_s,
                "main",
            ],
        );
        std::fs::write(wt.join("feature.txt"), "from task\n").unwrap();
        git(&wt, &["add", "-A"]);
        git(&wt, &["commit", "-qm", "task commit"]);

        // 主分支前进
        std::fs::write(root.join("main-only.txt"), "from main\n").unwrap();
        git(&root, &["add", "-A"]);
        git(&root, &["commit", "-qm", "main moves"]);

        let t = Task {
            id: "t-sync".into(),
            title: "同步测试".into(),
            branch: Some("task/general/t-sync".into()),
            worktree: Some(wt_s.clone()),
            ..Default::default()
        };

        // 配置测试门禁后自动同步会重跑门禁
        gate::save_config(
            &root,
            &gate::GateConfig {
                test_command: "echo gate-ok".into(),
                lint_command: String::new(),
            },
        )
        .unwrap();
        let out = sync_task_branch_with_main(&root, &t, "task/general/t-sync", &wt);
        assert!(out.synced, "note: {}", out.note);
        assert!(out.gate_ran, "note: {}", out.note);
        assert_eq!(out.gate_passed, Some(true), "note: {}", out.note);
        assert!(wt.join("main-only.txt").exists());
        assert!(wt.join("feature.txt").exists());
        let head = rev_parse(&root, "task/general/t-sync").unwrap();
        let meta = taskmeta::get(&root, "t-sync");
        assert_eq!(
            meta.gate_result.as_ref().map(|r| r.head.clone()),
            Some(head)
        );
        assert_eq!(meta.gate_result.as_ref().map(|r| r.passed), Some(true));
        assert!(meta.precheck.as_ref().is_some_and(|p| p.clean));
        assert!(meta.merge_state.is_none());

        // 已是最新时不再产生合并提交
        let before = git(&root, &["rev-parse", "task/general/t-sync"]);
        let again = sync_task_branch_with_main(&root, &t, "task/general/t-sync", &wt);
        assert!(again.up_to_date, "note: {}", again.note);
        assert_eq!(git(&root, &["rev-parse", "task/general/t-sync"]), before);
        assert!(!again.gate_ran, "门禁通过且 HEAD 未变时不重跑");

        let _ = gitops_cleanup(&root, &wt, &wt_root);
        let _ = std::fs::remove_dir_all(&root);
    }

    fn gitops_cleanup(root: &Path, wt: &Path, wt_root: &Path) -> Result<(), String> {
        let _ = worktree_remove_force(root, wt);
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(wt_root);
        Ok(())
    }

    #[test]
    fn sync_records_conflict_and_aborts_merge() {
        let root = init_repo("conflict");
        let wt_root = root
            .parent()
            .unwrap()
            .join(format!("coloop-maint-conflict-wt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wt_root);
        let wt = wt_root.join("t-conflict");
        let wt_s = wt.to_string_lossy().to_string();
        git(
            &root,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "task/general/t-conflict",
                &wt_s,
                "main",
            ],
        );
        std::fs::write(wt.join("README.md"), "task version\n").unwrap();
        git(&wt, &["add", "-A"]);
        git(&wt, &["commit", "-qm", "task edit"]);
        std::fs::write(root.join("README.md"), "main version\n").unwrap();
        git(&root, &["add", "-A"]);
        git(&root, &["commit", "-qm", "main edit"]);

        let t = Task {
            id: "t-conflict".into(),
            title: "冲突测试".into(),
            branch: Some("task/general/t-conflict".into()),
            worktree: Some(wt_s.clone()),
            ..Default::default()
        };
        let out = sync_task_branch_with_main(&root, &t, "task/general/t-conflict", &wt);
        assert!(!out.synced);
        assert!(
            out.conflicts.contains(&"README.md".to_string()),
            "{:?}",
            out.conflicts
        );
        assert!(out.note.contains("冲突"), "{}", out.note);
        let meta = taskmeta::get(&root, "t-conflict");
        let ms = meta.merge_state.expect("应记录 merge_state");
        assert!(ms.conflicts.contains(&"README.md".to_string()));
        assert!(!has_unmerged_conflicts(&wt));
        let _ = gitops_cleanup(&root, &wt, &wt_root);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn terminal_worktree_is_cleaned_but_branch_kept() {
        let root = init_repo("cleanup");
        let wt_root = root
            .parent()
            .unwrap()
            .join(format!("coloop-maint-cleanup-wt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wt_root);
        let wt = wt_root.join("t-done");
        let wt_s = wt.to_string_lossy().to_string();
        git(
            &root,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "task/general/t-done",
                &wt_s,
                "main",
            ],
        );
        std::fs::write(wt.join("work.txt"), "pending work\n").unwrap();

        let mut t = Task {
            id: "t-done".into(),
            title: "终态清理".into(),
            status: "failed".into(),
            branch: Some("task/general/t-done".into()),
            worktree: Some(wt_s.clone()),
            ..Default::default()
        };
        // 未落盘改动先落到分支，再移除 worktree
        task::upsert_task(&root, &t).unwrap();
        let note = cleanup_terminal_task_worktree(&root, &t).expect("应清理");
        assert!(note.contains("已清理"), "{note}");
        assert!(!wt.exists());
        assert!(branch_exists(&root, "task/general/t-done"));
        assert!(git(&root, &["show", "task/general/t-done:work.txt"]).contains("pending work"));
        let saved = task::get_task(&root, "t-done").unwrap();
        assert!(saved.worktree.is_none());

        // 非终态任务不清理
        t.status = "review".into();
        assert!(cleanup_terminal_task_worktree(&root, &t).is_none());
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&wt_root);
    }

    #[test]
    fn pending_worktree_changes_are_committed_before_merge() {
        use coloop_core::gitops::{branch_merge, cleanup_merged_branch};

        let root = init_repo("pending");
        let wt_root = root
            .parent()
            .unwrap()
            .join(format!("coloop-maint-pending-wt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wt_root);
        let wt = wt_root.join("t-pending");
        let wt_s = wt.to_string_lossy().to_string();
        let branch = "task/general/t-pending";
        git(
            &root,
            &["worktree", "add", "-q", "-b", branch, &wt_s, "main"],
        );

        // 分支还没有任何提交，Agent 只在 worktree 里写了文件没提交
        std::fs::write(wt.join("feature.txt"), "from agent\n").unwrap();
        let mut t = Task {
            id: "t-pending".into(),
            title: "合并补提交".into(),
            status: "review".into(),
            branch: Some(branch.into()),
            worktree: Some(wt_s.clone()),
            ..Default::default()
        };
        assert_eq!(
            git(&root, &["rev-list", "--count", &format!("main..{branch}")]).trim(),
            "0"
        );

        // 合并前补提交：未提交改动落到任务分支，并记录改动文件
        let note = commit_pending_task_worktree(&root, &mut t, branch)
            .unwrap()
            .expect("应补提交未落盘的改动");
        assert!(note.contains("补提交"), "{note}");
        assert!(
            t.changed_files.iter().any(|f| f == "feature.txt"),
            "{:?}",
            t.changed_files
        );
        assert_eq!(
            git(&root, &["show", &format!("{branch}:feature.txt")]).trim(),
            "from agent"
        );
        assert_eq!(
            branch_changed_files(&root, branch),
            vec!["feature.txt".to_string()]
        );

        // 再调用一次不会产生新提交
        let before = git(&root, &["rev-parse", branch]);
        assert!(
            commit_pending_task_worktree(&root, &mut t, branch)
                .unwrap()
                .is_none()
        );
        assert_eq!(git(&root, &["rev-parse", branch]), before);

        // 合并后主分支拿到改动，清理 worktree 与分支
        branch_merge(&root, branch, "merge pending").unwrap();
        assert_eq!(
            git(&root, &["show", "main:feature.txt"]).trim(),
            "from agent"
        );
        let note = cleanup_merged_branch(&root, branch);
        assert!(note.contains("已移除 worktree"), "{note}");
        assert!(!wt.exists());
        assert!(!branch_exists(&root, branch));

        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&wt_root);
    }

    #[test]
    fn runtime_state_paths_are_recognized() {
        assert!(is_runtime_state_path(".project-os/tasks.json"));
        assert!(is_runtime_state_path(".project-os/coloop.db"));
        assert!(is_runtime_state_path(".project-os/coloop.db-wal"));
        assert!(is_runtime_state_path(".project-os\\memory.json"));
        assert!(is_runtime_state_path(".project-os/audit/s.json"));
        assert!(is_runtime_state_path(".project-os/skills/demo/SKILL.md"));
        assert!(!is_runtime_state_path(".project-os/policy.json"));
        assert!(!is_runtime_state_path(".project-os/integrations.json"));
    }
}
