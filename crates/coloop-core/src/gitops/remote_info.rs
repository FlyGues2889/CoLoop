use crate::project::{clean_root, detect_main};
use std::path::Path;

use super::base::git_run;
use super::remote::git_remotes;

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
        &["log", &format!("-{}", limit), "--format=%h %s", branch],
    )
    .unwrap_or_default()
}

/// 读取指定远端的 URL（未配置返回 None）
pub fn remote_url(root: &Path, remote: &str) -> Option<String> {
    git_run(
        &clean_root(root),
        &["config", "--get", &format!("remote.{remote}.url")],
    )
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
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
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
