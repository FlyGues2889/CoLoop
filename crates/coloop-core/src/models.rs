//! 模型探测：通过 ACP 握手 + `session/new` 读取各 Agent 的 `configOptions` 里
//! `model` 配置项的当前值与候选数（不发起对话，不消耗 token）。
//! WorkBuddy 派发时会显式切模型，因此它的生效模型以派发覆盖为准。

use crate::agent::AgentId;
use crate::check::{data_dir, setup_env};
use crate::gitops::isolation_dir;
use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    InitializeRequest, NewSessionRequest, SessionConfigKind, SessionConfigOption,
    SessionConfigOptionCategory, SessionConfigSelectOptions,
};
use agent_client_protocol::{AcpAgent, AcpAgentConfig, Agent, Client};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ModelOption {
    pub value: String,
    pub label: String,
}

/// 思考强度（ACP `thought_level` 之类的配置项）
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ThoughtInfo {
    /// 配置项 id（派发时作为 configId 回传）
    pub id: String,
    /// 配置项可读名（如「思考强度」）
    pub name: String,
    /// 当前值
    pub current: String,
    /// 候选值
    pub options: Vec<ModelOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AgentModelInfo {
    pub agent: String,
    /// Agent 会话当前的模型 id（来自 configOptions）
    pub model: Option<String>,
    /// 候选里的可读名称
    pub label: Option<String>,
    /// 最终生效的模型（考虑派发时的显式覆盖）
    pub effective: Option<String>,
    pub candidates: u32,
    /// 可选模型清单（来自 configOptions 的 model 选项）
    #[serde(default)]
    pub options: Vec<ModelOption>,
    /// 思考强度配置（Agent 支持时才存在）
    #[serde(default)]
    pub thought: Option<ThoughtInfo>,
    /// ACP initialize 返回的 agentCapabilities.loadSession（探测后持久化）
    #[serde(default)]
    pub supports_session_resume: Option<bool>,
    pub ok: bool,
    pub note: String,
    pub probed_at: i64,
}

fn cache_path(agent: AgentId) -> PathBuf {
    data_dir()
        .join("models")
        .join(format!("{}.json", agent.id()))
}

pub fn load_cached_model(agent: AgentId) -> Option<AgentModelInfo> {
    std::fs::read_to_string(cache_path(agent))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
}

fn save_cached_model(info: &AgentModelInfo) {
    let p = cache_path_agent(&info.agent);
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(t) = serde_json::to_string_pretty(info) {
        let _ = std::fs::write(p, t);
    }
}

fn cache_path_agent(agent: &str) -> PathBuf {
    data_dir().join("models").join(format!("{agent}.json"))
}

/// 读取缓存的 ACP initialize loadSession 能力（尚未探测过返回 None）
pub fn cached_supports_session_resume(agent: AgentId) -> Option<bool> {
    load_cached_model(agent).and_then(|c| c.supports_session_resume)
}

/// 运行期握手拿到 loadSession 后回写已有缓存（仅更新已有文件，避免污染 model_probe 检查点）
pub fn update_cached_session_resume(agent: &AgentId, supported: bool) {
    if let Some(mut c) = load_cached_model(agent.clone())
        && c.supports_session_resume != Some(supported)
    {
        c.supports_session_resume = Some(supported);
        save_cached_model(&c);
    }
}

/// 由探测结果推导最终展示/生效的模型名：派发覆盖优先；可读名过长时退回模型 id
fn effective_for(agent: AgentId, info: &AgentModelInfo) -> Option<String> {
    if let Some(m) = agent.default_model() {
        return Some(m);
    }
    if !info.ok {
        return None;
    }
    let label = info.label.clone().unwrap_or_default();
    Some(if !label.is_empty() && label.chars().count() <= 24 {
        label
    } else {
        info.model.clone().unwrap_or(label)
    })
}

/// 复用已读取的探测缓存推导最终展示/生效的模型名（避免重复读盘）。
pub fn effective_model_from_cache(
    agent: &AgentId,
    cached: Option<&AgentModelInfo>,
) -> Option<String> {
    if let Some(m) = agent.default_model() {
        return Some(m);
    }
    let c = cached?;
    effective_for(agent.clone(), c)
}

/// 不探测、仅取已有情报：缓存 → WorkBuddy 派发覆盖 → 无
pub fn effective_model(agent: AgentId) -> Option<String> {
    if let Some(m) = agent.default_model() {
        return Some(m);
    }
    let c = load_cached_model(agent.clone())?;
    effective_for(agent, &c)
}

/// 是否为思考强度类配置项（优先看语义 category，再退回 id/名称关键词）
fn is_thought_option(o: &SessionConfigOption) -> bool {
    if matches!(o.category, Some(SessionConfigOptionCategory::ThoughtLevel)) {
        return true;
    }
    let id = o.id.0.to_string().to_lowercase();
    let name = o.name.to_lowercase();
    id.contains("thought")
        || id.contains("reasoning")
        || id.contains("thinking")
        || name.contains("thinking")
        || name.contains("reasoning")
        || o.name.contains("思考")
        || o.name.contains("推理")
}

/// 把 select 型配置项的候选拍平（兼容分组）
fn flatten_select(
    sel: &agent_client_protocol::v1::schema::SessionConfigSelect,
) -> Vec<ModelOption> {
    let mut opts: Vec<ModelOption> = vec![];
    match &sel.options {
        SessionConfigSelectOptions::Ungrouped(v) => {
            for x in v {
                opts.push(ModelOption {
                    value: x.value.0.to_string(),
                    label: x.name.clone(),
                });
            }
        }
        SessionConfigSelectOptions::Grouped(gs) => {
            for g in gs {
                for x in &g.options {
                    opts.push(ModelOption {
                        value: x.value.0.to_string(),
                        label: x.name.clone(),
                    });
                }
            }
        }
        _ => {}
    }
    opts
}

/// 探测某 Agent 当前模型（缓存 10 分钟内直接复用）
///
/// `repo_root` 决定探测工作区位置：跟着项目走（`<仓库名>.worktrees/_probe`）。
pub async fn probe_agent_model(
    agent: AgentId,
    refresh: bool,
    repo_root: Option<&Path>,
) -> AgentModelInfo {
    if !refresh && let Some(mut c) = load_cached_model(agent.clone()) {
        let age = chrono::Utc::now().timestamp() - c.probed_at;
        if c.ok && (0..600).contains(&age) {
            c.effective = effective_for(agent, &c);
            return c;
        }
    }

    if !agent.exists() {
        let info = AgentModelInfo {
            agent: agent.id().to_string(),
            effective: agent.default_model(),
            ok: false,
            note: agent.missing_hint(),
            probed_at: chrono::Utc::now().timestamp(),
            ..Default::default()
        };
        save_cached_model(&info);
        return info;
    }

    let ws = isolation_dir(repo_root, "_probe");
    let _ = std::fs::create_dir_all(&ws);
    let managed = isolation_dir(repo_root, "_managed");
    let _ = std::fs::create_dir_all(&managed);
    let env = setup_env(&agent, &managed);

    let mut cfg = AcpAgentConfig::new(agent.bin());
    for a in agent.args() {
        cfg = cfg.arg(a);
    }
    for (k, v) in &env {
        cfg = cfg.env(k, v);
    }
    let acp = AcpAgent::new(cfg);

    let out: Arc<Mutex<AgentModelInfo>> = Arc::new(Mutex::new(AgentModelInfo {
        agent: agent.id().to_string(),
        ..Default::default()
    }));
    let out_c = out.clone();
    let ws_c = ws.clone();
    let fut = Client
        .v1()
        .connect_with(acp, move |cx: ConnectionTo<Agent>| async move {
            let mut init = InitializeRequest::new(ProtocolVersion::V1);
            init.client_info = Some(agent_client_protocol::v1::schema::Implementation::new(
                "CoLoop", "0.1.0",
            ));
            crate::runner::apply_client_capabilities(&mut init);
            let init_resp = cx.send_request(init).block_task().await?;
            out_c.lock().unwrap().supports_session_resume =
                Some(init_resp.agent_capabilities.load_session);
            let sess = cx
                .send_request(NewSessionRequest::new(ws_c))
                .block_task()
                .await?;

            let mut found = false;
            if let Some(opts) = &sess.config_options {
                for o in opts.iter() {
                    if o.id.0.as_ref() == "model" {
                        if let SessionConfigKind::Select(sel) = &o.kind {
                            let cur = sel.current_value.0.to_string();
                            let mut label = None;
                            let mut n = 0u32;
                            let mut opts: Vec<ModelOption> = vec![];
                            match &sel.options {
                                SessionConfigSelectOptions::Ungrouped(v) => {
                                    n = v.len() as u32;
                                    for x in v {
                                        let val = x.value.0.to_string();
                                        if val == cur {
                                            label = Some(x.name.clone());
                                        }
                                        opts.push(ModelOption {
                                            value: val,
                                            label: x.name.clone(),
                                        });
                                    }
                                }
                                SessionConfigSelectOptions::Grouped(gs) => {
                                    for g in gs {
                                        for x in &g.options {
                                            n += 1;
                                            let val = x.value.0.to_string();
                                            if val == cur {
                                                label = Some(x.name.clone());
                                            }
                                            opts.push(ModelOption {
                                                value: val,
                                                label: x.name.clone(),
                                            });
                                        }
                                    }
                                }
                                _ => {}
                            }
                            let mut m = out_c.lock().unwrap();
                            m.model = Some(cur);
                            m.label = label;
                            m.candidates = n;
                            m.options = opts;
                            m.ok = true;
                            found = true;
                        }
                    } else if is_thought_option(o)
                        && let SessionConfigKind::Select(sel) = &o.kind
                    {
                        let info = ThoughtInfo {
                            id: o.id.0.to_string(),
                            name: o.name.clone(),
                            current: sel.current_value.0.to_string(),
                            options: flatten_select(sel),
                        };
                        out_c.lock().unwrap().thought = Some(info);
                    }
                }
            }
            if !found {
                let mut m = out_c.lock().unwrap();
                m.note = "会话未提供 model 配置项".to_string();
            }
            Ok(())
        });

    let res = tokio::time::timeout(Duration::from_secs(25), fut).await;
    let mut info = out.lock().unwrap().clone();
    match res {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            info.ok = false;
            info.note = format!("握手失败：{e:?}");
        }
        Err(_) => {
            info.ok = false;
            info.note = "探测超时".to_string();
        }
    }
    // 派发时显式切换的模型优先（WorkBuddy 默认模型不可用，必须切）
    if let Some(m) = agent.default_model()
        && info.ok
        && info.model.as_deref() != Some(m.as_str())
    {
        let cur = info
            .label
            .clone()
            .or_else(|| info.model.clone())
            .unwrap_or_default();
        if !cur.is_empty() {
            info.note = format!("派发时从 {cur} 切到 {m}");
        }
    }
    if !info.ok {
        let lower = info.note.to_ascii_lowercase();
        if lower.contains("module_not_found") || lower.contains("cannot find module") {
            info.note = format!("启动脚本缺失：{}", info.note);
        }
    }
    info.effective = effective_for(agent, &info);
    info.probed_at = chrono::Utc::now().timestamp();
    save_cached_model(&info);
    info
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn probe_missing_agent_returns_error_immediately() {
        let missing = AgentId::Generic("nonexistent-probe-agent".into());
        let start = std::time::Instant::now();
        let info = probe_agent_model(missing, true, None).await;
        assert!(start.elapsed() < Duration::from_secs(2));
        assert!(!info.ok);
        assert!(!info.note.trim().is_empty());
        let _ = std::fs::remove_file(cache_path_agent("nonexistent-probe-agent"));
    }
}
