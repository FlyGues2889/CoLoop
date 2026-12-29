pub const MCP_FLAG: &str = "--coloop-mcp";
/// 注入会话时使用的 MCP 服务名
pub const SERVER_NAME: &str = "coloop";
/// 暴露给 AI 的工具名
pub const TOOL_NAME: &str = "request_extra_scope";
/// 委派子任务工具名
pub const TOOL_NAME_DELEGATE: &str = "delegate_task";

/// 委派入参长度上限
pub const MAX_DELEGATE_TITLE: usize = 60;
pub const MIN_DELEGATE_GOAL: usize = 10;
pub const MAX_DELEGATE_GOAL: usize = 4000;
pub const MAX_DELEGATE_ACCEPTANCE: usize = 8;
pub const MAX_DELEGATE_ACCEPTANCE_ITEM: usize = 200;
pub const MAX_DELEGATE_REASON: usize = 300;
/// 每个父任务名下未归档子任务上限
pub const MAX_DELEGATE_CHILDREN: usize = 5;

pub const ENV_CONTROL_ADDR: &str = "COLOOP_CONTROL_ADDR";
pub const ENV_CONTROL_TOKEN: &str = "COLOOP_CONTROL_TOKEN";
pub const ENV_PROJECT_ROOT: &str = "COLOOP_PROJECT_ROOT";
pub const ENV_TASK_ID: &str = "COLOOP_TASK_ID";
pub const ENV_ASK_TIMEOUT: &str = "COLOOP_ASK_TIMEOUT";

pub(super) const DEFAULT_TIMEOUT_SECS: u64 = 120;
pub(super) const MIN_TIMEOUT_SECS: u64 = 5;
/// 宿主（如豆包 CLI）对单次 MCP 工具调用有 60 秒上限，弹窗等待必须短于它，
/// 才能在宿主超时前把“超时已自动拒绝”的明确结果返回给 Agent。
pub(super) const MAX_TIMEOUT_SECS: u64 = 55;
