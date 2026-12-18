//! 策略模型与裁决：派发前预授权的规则集 + 路径/命令匹配。

use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Allow,
    Deny,
    #[default]
    Ask,
}

impl Action {
    pub fn as_str(&self) -> &'static str {
        match self {
            Action::Allow => "allow",
            Action::Deny => "deny",
            Action::Ask => "ask",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Rule {
    #[serde(default)]
    pub action: Action,
    /// 工具类别或工具名：read / edit / execute / fetch / other / * （不区分大小写）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// 相对工作区的路径 glob（如 `src/**`、`.project-os/**`）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// 命令文本 glob（只对 execute 生效，如 `rm -rf*`）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Policy {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub default: Action,
    #[serde(default)]
    pub rules: Vec<Rule>,
}

fn default_version() -> u32 {
    1
}

impl Default for Policy {
    fn default() -> Self {
        Self::builtin()
    }
}

impl Policy {
    /// 内置默认策略：工作区内 read 放行，其余一律 ask；
    /// `.project-os/` 被拒绝写入（防 Agent 改策略/审计）
    pub fn builtin() -> Self {
        Policy {
            version: 1,
            default: Action::Ask,
            rules: vec![
                Rule {
                    action: Action::Deny,
                    tool: None,
                    path: Some(".project-os/**".to_string()),
                    command: None,
                },
                Rule {
                    action: Action::Deny,
                    tool: None,
                    path: Some(".codebuddy/**".to_string()),
                    command: None,
                },
                Rule {
                    action: Action::Allow,
                    tool: Some("read".to_string()),
                    path: Some("**".to_string()),
                    command: None,
                },
                Rule {
                    action: Action::Deny,
                    tool: Some("execute".to_string()),
                    path: None,
                    command: Some("rm -rf*".to_string()),
                },
                Rule {
                    action: Action::Deny,
                    tool: Some("execute".to_string()),
                    path: None,
                    command: Some("git push --force*".to_string()),
                },
                Rule {
                    action: Action::Deny,
                    tool: Some("execute".to_string()),
                    path: None,
                    command: Some("*curl *| sh*".to_string()),
                },
            ],
        }
    }

    pub fn load(path: &Path) -> std::result::Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("读取策略失败: {e}"))?;
        serde_json::from_str(&text).map_err(|e| format!("解析策略失败: {e}"))
    }

    /// 从工作区加载 `.project-os/policy.json`，不存在时用内置策略
    pub fn load_for_workspace(workspace: &Path) -> Self {
        let p = workspace.join(".project-os").join("policy.json");
        if p.exists() {
            match Self::load(&p) {
                Ok(pol) => pol,
                Err(e) => {
                    eprintln!("[policy] 警告：{e}，回退到内置策略");
                    Self::builtin()
                }
            }
        } else {
            Self::builtin()
        }
    }
}

/// 从权限请求中抽取的裁决所需信息
#[derive(Debug, Clone, Default)]
pub struct PermissionInfo {
    pub tool: Option<String>,
    /// read / edit / execute / fetch / other
    pub kind: String,
    pub title: String,
    pub paths: Vec<PathBuf>,
    /// 规范化后的相对路径（工作区外为 None）
    pub rel_paths: Vec<String>,
    pub outside: bool,
    pub command: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Verdict {
    pub decision: String,
    pub matched_rule: Option<usize>,
    pub reason: String,
}

fn norm_lexical(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// 规范化路径：能 canonicalize 就 canonicalize，否则按父目录 canonicalize + 文件名
pub fn normalize_path(p: &Path) -> PathBuf {
    if let Ok(c) = std::fs::canonicalize(p) {
        return c;
    }
    if let Some(parent) = p.parent() {
        if let Ok(pc) = std::fs::canonicalize(parent) {
            if let Some(name) = p.file_name() {
                return pc.join(name);
            }
        }
    }
    norm_lexical(p)
}

/// 把请求路径相对化到工作区；工作区外返回 None
pub fn rel_to_workspace(workspace: &Path, p: &Path) -> Option<String> {
    let ws = normalize_path(workspace);
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        ws.join(p)
    };
    let n = normalize_path(&abs);
    let ws_s = ws.to_string_lossy().replace('\\', "/").to_lowercase();
    let n_s = n.to_string_lossy().replace('\\', "/").to_lowercase();
    let rel = if n_s == ws_s {
        String::new()
    } else if let Some(rest) = n_s.strip_prefix(&(ws_s.clone() + "/")) {
        rest.to_string()
    } else {
        return None;
    };
    Some(rel)
}

fn glob_match(pattern: &str, value: &str) -> bool {
    match globset::GlobBuilder::new(pattern)
        .literal_separator(false)
        .case_insensitive(true)
        .build()
    {
        Ok(g) => g.compile_matcher().is_match(value),
        Err(_) => pattern.eq_ignore_ascii_case(value),
    }
}

fn rule_matches(rule: &Rule, info: &PermissionInfo) -> bool {
    if rule.tool.is_none() && rule.path.is_none() && rule.command.is_none() {
        return false; // 空规则不匹配任何请求
    }
    if let Some(t) = &rule.tool {
        let t = t.trim().to_ascii_lowercase();
        if t != "*" {
            let tool_hit = info
                .tool
                .as_deref()
                .map(|x| x.eq_ignore_ascii_case(&t))
                .unwrap_or(false);
            let kind_hit = info.kind.eq_ignore_ascii_case(&t);
            if !tool_hit && !kind_hit {
                return false;
            }
        }
    }
    if let Some(g) = &rule.path {
        let hit = info.rel_paths.iter().any(|rp| glob_match(g, rp));
        if !hit {
            return false;
        }
    }
    if let Some(g) = &rule.command {
        match &info.command {
            Some(cmd) if glob_match(g, cmd) => {}
            _ => return false,
        }
    }
    true
}

/// 对一次权限请求做裁决。
/// 硬规则：只要任一路径在工作区外 → 无条件拒绝（策略不能放开工作区外）。
pub fn evaluate(policy: &Policy, info: &PermissionInfo) -> Verdict {
    if info.outside {
        return Verdict {
            decision: Action::Deny.as_str().to_string(),
            matched_rule: None,
            reason: "路径在工作区之外（硬拒绝）".to_string(),
        };
    }
    for (i, rule) in policy.rules.iter().enumerate() {
        if rule_matches(rule, info) {
            return Verdict {
                decision: rule.action.as_str().to_string(),
                matched_rule: Some(i),
                reason: format!("命中规则 #{}", i),
            };
        }
    }
    Verdict {
        decision: policy.default.as_str().to_string(),
        matched_rule: None,
        reason: "默认策略".to_string(),
    }
}

/// 板块沙箱：`scope` 为相对工作区的板块目录（`"."` 表示根目录直属文件）。
/// 判断一个相对路径是否落在该板块内。
pub fn path_in_scope(scope: &str, rel: &str) -> bool {
    let scope = scope.trim_matches('/').replace('\\', "/").to_lowercase();
    let rel = rel.trim_start_matches("./").replace('\\', "/").to_lowercase();
    if scope.is_empty() || scope == "." {
        return !rel.contains('/');
    }
    rel == scope || rel.starts_with(&format!("{scope}/"))
}

/// 项目策略文件路径
pub fn policy_path(workspace: &Path) -> PathBuf {
    workspace.join(".project-os").join("policy.json")
}

/// 策略来源：`project`（.project-os/policy.json 存在且可解析）或 `builtin`
pub fn policy_source(workspace: &Path) -> &'static str {
    let p = policy_path(workspace);
    if p.exists() && Policy::load(&p).is_ok() {
        "project"
    } else {
        "builtin"
    }
}

/// 把内置策略写成 `.project-os/policy.json` 模板（已存在则不覆盖），返回路径
pub fn write_policy_template(workspace: &Path) -> std::result::Result<PathBuf, String> {
    let p = policy_path(workspace);
    if p.exists() {
        return Ok(p);
    }
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("创建目录失败: {e}"))?;
    }
    let text = serde_json::to_string_pretty(&Policy::builtin())
        .map_err(|e| format!("序列化策略失败: {e}"))?;
    std::fs::write(&p, text).map_err(|e| format!("写入策略失败: {e}"))?;
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(kind: &str, rel: &str) -> PermissionInfo {
        PermissionInfo {
            tool: Some(kind.to_string()),
            kind: kind.to_string(),
            title: String::new(),
            paths: vec![],
            rel_paths: vec![rel.to_string()],
            outside: false,
            command: None,
        }
    }

    #[test]
    fn builtin_allows_ws_read() {
        let p = Policy::builtin();
        assert_eq!(evaluate(&p, &info("read", "src/main.rs")).decision, "allow");
    }

    #[test]
    fn builtin_denies_project_os() {
        let p = Policy::builtin();
        assert_eq!(
            evaluate(&p, &info("edit", ".project-os/policy.json")).decision,
            "deny"
        );
    }

    #[test]
    fn outside_denied_hard() {
        let p = Policy::builtin();
        let mut i = info("read", "");
        i.outside = true;
        assert_eq!(evaluate(&p, &i).decision, "deny");
    }

    #[test]
    fn sector_scope_basics() {
        assert!(path_in_scope("src/components", "src/components/App.vue"));
        assert!(!path_in_scope("src/components", "src/main.js"));
        assert!(!path_in_scope("src/components", "src/components-x/a.js"));
        assert!(path_in_scope(".", "README.md"));
        assert!(!path_in_scope(".", "docs/guide.md"));
    }

    #[test]
    fn dangerous_command_denied() {
        let p = Policy::builtin();
        let mut i = info("execute", "");
        i.command = Some("rm -rf /".to_string());
        assert_eq!(evaluate(&p, &i).decision, "deny");
    }
}
