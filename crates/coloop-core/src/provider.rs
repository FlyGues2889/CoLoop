//! Provider 驱动注册表：把各 Agent 平台的差异收敛成两层。
//!
//! - **Driver**（数据）：一个平台的静态画像——默认可执行文件 / 启动参数 / 默认模型 / 登录提示 /
//!   能否用 `session/load` 续聊 / 是否有平台级防篡改自检 / 来源（managed / builtin / custom）。
//! - **Adapter**（行为）：按接入方式分的两类实现——`ManagedProvider`（4 个受管平台）与
//!   `GenericAcpProvider`（内置 ACP 目录 + 用户自定义 ACP CLI）。
//!
//! `AgentId` 的平台相关方法全部委托到这里，新增平台时只改注册表，不再散落 match。

use crate::agent::{
    AgentId, DEFAULT_DOUBAO_BIN, DEFAULT_DSH_BIN, DEFAULT_OPENCODE_BIN, DEFAULT_WORKBUDDY_BIN,
    DEFAULT_WORKBUDDY_MODEL, DEFAULT_WORKBUDDY_SCRIPT, builtin_spec, custom_agent,
};
use serde::{Deserialize, Serialize};

/// 平台画像（Driver 层）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProviderDriver {
    pub id: String,
    pub display: String,
    /// managed | builtin | custom | unknown
    pub source: String,
    /// 是否受管平台（有平台级策略注入与专属自检）
    pub managed: bool,
    /// 是否有平台级防篡改自检
    pub tamper_guard: bool,
    /// 能否用 session/load 在原会话续聊
    pub supports_session_resume: bool,
    /// 内置默认可执行文件（可能不存在于本机）
    pub default_bin: String,
    /// 内置默认启动参数
    pub default_args: Vec<String>,
    /// 必须显式指定的默认模型（如 WorkBuddy 的默认模型会静默空转）
    pub default_model: Option<String>,
    pub login_command: Option<String>,
    pub login_hint: Option<String>,
}

/// 接入方式适配器（Adapter 层）
pub trait ProviderAdapter: Sync + Send {
    /// 适配器种类：managed / generic-acp
    fn kind(&self) -> &'static str;
    fn is_managed(&self, agent: &AgentId) -> bool;
    fn driver(&self, agent: &AgentId) -> ProviderDriver;
    fn supports_session_resume(&self, agent: &AgentId) -> bool {
        self.driver(agent).supports_session_resume
    }
    fn default_model(&self, agent: &AgentId) -> Option<String> {
        self.driver(agent).default_model
    }
}

/// 受管平台适配器：OpenCode / WorkBuddy / DSH / 豆包
pub struct ManagedProvider;
/// 通用 ACP 适配器：内置目录 17 项 + 用户自定义 ACP CLI
pub struct GenericAcpProvider;

static MANAGED: ManagedProvider = ManagedProvider;
static GENERIC: GenericAcpProvider = GenericAcpProvider;

fn managed_driver(id: &str) -> Option<ProviderDriver> {
    let base = |id: &str,
                display: &str,
                bin: &str,
                args: &[&str],
                login: Option<&str>,
                resume: bool,
                model: Option<&str>| ProviderDriver {
        id: id.to_string(),
        display: display.to_string(),
        source: "managed".to_string(),
        managed: true,
        tamper_guard: true,
        supports_session_resume: resume,
        default_bin: bin.to_string(),
        default_args: args.iter().map(|s| s.to_string()).collect(),
        default_model: model.map(|s| s.to_string()),
        login_command: login.map(|s| s.to_string()),
        login_hint: None,
    };
    match id {
        "opencode" => Some(base(
            "opencode",
            "OpenCode",
            DEFAULT_OPENCODE_BIN,
            &["acp"],
            Some("opencode auth login"),
            true,
            None,
        )),
        "workbuddy" => Some(base(
            "workbuddy",
            "WorkBuddy Code",
            DEFAULT_WORKBUDDY_BIN,
            &[DEFAULT_WORKBUDDY_SCRIPT],
            None,
            true,
            Some(DEFAULT_WORKBUDDY_MODEL),
        )),
        // DSH 未声明 session/load 能力，不支持原会话续聊
        "dsh" => Some(base(
            "dsh",
            "DSH (DeepSeek Harness)",
            DEFAULT_DSH_BIN,
            &["--profile", "acp"],
            None,
            false,
            None,
        )),
        "doubao" => Some(base(
            "doubao",
            "豆包 (Doubao)",
            DEFAULT_DOUBAO_BIN,
            &["acp", "serve"],
            Some("doubao auth login"),
            true,
            None,
        )),
        _ => None,
    }
}

impl ProviderAdapter for ManagedProvider {
    fn kind(&self) -> &'static str {
        "managed"
    }

    fn is_managed(&self, agent: &AgentId) -> bool {
        matches!(
            agent,
            AgentId::OpenCode | AgentId::WorkBuddy | AgentId::Dsh | AgentId::Doubao
        )
    }

    fn driver(&self, agent: &AgentId) -> ProviderDriver {
        match managed_driver(agent.id()) {
            Some(d) => d,
            // 不该发生：受管适配器收到未知 id 时退回通用适配器
            None => GENERIC.driver(agent),
        }
    }
}

impl ProviderAdapter for GenericAcpProvider {
    fn kind(&self) -> &'static str {
        "generic-acp"
    }

    fn is_managed(&self, _agent: &AgentId) -> bool {
        false
    }

    fn driver(&self, agent: &AgentId) -> ProviderDriver {
        let id = agent.id().to_string();
        if let Some(b) = builtin_spec(&id) {
            return ProviderDriver {
                id: id.clone(),
                display: b.display.to_string(),
                source: "builtin".to_string(),
                managed: false,
                tamper_guard: false,
                supports_session_resume: b.supports_session_resume,
                default_bin: b.launchers.first().copied().unwrap_or("").to_string(),
                default_args: b.args.iter().map(|s| s.to_string()).collect(),
                default_model: None,
                login_command: b.login_command.map(|s| s.to_string()),
                login_hint: Some(b.login_hint.to_string()),
            };
        }
        if let Some(c) = custom_agent(&id) {
            return ProviderDriver {
                id: id.clone(),
                display: c.display.clone(),
                source: "custom".to_string(),
                managed: false,
                tamper_guard: false,
                supports_session_resume: true,
                default_bin: c.bin.clone(),
                default_args: c.args.clone(),
                default_model: None,
                login_command: c.login_command.clone(),
                login_hint: c.login_hint.clone(),
            };
        }
        ProviderDriver {
            id: id.clone(),
            display: id,
            source: "unknown".to_string(),
            managed: false,
            tamper_guard: false,
            supports_session_resume: true,
            default_bin: String::new(),
            default_args: vec![],
            default_model: None,
            login_command: None,
            login_hint: None,
        }
    }
}

/// 按接入方式挑选适配器（只看 AgentId 枚举形态，不回调 AgentId 的方法，避免递归）
pub fn adapter_of(agent: &AgentId) -> &'static dyn ProviderAdapter {
    match agent {
        AgentId::Generic(_) => &GENERIC,
        _ => &MANAGED,
    }
}

/// 解析后的平台画像（Driver）
pub fn driver_of(agent: &AgentId) -> ProviderDriver {
    adapter_of(agent).driver(agent)
}

/// 注册表快照：全部可用平台（4 受管 + 内置通用 + 自定义）及其 Driver
pub fn registry() -> Vec<ProviderDriver> {
    AgentId::all().iter().map(driver_of).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn managed_drivers_expose_platform_traits() {
        let oc = driver_of(&AgentId::OpenCode);
        assert!(oc.managed && oc.tamper_guard && oc.supports_session_resume);
        assert_eq!(oc.default_args, vec!["acp".to_string()]);
        assert_eq!(oc.login_command.as_deref(), Some("opencode auth login"));

        let wb = driver_of(&AgentId::WorkBuddy);
        assert_eq!(wb.default_model.as_deref(), Some(DEFAULT_WORKBUDDY_MODEL));
        assert_eq!(wb.default_args, vec![DEFAULT_WORKBUDDY_SCRIPT.to_string()]);

        let dsh = driver_of(&AgentId::Dsh);
        assert!(dsh.managed && !dsh.supports_session_resume);
    }

    #[test]
    fn generic_driver_reads_builtin_catalog() {
        let claude = driver_of(&AgentId::Generic("claude-agent".into()));
        assert_eq!(claude.source, "builtin");
        assert!(!claude.managed && !claude.tamper_guard);
        assert_eq!(claude.display, "Claude Agent");
        assert!(claude.default_args.contains(&"dlx".to_string()));
        assert!(claude.login_command.as_deref() == Some("claude login"));
        // 通用 ACP 是否支持续聊由目录静态标志与握手能力共同判定
        assert!(claude.supports_session_resume);

        let agy = driver_of(&AgentId::Generic("antigravity".into()));
        assert!(!agy.supports_session_resume);

        let unknown = driver_of(&AgentId::Generic("no-such-agent".into()));
        assert_eq!(unknown.source, "unknown");
        assert!(unknown.default_bin.is_empty());
    }

    #[test]
    fn registry_covers_all_agents() {
        let reg = registry();
        assert_eq!(reg.len(), AgentId::all().len());
        assert_eq!(reg.iter().filter(|d| d.managed).count(), 4);
        assert!(reg.iter().any(|d| d.id == "doubao" && d.managed));
    }
}
