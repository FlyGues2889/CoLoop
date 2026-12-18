//! 模型探测：通过 ACP 握手 + `session/new` 读取各 Agent 的 `configOptions` 里
//! `model` 配置项的当前值与候选数（不发起对话，不消耗 token）。
//! WorkBuddy 派发时会显式切模型，因此它的生效模型以派发覆盖为准。

use crate::agent::AgentId;
use crate::check::{data_dir, setup_env};
use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    ElicitationCapabilities, ElicitationFormCapabilities, ElicitationUrlCapabilities,
    InitializeRequest, NewSessionRequest, SessionConfigKind, SessionConfigSelectOptions,
};
use agent_client_protocol::{AcpAgent, AcpAgentConfig, Agent, Client};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ModelOption {
    pub value: String,
    pub label: String,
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
    pub ok: bool,
    pub note: String,
    pub probed_at: i64,
}

fn cache_path(agent: AgentId) -> PathBuf {
    data_dir().join("models").join(format!("{}.json", agent.id()))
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

/// 不探测、仅取已有情报：缓存 → WorkBuddy 派发覆盖 → 无
pub fn effective_model(agent: AgentId) -> Option<String> {
    if let Some(m) = agent.default_model() {
        return Some(m);
    }
    let c = load_cached_model(agent)?;
    effective_for(agent, &c)
}

/// 探测某 Agent 当前模型（缓存 10 分钟内直接复用）
pub async fn probe_agent_model(agent: AgentId, refresh: bool) -> AgentModelInfo {
    if !refresh {
        if let Some(mut c) = load_cached_model(agent) {
            let age = chrono::Utc::now().timestamp() - c.probed_at;
            if age >= 0 && age < 600 {
                c.effective = effective_for(agent, &c);
                return c;
            }
        }
    }

    let ws = data_dir().join("probe-ws");
    let _ = std::fs::create_dir_all(&ws);
    let managed = data_dir().join("managed");
    let _ = std::fs::create_dir_all(&managed);
    let env = setup_env(agent, &managed);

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
    let fut = Client.v1().connect_with(acp, move |cx: ConnectionTo<Agent>| async move {
        let mut init = InitializeRequest::new(ProtocolVersion::V1);
        init.client_info = Some(agent_client_protocol::v1::schema::Implementation::new("CoLoop", "0.1.0"));
        init.client_capabilities.elicitation = Some(
            ElicitationCapabilities::new()
                .form(ElicitationFormCapabilities::new())
                .url(ElicitationUrlCapabilities::new()),
        );
        cx.send_request(init).block_task().await?;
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
                                    opts.push(ModelOption { value: val, label: x.name.clone() });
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
                                        opts.push(ModelOption { value: val, label: x.name.clone() });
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
    if let Some(m) = agent.default_model() {
        if info.ok && info.model.as_deref() != Some(m.as_str()) {
            let cur = info.label.clone().or_else(|| info.model.clone()).unwrap_or_default();
            if !cur.is_empty() {
                info.note = format!("派发时从 {cur} 切到 {m}");
            }
        }
    }
    info.effective = effective_for(agent, &info);
    info.probed_at = chrono::Utc::now().timestamp();
    if info.ok || info.note.is_empty() {
        save_cached_model(&info);
    }
    info
}
