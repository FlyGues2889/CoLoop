use super::constants::{
    ENV_CONTROL_ADDR, MAX_DELEGATE_ACCEPTANCE, MAX_DELEGATE_ACCEPTANCE_ITEM, MAX_DELEGATE_GOAL,
    MAX_DELEGATE_TITLE, SERVER_NAME, TOOL_NAME, TOOL_NAME_DELEGATE,
};
use super::runtime::{
    ScopeControlClient, handle_message, handle_message_with, parse_delegate_args,
};
use super::scope::{
    ScopeDecision, ScopePrecheck, already_in_scope, await_scope_decision, merge_extra_scopes,
    normalize_scope_request, precheck_scope_request, resolve_scope_decision,
};
use super::server::{prompt_note, server};
use super::types::{ScopeControlReply, ScopeControlRequest, normalize_timeout_secs};
use agent_client_protocol::v1::schema::McpServer;
use serde_json::json;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

fn strs(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn temp_ws(tag: &str) -> PathBuf {
    let ws = std::env::temp_dir().join(format!("coloop-scope-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(ws.join("docs")).unwrap();
    std::fs::create_dir_all(ws.join("src")).unwrap();
    ws
}

fn mock_control(
    reply: Option<ScopeControlReply>,
    hold: Duration,
) -> (String, mpsc::Receiver<ScopeControlRequest>) {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) > 0 {
                let req: ScopeControlRequest = serde_json::from_str(line.trim()).unwrap();
                let _ = tx.send(req);
                std::thread::sleep(hold);
                if let Some(r) = reply {
                    let mut out = serde_json::to_string(&r).unwrap();
                    out.push('\n');
                    let _ = stream.write_all(out.as_bytes());
                    let _ = stream.flush();
                }
            }
        }
    });
    (addr, rx)
}

fn test_client(addr: String, timeout_secs: u64) -> ScopeControlClient {
    ScopeControlClient {
        addr,
        token: "tok-test".to_string(),
        project_root: std::env::temp_dir()
            .join("coloop-scope-client-root")
            .to_string_lossy()
            .to_string(),
        task_id: "t-scope".to_string(),
        timeout_secs: normalize_timeout_secs(timeout_secs),
    }
}

#[test]
fn normalize_paths_and_protect() {
    let ws = temp_ws("norm");
    let ok = normalize_scope_request(
        &ws,
        &[
            "docs".to_string(),
            "README.md".to_string(),
            "docs".to_string(),
            ws.join("docs").to_string_lossy().to_string(),
        ],
    );
    assert_eq!(ok.paths, vec!["docs".to_string(), "README.md".to_string()]);
    assert!(ok.rejected.is_empty());
    let outside = normalize_scope_request(&ws, &["../outside".to_string()]);
    assert!(outside.paths.is_empty());
    assert_eq!(outside.rejected.len(), 1);
    let protected = normalize_scope_request(&ws, &[".project-os".to_string()]);
    assert!(protected.paths.is_empty());
    assert!(protected.rejected[0].contains("受保护"));
    assert!(
        normalize_scope_request(&ws, &[".git/config".to_string()])
            .paths
            .is_empty()
    );
    assert!(
        normalize_scope_request(&ws, &[".codebuddy/settings.json".to_string()])
            .paths
            .is_empty()
    );
    assert!(
        normalize_scope_request(&ws, &["  ".to_string()])
            .paths
            .is_empty()
    );
    assert_eq!(
        normalize_scope_request(&ws, &[".".to_string()]).paths,
        vec![".".to_string()]
    );
    let mixed = normalize_scope_request(&ws, &[".".to_string(), ".project-os".to_string()]);
    assert_eq!(mixed.paths, vec![".".to_string()]);
    assert_eq!(mixed.rejected.len(), 1);
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn server_passes_system_env_for_mcp_helper() {
    let exe = std::env::current_exe().unwrap();
    let root = std::env::temp_dir();
    let srv = server(&exe, &root, "t-1", "127.0.0.1:1", "tok", 30);
    let McpServer::Stdio(stdio) = srv else {
        panic!("expected stdio server");
    };
    let keys: Vec<String> = stdio.env.iter().map(|e| e.name.clone()).collect();
    assert!(keys.iter().any(|k| k == ENV_CONTROL_ADDR));
    if cfg!(windows) {
        assert!(keys.iter().any(|k| k.eq_ignore_ascii_case("SystemRoot")));
    }
}

#[test]
fn mcp_protocol_lists_and_calls_tool() {
    let init = handle_message(&json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": "2025-03-26" }
    }))
    .unwrap();
    assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(init["result"]["serverInfo"]["name"], SERVER_NAME);

    let list =
        handle_message(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })).unwrap();
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 2);
    assert_eq!(tools[0]["name"], TOOL_NAME);
    assert!(tools[0]["inputSchema"]["properties"]["paths"].is_object());
    assert_eq!(tools[1]["name"], TOOL_NAME_DELEGATE);
    let schema = tools[1]["inputSchema"]["properties"].as_object().unwrap();
    assert!(schema["title"].is_object());
    assert!(schema["goal"].is_object());
    assert!(schema["acceptance"].is_object());
    assert!(schema["agent"].is_object());
    assert!(schema["reason"].is_object());
    assert!(schema["clause_id"].is_object());

    assert!(
        handle_message(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            .is_none()
    );
    let unknown = handle_message(
        &json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "nope" } }),
    )
    .unwrap();
    assert_eq!(unknown["error"]["code"], -32602);
    let missing = handle_message(&json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": TOOL_NAME, "arguments": {} } })).unwrap();
    assert_eq!(missing["result"]["isError"], true);
    assert!(
        missing["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("缺少 paths")
    );
}

#[test]
fn mcp_tools_call_roundtrip_approved() {
    let (addr, rx) = mock_control(
        Some(ScopeControlReply {
            approved: true,
            message: "用户已批准额外修改范围：docs。".to_string(),
            scopes: vec!["src".to_string(), "docs".to_string()],
        }),
        Duration::from_millis(1),
    );
    let client = test_client(addr, 120);
    assert_eq!(client.timeout_secs, 55);
    let resp = handle_message_with(
        &json!({
            "jsonrpc": "2.0", "id": 9, "method": "tools/call",
            "params": { "name": TOOL_NAME, "arguments": { "paths": ["docs"], "reason": "需要改文档" } }
        }),
        Some((&client, Some(Duration::from_secs(2)))),
    )
    .unwrap();
    assert_eq!(resp["result"]["isError"], false);
    assert!(
        resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("已批准")
    );
    let req = rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let scope = req.scope().expect("应为范围申请");
    assert_eq!(scope.token, "tok-test");
    assert_eq!(scope.task_id, "t-scope");
    assert_eq!(scope.paths, vec!["docs".to_string()]);
    assert_eq!(scope.reason, "需要改文档");
    assert_eq!(scope.timeout_secs, 55);
}

#[test]
fn mcp_tools_call_roundtrip_denied() {
    let (addr, rx) = mock_control(
        Some(ScopeControlReply {
            approved: false,
            message: "用户拒绝了额外修改范围申请。".to_string(),
            scopes: vec!["src".to_string()],
        }),
        Duration::from_millis(1),
    );
    let client = test_client(addr, 30);
    let resp = handle_message_with(
        &json!({
            "jsonrpc": "2.0", "id": 10, "method": "tools/call",
            "params": { "name": TOOL_NAME, "arguments": { "paths": ["docs"] } }
        }),
        Some((&client, Some(Duration::from_secs(2)))),
    )
    .unwrap();
    assert_eq!(resp["result"]["isError"], true);
    assert!(
        resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("拒绝")
    );
    assert!(rx.recv_timeout(Duration::from_secs(2)).is_ok());
}

#[test]
fn mcp_tools_call_roundtrip_timeout() {
    let (addr, rx) = mock_control(None, Duration::from_millis(400));
    let client = test_client(addr, 30);
    let resp = handle_message_with(
        &json!({
            "jsonrpc": "2.0", "id": 11, "method": "tools/call",
            "params": { "name": TOOL_NAME, "arguments": { "paths": ["docs"] } }
        }),
        Some((&client, Some(Duration::from_millis(120)))),
    )
    .unwrap();
    assert_eq!(resp["result"]["isError"], true);
    assert!(
        resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("等待用户决定超时")
    );
    let req = rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(req.scope().unwrap().timeout_secs <= 55);
}

#[test]
fn precheck_ignores_protected_and_outside_paths() {
    let ws = temp_ws("precheck");
    let current = vec!["src".to_string()];
    let plan = precheck_scope_request(
        &ws,
        &current,
        &strs(&[
            "docs",
            ".project-os",
            ".git/config",
            ".codebuddy/settings.json",
            "../outside",
        ]),
    );
    match plan {
        ScopePrecheck::NeedsApproval {
            needed,
            rejected,
            rejected_note,
        } => {
            assert_eq!(needed, vec!["docs".to_string()]);
            assert_eq!(rejected.len(), 4);
            assert!(rejected_note.contains("已忽略"));
            assert!(rejected.iter().any(|r| r.contains("受保护")));
            assert!(rejected.iter().any(|r| r.contains("不在工作区内")));
        }
        other => panic!("expected NeedsApproval, got {other:?}"),
    }
    let plan = precheck_scope_request(&ws, &current, &strs(&[".project-os", "../outside"]));
    match plan {
        ScopePrecheck::NothingRequested { message, rejected } => {
            assert!(message.contains("已忽略"));
            assert_eq!(rejected.len(), 2);
        }
        other => panic!("expected NothingRequested, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn precheck_skips_popup_when_already_in_scope_or_unrestricted() {
    let ws = temp_ws("precheck2");
    let already = precheck_scope_request(&ws, &strs(&["src", "docs"]), &strs(&["docs/guide.md"]));
    match already {
        ScopePrecheck::AlreadyInScope { message, .. } => assert!(message.contains("无需额外申请")),
        other => panic!("expected AlreadyInScope, got {other:?}"),
    }
    let no_scope = precheck_scope_request(&ws, &[], &strs(&["docs"]));
    match no_scope {
        ScopePrecheck::NoRestriction { message, .. } => assert!(message.contains("不需要额外申请")),
        other => panic!("expected NoRestriction, got {other:?}"),
    }
    let no_scope_protected = precheck_scope_request(&ws, &[], &strs(&[".project-os"]));
    match no_scope_protected {
        ScopePrecheck::NoRestriction { message, rejected } => {
            assert!(message.contains("已忽略") && rejected.len() == 1);
        }
        other => panic!("expected NoRestriction with rejected note, got {other:?}"),
    }
    let empty = precheck_scope_request(&ws, &strs(&["src"]), &[]);
    assert!(matches!(empty, ScopePrecheck::NothingRequested { .. }));
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn decision_approve_deny_timeout_update_scopes() {
    let current = strs(&["src"]);
    let needed = strs(&["docs"]);
    let approved = resolve_scope_decision(&current, &needed, ScopeDecision::Approved);
    assert!(approved.approved);
    assert_eq!(approved.scopes, strs(&["src", "docs"]));
    assert_eq!(approved.added, needed);
    assert!(already_in_scope(&approved.scopes, "docs/guide.md"));

    for decision in [
        ScopeDecision::Denied,
        ScopeDecision::TimedOut,
        ScopeDecision::Cancelled,
    ] {
        let out = resolve_scope_decision(&current, &needed, decision);
        assert!(!out.approved);
        assert_eq!(out.scopes, current);
        assert!(out.added.is_empty());
        assert!(!already_in_scope(&out.scopes, "docs/guide.md"));
    }
}

#[test]
fn await_decision_handles_approve_deny_disconnect_and_timeout() {
    let (tx, rx) = mpsc::channel();
    tx.send(true).unwrap();
    assert_eq!(
        await_scope_decision(&rx, Duration::from_millis(500)),
        ScopeDecision::Approved
    );

    let (tx, rx) = mpsc::channel();
    tx.send(false).unwrap();
    assert_eq!(
        await_scope_decision(&rx, Duration::from_millis(500)),
        ScopeDecision::Denied
    );

    let (tx, rx) = mpsc::channel::<bool>();
    drop(tx);
    assert_eq!(
        await_scope_decision(&rx, Duration::from_millis(500)),
        ScopeDecision::Cancelled
    );

    let (_tx, rx) = mpsc::channel::<bool>();
    assert_eq!(
        await_scope_decision(&rx, Duration::from_millis(30)),
        ScopeDecision::TimedOut
    );
}

#[test]
fn merge_extra_scopes_dedups_for_resume() {
    let mut extra = vec!["docs".to_string()];
    merge_extra_scopes(&mut extra, &strs(&["Docs", "README.md", " "]));
    assert_eq!(extra, strs(&["docs", "README.md"]));
}

#[test]
fn prompt_note_mentions_tool() {
    let note = prompt_note(&["src".to_string(), ".".to_string()]);
    assert!(note.contains("`src`"));
    assert!(note.contains(TOOL_NAME));
    assert!(note.contains(SERVER_NAME));
}

#[test]
fn parse_delegate_args_validates_and_trims() {
    // 缺少标题
    assert!(
        parse_delegate_args(&json!({ "goal": "这是一段至少十个字的任务说明" }))
            .unwrap_err()
            .contains("title")
    );
    // 标题超长
    let long_title: String = "标".repeat(MAX_DELEGATE_TITLE + 1);
    assert!(
        parse_delegate_args(
            &json!({ "title": long_title, "goal": "这是一段至少十个字的任务说明" })
        )
        .unwrap_err()
        .contains("title")
    );
    // 任务书过短 / 过长
    assert!(
        parse_delegate_args(&json!({ "title": "子任务", "goal": "太短" }))
            .unwrap_err()
            .contains("goal")
    );
    let long_goal: String = "目".repeat(MAX_DELEGATE_GOAL + 1);
    assert!(
        parse_delegate_args(&json!({ "title": "子任务", "goal": long_goal }))
            .unwrap_err()
            .contains("goal")
    );
    // 验收条目超长
    let long_item: String = "条".repeat(MAX_DELEGATE_ACCEPTANCE_ITEM + 1);
    assert!(
        parse_delegate_args(&json!({
            "title": "子任务", "goal": "这是一段至少十个字的任务说明", "acceptance": [long_item]
        }))
        .unwrap_err()
        .contains("验收标准")
    );

    let input = parse_delegate_args(&json!({
        "title": "  修一下登录页  ",
        "goal": "  修复登录页的校验提示，确保错误信息可见。  ",
        "acceptance": ["  ", "校验提示可见", "  密码错误提示", "a", "b", "c", "d", "e", "f", "g"],
        "agent": "  ",
        "reason": "拆分原因：登录校验独立成项。",
        "clause_id": "  ",
    }))
    .unwrap();
    assert_eq!(input.title, "修一下登录页");
    assert_eq!(input.goal, "修复登录页的校验提示，确保错误信息可见。");
    assert_eq!(input.acceptance.len(), MAX_DELEGATE_ACCEPTANCE);
    assert_eq!(input.acceptance[0], "校验提示可见");
    assert!(input.agent.is_none());
    assert!(input.clause_id.is_none());
    assert!(input.reason.starts_with("拆分原因"));

    let with_agent = parse_delegate_args(&json!({
        "title": "子任务", "goal": "这是一段至少十个字的任务说明", "agent": "opencode", "clause_id": "C2"
    }))
    .unwrap();
    assert_eq!(with_agent.agent.as_deref(), Some("opencode"));
    assert_eq!(with_agent.clause_id.as_deref(), Some("C2"));
}

#[test]
fn control_request_compat_old_format_and_delegate() {
    // 旧格式：没有 op 字段，反序列化按 scope 处理
    let old: ScopeControlRequest = serde_json::from_value(json!({
        "token": "t", "projectRoot": "/root", "taskId": "t-1",
        "paths": ["docs"], "reason": "改文档", "timeoutSecs": 30
    }))
    .unwrap();
    let scope = old.scope().expect("旧格式应为 scope");
    assert_eq!(scope.token, "t");
    assert_eq!(scope.task_id, "t-1");
    assert_eq!(scope.paths, vec!["docs".to_string()]);
    assert!(old.delegate().is_none());

    // 显式 op=scope 同样识别为 scope
    let explicit: ScopeControlRequest = serde_json::from_value(json!({
        "op": "scope", "token": "t", "projectRoot": "/root", "taskId": "t-2", "paths": []
    }))
    .unwrap();
    assert!(explicit.scope().is_some());

    // delegate 请求
    let del: ScopeControlRequest = serde_json::from_value(json!({
        "op": "delegate", "token": "t", "projectRoot": "/root", "taskId": "t-3",
        "delegate": { "title": "子任务", "goal": "这是一段至少十个字的任务说明", "acceptance": ["验收一"] }
    }))
    .unwrap();
    let d = del.delegate().expect("应为 delegate 请求");
    assert_eq!(d.task_id, "t-3");
    assert_eq!(d.delegate.title, "子任务");
    assert_eq!(d.delegate.acceptance, vec!["验收一".to_string()]);
    assert!(del.scope().is_none());

    // 序列化往返：带 op 标签
    let text = serde_json::to_string(&del).unwrap();
    assert!(text.contains("\"op\":\"delegate\""));
    let back: ScopeControlRequest = serde_json::from_str(&text).unwrap();
    assert!(back.delegate().is_some());
}

#[test]
fn delegate_tool_call_roundtrip_and_text_passthrough() {
    let (addr, rx) = mock_control(
        Some(ScopeControlReply {
            approved: true,
            message: "已创建草稿子任务「修登录页」（t-abc123），等待用户批准并派发。".to_string(),
            scopes: vec![],
        }),
        Duration::from_millis(1),
    );
    let client = test_client(addr, 30);
    let resp = handle_message_with(
        &json!({
            "jsonrpc": "2.0", "id": 12, "method": "tools/call",
            "params": { "name": TOOL_NAME_DELEGATE, "arguments": {
                "title": "修登录页", "goal": "修复登录页校验提示，确保错误信息可见。", "reason": "登录校验独立"
            } }
        }),
        Some((&client, Some(Duration::from_secs(2)))),
    )
    .unwrap();
    assert_eq!(resp["result"]["isError"], false);
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("草稿子任务") && text.contains("等待用户批准并派发"));
    let req = rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let d = req.delegate().expect("应为 delegate 请求");
    assert_eq!(d.delegate.title, "修登录页");
    assert_eq!(d.delegate.reason, "登录校验独立");
}

#[test]
fn delegate_tool_rejects_invalid_args() {
    let resp = handle_message(&json!({
        "jsonrpc": "2.0", "id": 13, "method": "tools/call",
        "params": { "name": TOOL_NAME_DELEGATE, "arguments": { "title": "x" } }
    }))
    .unwrap();
    assert_eq!(resp["result"]["isError"], true);
    assert!(
        resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("goal")
    );
}
