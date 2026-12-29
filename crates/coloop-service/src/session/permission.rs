use coloop_core::policy::{PermissionInfo, PermissionPreset, Policy, rel_to_workspace};
use coloop_core::reply::ReplyTracker;
use coloop_core::runner::{ElicitationHandler, EventHandler, PermRecord, PermissionMode};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
pub(crate) struct State {
    pub(crate) agent_id: String,
    pub(crate) policy: Policy,
    pub(crate) mode: PermissionMode,
    pub(crate) session_id: String,
    /// 最新一轮助手回答（不拼接历史轮次、回放消息与重复下发）
    pub(crate) reply: ReplyTracker,
    /// 正在 `session/load` 回放历史会话：回放期间的通知不进入回复、审计与实时事件
    pub(crate) replaying: bool,
    pub(crate) perms: Vec<PermRecord>,
    pub(crate) updates: usize,
    pub(crate) stop_reason: String,
    pub(crate) audit: Option<Arc<coloop_core::audit::AuditStore>>,
    pub(crate) on_event: Option<EventHandler>,
    pub(crate) elicitation_handler: Option<ElicitationHandler>,
    pub(crate) sector_scopes: Vec<String>,
    /// 权限预设
    pub(crate) permission_preset: PermissionPreset,
    pub(crate) allow_all: bool,
    pub(crate) last_activity: std::time::Instant,
    pub(crate) pending_asks: usize,
    /// 握手 / 恢复会话阶段的致命错误（如 Agent 不支持 session/load）
    pub(crate) fatal: Option<String>,
}

pub(crate) fn kind_from_str(k: &str) -> Option<&'static str> {
    match k {
        "read" => Some("read"),
        "edit" | "delete" | "move" => Some("edit"),
        "execute" => Some("execute"),
        "fetch" => Some("fetch"),
        "search" => Some("read"),
        _ => None,
    }
}

pub(crate) fn infer_kind(tc: &Value) -> String {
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
pub(crate) fn parse_perm(params: &Value, workspace: &Path) -> PermissionInfo {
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

    // WorkBuddy 的 subject.toolCall 没有 name，title 形如 "Write <workspace>..."——取首词作工具名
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

/// 内置 coloop 的范围申请工具本身不直接读写项目文件，是否放行由之后的 scope-request 弹窗决定。
/// 自动放行它的通用权限确认，避免多弹一层权限框，或用户选“本会话无限制”后跳过范围弹窗。
pub(crate) fn is_coloop_scope_tool(info: &PermissionInfo) -> bool {
    if info.kind != "other" || !info.rel_paths.is_empty() {
        return false;
    }
    let title = info.title.to_lowercase();
    let tool = info.tool.as_deref().unwrap_or("").to_lowercase();
    let server = coloop_core::scope_mcp::SERVER_NAME;
    let tool_name = coloop_core::scope_mcp::TOOL_NAME;
    (tool == server || title.contains(&format!("{server} /"))) && title.contains(tool_name)
}

/// 从 `options` 里挑 allow_once / reject_once 的 optionId
pub(crate) fn pick_option(params: &Value, want_allow: bool) -> Option<String> {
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
