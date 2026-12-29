use crate::project::{clean_root, detect_main};
use std::path::Path;

use super::base::{current_branch, git_run};
use super::repo_helpers::{ensure_git_repo, validate_repo_paths};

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
        text.strip_suffix('\n')
            .unwrap_or(&text)
            .split('\n')
            .collect()
    };
    let mut out =
        format!("diff --git a/{rel} b/{rel}\nnew file mode 100644\n--- /dev/null\n+++ b/{rel}\n");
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
