use agent_client_protocol::v1::schema::{
    EnvVariable, HttpHeader, McpServer, McpServerHttp, McpServerSse, McpServerStdio,
    NewSessionRequest,
};
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::path::{Path, PathBuf};

use super::model::{ExtraMcp, ProjectIntegrations};
use super::scan::{
    RawMcp, default_home, default_local_app_data, load_project_config, scan_machine,
};

pub fn session_mcp_servers(root: &Path) -> Vec<McpServer> {
    let config = match load_project_config(root) {
        Ok(Some(c)) => c,
        Ok(None) => return Vec::new(),
        Err(e) => {
            eprintln!("[integrations] 警告：{e}");
            return Vec::new();
        }
    };
    if config.mcp_enabled.is_empty() {
        return Vec::new();
    }
    let (scan, raw_machine) = scan_machine(&default_home(), &default_local_app_data());
    for w in &scan.warnings {
        eprintln!("[integrations] 警告：{w}");
    }
    build_mcp_servers(&config, &raw_machine, &mut |w| {
        eprintln!("[integrations] 警告：{w}")
    })
}

fn raw_from_extra(extra: &ExtraMcp) -> RawMcp {
    RawMcp {
        transport: extra.transport.clone().unwrap_or_default(),
        command: extra.command.clone(),
        args: extra.args.clone(),
        env: extra
            .env
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        url: extra.url.clone(),
        headers: extra
            .headers
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
    }
}

fn raw_to_mcp_server(name: &str, raw: &RawMcp) -> Option<McpServer> {
    let transport = raw.normalized_transport();
    if transport == "http" || transport == "sse" {
        let url = raw.url.clone()?;
        let headers: Vec<HttpHeader> = raw
            .headers
            .iter()
            .map(|(k, v)| HttpHeader::new(k.clone(), v.clone()))
            .collect();
        if transport == "sse" {
            Some(McpServer::Sse(
                McpServerSse::new(name, url).headers(headers),
            ))
        } else {
            Some(McpServer::Http(
                McpServerHttp::new(name, url).headers(headers),
            ))
        }
    } else {
        let command = raw.command.clone()?;
        let env: Vec<EnvVariable> = raw
            .env
            .iter()
            .map(|(k, v)| EnvVariable::new(k.clone(), v.clone()))
            .collect();
        Some(McpServer::Stdio(
            McpServerStdio::new(name, command)
                .args(raw.args.clone())
                .env(env),
        ))
    }
}

pub(crate) fn build_mcp_servers(
    config: &ProjectIntegrations,
    raw_machine: &BTreeMap<String, RawMcp>,
    warn: &mut dyn FnMut(String),
) -> Vec<McpServer> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for raw_name in &config.mcp_enabled {
        let name = raw_name.trim();
        if name.is_empty() || !seen.insert(name.to_string()) {
            continue;
        }
        let raw = if let Some(extra) = config.extra_mcp.get(name) {
            let mut r = raw_from_extra(extra);
            if let Some(m) = raw_machine.get(name) {
                if r.env.is_empty() {
                    r.env = m.env.clone();
                }
                if r.headers.is_empty() {
                    r.headers = m.headers.clone();
                }
            }
            r
        } else if let Some(m) = raw_machine.get(name) {
            m.clone()
        } else {
            warn(format!(
                "MCP 白名单中的 `{name}` 未在本机配置或 extra_mcp 中找到"
            ));
            continue;
        };
        match raw_to_mcp_server(name, &raw) {
            Some(server) => out.push(server),
            None => warn(format!("MCP `{name}` 缺少可用的 command 或 url")),
        }
    }
    out
}

/// 带 MCP 创建会话失败时退回空列表重试一次；返回 `(结果, 是否发生了回退)`。
pub async fn new_session_with_fallback<F, Fut, T, E>(
    workspace: PathBuf,
    mcp_servers: Vec<McpServer>,
    mut send: F,
) -> Result<(T, bool), E>
where
    F: FnMut(NewSessionRequest) -> Fut,
    Fut: Future<Output = Result<T, E>>,
{
    let mut first = NewSessionRequest::new(workspace.clone());
    first.mcp_servers = mcp_servers.clone();
    if mcp_servers.is_empty() {
        return send(first).await.map(|r| (r, false));
    }
    match send(first).await {
        Ok(r) => Ok((r, false)),
        Err(_) => {
            let mut retry = NewSessionRequest::new(workspace);
            retry.mcp_servers = Vec::new();
            send(retry).await.map(|r| (r, true))
        }
    }
}
