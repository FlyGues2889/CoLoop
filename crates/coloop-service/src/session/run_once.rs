use super::cancel::CancelToken;
use super::connection::ConnectionHandle;
use super::permission::{is_coloop_scope_tool, parse_perm, pick_option};
use super::run_once_helpers::{build_acp_agent, finalize_attempt, init_session_state};
use super::*;
use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    CancelNotification, CompleteElicitationNotification, ContentBlock, InitializeRequest,
    LoadSessionRequest, PromptRequest, SessionId, SessionNotification, SessionUpdate, TextContent,
};
use agent_client_protocol::{Agent, UntypedMessage};
use coloop_core::audit::VerdictRow;
use coloop_core::knowledge::is_prompt_file;
use coloop_core::policy::{dangerous_reason, decide_with_preset, is_tool_file, path_in_scope};
use coloop_core::runner::{
    AskAnswer, AskPrompt, PermRecord, PermissionMode, RequestRoute, RunRequest,
    apply_client_capabilities, handle_elicitation_request, route_request_method,
};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
#[allow(clippy::type_complexity)]
pub(crate) async fn run_once(
    req: &RunRequest,
    resume: Option<String>,
    prompt: String,
    cancel: Option<CancelToken>,
    conn: ConnectionHandle,
    attempt: u32,
    on_session: Option<Arc<dyn Fn(&str) + Send + Sync>>,
) -> AttemptResult {
    let started_at = chrono::Utc::now().to_rfc3339();
    let state = init_session_state(req, cancel.as_ref());

    let agent = build_acp_agent(req);

    let st_notif = state.clone();
    let st_perm = state.clone();
    let ws_perm = req.workspace.clone();
    let ws_conn = req.workspace.clone();
    let state_conn = state.clone();
    let conn_notif = conn.clone();
    let conn_perm = conn.clone();
    let conn_conn = conn.clone();
    let model = req.model.clone();
    let thought = req.thought.clone();
    let quiet = req.quiet;
    let ask_handler = req.ask_handler.clone();
    let mcp_servers = if req.mode == PermissionMode::RejectAll {
        Vec::new()
    } else {
        req.mcp_servers.clone()
    };
    let agent_label = req.agent.display().to_string();
    let cancel_conn = cancel.clone();
    let cancel_perm = cancel.clone();
    let st_complete = state.clone();
    let conn_complete = conn.clone();

    let fut = agent_client_protocol::Client
        .v1()
        .on_receive_notification(
            async move |n: SessionNotification, _cx| {
                conn_notif.touch();
                let (sid, ag, kind, payload, audit, handler, replayed) = {
                    let mut s = st_notif.lock().unwrap();
                    s.last_activity = std::time::Instant::now();
                    let replayed = s.replaying;
                    if !replayed {
                        s.updates += 1;
                    }
                    let upd = &n.update;
                    if s.session_id.is_empty() {
                        s.session_id = n.session_id.0.to_string();
                    }
                    if !replayed {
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
                                    eprintln!("[tool] {} {:?}", title, tc.kind);
                                }
                            }
                            SessionUpdate::UserMessageChunk(_) => {
                                // 新的用户消息（含插话 / 续聊）开启新的一轮回答
                                s.reply.finish_round();
                            }
                            _ => {}
                        }
                    }
                    let kind = match upd {
                        SessionUpdate::ToolCall(_) => "tool_call",
                        SessionUpdate::ToolCallUpdate(_) => "tool_call_update",
                        SessionUpdate::AgentMessageChunk(_) => "agent_message",
                        SessionUpdate::AgentThoughtChunk(_) => "agent_thought",
                        SessionUpdate::UsageUpdate(_) => "usage",
                        _ => "update",
                    };
                    let payload =
                        serde_json::to_string(upd).unwrap_or_else(|_| format!("{upd:?}"));
                    (
                        s.session_id.clone(),
                        s.agent_id.clone(),
                        kind,
                        payload,
                        s.audit.clone(),
                        s.on_event.clone(),
                        replayed,
                    )
                };
                conn_notif.set_session(&sid);
                if replayed {
                    // session/load 回放的历史消息：不落审计、不推实时事件，也不计入回复
                    return Ok(());
                }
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
        // URL 模式提问完成通知：转给前端关闭等待中的弹窗
        .on_receive_notification(
            async move |n: CompleteElicitationNotification, _cx| {
                conn_complete.touch();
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
                conn_perm.touch();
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
                        let conn_wait = conn_perm.clone();
                        let res = handle_elicitation_request(
                            &rq.params,
                            &sid,
                            &ag,
                            mode,
                            elicit_handler.as_ref(),
                            audit.as_ref(),
                            on_event.as_ref(),
                            move |on| {
                                if on {
                                    conn_wait.begin_wait_input();
                                } else {
                                    conn_wait.end_wait_input();
                                }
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
                            Err(msg) => responder.respond_with_error(
                                agent_client_protocol::Error::new(
                                    agent_client_protocol::ErrorCode::INVALID_PARAMS,
                                    msg,
                                ),
                            ),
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
                let (mut decision, mut reason, mode, audit, sid, ag, sector_scopes) = {
                    let s = st_perm.lock().unwrap();
                    let reject_all = s.mode == PermissionMode::RejectAll;
                    let scopes_now = cancel_perm
                        .as_ref()
                        .map(|t| t.scopes())
                        .unwrap_or_else(|| s.sector_scopes.clone());
                    // 板块沙箱：路径超出所选板块范围时不再直接拒绝，改为弹窗让用户确认是否允许跨出；
                    // 策略本身拒绝（如 .project-os 禁止写入）或自检模式保持拒绝。
                    // 允许范围：以取消令牌里的实时范围为准（运行中批准额外范围后立即生效）
                    let sector_outside = !scopes_now.is_empty()
                        && !info.rel_paths.is_empty()
                        && info.rel_paths.iter().any(|rp| {
                            !is_prompt_file(rp)
                                && !is_tool_file(rp)
                                && !scopes_now.iter().any(|sc| path_in_scope(sc, rp))
                        });
                    let mut sector_scopes = if sector_outside {
                        scopes_now.clone()
                    } else {
                        Vec::new()
                    };
                    let (d, r) = decide_with_preset(
                        &s.policy,
                        s.permission_preset,
                        &info,
                        danger.as_deref(),
                        sector_outside,
                        &scopes_now,
                        s.allow_all,
                        reject_all,
                    );
                    let mut decision = d;
                    let mut reason = if sector_outside && decision == "ask" {
                        format!("{SECTOR_REQUEST_PREFIX}{r}")
                    } else {
                        r
                    };
                    // 内置 coloop 范围申请工具不直接操作文件，由 scope-request 弹窗负责真正的范围确认；
                    // 这里直接放行其通用权限层，避免先弹权限框或“本会话无限制”把范围弹窗吞掉
                    if decision == "ask" && is_coloop_scope_tool(&info) {
                        decision = "allow".to_string();
                        reason = "内置范围申请工具（由范围审批弹窗确认）".to_string();
                        sector_scopes.clear();
                    }
                    (
                        decision,
                        reason,
                        s.mode,
                        s.audit.clone(),
                        s.session_id.clone(),
                        s.agent_id.clone(),
                        sector_scopes,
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
                        conn_perm.begin_wait_input();
                        let ans = if let Some(handler) = &ask_handler {
                            let sector_reason = if sector_scopes.is_empty() {
                                None
                            } else {
                                let mut msg = format!(
                                    "当前仅允许 {}，该请求涉及板块外路径",
                                    sector_scopes.join("、")
                                );
                                if let Some(d) = &danger {
                                    msg.push_str(&format!("；同时命中{}", d));
                                }
                                Some(format!("{SECTOR_REQUEST_PREFIX}{msg}"))
                            };
                            let preset_str = st_perm.lock().unwrap().permission_preset.as_str().to_string();
                            let p = AskPrompt {
                                tool: rec.tool.clone(),
                                kind: rec.kind.clone(),
                                title: rec.title.clone(),
                                paths: rec.paths.clone(),
                                command: rec.command.clone(),
                                timeout_secs,
                                dangerous: danger.is_some() || !sector_scopes.is_empty(),
                                danger_reason: sector_reason.or_else(|| danger.clone()),
                                permission_preset: Some(preset_str),
                            };
                            handler(p).await
                        } else {
                            AskAnswer::deny("没有可用的权限确认通道")
                        };
                        conn_perm.end_wait_input();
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
                        reason = if sector_scopes.is_empty() {
                            ans.reason
                        } else {
                            format!("{SECTOR_REQUEST_PREFIX}{}", ans.reason)
                        };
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
                conn_perm.touch();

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
                "CoLoop",
                env!("CARGO_PKG_VERSION"),
            ));
            apply_client_capabilities(&mut init_req);
            let init_resp = cx.send_request(init_req).block_task().await?;
            coloop_core::models::update_cached_session_resume(
                &req.agent,
                init_resp.agent_capabilities.load_session,
            );

            let session_id: SessionId = if let Some(prev) = &resume {
                if !init_resp.agent_capabilities.load_session {
                    state_conn.lock().unwrap().fatal = Some(format!(
                        "{agent_label} 不支持恢复历史会话（未声明 session/load 能力），请改用「重新派发」"
                    ));
                    return Ok(());
                }
                let load = || {
                    let mut r = LoadSessionRequest::new(
                        SessionId::new(prev.clone()),
                        ws_conn.clone(),
                    );
                    if !mcp_servers.is_empty() {
                        r = r.mcp_servers(mcp_servers.clone());
                    }
                    r
                };
                // `session/load` 期间 Agent 会回放历史会话（旧消息、旧工具调用等通知）：
                // 回放内容不属于本轮新事件，不进入回复、审计与实时事件。
                state_conn.lock().unwrap().replaying = true;
                let loaded = match cx.send_request(load()).block_task().await {
                    Ok(_) => Ok(()),
                    Err(e) if !mcp_servers.is_empty() => {
                        // 部分 Agent 的 session/load 不接受 MCP 列表：去掉后重试，保证继续会话可用
                        if !quiet {
                            eprintln!("[mcp] 载入会话附带 MCP 失败，改为不带 MCP 重试: {e:?}");
                        }
                        let mut r = LoadSessionRequest::new(
                            SessionId::new(prev.clone()),
                            ws_conn.clone(),
                        );
                        r = r.mcp_servers(Vec::new());
                        cx.send_request(r).block_task().await.map(|_| ())
                    }
                    Err(e) => Err(e),
                };
                {
                    let mut s = state_conn.lock().unwrap();
                    s.replaying = false;
                    // 丢弃回放期间可能残留的内容，保证只保留本轮新回答
                    s.reply.reset();
                }
                if let Err(e) = loaded {
                    state_conn.lock().unwrap().fatal =
                        Some(format!("{agent_label} 载入历史会话失败：{e:?}"));
                    return Ok(());
                }
                SessionId::new(prev.clone())
            } else {
                match coloop_core::integrations::new_session_with_fallback(
                    ws_conn.clone(),
                    mcp_servers,
                    |r| {
                        let cx = cx.clone();
                        async move { cx.send_request(r).block_task().await }
                    },
                )
                .await
                {
                    Ok((sess, fallback)) => {
                        if fallback && !quiet {
                            eprintln!("[mcp] 带 MCP 创建会话失败，已改为空列表重试一次");
                        }
                        sess.session_id
                    }
                    Err(e) => {
                        state_conn.lock().unwrap().fatal =
                            Some(format!("{agent_label} 创建会话失败：{e:?}"));
                        return Ok(());
                    }
                }
            };
            let sid_str = session_id.0.to_string();
            if let Some(hook) = &on_session {
                hook(&sid_str);
            }
            {
                let mut s = state_conn.lock().unwrap();
                s.session_id = sid_str.clone();
            }
            conn_conn.mark_connected(&sid_str, attempt);
            if attempt > 0 {
                let (audit_c, ev_c, ag_c) = {
                    let s = state_conn.lock().unwrap();
                    (s.audit.clone(), s.on_event.clone(), s.agent_id.clone())
                };
                emit_connection_event(
                    &audit_c,
                    &ev_c,
                    &ag_c,
                    &sid_str,
                    "reconnected",
                    &format!("已重新连接 Agent 平台（第 {attempt} 次重连成功）"),
                    attempt,
                    None,
                );
            }

            if let Some(m) = &model {
                let raw = UntypedMessage::new(
                    "session/set_config_option",
                    json!({
                        "sessionId": session_id.0,
                        "configId": "model",
                        "type": "id",
                        "value": m
                    }),
                )?;
                match cx.send_request::<UntypedMessage>(raw).block_task().await {
                    Ok(_) => {
                        if !quiet {
                            eprintln!("[model] 已切换为 {m}");
                        }
                    }
                    Err(e) => eprintln!("[model] 切换失败: {e:?}"),
                }
            }

            if let Some((cfg_id, value)) = &thought {
                let raw = UntypedMessage::new(
                    "session/set_config_option",
                    json!({
                        "sessionId": session_id.0,
                        "configId": cfg_id,
                        "type": "id",
                        "value": value
                    }),
                )?;
                match cx.send_request::<UntypedMessage>(raw).block_task().await {
                    Ok(_) => {
                        if !quiet {
                            eprintln!("[thought] {cfg_id} = {value}");
                        }
                    }
                    Err(e) => eprintln!("[thought] 设置失败: {e:?}"),
                }
            }

            // 取消 / 插话监听：收到取消令牌或插话时向 Agent 发送 session/cancel，
            // 当前回合结束（或仍被保留）后由下面的循环决定退出还是带着插话继续
            let mut cancel_guard: Option<tokio::sync::oneshot::Sender<()>> = None;
            if let Some(tok) = cancel_conn.clone() {
                let cx_cancel = cx.clone();
                let sid_cancel = session_id.clone();
                let (tx, mut rx) = tokio::sync::oneshot::channel::<()>();
                cancel_guard = Some(tx);
                tokio::spawn(async move {
                    let mut seen = tok.interject_seq();
                    loop {
                        tokio::select! {
                            _ = tok.cancelled() => {
                                let _ = cx_cancel.send_notification(CancelNotification::new(sid_cancel.clone()));
                                break;
                            }
                            _ = tok.interject_after(&mut seen) => {
                                // 插话：打断当前回合；prompt 返回后主循环会把插话作为新指令在同一会话里续跑
                                if tok.is_cancelled() {
                                    let _ = cx_cancel.send_notification(CancelNotification::new(sid_cancel.clone()));
                                    break;
                                }
                                if tok.has_interject() {
                                    let _ = cx_cancel.send_notification(CancelNotification::new(sid_cancel.clone()));
                                }
                            }
                            _ = &mut rx => break,
                        }
                    }
                });
            }

            let mut current_prompt = prompt.clone();
            let stop_reason = loop {
                {
                    let mut s = state_conn.lock().unwrap();
                    // 新的 prompt 开启新的一轮回答：即使上一轮留下了文字，也会被本轮的新回答替换
                    s.reply.finish_round();
                }
                let resp = cx
                    .send_request(PromptRequest::new(
                        session_id.clone(),
                        vec![ContentBlock::Text(TextContent::new(current_prompt))],
                    ))
                    .block_task()
                    .await?;
                let reason = format!("{:?}", resp.stop_reason);
                if cancel_conn.as_ref().is_some_and(|t| t.is_cancelled()) {
                    break reason;
                }
                let queued = cancel_conn
                    .as_ref()
                    .map(|t| t.take_interjects())
                    .unwrap_or_default();
                if queued.is_empty() {
                    break reason;
                }
                // 把排队的插话记入审计并推到实时流，然后在同一会话里继续
                let payloads: Vec<String> = queued
                    .iter()
                    .map(|text| json!({ "text": text }).to_string())
                    .collect();
                {
                    let mut s = state_conn.lock().unwrap();
                    // 插话即新的一轮对话：之前的文字不与新回答拼接
                    s.reply.finish_round();
                    let audit = s.audit.clone();
                    let handler = s.on_event.clone();
                    let agent_id = s.agent_id.clone();
                    let sid = session_id.0.to_string();
                    for payload in &payloads {
                        if let Some(a) = &audit {
                            a.record_event(&sid, &agent_id, "user_interject", payload);
                        }
                        if let Some(h) = &handler {
                            h(&sid, "user_interject", payload);
                        }
                    }
                }
                if cancel_conn.as_ref().is_some_and(|t| t.is_cancelled()) {
                    break reason;
                }
                current_prompt = format!(
                    "用户在任务执行过程中插话，补充要求如下（请优先照此调整，并继续完成原任务）：\n{}",
                    queued.join("\n")
                );
            };
            if let Some(tx) = cancel_guard.take() {
                let _ = tx.send(());
            }
            {
                let mut s = state_conn.lock().unwrap();
                s.stop_reason = stop_reason;
            }
            Ok(())
        });

    // 会话存活监控：timeout_secs = 0 时不限制总时长；取消时留出宽限期再强制终止
    let started_mono = std::time::Instant::now();
    let mut outcome_error: Option<String> = None;
    let mut forced_cancel = false;
    let mut transport_err = false;
    let mut manual_lost: Option<String> = None;
    let mut recheck_seen = conn.recheck_seq();
    let deadline = if req.timeout_secs > 0 {
        Some(std::time::Instant::now() + Duration::from_secs(req.timeout_secs))
    } else {
        None
    };
    let mut cancel_deadline: Option<std::time::Instant> = None;
    let mut interject_deadline: Option<std::time::Instant> = None;
    let mut next_report = std::time::Instant::now() + Duration::from_secs(60);
    {
        let mut fut = Box::pin(fut);
        loop {
            tokio::select! {
                r = &mut fut => {
                    match r {
                        Ok(()) => {}
                        Err(e) => {
                            outcome_error = Some(format!("{e:?}"));
                            transport_err = true;
                        }
                    }
                    break;
                }
                _ = conn.recheck_after(&mut recheck_seen) => {
                    // 刷新检测判定会话无响应：立刻断开当前连接走重连流程
                    let reason = conn
                        .take_recheck()
                        .unwrap_or_else(|| "手动检测：会话长时间无响应".to_string());
                    if conn.waiting_input() > 0 {
                        // 正在等用户点权限确认，连接仍然存活：忽略本次重连请求
                        if !quiet {
                            eprintln!("[conn] 正在等待权限确认，忽略刷新检测的重连请求");
                        }
                        continue;
                    }
                    manual_lost = Some(reason);
                    break;
                }
                _ = wait_cancelled(cancel.as_ref()), if cancel.is_some() && cancel_deadline.is_none() => {
                    cancel_deadline = Some(std::time::Instant::now() + Duration::from_secs(CANCEL_GRACE_SECS));
                    if !quiet {
                        eprintln!("[cancel] 已发送 session/cancel，等待 Agent 停止（最多 {CANCEL_GRACE_SECS}s）");
                    }
                }
                _ = tokio::time::sleep(Duration::from_millis(250)) => {
                    let now = std::time::Instant::now();
                    if let Some(dl) = deadline
                        && now >= dl {
                            outcome_error = Some(format!("任务超时（{}s）", req.timeout_secs));
                            break;
                        }
                    if let Some(cdl) = cancel_deadline
                        && now >= cdl {
                            forced_cancel = true;
                            break;
                        }
                    // 插话后等待 Agent 停止当前回合的宽限期；插话被取走续跑后重置
                    let interjecting = cancel
                        .as_ref()
                        .is_some_and(|c| !c.is_cancelled() && c.has_interject());
                    if interjecting {
                        match interject_deadline {
                            None => {
                                interject_deadline =
                                    Some(now + Duration::from_secs(CANCEL_GRACE_SECS));
                            }
                            Some(dl) if now >= dl => {
                                outcome_error = Some(format!(
                                    "插话未生效：Agent 未在 {CANCEL_GRACE_SECS} 秒内停止当前回合"
                                ));
                                break;
                            }
                            _ => {}
                        }
                    } else {
                        interject_deadline = None;
                    }
                    if now >= next_report {
                        next_report = now + Duration::from_secs(60);
                        let (updates, last_activity, pending) = {
                            let s = state.lock().unwrap();
                            (s.updates, s.last_activity, s.pending_asks)
                        };
                        if !quiet {
                            let silent = last_activity.elapsed().as_secs();
                            let waiting = if pending > 0 {
                                format!("，等待权限确认 {pending} 个")
                            } else {
                                String::new()
                            };
                            eprintln!(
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
        // 强制终止：丢弃连接（ACP SDK 会 kill 子进程）
        drop(fut);
    }

    finalize_attempt(
        started_at,
        &state,
        cancel.as_ref(),
        outcome_error,
        forced_cancel,
        manual_lost,
        transport_err,
    )
}
