use crate::policy::path_in_scope;
use std::path::{Path, PathBuf};
use std::time::Duration;
pub struct ScopeNormalizeResult {
    pub paths: Vec<String>,
    pub rejected: Vec<String>,
}

/// 把 AI 申请的路径规范化为相对工作区的范围项；工作区外路径与受保护目录记入 rejected，不进入申请列表
pub fn normalize_scope_request(workspace: &Path, raw_paths: &[String]) -> ScopeNormalizeResult {
    let mut out: Vec<String> = Vec::new();
    let mut bad: Vec<String> = Vec::new();
    for raw in raw_paths {
        let p = raw.trim();
        if p.is_empty() {
            continue;
        }
        let cleaned = p.replace('\\', "/");
        let rel = if cleaned == "." || cleaned == "./" {
            ".".to_string()
        } else {
            match relative_path(workspace, p) {
                Some(r) => r,
                None => {
                    bad.push(format!("`{p}` 不在工作区内"));
                    continue;
                }
            }
        };
        let rel = rel
            .trim_start_matches("./")
            .trim_end_matches('/')
            .to_string();
        if rel.is_empty() {
            continue;
        }
        if is_protected_path(&rel) {
            bad.push(format!("`{p}` 属于受保护路径，不能申请修改"));
            continue;
        }
        if !out.iter().any(|x| x.eq_ignore_ascii_case(&rel)) {
            out.push(rel);
        }
    }
    ScopeNormalizeResult {
        paths: out,
        rejected: bad,
    }
}

/// 被忽略的路径说明（受保护路径 / 工作区外路径）
pub fn rejected_note(rejected: &[String]) -> String {
    if rejected.is_empty() {
        String::new()
    } else {
        format!("（以下路径不能申请，已忽略：{}）", rejected.join("；"))
    }
}

/// 弹窗前对一次范围申请的判定
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScopePrecheck {
    /// 没有有效路径（未提供路径，或全部被忽略）
    NothingRequested {
        message: String,
        rejected: Vec<String>,
    },
    /// 当前任务没有板块修改范围限制，无需申请
    NoRestriction {
        message: String,
        rejected: Vec<String>,
    },
    /// 申请的有效路径都已在允许范围内
    AlreadyInScope {
        message: String,
        rejected: Vec<String>,
    },
    /// 存在范围外路径，需要弹窗让用户审批
    NeedsApproval {
        needed: Vec<String>,
        rejected: Vec<String>,
        rejected_note: String,
    },
}

/// 合并规范化、忽略过滤与“已在范围内 / 无限制”判断；只有 `NeedsApproval` 才应弹窗
pub fn precheck_scope_request(
    workspace: &Path,
    current_scopes: &[String],
    raw_paths: &[String],
) -> ScopePrecheck {
    let normalized = normalize_scope_request(workspace, raw_paths);
    let paths = normalized.paths;
    let rejected = normalized.rejected;
    let note = rejected_note(&rejected);
    if paths.is_empty() && rejected.is_empty() {
        return ScopePrecheck::NothingRequested {
            message: "未提供有效的路径（paths 需要相对工作区根目录的目录或文件路径）".to_string(),
            rejected,
        };
    }
    if current_scopes.is_empty() {
        return ScopePrecheck::NoRestriction {
            message: format!(
                "当前任务没有板块修改范围限制，不需要额外申请，可以直接在项目内工作。{note}"
            ),
            rejected,
        };
    }
    if !paths.is_empty() {
        let needed: Vec<String> = paths
            .iter()
            .filter(|p| !already_in_scope(current_scopes, p))
            .cloned()
            .collect();
        if needed.is_empty() {
            return ScopePrecheck::AlreadyInScope {
                message: format!(
                    "申请的路径已在当前允许修改范围内，无需额外申请。当前允许范围：{}。{note}",
                    current_scopes.join("、")
                ),
                rejected,
            };
        }
        return ScopePrecheck::NeedsApproval {
            needed,
            rejected,
            rejected_note: note,
        };
    }
    ScopePrecheck::NothingRequested {
        message: format!("以下路径无法申请，已忽略：{}。", rejected.join("；")),
        rejected,
    }
}

/// 相对工作区路径（保留大小写以便展示）；工作区外返回 None
fn relative_path(workspace: &Path, raw: &str) -> Option<String> {
    let ws = crate::policy::normalize_path(workspace);
    let abs = if Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        ws.join(raw)
    };
    let n = crate::policy::normalize_path(&abs);
    let ws_disp = ws.to_string_lossy().replace('\\', "/");
    let n_disp = n.to_string_lossy().replace('\\', "/");
    let ws_low = ws_disp.to_lowercase();
    let n_low = n_disp.to_lowercase();
    if n_low == ws_low {
        return Some(".".to_string());
    }
    if !n_low.starts_with(&format!("{ws_low}/")) {
        return None;
    }
    let skip = ws_low.chars().count() + 1;
    Some(n_disp.chars().skip(skip).collect())
}

fn is_protected_path(rel: &str) -> bool {
    let n = rel.replace('\\', "/").to_ascii_lowercase();
    let n = n.trim_start_matches("./").trim_end_matches('/');
    [".project-os", ".codebuddy", ".git"]
        .iter()
        .any(|p| n == *p || n.starts_with(&format!("{p}/")))
}

pub fn already_in_scope(scopes: &[String], path: &str) -> bool {
    scopes.iter().any(|sc| path_in_scope(sc, path))
}

/// 一次范围申请等待到的决定
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeDecision {
    Approved,
    Denied,
    TimedOut,
    Cancelled,
}

/// 等待用户决定（批准 / 拒绝 / 超时 / 通道关闭），供桌面端和测试复用
pub fn await_scope_decision(
    rx: &std::sync::mpsc::Receiver<bool>,
    timeout: Duration,
) -> ScopeDecision {
    match rx.recv_timeout(timeout) {
        Ok(true) => ScopeDecision::Approved,
        Ok(false) => ScopeDecision::Denied,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => ScopeDecision::TimedOut,
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => ScopeDecision::Cancelled,
    }
}

/// 决定生效后的范围结果：只有批准才会追加路径
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeDecisionOutcome {
    pub approved: bool,
    pub scopes: Vec<String>,
    pub added: Vec<String>,
}

pub fn resolve_scope_decision(
    current: &[String],
    needed: &[String],
    decision: ScopeDecision,
) -> ScopeDecisionOutcome {
    if decision != ScopeDecision::Approved {
        return ScopeDecisionOutcome {
            approved: false,
            scopes: current.to_vec(),
            added: Vec::new(),
        };
    }
    let mut scopes = current.to_vec();
    let mut added = Vec::new();
    for p in needed {
        let p = p.trim();
        if p.is_empty() || scopes.iter().any(|x| x.eq_ignore_ascii_case(p)) {
            continue;
        }
        scopes.push(p.to_string());
        added.push(p.to_string());
    }
    ScopeDecisionOutcome {
        approved: true,
        scopes,
        added,
    }
}

/// 把批准的额外范围合并进任务的 `extra_scopes`（去重、忽略大小写）
pub fn merge_extra_scopes(extra: &mut Vec<String>, added: &[String]) {
    for p in added {
        let p = p.trim();
        if !p.is_empty() && !extra.iter().any(|x| x.eq_ignore_ascii_case(p)) {
            extra.push(p.to_string());
        }
    }
}
