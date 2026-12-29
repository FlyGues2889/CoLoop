use crate::project::{clean_root, detect_main};
use std::path::Path;

use super::base::{current_branch, dirty_entries, git_run, norm_path};
use super::commit::{CommitOutcome, is_ephemeral, stage_worktree_changes};
use super::conflicts::{has_unmerged_conflicts, unmerged_paths};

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
    let ahead = git_run(
        &root,
        &["rev-list", "--count", &format!("{main}..{branch}")],
    )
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
