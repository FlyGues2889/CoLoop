use super::elicitation::handle_elicitation_request;
use super::perm::{ask_human_interactive, parse_perm, pick_option};
use super::types::{
    AskAnswer, AskPrompt, ElicitationHandler, EventHandler, PermRecord, PermissionMode,
    RequestRoute, RunOutcome, RunRequest, apply_client_capabilities, route_request_method,
};
use crate::audit::{AuditStore, VerdictRow};
use crate::integrations::new_session_with_fallback;
use crate::knowledge::is_prompt_file;
use crate::policy::{Policy, dangerous_reason, evaluate, is_tool_file, path_in_scope};
use crate::reply::ReplyTracker;
use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    ContentBlock, InitializeRequest, PromptRequest, SessionNotification, SessionUpdate, TextContent,
};
use agent_client_protocol::{AcpAgent, AcpAgentConfig, Agent, UntypedMessage};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;
struct State {
    agent_id: String,
    policy: Policy,
    mode: PermissionMode,
    session_id: String,
    reply: ReplyTracker,
    perms: Vec<PermRecord>,
    updates: usize,
    stop_reason: String,
    audit: Option<Arc<AuditStore>>,
    on_event: Option<EventHandler>,
    elicitation_handler: Option<ElicitationHandler>,
    sector_scopes: Vec<String>,
    /// 会话内已批量放行：后续请求全部放行，高危操作除外
    allow_all: bool,
    /// 最近一次会话活动（通知 / 权限请求 / 权限应答）
    last_activity: std::time::Instant,
    /// 正在等待人工确认的权限请求数
    pending_asks: usize,
}

pub async fn run_session(req: RunRequest) -> RunOutcome {
    let started_at = chrono::Utc::now().to_rfc3339();
    let state = Arc::new(Mutex::new(State {
        agent_id: req.agent.id().to_string(),
        policy: req.policy.clone(),
        mode: req.mode,
        session_id: String::new(),
        reply: ReplyTracker::new(),
        perms: vec![],
        updates: 0,
        stop_reason: String::new(),
        audit: req.audit.clone(),
        on_event: req.on_event.clone(),
        elicitation_handler: req.elicitation_handler.clone(),
        sector_scopes: req.sector_scopes.clone(),
        allow_all: false,
        last_activity: std::time::Instant::now(),
        pending_asks: 0,
    }));

    let mut cfg = AcpAgentConfig::new(req.agent.bin());
    for a in req.agent.args() {
        cfg = cfg.arg(a);
    }
    for (k, v) in &req.env {
        cfg = cfg.env(k, v);
    }
    let agent = if std::env::var("COLOOP_DEBUG").is_ok() {
        AcpAgent::new(cfg).with_debug(|line, dir| {
            let s: String = line.chars().take(300).collect();
            crate::log_debug!("[wire {:?}] {}", dir, s);
        })
    } else {
        AcpAgent::new(cfg)
    };

    let st_notif = state.clone();
    let st_perm = state.clone();
    let st_complete = state.clone();
    let ws_perm = req.workspace.clone();
    let ws_conn = req.workspace.clone();
    let state_conn = state.clone();
    let prompt = req.prompt.clone();
    let model = req.model.clone();
    let thought = req.thought.clone();
    let quiet = req.quiet;
    let ask_handler = req.ask_handler.clone();
    let mcp_servers = if req.mode == PermissionMode::RejectAll {
        Vec::new()
    } else {
        req.mcp_servers.clone()
    };

    let fut = agent_client_protocol::Client
        .v1()
        .on_receive_notification(
            async move |n: SessionNotification, _cx| {
                let (sid, ag, kind, payload, audit, handler) = {
                    let mut s = st_notif.lock().unwrap();
                    s.updates += 1;
                    s.last_activity = std::time::Instant::now();
                    let upd = &n.update;
                    if s.session_id.is_empty() {
                        s.session_id = n.session_id.0.to_string();
                    }
                    match upd {
                        SessionUpdate::AgentMessageChunk(chunk) => {
                            if let ContentBlock::Text(t) = &chunk.content {
                                s.reply.push(&t.text);
                            }
                        }
                        SessionUpdate::ToolCall(tc) => {
                            // 新的工具调用意味着上一段文字已经说完，下一段文字属于新一轮回答
                            s.reply.finish_round();
                            if !quiet {
                                let title = tc.title.replace('\n', " ");
                                let title: String = title.chars().take(80).collect();
                                crate::log_debug!("[tool] {} {:?}", title, tc.kind);
                            }
                        }
                        SessionUpdate::UserMessageChunk(_) => {
                            // 新的用户消息（含插话 / 续聊）开启新的一轮回答
                            s.reply.finish_round();
                        }
                        _ => {}
                    }
                    let kind = match upd {
                        SessionUpdate::ToolCall(_) => "tool_call",
                        SessionUpdate::ToolCallUpdate(_) => "tool_call_update",
                        SessionUpdate::AgentMessageChunk(_) => "agent_message",
                        SessionUpdate::AgentThoughtChunk(_) => "agent_thought",
                        SessionUpdate::UsageUpdate(_) => "usage",
                        _ => "update",
                    };
                    let payload = serde_json::to_string(upd).unwrap_or_else(|_| format!("{upd:?}"));
                    (
                        s.session_id.clone(),
                        s.agent_id.clone(),
                        kind,
                        payload,
                        s.audit.clone(),
                        s.on_event.clone(),
                    )
                };
                if let Some(a) = &audit {
                    a.record_event(&sid, &ag, kind, &payload);
                }
                if let Some(h) = &handler {
                    h(&sid, kind, &payload);
                }
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        // URL 模式提问完成通知
        .on_receive_notification(
            async move |n: agent_client_protocol::v1::schema::CompleteElicitationNotification,
                        _cx| {
                let (sid, on_event) = {
                    let mut s = st_complete.lock().unwrap();
                    s.last_activity = std::time::Instant::now();
                    (s.session_id.clone(), s.on_event.clone())
                };
                if let Some(h) = on_event {
                    let payload = json!({
                        "elicitationId": n.elicitation_id.0.to_string(),
                    })
                    .to_string();
                    h(&sid, "elicitation_complete", &payload);
                }
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |rq: UntypedMessage, responder, _cx| {
                match route_request_method(&rq.method) {
                    RequestRoute::Elicitation => {
                        let (sid, ag, mode, audit, on_event, elicit_handler) = {
                            let mut s = st_perm.lock().unwrap();
                            // 结构化提问会暂停等待用户回答：回答之后输出的是新的一轮回复
                            s.reply.finish_round();
                            (
                                s.session_id.clone(),
                                s.agent_id.clone(),
                                s.mode,
                                s.audit.clone(),
                                s.on_event.clone(),
                                s.elicitation_handler.clone(),
                            )
                        };
                        let st_wait = st_perm.clone();
                        let res = handle_elicitation_request(
                            &rq.params,
                            &sid,
                            &ag,
                            mode,
                            elicit_handler.as_ref(),
                            audit.as_ref(),
                            on_event.as_ref(),
                            move |on| {
                                let mut s = st_wait.lock().unwrap();
                                if on {
                                    s.pending_asks += 1;
                                } else {
                                    s.pending_asks = s.pending_asks.saturating_sub(1);
                                }
                                s.last_activity = std::time::Instant::now();
                            },
                        )
                        .await;
                        return match res {
                            Ok(v) => responder.respond(v),
                            Err(msg) => {
                                responder.respond_with_error(agent_client_protocol::Error::new(
                                    agent_client_protocol::ErrorCode::INVALID_PARAMS,
                                    msg,
                                ))
                            }
                        };
                    }
                    RequestRoute::Permission => {}
                    RequestRoute::Unknown => {
                        return responder.respond_with_error(agent_client_protocol::Error::new(
                            agent_client_protocol::ErrorCode::METHOD_NOT_FOUND,
                            format!("Method not found: {}", rq.method),
                        ));
                    }
                }
                let info = parse_perm(&rq.params, &ws_perm);
                let danger = dangerous_reason(&info);

                // 1) 取裁决（锁内）
                let (mut decision, mut reason, mode, audit, sid, ag) = {
                    let s = st_perm.lock().unwrap();
                    let v = evaluate(&s.policy, &info);
                    let mode = s.mode;
                    let mut decision = v.decision.clone();
                    let mut reason = v.reason.clone();
                    if mode == PermissionMode::RejectAll {
                        decision = "deny".to_string();
                        reason = "自检模式：一律拒绝".to_string();
                    }
                    // 会话内批量放行：全部放行，高危操作仍要人工确认
                    if decision == "ask" && s.allow_all && danger.is_none() {
                        decision = "allow".to_string();
                        reason = "批量放行（本会话内全部允许）".to_string();
                    }
                    // 板块沙箱：路径超出所选板块范围 → 直接拒绝（策略不能放开板块外）；
                    // 任务书引用的知识库文件例外，否则 Agent 读不到规范
                    if !s.sector_scopes.is_empty() && !info.rel_paths.is_empty() {
                        let outside = info.rel_paths.iter().any(|rp| {
                            !is_prompt_file(rp)
                                && !is_tool_file(rp)
                                && !s.sector_scopes.iter().any(|sc| path_in_scope(sc, rp))
                        });
                        if outside {
                            decision = "deny".to_string();
                            reason = format!(
                                "超出板块范围（沙箱收窄到 {}）",
                                s.sector_scopes.join("、")
                            );
                        }
                    }
                    (
                        decision,
                        reason,
                        mode,
                        s.audit.clone(),
                        s.session_id.clone(),
                        s.agent_id.clone(),
                    )
                };

                let mut rec = PermRecord {
                    tool: info.tool.clone(),
                    kind: info.kind.clone(),
                    title: info.title.clone(),
                    paths: info
                        .paths
                        .iter()
                        .map(|p| p.to_string_lossy().to_string())
                        .collect(),
                    command: info.command.clone(),
                    decision: String::new(),
                    reason: String::new(),
                };

                // 2) Ask 时：交互确认（不持锁）；等待人工期间计入会话活跃状态
                if decision == "ask" {
                    if let PermissionMode::Interactive { timeout_secs } = mode {
                        {
                            let mut s = st_perm.lock().unwrap();
                            s.pending_asks += 1;
                            s.last_activity = std::time::Instant::now();
                        }
                        let ans = if let Some(handler) = &ask_handler {
                            let p = AskPrompt {
                                tool: rec.tool.clone(),
                                kind: rec.kind.clone(),
                                title: rec.title.clone(),
                                paths: rec.paths.clone(),
                                command: rec.command.clone(),
                                timeout_secs,
                                dangerous: danger.is_some(),
                                danger_reason: danger.clone(),
                                permission_preset: None,
                            };
                            handler(p).await
                        } else {
                            let (ok, why) = ask_human_interactive(&rec, timeout_secs);
                            if ok {
                                AskAnswer {
                                    allow: true,
                                    remember: false,
                                    reason: why,
                                }
                            } else {
                                AskAnswer::deny(why)
                            }
                        };
                        {
                            let mut s = st_perm.lock().unwrap();
                            s.pending_asks = s.pending_asks.saturating_sub(1);
                            s.last_activity = std::time::Instant::now();
                        }
                        decision = if ans.allow {
                            "allow".to_string()
                        } else {
                            "deny".to_string()
                        };
                        reason = ans.reason;
                        if ans.allow && ans.remember {
                            st_perm.lock().unwrap().allow_all = true;
                        }
                    } else {
                        decision = "deny".to_string();
                        reason = "自检模式：一律拒绝".to_string();
                    }
                }

                rec.decision = decision.clone();
                rec.reason = reason.clone();

                // 3) 落审计（锁内）
                let perm_payload = serde_json::to_string(&rec).unwrap_or_default();
                let handler = {
                    let mut s = st_perm.lock().unwrap();
                    s.perms.push(rec.clone());
                    if let Some(a) = &audit {
                        let target = if let Some(c) = &info.command {
                            c.clone()
                        } else if !info.paths.is_empty() {
                            info.paths
                                .iter()
                                .map(|p| p.to_string_lossy().to_string())
                                .collect::<Vec<_>>()
                                .join("; ")
                        } else {
                            info.title.clone()
                        };
                        a.record_verdict(&VerdictRow {
                            ts: chrono::Utc::now().to_rfc3339(),
                            session_id: sid.clone(),
                            agent: ag.clone(),
                            tool: info.tool.clone(),
                            kind: info.kind.clone(),
                            target,
                            decision: decision.clone(),
                            reason: reason.clone(),
                        });
                        a.record_event(&sid, &ag, "permission_request", &perm_payload);
                    }
                    s.on_event.clone()
                };
                if let Some(h) = handler {
                    h(&sid, "permission_request", &perm_payload);
                }

                // 4) 按形状应答：只用 allow_once / reject_once
                let want_allow = decision == "allow";
                let opt = pick_option(&rq.params, want_allow);
                let resp: Value = match opt {
                    Some(id) => json!({
                        "outcome": { "outcome": "selected", "optionId": id }
                    }),
                    None => json!({ "outcome": { "outcome": "cancelled" } }),
                };
                responder.respond(resp)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(agent, move |cx: ConnectionTo<Agent>| async move {
            let mut init_req = InitializeRequest::new(ProtocolVersion::V1);
            init_req.client_info = Some(agent_client_protocol::v1::schema::Implementation::new(
                "CoLoop", "0.1.0",
            ));
            apply_client_capabilities(&mut init_req);
            cx.send_request(init_req).block_task().await?;

            let (sess, mcp_fallback) =
                new_session_with_fallback(ws_conn.clone(), mcp_servers, |r| {
                    let cx = cx.clone();
                    async move { cx.send_request(r).block_task().await }
                })
                .await?;
            if mcp_fallback && !quiet {
                crate::log_warn!("[mcp] 带 MCP 创建会话失败，已改为空列表重试一次");
            }
            {
                let mut s = state_conn.lock().unwrap();
                s.session_id = sess.session_id.0.to_string();
            }

            if let Some(m) = &model {
                let raw = UntypedMessage::new(
                    "session/set_config_option",
                    json!({
                        "sessionId": sess.session_id.0,
                        "configId": "model",
                        "type": "id",
                        "value": m
                    }),
                )?;
                match cx.send_request::<UntypedMessage>(raw).block_task().await {
                    Ok(_) => {
                        if !quiet {
                            crate::log_debug!("[model] 已切换为 {m}");
                        }
                    }
                    Err(e) => crate::log_warn!("[model] 切换失败: {e:?}"),
                }
            }

            // 思考强度：按任务的配置项 id 回传（不同 Agent 的 id 不同，如 thought_level）
            if let Some((cfg_id, value)) = &thought {
                let raw = UntypedMessage::new(
                    "session/set_config_option",
                    json!({
                        "sessionId": sess.session_id.0,
                        "configId": cfg_id,
                        "type": "id",
                        "value": value
                    }),
                )?;
                match cx.send_request::<UntypedMessage>(raw).block_task().await {
                    Ok(_) => {
                        if !quiet {
                            crate::log_debug!("[thought] {cfg_id} = {value}");
                        }
                    }
                    Err(e) => crate::log_warn!("[thought] 设置失败: {e:?}"),
                }
            }

            {
                let mut s = state_conn.lock().unwrap();
                // 新的 prompt 开启新的一轮回答：即使上一轮留下了内容，也会被新回答替换
                s.reply.finish_round();
            }
            let resp = cx
                .send_request(PromptRequest::new(
                    sess.session_id.clone(),
                    vec![ContentBlock::Text(TextContent::new(prompt.clone()))],
                ))
                .block_task()
                .await?;
            {
                let mut s = state_conn.lock().unwrap();
                s.stop_reason = format!("{:?}", resp.stop_reason);
            }
            Ok(())
        });

    // 会话存活监控：timeout_secs = 0 时不限制总时长，只要连接尚未结束就认为会话仍在运行
    // （任务耗时长不应被粗暴判失败；进程异常退出时 fut 会立即返回错误）。
    let started_mono = std::time::Instant::now();
    let mut outcome_error: Option<String> = None;
    if req.timeout_secs == 0 {
        let mut fut = Box::pin(fut);
        let mut next_report = std::time::Instant::now() + Duration::from_secs(60);
        loop {
            tokio::select! {
                r = &mut fut => {
                    match r {
                        Ok(()) => {}
                        Err(e) => outcome_error = Some(format!("{e:?}")),
                    }
                    break;
                }
                _ = tokio::time::sleep(Duration::from_secs(5)) => {
                    let (updates, last_activity, pending) = {
                        let s = state.lock().unwrap();
                        (s.updates, s.last_activity, s.pending_asks)
                    };
                    if std::time::Instant::now() >= next_report {
                        next_report = std::time::Instant::now() + Duration::from_secs(60);
                        if !quiet {
                            let silent = last_activity.elapsed().as_secs();
                            let waiting = if pending > 0 {
                                format!("，等待权限确认 {pending} 个")
                            } else {
                                String::new()
                            };
                            crate::log_debug!(
                                "[watch] 会话仍在运行：已持续 {}s，累计事件 {} 条，最近活动 {}s 前{}",
                                started_mono.elapsed().as_secs(),
                                updates,
                                silent,
                                waiting
                            );
                        }
                    }
                }
            }
        }
    } else {
        let res = tokio::time::timeout(Duration::from_secs(req.timeout_secs), fut).await;
        match res {
            Ok(Ok(())) => {}
            Ok(Err(e)) => outcome_error = Some(format!("{e:?}")),
            Err(_) => outcome_error = Some(format!("任务超时（{}s）", req.timeout_secs)),
        }
    }

    let ended_at = chrono::Utc::now().to_rfc3339();
    let mut outcome = {
        let s = state.lock().unwrap();
        RunOutcome {
            session_id: s.session_id.clone(),
            stop_reason: s.stop_reason.clone(),
            assistant_text: s.reply.latest().to_string(),
            perms: s.perms.clone(),
            updates: s.updates,
            started_at,
            ended_at,
            error: None,
        }
    };
    outcome.error = outcome_error;
    outcome
}
