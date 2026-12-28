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
        if let Some((_, why)) = DANGEROUS_COMMANDS.iter().find(|(needle, _)| c.contains(needle)) {
            return Some(format!("高危命令（{why}）"));
        }
    }
    let text = format!(
        "{} {}",
        info.tool.clone().unwrap_or_default(),
        info.title
    )
    .to_lowercase();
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
            PermissionPreset::AcceptEdits => "工作区内普通修改自动放行；命令、网络等仍询问，高危、跨板块仍问",
            PermissionPreset::Auto => "读取 / 修改 / 命令 / 网络的非高危请求自动放行；高危、跨板块仍问",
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
        PermissionPreset::AcceptEdits => {
            danger.is_none() && info.kind.eq_ignore_ascii_case("edit")
        }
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
        return ("allow".to_string(), "批量放行（本会话内全部允许）".to_string());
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

    #[test]
    fn knowledge_file_readable_but_project_os_still_denied() {
        let p = Policy::builtin();
        assert_eq!(
            evaluate(&p, &info("read", ".project-os/knowledge.md")).decision,
            "allow"
        );
        // 顺带读别的 .project-os 文件不算知识库读取
        let mut mixed = info("read", ".project-os/knowledge.md");
        mixed.rel_paths.push(".project-os/policy.json".to_string());
        assert_eq!(evaluate(&p, &mixed).decision, "deny");
        assert_eq!(
            evaluate(&p, &info("edit", ".project-os/knowledge.md")).decision,
            "deny"
        );
    }

    #[test]
    fn contract_file_readable_but_not_writable() {
        let p = Policy::builtin();
        assert_eq!(
            evaluate(&p, &info("read", ".project-os/contract.md")).decision,
            "allow"
        );
        assert_eq!(
            evaluate(&p, &info("edit", ".project-os/contract.md")).decision,
            "deny"
        );
        let mut mixed = info("read", ".project-os/contract.md");
        mixed.rel_paths.push(".project-os/contracts.json".to_string());
        assert_eq!(evaluate(&p, &mixed).decision, "deny");
    }

    #[test]
    fn skill_files_readable_but_other_project_os_still_denied() {
        let p = Policy::builtin();
        assert_eq!(
            evaluate(&p, &info("read", ".project-os/skills/apple-design/SKILL.md")).decision,
            "allow"
        );
        let mut both = info("read", ".project-os/knowledge.md");
        both.rel_paths.push(".project-os/skills/ux-writer/SKILL.md".to_string());
        assert_eq!(evaluate(&p, &both).decision, "allow");

        // Skill 只读放行，写入仍拒绝
        assert_eq!(
            evaluate(&p, &info("edit", ".project-os/skills/apple-design/SKILL.md")).decision,
            "deny"
        );
        // 混读其它 .project-os 文件拒绝
        let mut mixed = info("read", ".project-os/skills/apple-design/SKILL.md");
        mixed.rel_paths.push(".project-os/policy.json".to_string());
        assert_eq!(evaluate(&p, &mixed).decision, "deny");
        // 相似前缀与目录穿越不算 Skill 文件
        assert_eq!(
            evaluate(&p, &info("read", ".project-os/skills-evil/a.md")).decision,
            "deny"
        );
        assert!(!is_tool_file(".project-os/skills"));
        assert!(!is_tool_file(".project-os/skills/../policy.json"));
        assert!(is_tool_file(".project-os/skills/apple-design/SKILL.md"));
    }

    #[test]
    fn dangerous_reason_flags_high_risk_only() {
        let mut rm = info("execute", "");
        rm.command = Some("Remove-Item -Recurse build".to_string());
        assert!(dangerous_reason(&rm).is_some());

        let mut del = info("edit", "src/a.rs");
        del.title = "Delete src/a.rs".to_string();
        assert!(dangerous_reason(&del).is_some());

        let git = info("edit", ".git/config");
        assert!(dangerous_reason(&git).is_some());

        let mut ok = info("edit", "src/a.rs");
        ok.title = "Write src/a.rs".to_string();
        assert!(dangerous_reason(&ok).is_none());
    }

    #[test]
    fn preset_parse_and_labels() {
        assert_eq!(PermissionPreset::parse("auto"), Some(PermissionPreset::Auto));
        assert_eq!(PermissionPreset::parse("full").unwrap().as_str(), "full");
        assert!(PermissionPreset::parse("bogus").is_none());
        assert_eq!(PermissionPreset::Full.label(), "完全访问");
        assert_eq!(PermissionPreset::Supervised.as_str(), "supervised");
    }

    #[test]
    fn presets_decision_matrix() {
        let p = Policy::builtin();
        let scopes: Vec<String> = vec!["src".to_string()];
        // (kind, rel, command, sector_outside, outside, danger)
        let cases: Vec<(&str, &str, Option<&str>, bool, bool, Option<&str>)> = vec![
            ("read", "src/a.rs", None, false, false, None), // 普通 read
            ("edit", "src/a.rs", None, false, false, None), // 普通 edit
            ("execute", "ls", None, false, false, None), // 普通 execute
            ("execute", "", Some("Remove-Item -Recurse build"), false, false, Some("高危操作（删除 / 移除类）")), // 高危命令
            ("edit", "other/x.rs", None, true, false, None), // 跨板块
            ("edit", ".project-os/policy.json", None, false, false, None), // .project-os 写入
            ("read", "/etc/passwd", None, false, true, None), // 工作区外
        ];
        // 每场景四档预期：supervised / accept_edits / auto / full
        let expected: Vec<[&str; 4]> = vec![
            ["allow", "allow", "allow", "allow"],
            ["ask", "allow", "allow", "allow"],
            ["ask", "ask", "allow", "allow"],
            ["ask", "ask", "ask", "allow"],
            ["ask", "ask", "ask", "allow"],
            ["deny", "deny", "deny", "deny"],
            ["deny", "deny", "deny", "deny"],
        ];
        for (idx, (kind, rel, cmd, sector_outside, outside, danger)) in
            cases.iter().enumerate()
        {
            let mut i = info(kind, rel);
            i.command = cmd.map(|s| s.to_string());
            i.outside = *outside;
            let danger = danger.map(|s| s.to_string());
            for (pi, preset) in [
                PermissionPreset::Supervised,
                PermissionPreset::AcceptEdits,
                PermissionPreset::Auto,
                PermissionPreset::Full,
            ]
            .iter()
            .enumerate()
            {
                let (decision, _) = decide_with_preset(
                    &p,
                    *preset,
                    &i,
                    danger.as_deref(),
                    *sector_outside,
                    &scopes,
                    false,
                    false,
                );
                assert_eq!(decision, expected[idx][pi], "case {idx} preset {preset:?}");
            }
        }
    }

    #[test]
    fn allow_all_still_blocks_danger_and_deny_keeps_winning() {
        let p = Policy::builtin();
        let scopes: Vec<String> = vec!["src".to_string()];
        // 会话无限制 + 高危：仍询问
        let mut danger = info("execute", "");
        danger.command = Some("Remove-Item -Recurse build".to_string());
        let d = dangerous_reason(&danger);
        let (decision, _) =
            decide_with_preset(&p, PermissionPreset::Supervised, &danger, d.as_deref(), false, &scopes, true, false);
        assert_eq!(decision, "ask");
        // 项目策略 deny 不被任何预设 / 会话无限制越过
        let deny = info("edit", ".project-os/policy.json");
        for preset in [
            PermissionPreset::Supervised,
            PermissionPreset::AcceptEdits,
            PermissionPreset::Auto,
            PermissionPreset::Full,
        ] {
            let (decision, _) =
                decide_with_preset(&p, preset, &deny, None, false, &scopes, true, false);
            assert_eq!(decision, "deny");
        }
    }
}
