use super::consts::{GH_CACHE_TTL, GH_TIMEOUT};
use crate::*;
use coloop_core::gitops;
use coloop_core::task::{self, Task};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};
/// 检测本机 `gh` 是否安装且已登录（结果缓存 60 秒）。
fn gh_available() -> bool {
    static CACHE: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    {
        let guard = CACHE.lock().unwrap();
        if let Some((at, ok)) = *guard
            && at.elapsed() < GH_CACHE_TTL
        {
            return ok;
        }
    }
    let ok = run_gh_auth_status();
    let mut guard = CACHE.lock().unwrap();
    *guard = Some((Instant::now(), ok));
    ok
}

#[cfg(windows)]
fn hidden_command(program: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let mut c = std::process::Command::new(program);
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    c
}

#[cfg(not(windows))]
fn hidden_command(program: &str) -> std::process::Command {
    std::process::Command::new(program)
}

fn run_gh_auth_status() -> bool {
    let out = hidden_command("gh").args(["auth", "status"]).output();
    match out {
        Ok(o) => o.status.success(),
        Err(_) => false,
    }
}

/// 读取远端配置：返回 (远端名, URL)。
fn resolve_remote(root: &Path, branch: &str) -> Option<(String, String)> {
    let configured = gitops::remote_url(root, &format!("branch.{branch}.remote"))
        .and_then(|remote| gitops::remote_url(root, &remote).map(|url| (remote, url)));
    if configured.is_some() {
        return configured;
    }
    let remotes = gitops::git_remotes_pub(root);
    let remote = remotes
        .iter()
        .find(|r| r.as_str() == "origin")
        .or_else(|| remotes.first());
    remote.and_then(|r| gitops::remote_url(root, r).map(|url| (r.clone(), url)))
}

/// 生成 PR 默认正文：任务目标 + 验收清单 + 变更文件摘要 + 最近提交。
fn default_pr_body(root: &Path, t: &Task, branch: &str) -> String {
    let mut body = String::new();
    let goal = t.goal.trim();
    if !goal.is_empty() {
        body.push_str("## 任务目标\n");
        body.push_str(goal);
        body.push('\n');
    }
    if !t.acceptance.is_empty() {
        body.push_str("\n## 验收标准\n");
        for a in &t.acceptance {
            let mark = if a.done { "x" } else { " " };
            body.push_str(&format!("- [{}] {}\n", mark, a.text.trim()));
        }
    }
    if !t.changed_files.is_empty() {
        body.push_str("\n## 变更文件\n");
        for f in t.changed_files.iter().take(20) {
            body.push_str(&format!("- {}\n", f));
        }
        if t.changed_files.len() > 20 {
            body.push_str(&format!("- …（共 {} 个文件）\n", t.changed_files.len()));
        }
    }
    let log = gitops::git_log_oneline(root, branch, 10);
    if !log.is_empty() {
        body.push_str("\n## 最近提交\n");
        body.push_str(&log);
    }
    body
}

/// 准备创建 PR：分支 / 基准 / 远端 / 平台 / 领先提交数 / gh 可用性 / 创建页链接与默认文案。
pub(crate) async fn task_pr_prepare(root: String, id: String) -> Result<serde_json::Value, String> {
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let root_p = clean_dir(&root);
        let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        let branch = t
            .branch
            .clone()
            .ok_or_else(|| "任务没有分支，无法创建 PR".to_string())?;
        let base = gitops::detect_main_pub(&root_p, &gitops::current_branch(&root_p));
        let remote = resolve_remote(&root_p, &branch);
        let has_upstream =
            gitops::remote_url(&root_p, &format!("branch.{branch}.remote")).is_some();
        let ahead = gitops::branch_ahead(&root_p, &branch);
        let supported = remote.is_some() && branch != base;
        let (remote_name, url) = remote.unwrap_or_default();
        let host = if url.is_empty() {
            "other".to_string()
        } else {
            gitops::parse_remote_host(&url).to_string()
        };
        let gh_available = gh_available();
        let title = if t.title.trim().is_empty() {
            branch.clone()
        } else {
            t.title.trim().to_string()
        };
        let body = default_pr_body(&root_p, &t, &branch);
        let compare = if url.is_empty() {
            String::new()
        } else {
            gitops::compare_url(&url, &host, &base, &branch, &title, &body)
        };
        Ok(serde_json::json!({
            "branch": branch,
            "base": base,
            "remote": remote_name,
            "host": host,
            "ahead": ahead,
            "hasUpstream": has_upstream,
            "supported": supported,
            "ghAvailable": gh_available,
            "compareUrl": compare,
            "defaultTitle": title,
            "defaultBody": body,
        }))
    })
    .await
    .map_err(|e| format!("准备 PR 信息失败：{e}"))?
}

/// 推送分支并返回打开 PR 创建页的链接（浏览器由前端 `openUrl` 打开）。
pub(crate) async fn task_pr_push_open(
    root: String,
    id: String,
    title: String,
    body: String,
) -> Result<serde_json::Value, String> {
    let t = tokio::task::spawn_blocking(
        move || -> Result<(Task, String, String, String, String), String> {
            let root_p = clean_dir(&root);
            let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
            let branch = t
                .branch
                .clone()
                .ok_or_else(|| "任务没有分支，无法创建 PR".to_string())?;
            let base = gitops::detect_main_pub(&root_p, &gitops::current_branch(&root_p));
            if branch == base {
                return Err("当前分支就是主分支，不需要创建 PR".to_string());
            }
            let remote = resolve_remote(&root_p, &branch)
                .ok_or_else(|| "没有配置远端仓库，先为仓库添加远端".to_string())?;
            gitops::git_push(&root_p, Some(&branch), true)?;
            let host = gitops::parse_remote_host(&remote.1).to_string();
            let url = gitops::compare_url(&remote.1, &host, &base, &branch, &title, &body);
            Ok((t, branch, base, remote.1, url))
        },
    )
    .await
    .map_err(|e| format!("推送失败：{e}"))??;
    let (_t, _branch, _base, _url, compare) = t;
    Ok(serde_json::json!({ "url": compare, "pushed": true }))
}

/// 用本机 `gh` 直接创建 PR（body 走 stdin，60 秒超时）。
pub(crate) async fn task_pr_create_gh(
    root: String,
    id: String,
    title: String,
    body: String,
) -> Result<serde_json::Value, String> {
    let out = tokio::task::spawn_blocking(move || -> Result<String, String> {
        let root_p = clean_dir(&root);
        let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        let branch = t.branch.clone().ok_or_else(|| "任务没有分支".to_string())?;
        let base = gitops::detect_main_pub(&root_p, &gitops::current_branch(&root_p));
        if branch == base {
            return Err("当前分支就是主分支，不需要创建 PR".to_string());
        }
        if !gh_available() {
            return Err(
                "未检测到已登录的 GitHub CLI（gh），请先安装 gh 并登录，或改用「推送并打开创建页」"
                    .to_string(),
            );
        }
        let mut cmd = hidden_command("gh");
        cmd.args([
            "pr",
            "create",
            "--base",
            &base,
            "--head",
            &branch,
            "--title",
            title.trim(),
            "--body-file",
            "-",
        ]);
        cmd.stdin(std::process::Stdio::piped());
        cmd.stdout(std::process::Stdio::piped());
        cmd.stderr(std::process::Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => "未安装 GitHub CLI（gh）".to_string(),
            _ => format!("启动 gh 失败：{e}"),
        })?;
        {
            let mut stdin = child
                .stdin
                .take()
                .ok_or_else(|| "gh 启动失败".to_string())?;
            use std::io::Write;
            stdin
                .write_all(body.as_bytes())
                .map_err(|e| format!("写入 PR 正文失败：{e}"))?;
            stdin.flush().ok();
        }
        let output = wait_with_timeout(&mut child, GH_TIMEOUT)
            .map_err(|e| format!("gh 创建 PR 超时或失败：{e}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            let msg = stderr.clone();
            if msg.to_lowercase().contains("not logged in") || msg.contains("auth") {
                return Err("gh 未登录，请先运行 `gh auth login`".to_string());
            }
            return Err(if msg.is_empty() {
                "gh 创建 PR 失败".to_string()
            } else {
                msg
            });
        }
        let url = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if url.is_empty() {
            return Err("gh 未返回 PR 链接".to_string());
        }
        Ok(url)
    })
    .await
    .map_err(|e| format!("创建 PR 失败：{e}"))??;
    Ok(serde_json::json!({ "url": out }))
}

#[cfg(not(windows))]
fn wait_with_timeout(
    child: &mut std::process::Child,
    _timeout: Duration,
) -> Result<std::process::Output, String> {
    let out = child.wait_with_output().map_err(|e| format!("{e}"))?;
    Ok(out)
}

#[cfg(windows)]
fn wait_with_timeout(
    child: &mut std::process::Child,
    timeout: Duration,
) -> Result<std::process::Output, String> {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|e| format!("{e}"))? {
            let stdout = child
                .stdout
                .take()
                .map(|mut s| {
                    let mut v = Vec::new();
                    std::io::Read::read_to_end(&mut s, &mut v).ok();
                    v
                })
                .unwrap_or_default();
            let stderr = child
                .stderr
                .take()
                .map(|mut s| {
                    let mut v = Vec::new();
                    std::io::Read::read_to_end(&mut s, &mut v).ok();
                    v
                })
                .unwrap_or_default();
            return Ok(std::process::Output {
                status,
                stdout,
                stderr,
            });
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            return Err("等待 gh 超时（60 秒）".to_string());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
