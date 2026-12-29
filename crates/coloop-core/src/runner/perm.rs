use crate::policy::{PermissionInfo, rel_to_workspace};
use serde_json::Value;
use std::path::{Path, PathBuf};

use super::types::PermRecord;
use std::time::Duration;
fn kind_from_str(k: &str) -> Option<&'static str> {
    match k {
        "read" => Some("read"),
        "edit" | "delete" | "move" => Some("edit"),
        "execute" => Some("execute"),
        "fetch" => Some("fetch"),
        "search" => Some("read"),
        _ => None,
    }
}

fn infer_kind(tc: &Value) -> String {
    if let Some(k) = tc.get("kind").and_then(|v| v.as_str())
        && let Some(s) = kind_from_str(k)
    {
        return s.to_string();
    }
    let t = format!(
        "{} {}",
        tc.get("name").and_then(|v| v.as_str()).unwrap_or(""),
        tc.get("title").and_then(|v| v.as_str()).unwrap_or("")
    )
    .to_lowercase();
    if t.contains("bash")
        || t.contains("shell")
        || t.contains("powershell")
        || t.contains("execute")
        || t.contains("terminal")
    {
        "execute".into()
    } else if t.contains("write")
        || t.contains("edit")
        || t.contains("delete")
        || t.contains("move")
        || t.contains("create")
    {
        "edit".into()
    } else if t.contains("read")
        || t.contains("glob")
        || t.contains("grep")
        || t.contains("list")
        || t.contains("search")
    {
        "read".into()
    } else if t.contains("fetch") || t.contains("web") {
        "fetch".into()
    } else {
        "other".into()
    }
}

/// 解析权限请求参数（兼容 ACP v1 标准与 WorkBuddy 的 `subject.toolCall` 形状）
pub(super) fn parse_perm(params: &Value, workspace: &Path) -> PermissionInfo {
    let tc = params
        .get("toolCall")
        .or_else(|| params.get("subject").and_then(|s| s.get("toolCall")))
        .cloned()
        .unwrap_or(Value::Null);

    let title = tc
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let name = tc
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let kind = infer_kind(&tc);

    let mut paths: Vec<PathBuf> = vec![];
    if let Some(arr) = tc.get("locations").and_then(|v| v.as_array()) {
        for l in arr {
            if let Some(p) = l.get("path").and_then(|v| v.as_str()) {
                paths.push(PathBuf::from(p));
            }
        }
    }
    let raw_input = tc.get("rawInput");
    if paths.is_empty()
        && let Some(p) = raw_input
            .and_then(|r| r.get("path").or_else(|| r.get("file_path")))
            .and_then(|v| v.as_str())
    {
        paths.push(PathBuf::from(p));
    }
    let command = raw_input
        .and_then(|r| r.get("command"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    // WorkBuddy 的 subject.toolCall 没有 name，title 形如 "Write <路径>"——取首词作工具名
    let tool = name.or_else(|| {
        let first = title.split_whitespace().next().unwrap_or("");
        if first.is_empty() {
            None
        } else {
            Some(first.to_lowercase())
        }
    });

    let mut rel_paths = vec![];
    let mut outside = false;
    for p in &paths {
        match rel_to_workspace(workspace, p) {
            Some(r) => rel_paths.push(r),
            None => outside = true,
        }
    }
    PermissionInfo {
        tool,
        kind,
        title,
        paths,
        rel_paths,
        outside,
        command,
    }
}

/// 从 `options` 里挑 allow_once / reject_once 的 optionId
pub(super) fn pick_option(params: &Value, want_allow: bool) -> Option<String> {
    let opts = params.get("options").and_then(|v| v.as_array())?;
    let want_kind = if want_allow {
        "allow_once"
    } else {
        "reject_once"
    };
    let oid = |o: &Value| -> Option<String> {
        o.get("optionId")
            .or_else(|| o.get("option_id"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    };
    if let Some(found) = opts
        .iter()
        .find(|o| o.get("kind").and_then(|v| v.as_str()) == Some(want_kind))
        && let Some(id) = oid(found)
    {
        return Some(id);
    }
    // 兜底：按 optionId 文本匹配（如 allow-once / reject-once）
    let needle = if want_allow { "allow" } else { "reject" };
    opts.iter().find_map(|o| {
        let id = oid(o)?;
        let l = id.to_lowercase();
        if l.contains(needle) && (l.contains("once") || l == "allow" || l == "reject") {
            Some(id)
        } else {
            None
        }
    })
}

pub(super) fn ask_human_interactive(rec: &PermRecord, timeout_secs: u64) -> (bool, String) {
    use std::io::Write;
    eprintln!("\n[CoLoop] 权限请求待确认：");
    eprintln!(
        "  工具: {} / 类别: {}",
        rec.tool.clone().unwrap_or_else(|| "-".into()),
        rec.kind
    );
    if !rec.title.is_empty() {
        eprintln!("  标题: {}", rec.title);
    }
    if !rec.paths.is_empty() {
        eprintln!("  路径: {}", rec.paths.join(", "));
    }
    if let Some(c) = &rec.command {
        eprintln!("  命令: {c}");
    }
    eprint!("  允许本次执行? [y/N] ({timeout_secs}s 超时自动拒绝): ");
    let _ = std::io::stderr().flush();

    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line).is_ok() {
            let _ = tx.send(line);
        }
    });
    match rx.recv_timeout(Duration::from_secs(timeout_secs)) {
        Ok(line) => {
            let a = line.trim().to_ascii_lowercase();
            if a == "y" || a == "yes" {
                (true, "人工确认放行".to_string())
            } else {
                (false, "人工拒绝".to_string())
            }
        }
        Err(_) => (false, format!("{timeout_secs} 秒无响应，自动拒绝")),
    }
}
