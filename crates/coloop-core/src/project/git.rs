use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

/// 把一段 git log 输出解析成（时间, 改动文件集合）
pub(crate) fn parse_log_commits(out: &str) -> Vec<(String, String, i64, String, Vec<String>)> {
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

pub(crate) fn same_path(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

// ---------------- Git ----------------

pub(crate) fn git_exe() -> String {
    if let Ok(g) = std::env::var("COLOOP_GIT")
        && !g.trim().is_empty()
    {
        return g;
    }
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(base) = std::env::var_os(var) {
            let cand = Path::new(&base).join(r"Git\cmd\git.exe");
            if cand.is_file() {
                return cand.to_string_lossy().into_owned();
            }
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
            Some(CommitInfo {
                hash,
                author,
                time,
                subject,
            })
        })
        .collect()
}

pub(crate) fn detect_main(root: &Path, current: &str) -> String {
    if let Some(s) = git_cmd(
        root,
        &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
    ) {
        let s = s.trim();
        if let Some(n) = s.strip_prefix("origin/")
            && !n.is_empty()
        {
            return n.to_string();
        }
    }
    for cand in ["main", "master"] {
        if git_cmd(
            root,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("refs/heads/{cand}"),
            ],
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

pub(crate) fn unquote(s: &str) -> String {
    let t = s.trim();
    let t = t
        .strip_prefix('"')
        .and_then(|x| x.strip_suffix('"'))
        .unwrap_or(t);
    t.replace("\\\"", "\"").replace("\\\\", "\\")
}

/// 将相对路径归到所属板块（目录最长匹配优先；`"."` 板块只认根层文件）
pub(crate) fn owner_of(rel: &str, dirs: &[(String, usize)]) -> Option<usize> {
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
