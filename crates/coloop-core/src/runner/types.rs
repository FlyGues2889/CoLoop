use crate::agent::AgentId;
use crate::audit::AuditStore;
use crate::elicitation::{ElicitationFormSpec, ElicitationScopeInfo, ElicitationUrlSpec};
use crate::policy::{PermissionPreset, Policy};
use agent_client_protocol::v1::schema::{
    ClientCapabilities, ElicitationCapabilities, ElicitationFormCapabilities,
    ElicitationUrlCapabilities, InitializeRequest, McpServer,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionMode {
    /// 自检模式：所有权限请求一律拒绝（不执行任何工具）
    RejectAll,
    /// 正常模式：命中策略自动裁决，未命中挂起等人工输入，超时自动拒绝
    Interactive { timeout_secs: u64 },
}

/// 权限确认的默认超时（秒）
pub use crate::memory::DEFAULT_ASK_TIMEOUT_SECS;

pub const PERMISSION_METHOD: &str = "session/request_permission";
pub const ELICITATION_CREATE_METHOD: &str = "elicitation/create";

/// agent → client 请求按 method 分流
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestRoute {
    Permission,
    Elicitation,
    Unknown,
}

pub fn route_request_method(method: &str) -> RequestRoute {
    match method {
        PERMISSION_METHOD => RequestRoute::Permission,
        ELICITATION_CREATE_METHOD => RequestRoute::Elicitation,
        _ => RequestRoute::Unknown,
    }
}

/// 客户端能力声明（唯一来源）：runner / src-tauri session / models 探测共用。
/// 表单与 URL 两种 elicitation 均已实现，因此声明 form + url。
pub fn client_capabilities() -> ClientCapabilities {
    let mut caps = ClientCapabilities::new();
    caps.elicitation = Some(
        ElicitationCapabilities::new()
            .form(ElicitationFormCapabilities::new())
            .url(ElicitationUrlCapabilities::new()),
    );
    caps
}

/// 把共享的客户端能力声明写入 initialize 请求。
pub fn apply_client_capabilities(req: &mut InitializeRequest) {
    req.client_capabilities = client_capabilities();
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PermRecord {
    pub tool: Option<String>,
    pub kind: String,
    pub title: String,
    pub paths: Vec<String>,
    pub command: Option<String>,
    pub decision: String,
    pub reason: String,
}

/// 交给外部（如 Tauri 前端）确认的权限提示
#[derive(Debug, Clone)]
pub struct AskPrompt {
    pub tool: Option<String>,
    pub kind: String,
    pub title: String,
    pub paths: Vec<String>,
    pub command: Option<String>,
    pub timeout_secs: u64,
    /// 高危操作：批量放行不覆盖，必须逐次确认
    pub dangerous: bool,
    pub danger_reason: Option<String>,
    /// 当前生效的权限预设（前端弹窗展示用）
    pub permission_preset: Option<String>,
}
/// 人工对权限请求的回答
#[derive(Debug, Clone, Default)]
pub struct AskAnswer {
    pub allow: bool,
    /// 批量放行：本会话内后续请求全部放行（高危操作仍会询问）
    pub remember: bool,
    pub reason: String,
}
impl AskAnswer {
    pub fn allow_once() -> Self {
        Self {
            allow: true,
            remember: false,
            reason: "人工确认放行".to_string(),
        }
    }
    pub fn allow_always() -> Self {
        Self {
            allow: true,
            remember: true,
            reason: "人工批量放行（本会话内全部允许，高危操作仍需审批）".to_string(),
        }
    }
    pub fn deny(reason: impl Into<String>) -> Self {
        Self {
            allow: false,
            remember: false,
            reason: reason.into(),
        }
    }
}

pub type AskHandler =
    Arc<dyn Fn(AskPrompt) -> Pin<Box<dyn Future<Output = AskAnswer> + Send>> + Send + Sync>;

/// 交给外部（如 Tauri 前端）回答的结构化提问（与权限的 AskPrompt 独立）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElicitationPrompt {
    pub id: String,
    /// `form` / `url` / 未知 mode 原值
    pub mode: String,
    pub message: String,
    pub scope: ElicitationScopeInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub form: Option<ElicitationFormSpec>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<ElicitationUrlSpec>,
    pub timeout_secs: u64,
    /// 原始请求参数（未知 mode / 未知字段时保留）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElicitationAnswerKind {
    Accept,
    Decline,
    Cancel,
}

impl ElicitationAnswerKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Accept => "accept",
            Self::Decline => "decline",
            Self::Cancel => "cancel",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "accept" => Some(Self::Accept),
            "decline" => Some(Self::Decline),
            "cancel" => Some(Self::Cancel),
            _ => None,
        }
    }
}

/// 人工对结构化提问的回答
#[derive(Debug, Clone)]
pub struct ElicitationAnswer {
    pub action: ElicitationAnswerKind,
    /// accept 时用户填写的表单内容（JSON 对象）；url 模式可为 None
    pub content: Option<Value>,
    pub reason: Option<String>,
}

impl ElicitationAnswer {
    pub fn accept(content: Option<Value>) -> Self {
        Self {
            action: ElicitationAnswerKind::Accept,
            content,
            reason: None,
        }
    }

    pub fn decline(reason: impl Into<String>) -> Self {
        Self {
            action: ElicitationAnswerKind::Decline,
            content: None,
            reason: Some(reason.into()),
        }
    }

    pub fn cancel(reason: impl Into<String>) -> Self {
        Self {
            action: ElicitationAnswerKind::Cancel,
            content: None,
            reason: Some(reason.into()),
        }
    }
}

pub type ElicitationHandler = Arc<
    dyn Fn(ElicitationPrompt) -> Pin<Box<dyn Future<Output = ElicitationAnswer> + Send>>
        + Send
        + Sync,
>;

/// 会话事件回调：`(session_id, kind, payload_json)`，用于把执行过程实时推给外部（前端）
pub type EventHandler = Arc<dyn Fn(&str, &str, &str) + Send + Sync>;

#[derive(Clone)]
pub struct RunRequest {
    pub agent: AgentId,
    pub workspace: PathBuf,
    pub prompt: String,
    pub policy: Policy,
    pub mode: PermissionMode,
    /// 任务整体超时（秒）；0 = 不限制总时长，只持续监控会话是否仍在运行
    pub timeout_secs: u64,
    pub model: Option<String>,
    /// 思考强度：(配置项 id, 取值)
    pub thought: Option<(String, String)>,
    pub env: Vec<(String, String)>,
    pub audit: Option<Arc<AuditStore>>,
    pub quiet: bool,
    pub ask_handler: Option<AskHandler>,
    /// 结构化提问处理回调（与权限确认独立）；None 时自动 decline
    pub elicitation_handler: Option<ElicitationHandler>,
    /// 实时事件回调：每条会话通知 / 权限裁决都会回调一次
    pub on_event: Option<EventHandler>,
    /// 板块沙箱：非空时，工具请求的相对路径必须落在这些板块目录之一内（"." = 根目录直属文件）
    pub sector_scopes: Vec<String>,
    /// 权限预设（默认 `Supervised`）
    pub permission_preset: PermissionPreset,
    /// 项目白名单启用的 MCP 服务；自检模式不注入
    pub mcp_servers: Vec<McpServer>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunOutcome {
    pub session_id: String,
    pub stop_reason: String,
    /// 最新一轮助手回答文本（不拼接此前轮次，不含回放与重复下发）
    pub assistant_text: String,
    pub perms: Vec<PermRecord>,
    pub updates: usize,
    pub started_at: String,
    pub ended_at: String,
    pub error: Option<String>,
}
