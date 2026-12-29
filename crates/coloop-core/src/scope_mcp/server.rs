use super::constants::{
    ENV_ASK_TIMEOUT, ENV_CONTROL_ADDR, ENV_CONTROL_TOKEN, ENV_PROJECT_ROOT, ENV_TASK_ID, MCP_FLAG,
    SERVER_NAME, TOOL_NAME,
};
use agent_client_protocol::v1::schema::{EnvVariable, McpServer, McpServerStdio};
use std::path::Path;
pub fn server(
    exe: &Path,
    project_root: &Path,
    task_id: &str,
    control_addr: &str,
    control_token: &str,
    ask_timeout_secs: u64,
) -> McpServer {
    let mut env = vec![
        EnvVariable::new(ENV_CONTROL_ADDR, control_addr),
        EnvVariable::new(ENV_CONTROL_TOKEN, control_token),
        EnvVariable::new(ENV_PROJECT_ROOT, project_root.to_string_lossy().to_string()),
        EnvVariable::new(ENV_TASK_ID, task_id),
        EnvVariable::new(ENV_ASK_TIMEOUT, ask_timeout_secs.to_string()),
    ];
    // 部分 Agent（如豆包 CLI）拉起 MCP 子进程时只传这里列出的环境变量，不继承父进程环境；
    // Windows 缺 SystemRoot 时 Winsock 初始化失败（os error 10106），控制通道连不上、弹窗无法触发
    for key in system_env_keys() {
        if let Ok(v) = std::env::var(key)
            && !v.trim().is_empty()
        {
            env.push(EnvVariable::new(*key, v));
        }
    }
    McpServer::Stdio(
        McpServerStdio::new(SERVER_NAME, exe)
            .args(vec![MCP_FLAG.to_string()])
            .env(env),
    )
}

/// 需要透传给 MCP 子进程的系统环境变量
fn system_env_keys() -> &'static [&'static str] {
    if cfg!(windows) {
        &["SystemRoot", "windir", "SystemDrive"]
    } else {
        &[]
    }
}

/// 任务书里的范围说明与申请方式
pub fn prompt_note(scopes: &[String]) -> String {
    let list: Vec<String> = scopes
        .iter()
        .map(|d| {
            if d == "." {
                ".\\（根目录文件）".to_string()
            } else {
                format!("`{d}`")
            }
        })
        .collect();
    format!(
        "注意：当前只允许修改这些范围内的文件：{}；范围外的访问会被拦截。\n\
         如果完成任务确实需要修改范围外的文件，请调用 `{SERVER_NAME}` MCP 服务提供的 `{TOOL_NAME}` 工具申请额外修改范围：paths 传相对工作区根目录的目录或文件路径，reason 说明原因；`.project-os`、`.git`、`.codebuddy` 等受保护路径不能申请。用户批准后这些路径会加入本任务的允许修改范围，再继续修改；审批前不要直接尝试修改范围外的文件。",
        list.join("、")
    )
}
