use super::permission::is_coloop_scope_tool;
use super::*;
use coloop_core::policy::PermissionInfo;
use std::sync::Arc;
use std::time::Duration;

#[test]
fn coloop_scope_tool_permission_is_auto_allowed() {
    let info = PermissionInfo {
        tool: Some("coloop".to_string()),
        kind: "other".to_string(),
        title: "coloop / request_extra_scope".to_string(),
        ..Default::default()
    };
    assert!(is_coloop_scope_tool(&info));
    let other_tool = PermissionInfo {
        tool: Some("coloop".to_string()),
        kind: "other".to_string(),
        title: "coloop / other_tool".to_string(),
        ..Default::default()
    };
    assert!(!is_coloop_scope_tool(&other_tool));
    let edit = PermissionInfo {
        tool: Some("Edit".to_string()),
        kind: "edit".to_string(),
        title: "Edit request_extra_scope".to_string(),
        ..Default::default()
    };
    assert!(!is_coloop_scope_tool(&edit));
}

#[test]
fn interject_queues_in_order_and_cancel_wins() {
    let tok = CancelToken::new();
    tok.interject(" 先补测试 ".into());
    tok.interject("再跑 lint".into());
    assert!(tok.has_interject());
    assert_eq!(
        tok.take_interjects(),
        vec!["先补测试".to_string(), "再跑 lint".to_string()]
    );
    assert!(!tok.has_interject());
    assert!(tok.take_interjects().is_empty());

    tok.cancel();
    tok.interject("取消后的插话应忽略".into());
    assert!(!tok.has_interject());
}

#[test]
fn detects_agent_platform_disconnect_errors() {
    assert!(is_connection_loss_text("Agent 平台失去本地电脑连接"));
    assert!(is_connection_loss_text(
        "Error: connection reset by peer (os error 10054)"
    ));
    assert!(is_connection_loss_text(
        "Process exited with code 1: 网络连接已断开"
    ));
    assert!(!is_connection_loss_text("模型额度不足"));
    assert!(!is_connection_loss_text("工具调用被策略拒绝"));
}

#[test]
fn connection_handle_tracks_reconnect_lifecycle() {
    let h = ConnectionHandle::new();
    assert_eq!(h.snapshot().status, "connecting");
    h.set_agent("doubao");
    h.mark_connected("sess-1", 0);
    let s = h.snapshot();
    assert_eq!(s.status, "connected");
    assert_eq!(s.agent, "doubao");
    assert_eq!(s.session_id, "sess-1");
    assert!(s.last_error.is_none());

    h.mark_lost("Agent 平台失去本地电脑连接");
    assert_eq!(h.snapshot().status, "lost");
    h.mark_reconnecting(1, "Agent 平台失去本地电脑连接");
    let s = h.snapshot();
    assert_eq!(s.status, "reconnecting");
    assert_eq!(s.attempt, 1);

    h.mark_connected("sess-1", 1);
    let s = h.snapshot();
    assert_eq!(s.status, "connected");
    assert_eq!(s.attempt, 1);
    assert!(s.message.contains("已重新连接"));
    assert!(s.last_error.is_none());

    h.mark_failed("still offline");
    assert_eq!(h.snapshot().status, "failed");

    h.begin_wait_input();
    assert_eq!(h.snapshot().waiting_input, 1);
    h.end_wait_input();
    assert_eq!(h.snapshot().waiting_input, 0);
    // 多余的 end 调用不应下溢
    h.end_wait_input();
    assert_eq!(h.snapshot().waiting_input, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reply_collector_keeps_only_latest_round_and_skips_replay() {
    use coloop_core::agent::AgentId;
    use coloop_core::policy::Policy;
    use coloop_core::runner::{AskAnswer, AskHandler, PermissionMode, RunRequest};

    let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("coloop-core")
        .join("tests")
        .join("fixtures")
        .join("mock_reply_rounds.py");
    assert!(
        fixture.is_file(),
        "缺少 mock fixture: {}",
        fixture.display()
    );
    let root = std::env::temp_dir().join(format!("coloop-reply-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let workspace = root.join("ws");
    std::fs::create_dir_all(&workspace).unwrap();

    // 让 run_session_ext 拉起本地 Python mock Agent（本模块只有这一个测试会拉起 Agent）
    unsafe {
        std::env::set_var("COLOOP_OPENCODE_BIN", "python");
        std::env::set_var(
            "COLOOP_OPENCODE_ARGS",
            fixture.to_string_lossy().to_string(),
        );
    }

    let ask: AskHandler = Arc::new(|_p| Box::pin(async { AskAnswer::allow_once() }));
    let make_req = |mode: &str| RunRequest {
        agent: AgentId::OpenCode,
        workspace: workspace.clone(),
        prompt: "请处理".to_string(),
        policy: Policy::builtin(),
        mode: PermissionMode::Interactive { timeout_secs: 20 },
        timeout_secs: 30,
        model: None,
        thought: None,
        env: vec![
            ("MOCK_REPLY_MODE".to_string(), mode.to_string()),
            (
                "MOCK_REPLY_LOG".to_string(),
                root.join(format!("log-{mode}.json"))
                    .to_string_lossy()
                    .to_string(),
            ),
        ],
        audit: None,
        quiet: true,
        ask_handler: Some(ask.clone()),
        elicitation_handler: None,
        on_event: None,
        sector_scopes: vec![],
        permission_preset: coloop_core::policy::PermissionPreset::Supervised,
        mcp_servers: vec![],
    };

    // 1) 多轮过程 + 权限审批 + 流式结束后整段重复下发：只保留最终一轮回答
    let rounds = run_session_ext(make_req("rounds"), None, None, None, None).await;
    assert!(rounds.error.is_none(), "rounds 出错: {:?}", rounds.error);
    assert_eq!(rounds.session_id, "mock-reply-session-1");
    assert_eq!(rounds.perms.len(), 1, "权限请求应正常走审批流程");
    assert_eq!(rounds.assistant_text, "测试通过，已修复。");

    // 2) session/load 回放历史：回放内容不进入回复，只保留本轮新回答
    let resume = run_session_ext(
        make_req("resume"),
        Some("mock-reply-session-1".to_string()),
        None,
        None,
        None,
    )
    .await;
    assert!(resume.error.is_none(), "resume 出错: {:?}", resume.error);
    assert_eq!(resume.assistant_text, "新的回答。");

    unsafe {
        std::env::remove_var("COLOOP_OPENCODE_BIN");
        std::env::remove_var("COLOOP_OPENCODE_ARGS");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn recheck_request_wakes_waiter_once() {
    let h = ConnectionHandle::new();
    let mut seen = h.recheck_seq();
    h.request_reconnect("刷新检测：会话长时间无响应");
    tokio::time::timeout(Duration::from_secs(1), h.recheck_after(&mut seen))
        .await
        .expect("request_reconnect 应唤醒等待方");
    assert_eq!(
        h.take_recheck().as_deref(),
        Some("刷新检测：会话长时间无响应")
    );
    assert!(h.take_recheck().is_none());
}
