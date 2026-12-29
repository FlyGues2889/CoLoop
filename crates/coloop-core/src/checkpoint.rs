//! 回合级检查点（Turn Checkpoint）：每轮 Agent 执行结束时，把 worktree 快照写进隐藏 git ref
//! `refs/coloop/checkpoints/<任务 id>/<回合>`，不新增提交、不动任务分支。
//!
//! - `capture`：用临时 index 快照整个 worktree（含未跟踪文件，遵守 .gitignore、剔除 CoLoop 临时文件），
//!   写成挂在当前 HEAD 上的隐藏提交，并记下与上一回合的快照差异（文件列表 / 增删行数）。
//! - `diff_turn`：按回合查看相对上一回合的 diff 文本。
//! - `revert`：把任务 worktree 恢复到某个回合快照对应的文件状态（`git read-tree --reset -u`，
//!   HEAD 与任务分支保持不动），删掉更晚回合的检查点，并标记「会话已失配」。
//!   Agent 的对话无法回退，所以回退文件后下一次继续会话必须改开新会话并带交接说明（由编排层处理）。

use crate::gitops::{
    EPHEMERAL_PATHS, EPHEMERAL_PREFIXES, dirty_entries, has_unmerged_conflicts, is_git_repo,
};
use crate::project::{clean_root, git_exe, hidden_command};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const CHECKPOINT_REF_PREFIX: &str = "refs/coloop/checkpoints";
/// git 约定的空树对象 id（用于给仓库第一个提交之前的基线做 diff）
pub const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
/// 单次回合 diff 的文本上限，超出截断（只是评审辅助，不用于恢复）
const PATCH_LIMIT: usize = 300_000;

static STORE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct CheckpointFile {
    pub path: String,
    /// A 新增 / M 修改 / D 删除 / R 重命名 / C 复制 / T 类型变化
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub added: u32,
    #[serde(default)]
    pub deleted: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Checkpoint {
    pub turn: u32,
    /// 隐藏引用名：refs/coloop/checkpoints/<task>/<turn>
    #[serde(default)]
    pub refname: String,
    /// 隐藏提交（挂在当时 HEAD 上，不是任务分支上的提交）
    #[serde(default)]
    pub commit: String,
    /// 快照树对象
    #[serde(default)]
    pub tree: String,
    /// 上一回合快照树（首回合为当时 HEAD 的树）：本回合 diff 的基线
    #[serde(default)]
    pub base_tree: String,
    /// 捕获时任务分支的 HEAD
    #[serde(default)]
    pub head: String,
    #[serde(default)]
    pub at: i64,
    /// dispatch | resume | redispatch
    #[serde(default)]
    pub kind: String,
    /// 回合说明（任务标题 / 继续会话的补充说明摘要）
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub agent: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub stop_reason: String,
    #[serde(default)]
    pub files: Vec<CheckpointFile>,
    #[serde(default)]
    pub added: u32,
    #[serde(default)]
    pub deleted: u32,
    /// 曾经回退到过这个检查点的时间（0 = 未回退过）
    #[serde(default)]
    pub reverted_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct TaskCheckpoints {
    #[serde(default)]
    pub turns: Vec<Checkpoint>,
    /// 回退过文件但 Agent 会话没法回退：下一次继续会话要开新会话并带交接说明
    #[serde(default)]
    pub session_desynced: bool,
    #[serde(default)]
    pub reverted_turn: u32,
    #[serde(default)]
    pub reverted_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Store {
    #[serde(default = "default_version")]
    version: u32,
    #[serde(default)]
    tasks: BTreeMap<String, TaskCheckpoints>,
}

fn default_version() -> u32 {
    1
}

impl Default for Store {
    fn default() -> Self {
        Self {
            version: 1,
            tasks: BTreeMap::new(),
        }
    }
}

pub fn store_path(root: &Path) -> PathBuf {
    root.join(".project-os").join("checkpoints.json")
}

fn load_store(root: &Path) -> Store {
    std::fs::read_to_string(store_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<Store>(&t).ok())
        .unwrap_or_default()
}

fn save_store(root: &Path, store: &Store) -> Result<(), String> {
    let p = store_path(root);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建 .project-os 失败：{e}"))?;
    }
    let text =
        serde_json::to_string_pretty(store).map_err(|e| format!("序列化回合检查点失败：{e}"))?;
    std::fs::write(&p, text).map_err(|e| format!("写入回合检查点失败：{e}"))
}

fn run_git(dir: &Path, args: &[&str], envs: &[(&str, String)]) -> Result<String, String> {
    let mut c = hidden_command(&git_exe());
    c.current_dir(dir)
        .args(["-c", "core.quotepath=false"])
        .args(args);
    for (k, v) in envs {
        c.env(k, v);
    }
    let out = c.output().map_err(|e| format!("无法运行 git：{e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if out.status.success() {
        Ok(stdout)
    } else if stderr.is_empty() {
        Err(format!("git {} 失败：{stdout}", args.join(" ")))
    } else {
        Err(stderr)
    }
}

fn identity_envs() -> Vec<(&'static str, String)> {
    vec![
        ("GIT_AUTHOR_NAME", "CoLoop".to_string()),
        ("GIT_AUTHOR_EMAIL", "coloop@local".to_string()),
        ("GIT_COMMITTER_NAME", "CoLoop".to_string()),
        ("GIT_COMMITTER_EMAIL", "coloop@local".to_string()),
    ]
}

/// 读取某个任务的检查点（无记录时返回空）
pub fn list(root: &Path, task_id: &str) -> TaskCheckpoints {
    let root = clean_root(root);
    load_store(&root)
        .tasks
        .get(task_id)
        .cloned()
        .unwrap_or_default()
}

/// 每个任务保留的检查点回合数（任务列表批量注入用，只读一次存储文件）
pub fn turn_counts(root: &Path) -> std::collections::BTreeMap<String, usize> {
    let root = clean_root(root);
    load_store(&root)
        .tasks
        .into_iter()
        .map(|(id, tc)| (id, tc.turns.len()))
        .collect()
}

/// 会话与文件状态是否失配（回退后还没开过新会话）
pub fn is_session_desynced(root: &Path, task_id: &str) -> bool {
    list(root, task_id).session_desynced
}

/// 新会话建立后调用：文件状态与会话重新对齐
pub fn mark_session_synced(root: &Path, task_id: &str) -> Result<(), String> {
    let root = clean_root(root);
    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut store = load_store(&root);
    if let Some(entry) = store.tasks.get_mut(task_id)
        && entry.session_desynced
    {
        entry.session_desynced = false;
        save_store(&root, &store)?;
    }
    Ok(())
}

/// 删除任务时清理记录与隐藏引用
pub fn forget_task(root: &Path, task_id: &str) -> Result<(), String> {
    let root = clean_root(root);
    let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut store = load_store(&root);
    if let Some(entry) = store.tasks.remove(task_id) {
        for c in &entry.turns {
            let _ = run_git(&root, &["update-ref", "-d", &c.refname], &[]);
        }
        save_store(&root, &store)?;
    }
    Ok(())
}

pub struct CaptureInput<'a> {
    pub root: &'a Path,
    pub worktree: &'a Path,
    pub task_id: &'a str,
    pub kind: &'a str,
    pub label: &'a str,
    pub session_id: &'a str,
    pub agent: &'a str,
    pub model: Option<&'a str>,
    pub stop_reason: &'a str,
}

/// 解析 `git diff --numstat --no-renames` 与 `--name-status --no-renames` 的输出
fn parse_diff_stats(numstat: &str, name_status: &str) -> Vec<CheckpointFile> {
    let mut status_of: BTreeMap<String, String> = BTreeMap::new();
    for line in name_status.lines() {
        let mut it = line.splitn(2, '\t');
        if let (Some(st), Some(path)) = (it.next(), it.next()) {
            let code = st.trim().chars().next().unwrap_or('M').to_string();
            status_of.insert(path.trim().to_string(), code);
        }
    }
    let mut out: Vec<CheckpointFile> = Vec::new();
    for line in numstat.lines() {
        let mut it = line.splitn(3, '\t');
        let (Some(a), Some(d), Some(path)) = (it.next(), it.next(), it.next()) else {
            continue;
        };
        let path = path.trim().to_string();
        if path.is_empty() {
            continue;
        }
        let added = a.trim().parse::<u32>().unwrap_or(0);
        let deleted = d.trim().parse::<u32>().unwrap_or(0);
        let status = status_of
            .get(&path)
            .cloned()
            .unwrap_or_else(|| "M".to_string());
        out.push(CheckpointFile {
            path,
            status,
            added,
            deleted,
        });
    }
    out
}

fn diff_stat_totals(
    root: &Path,
    base_tree: &str,
    tree: &str,
) -> Result<(Vec<CheckpointFile>, u32, u32), String> {
    let numstat = run_git(
        root,
        &["diff", "--numstat", "--no-renames", base_tree, tree],
        &[],
    )?;
    let name_status = run_git(
        root,
        &["diff", "--name-status", "--no-renames", base_tree, tree],
        &[],
    )?;
    let files = parse_diff_stats(&numstat, &name_status);
    let added = files.iter().map(|f| f.added).sum();
    let deleted = files.iter().map(|f| f.deleted).sum();
    Ok((files, added, deleted))
}

/// 在 worktree 上捕获当前状态的回合快照（不动工作区、暂存区与分支）。
pub fn capture(inp: &CaptureInput) -> Result<Checkpoint, String> {
    let root = clean_root(inp.root);
    let wt = clean_root(inp.worktree);
    if !wt.is_dir() {
        return Err("任务 worktree 不存在，无法建立回合检查点".to_string());
    }
    if !is_git_repo(&wt) {
        return Err("不是 Git 仓库，跳过回合检查点".to_string());
    }
    let head = run_git(&wt, &["rev-parse", "--verify", "HEAD"], &[])
        .ok()
        .filter(|s| !s.is_empty());
    let head_str = head.clone().unwrap_or_default();

    // 用临时 index 快照：不碰 worktree 真正的暂存区
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_index =
        std::env::temp_dir().join(format!("coloop-ck-{}-{nanos}.index", std::process::id()));
    let tmp_s = tmp_index.to_string_lossy().to_string();
    let idx_env = vec![("GIT_INDEX_FILE", tmp_s.clone())];

    let build_tree = || -> Result<String, String> {
        match &head {
            Some(h) => {
                run_git(&wt, &["read-tree", h], &idx_env)?;
            }
            None => {
                run_git(&wt, &["read-tree", "--empty"], &idx_env)?;
            }
        }
        let _ = run_git(&wt, &["add", "-A", "--", "."], &idx_env)?;
        // 临时文件只给 Agent 读，不进快照（与任务提交的规则保持一致）；
        // 用 rm --cached 而不是 reset：即使这些文件已经在 HEAD 里被跟踪，也要从快照索引里剔除
        for p in EPHEMERAL_PATHS
            .iter()
            .copied()
            .chain(EPHEMERAL_PREFIXES.iter().copied())
        {
            let _ = run_git(
                &wt,
                &["rm", "--cached", "--ignore-unmatch", "-r", "-q", "--", p],
                &idx_env,
            );
        }
        run_git(&wt, &["write-tree"], &idx_env)
    };
    let tree_res = build_tree();
    let _ = std::fs::remove_file(&tmp_index);
    let tree = tree_res?;

    let mut store = {
        let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        load_store(&root)
    };
    let entry = store.tasks.entry(inp.task_id.to_string()).or_default();
    let turn = entry.turns.iter().map(|c| c.turn).max().unwrap_or(0) + 1;
    let prev_tree = entry.turns.last().map(|c| c.tree.clone());

    let msg = format!(
        "coloop checkpoint {} turn {}\n\n{}\n",
        inp.task_id,
        turn,
        inp.label.lines().next().unwrap_or("").trim()
    );
    let mut args: Vec<String> = vec!["commit-tree".into(), tree.clone(), "-m".into(), msg];
    if let Some(h) = head.as_ref() {
        args.push("-p".into());
        args.push(h.clone());
    }
    let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let commit = run_git(&wt, &arg_refs, &identity_envs())?;
    let refname = format!("{CHECKPOINT_REF_PREFIX}/{}/{}", inp.task_id, turn);
    run_git(&wt, &["update-ref", &refname, &commit], &[])?;

    // 本回合的 diff 基线：上一回合快照；首回合用捕获时的 HEAD 树
    let base_tree = match prev_tree {
        Some(t) => t,
        None => match &head {
            Some(h) => run_git(&root, &["rev-parse", &format!("{h}^{{tree}}")], &[])
                .unwrap_or_else(|_| EMPTY_TREE.to_string()),
            None => EMPTY_TREE.to_string(),
        },
    };
    let (files, added, deleted) = diff_stat_totals(&root, &base_tree, &tree).unwrap_or_default();
    let cp = Checkpoint {
        turn,
        refname,
        commit,
        tree,
        base_tree,
        head: head_str,
        at: chrono::Utc::now().timestamp(),
        kind: inp.kind.to_string(),
        label: inp
            .label
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .chars()
            .take(160)
            .collect(),
        session_id: inp.session_id.to_string(),
        agent: inp.agent.to_string(),
        model: inp.model.unwrap_or("").to_string(),
        stop_reason: inp.stop_reason.to_string(),
        files,
        added,
        deleted,
        reverted_at: 0,
    };
    entry.turns.push(cp.clone());
    {
        let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut fresh = load_store(&root);
        let e = fresh.tasks.entry(inp.task_id.to_string()).or_default();
        // 并发派发极少见：保留已有记录，按 turn 去重后写入
        e.turns.retain(|c| c.turn != cp.turn);
        e.turns.push(cp.clone());
        e.turns.sort_by_key(|c| c.turn);
        save_store(&root, &fresh)?;
    }
    Ok(cp)
}

/// 某个回合相对上一回合的 diff 文本（截断到 PATCH_LIMIT）
pub fn diff_turn(root: &Path, task_id: &str, turn: u32) -> Result<String, String> {
    let root = clean_root(root);
    let entry = list(&root, task_id);
    let cp = entry
        .turns
        .iter()
        .find(|c| c.turn == turn)
        .ok_or_else(|| format!("第 {turn} 回合的检查点不存在"))?;
    let patch = run_git(
        &root,
        &[
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-renames",
            &cp.base_tree,
            &cp.tree,
        ],
        &[],
    )?;
    if patch.chars().count() > PATCH_LIMIT {
        let cut: String = patch.chars().take(PATCH_LIMIT).collect();
        Ok(format!("{cut}\n\n…（diff 过长，已截断）"))
    } else {
        Ok(patch)
    }
}

/// 回退到第 `turn` 回合结束时的文件状态：
/// 1) 先完成全部校验（会话在跑 / 有冲突 / 工作区脏都直接拒绝，不动任何文件）；
/// 2) `git read-tree --reset -u <tree>` 恢复 worktree 文件与暂存区，任务分支 HEAD 保持不动；
/// 3) 删除更晚回合的检查点与隐藏引用，并标记会话失配。
pub fn revert(
    root: &Path,
    worktree: &Path,
    task_id: &str,
    turn: u32,
) -> Result<TaskCheckpoints, String> {
    let root = clean_root(root);
    let wt = clean_root(worktree);
    if !wt.is_dir() {
        return Err("任务 worktree 不存在或已清理，无法回退文件".to_string());
    }
    let store = load_store(&root);
    let entry = store
        .tasks
        .get(task_id)
        .cloned()
        .ok_or_else(|| "该任务还没有任何回合检查点".to_string())?;
    let cp = entry
        .turns
        .iter()
        .find(|c| c.turn == turn)
        .cloned()
        .ok_or_else(|| format!("第 {turn} 回合的检查点不存在"))?;
    if has_unmerged_conflicts(&wt) {
        return Err("任务 worktree 仍有未解决冲突，请先处理冲突再回退".to_string());
    }
    let dirty = dirty_entries(&wt);
    if !dirty.is_empty() {
        let sample: Vec<String> = dirty.iter().take(3).map(|e| e.path.clone()).collect();
        return Err(format!(
            "任务 worktree 有 {} 个未提交改动（{}），请先提交或清理后再回退",
            dirty.len(),
            sample.join("、")
        ));
    }
    // 确认快照对象仍在对象库里
    run_git(
        &wt,
        &["cat-file", "-e", &format!("{}^{{tree}}", cp.tree)],
        &[],
    )
    .map_err(|_| "回合快照对象已丢失，无法回退".to_string())?;

    // 写入工作区：只动 index + 工作树，HEAD / 分支不动
    run_git(&wt, &["read-tree", "--reset", "-u", &cp.tree], &[])?;

    let now = chrono::Utc::now().timestamp();
    for c in entry.turns.iter().filter(|c| c.turn > turn) {
        let _ = run_git(&wt, &["update-ref", "-d", &c.refname], &[]);
    }
    {
        let _guard = STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut fresh = load_store(&root);
        // 极端情况：checkpoints.json 恰好被历史提交跟踪、又被 read-tree 从工作区移除 —— 回退到开头读到的存储
        let lost = fresh.tasks.get(task_id).is_none_or(|e| e.turns.is_empty());
        if lost
            && let Some(prev) = store.tasks.get(task_id)
            && !prev.turns.is_empty()
        {
            fresh.tasks.insert(task_id.to_string(), prev.clone());
        }
        let e = fresh.tasks.entry(task_id.to_string()).or_default();
        e.turns.retain(|c| c.turn <= turn);
        if let Some(target) = e.turns.iter_mut().find(|c| c.turn == turn) {
            target.reverted_at = now;
        }
        e.session_desynced = true;
        e.reverted_turn = turn;
        e.reverted_at = now;
        let out = e.clone();
        save_store(&root, &fresh)?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) {
        let st = Command::new("git")
            .current_dir(dir)
            .args(["-c", "user.name=test", "-c", "user.email=test@local"])
            .args(args)
            .status()
            .expect("git");
        assert!(st.success(), "git {args:?} 失败");
    }

    fn temp_repo(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("coloop-ck-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("repo")).unwrap();
        let repo = root.join("repo");
        git(&repo, &["init", "-q", "-b", "main"]);
        std::fs::write(repo.join("a.txt"), "line1\n").unwrap();
        std::fs::create_dir_all(repo.join(".project-os")).unwrap();
        // 与真实项目一致：运行态目录整体不进 git
        std::fs::write(repo.join(".gitignore"), ".project-os/\n").unwrap();
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", "init"]);
        repo
    }

    fn capture_at(repo: &Path, task: &str, kind: &str, label: &str) -> Checkpoint {
        capture(&CaptureInput {
            root: repo,
            worktree: repo,
            task_id: task,
            kind,
            label,
            session_id: "s-1",
            agent: "opencode",
            model: Some("m"),
            stop_reason: "end_turn",
        })
        .expect("capture")
    }

    #[test]
    fn capture_is_side_effect_free_and_tracks_turn_diffs() {
        let repo = temp_repo("cap");
        let head_before = run_git(&repo, &["rev-parse", "HEAD"], &[]).unwrap();

        // 第 1 回合：改 a.txt + 新增 b.txt；运行态文件不应进快照
        std::fs::write(repo.join("a.txt"), "line1\nline2\n").unwrap();
        std::fs::write(repo.join("b.txt"), "b\n").unwrap();
        std::fs::write(repo.join(".project-os/tasks.json"), "[]").unwrap();
        std::fs::write(repo.join(".project-os/knowledge.md"), "tmp").unwrap();
        let c1 = capture_at(&repo, "t-1", "dispatch", "第一回合");
        assert_eq!(c1.turn, 1);
        assert_eq!(
            c1.base_tree,
            run_git(&repo, &["rev-parse", "HEAD^{tree}"], &[]).unwrap()
        );
        assert!(
            c1.files
                .iter()
                .any(|f| f.path == "a.txt" && f.status == "M")
        );
        assert!(
            c1.files
                .iter()
                .any(|f| f.path == "b.txt" && f.status == "A")
        );
        assert!(!c1.files.iter().any(|f| f.path.contains(".project-os")));
        // 捕获不动工作区 / 暂存区 / 分支
        assert_eq!(
            run_git(&repo, &["rev-parse", "HEAD"], &[]).unwrap(),
            head_before
        );
        assert!(
            run_git(&repo, &["status", "--porcelain"], &[])
                .unwrap()
                .contains("M a.txt")
        );
        // 隐藏引用存在且不在分支上
        assert_eq!(
            run_git(&repo, &["rev-parse", &c1.refname], &[]).unwrap(),
            c1.commit
        );
        assert!(
            run_git(&repo, &["branch", "--list", "coloop*"], &[])
                .unwrap()
                .is_empty()
        );

        // 提交第 1 回合（模拟 task_commit），再跑第 2 回合
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", "task(t-1): turn1"]);
        std::fs::write(repo.join("a.txt"), "line1\nline2\nline3\n").unwrap();
        let c2 = capture_at(&repo, "t-1", "resume", "第二回合");
        assert_eq!(c2.turn, 2);
        assert_eq!(c2.base_tree, c1.tree);
        assert_eq!(c2.files.len(), 1);
        assert_eq!(c2.files[0].path, "a.txt");
        assert_eq!((c2.added, c2.deleted), (1, 0));

        let patch = diff_turn(&repo, "t-1", 2).unwrap();
        assert!(patch.contains("+line3"), "patch: {patch}");
        assert!(diff_turn(&repo, "t-1", 9).is_err());
        let _ = std::fs::remove_dir_all(repo.parent().unwrap());
    }

    #[test]
    fn revert_restores_files_without_moving_branch_and_marks_session_desynced() {
        let repo = temp_repo("rev");
        // 回合 1：给 a.txt 加一行
        std::fs::write(repo.join("a.txt"), "line1\nline1.5\n").unwrap();
        let c1 = capture_at(&repo, "t-2", "dispatch", "第一回合");
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", "task(t-2): turn1"]);
        let head_after_t1 = run_git(&repo, &["rev-parse", "HEAD"], &[]).unwrap();
        // 回合 2：再改 a.txt 并新增 c.txt
        std::fs::write(repo.join("a.txt"), "line1\nBAD\n").unwrap();
        std::fs::write(repo.join("c.txt"), "new\n").unwrap();
        let c2 = capture_at(&repo, "t-2", "resume", "第二回合");
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", "task(t-2): turn2"]);
        let head_after_t2 = run_git(&repo, &["rev-parse", "HEAD"], &[]).unwrap();
        assert_ne!(head_after_t1, head_after_t2);

        // 回退到第 1 回合：文件 = 第 1 回合快照，c.txt 被移除，分支 HEAD 保持第 2 回合提交
        let res = revert(&repo, &repo, "t-2", 1).unwrap();
        assert_eq!(
            std::fs::read_to_string(repo.join("a.txt"))
                .unwrap()
                .replace("\r\n", "\n"),
            "line1\nline1.5\n"
        );
        assert!(!repo.join("c.txt").exists());
        assert_eq!(
            run_git(&repo, &["rev-parse", "HEAD"], &[]).unwrap(),
            head_after_t2
        );
        assert!(res.session_desynced);
        assert_eq!(res.reverted_turn, 1);
        assert_eq!(res.turns.len(), 1);
        assert!(res.turns[0].reverted_at > 0);
        assert!(res.turns.iter().all(|c| c.turn != 2));
        // 第 2 回合的隐藏引用已删除
        assert!(run_git(&repo, &["rev-parse", "--verify", &c2.refname], &[]).is_err());
        assert!(run_git(&repo, &["rev-parse", "--verify", &c1.refname], &[]).is_ok());
        assert!(is_session_desynced(&repo, "t-2"));

        // 工作区此时有未提交的「回退改动」，再次回退应被拒绝（不动文件）
        let err = revert(&repo, &repo, "t-2", 1).unwrap_err();
        assert!(err.contains("未提交"), "err: {err}");

        mark_session_synced(&repo, "t-2").unwrap();
        assert!(!is_session_desynced(&repo, "t-2"));

        // 删除任务后记录与引用一并清理
        forget_task(&repo, "t-2").unwrap();
        assert!(list(&repo, "t-2").turns.is_empty());
        assert!(run_git(&repo, &["rev-parse", "--verify", &c1.refname], &[]).is_err());
        let _ = std::fs::remove_dir_all(repo.parent().unwrap());
    }
}
