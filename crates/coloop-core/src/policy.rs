//! 策略模型与裁决：派发前预授权的规则集 + 路径/命令匹配。

use crate::knowledge::is_prompt_file;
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
                    crate::log_warn!("[policy] 警告：{e}，回退到内置策略");
                    Self::builtin()
                }
            }
        } else {
            Self::builtin()
        }
    }
}

/// 任务书引用的知识库文件与 Skill 文件：只读时放行。
/// 只认「全部路径都是 knowledge.md 或 .project-os/skills/**」的读取，
/// 混读其它 `.project-os` 文件仍按策略裁决。
fn is_knowledge_read(info: &PermissionInfo) -> bool {
    if info.outside || info.command.is_some() || info.rel_paths.is_empty() {
        return false;
    }
    let read_like = info.kind.eq_ignore_ascii_case("read")
        || info
            .tool
            .as_deref()
            .is_some_and(|t| t.to_lowercase().contains("read"));
    read_like
        && info
            .rel_paths
            .iter()
            .all(|p| is_prompt_file(p) || is_tool_file(p))
}

/// 工作区内复制的 Skill 文件（`.project-os/skills/**`），只读放行
pub fn is_tool_file(rel: &str) -> bool {
    let n = rel
        .trim()
        .trim_start_matches("./")
        .replace('\\', "/")
        .to_lowercase();
    let prefix = ".project-os/skills/";
    if !n.starts_with(prefix) || n.len() == prefix.len() {
        return false;
    }
    !n.split('/').any(|seg| seg == "..")
}

/// 高危命令片段（小写匹配）：命中即视为危险操作
const DANGEROUS_COMMANDS: &[(&str, &str)] = &[
    ("rm -rf", "递归强制删除"),
    ("rm -fr", "递归强制删除"),
    ("rm -r ", "递归删除"),
    ("del /f", "强制删除"),
    ("del /s", "递归删除"),
    ("rd /s", "递归删除目录"),
    ("rmdir /s", "递归删除目录"),
    ("remove-item -recurse", "递归删除"),
    ("remove-item -force", "强制删除"),
    ("format ", "格式化磁盘"),
    ("diskpart", "磁盘分区操作"),
    ("mkfs", "格式化文件系统"),
    ("dd if=", "裸磁盘写入"),
    ("git push", "推送到远端"),
    ("git reset --hard", "丢弃本地改动"),
    ("git clean -f", "清理未跟踪文件"),
    ("git checkout -- .", "丢弃工作区改动"),
    ("reg delete", "修改注册表"),
    ("reg add", "修改注册表"),
    ("shutdown", "关机 / 重启"),
    ("restart-computer", "重启系统"),
    ("stop-computer", "关机"),
    ("taskkill /f", "强制结束进程"),
    ("sc delete", "删除系统服务"),
    ("net user", "修改系统账户"),
    ("invoke-expression", "执行任意代码"),
    ("iex ", "执行任意代码"),
    ("-encodedcommand", "执行编码后的命令"),
    ("| sh", "管道执行脚本"),
    ("| bash", "管道执行脚本"),
    ("| powershell", "管道执行脚本"),
    ("sudo ", "提权执行"),
    ("chmod -r 777", "放宽文件权限"),
    ("npm publish", "对外发布"),
    ("pnpm publish", "对外发布"),
    ("cargo publish", "对外发布"),
    ("docker push", "对外发布"),
    ("gh release", "对外发布"),
];

/// 删除 / 销毁类工具或标题（小写匹配）
const DANGEROUS_TOOLS: &[&str] = &[
    "delete", "remove", "rmdir", "unlink", "destroy", "trash", "purge", "删除", "移除", "清空",
];

/// 高危判定：即使会话内已经批量放行，这类请求仍然必须人工确认。
/// 返回命中的原因；None 表示可以随批量放行。
pub fn dangerous_reason(info: &PermissionInfo) -> Option<String> {
    if let Some(cmd) = &info.command {
        let c = cmd.to_lowercase();
        if let Some((_, why)) = DANGEROUS_COMMANDS
            .iter()
            .find(|(needle, _)| c.contains(needle))
        {
            return Some(format!("高危命令（{why}）"));
        }
    }
    let text = format!("{} {}", info.tool.clone().unwrap_or_default(), info.title).to_lowercase();
    if DANGEROUS_TOOLS.iter().any(|n| text.contains(n)) {
        return Some("高危操作（删除 / 移除类）".to_string());
    }
    if info
        .rel_paths
        .iter()
        .any(|p| p == ".git" || p.starts_with(".git/"))
    {
        return Some("高危操作（写入 Git 内部目录）".to_string());
    }
    None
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
    if let Some(parent) = p.parent()
        && let Ok(pc) = std::fs::canonicalize(parent)
        && let Some(name) = p.file_name()
    {
        return pc.join(name);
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
    // 任务书引用的知识库文件与 Skill 文件：只读时放行，策略里的 `.project-os` 拒绝规则不拦它
    if is_knowledge_read(info) {
        return Verdict {
            decision: Action::Allow.as_str().to_string(),
            matched_rule: None,
            reason: "任务书知识库 / Skill 文件（只读）".to_string(),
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

/// 任务权限预设四档：映射到底层 policy 裁决，不改写 `policy.json`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionPreset {
    #[default]
    Supervised,
    AcceptEdits,
    Auto,
    Full,
}

impl PermissionPreset {
    pub fn as_str(self) -> &'static str {
        match self {
            PermissionPreset::Supervised => "supervised",
            PermissionPreset::AcceptEdits => "accept_edits",
            PermissionPreset::Full => "full",
            PermissionPreset::Auto => "auto",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "supervised" => Some(PermissionPreset::Supervised),
            "accept_edits" => Some(PermissionPreset::AcceptEdits),
            "auto" => Some(PermissionPreset::Auto),
            "full" => Some(PermissionPreset::Full),
            _ => None,
        }
    }

    /// 界面短名
    pub fn label(self) -> &'static str {
        match self {
            PermissionPreset::Supervised => "受监督",
            PermissionPreset::AcceptEdits => "自动接受修改",
            PermissionPreset::Auto => "自动",
            PermissionPreset::Full => "完全访问",
        }
    }

    /// 档位说明（弹窗 / 安全页 supporting text）
    pub fn hint(self) -> &'static str {
        match self {
            PermissionPreset::Supervised => "工作区内读取放行，其余一律询问；高危、跨板块都问",
            PermissionPreset::AcceptEdits => {
                "工作区内普通修改自动放行；命令、网络等仍询问，高危、跨板块仍问"
            }
            PermissionPreset::Auto => {
                "读取 / 修改 / 命令 / 网络的非高危请求自动放行；高危、跨板块仍问"
            }
            PermissionPreset::Full => "全部自动放行（含高危、跨板块），范围申请直接回复无需申请",
        }
    }
}

/// 预设在 `ask` 情况下是否放行该请求；deny / allow 由 policy 先行裁决，预设不能越过。
pub fn preset_allows(
    preset: PermissionPreset,
    info: &PermissionInfo,
    danger: Option<&str>,
) -> bool {
    match preset {
        PermissionPreset::Supervised => false,
        PermissionPreset::AcceptEdits => danger.is_none() && info.kind.eq_ignore_ascii_case("edit"),
        PermissionPreset::Auto => danger.is_none(),
        PermissionPreset::Full => true,
    }
}

/// 统一裁决：policy 硬规则 → 板块沙箱 → 预设档位。返回 `(decision, reason)`，
/// `decision` 取值 `allow` / `deny` / `ask`。
///
/// - `sector_outside`：请求路径是否超出所选板块范围（知识库 / Skill 只读文件已豁免）；
/// - `sector_scopes`：当前生效的板块目录（用于弹窗说明）；
/// - `allow_all`：会话内已选「本会话无限制」（语义不变，高危除外）；
/// - `reject_all`：自检模式，一律拒绝。
#[allow(clippy::too_many_arguments)]
pub fn decide_with_preset(
    policy: &Policy,
    preset: PermissionPreset,
    info: &PermissionInfo,
    danger: Option<&str>,
    sector_outside: bool,
    sector_scopes: &[String],
    allow_all: bool,
    reject_all: bool,
) -> (String, String) {
    if reject_all {
        return ("deny".to_string(), "自检模式：一律拒绝".to_string());
    }
    let v = evaluate(policy, info);
    if v.decision == "deny" {
        return (v.decision, v.reason);
    }
    if v.decision == "allow" {
        return (v.decision, v.reason);
    }
    // 命中 ask：先套板块沙箱，再套预设
    let unlimited = allow_all && danger.is_none();
    if sector_outside {
        if preset == PermissionPreset::Full || unlimited {
            return (
                "allow".to_string(),
                format!("允许跨出板块限制（{}）", sector_scopes.join("、")),
            );
        }
        return (
            "ask".to_string(),
            format!("当前仅允许 {}", sector_scopes.join("、")),
        );
    }
    if unlimited {
        return (
            "allow".to_string(),
            "批量放行（本会话内全部允许）".to_string(),
        );
    }
    if preset_allows(preset, info, danger) {
        let reason = match preset {
            PermissionPreset::AcceptEdits => "权限预设：自动接受修改（edit）",
            PermissionPreset::Auto => "权限预设：自动放行（非高危）",
            PermissionPreset::Full => "权限预设：完全访问",
            PermissionPreset::Supervised => "权限预设：受监督",
        };
        return ("allow".to_string(), reason.to_string());
    }
    ("ask".to_string(), v.reason)
}

/// 板块沙箱：`scope` 为相对工作区的板块目录（`"."` 表示根目录直属文件）。
/// 判断一个相对路径是否落在该板块内。
pub fn path_in_scope(scope: &str, rel: &str) -> bool {
    let scope = scope.trim_matches('/').replace('\\', "/").to_lowercase();
    let rel = rel
        .trim_start_matches("./")
        .replace('\\', "/")
        .to_lowercase();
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
#[path = "policy_tests.rs"]
mod tests;
