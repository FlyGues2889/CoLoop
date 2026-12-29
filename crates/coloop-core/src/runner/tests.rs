use super::elicitation::handle_elicitation_request;
use super::types::{
    ElicitationAnswer, ElicitationHandler, ElicitationPrompt, EventHandler, PermissionMode,
    RequestRoute, apply_client_capabilities, client_capabilities, route_request_method,
};
use crate::audit::AuditStore;
use crate::elicitation::next_elicitation_id;
use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema::InitializeRequest;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::Mutex as StdMutex;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::time::Duration;

fn form_params() -> Value {
    json!({
        "mode": "form",
        "message": "请输入你的名字",
        "sessionId": "sess-q",
        "requestedSchema": {
            "type": "object",
            "properties": {
                "name": { "type": "string", "title": "名字", "minLength": 1, "maxLength": 20 },
                "age": { "type": "integer", "minimum": 1, "maximum": 120 }
            },
            "required": ["name"]
        }
    })
}

fn url_params() -> Value {
    json!({
        "mode": "url",
        "message": "请在浏览器完成授权",
        "elicitationId": "el-url-1",
        "url": "https://example.com/authorize"
    })
}

fn tmp_db(tag: &str) -> std::path::PathBuf {
    let base = std::env::var_os("CARGO_TARGET_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let p = base.join(format!(
        "coloop-elicit-test-{}-{}-{}.db",
        std::process::id(),
        tag,
        next_elicitation_id().replace('-', "_")
    ));
    let _ = std::fs::remove_file(&p);
    p
}

fn accepting_handler(content: Value) -> ElicitationHandler {
    Arc::new(move |_p: ElicitationPrompt| {
        let c = content.clone();
        Box::pin(async move { ElicitationAnswer::accept(Some(c)) })
    })
}

#[tokio::test]
async fn accept_valid_content_returns_accept_and_audits_without_values() {
    let db = tmp_db("accept");
    let audit = Arc::new(AuditStore::open(&db).unwrap());
    let seen: Arc<StdMutex<Vec<(String, String, String)>>> = Arc::new(StdMutex::new(Vec::new()));
    let seen_ev = seen.clone();
    let on_event: EventHandler = Arc::new(move |sid, kind, payload| {
        seen_ev
            .lock()
            .unwrap()
            .push((sid.to_string(), kind.to_string(), payload.to_string()));
    });
    let waits: Arc<StdMutex<Vec<bool>>> = Arc::new(StdMutex::new(Vec::new()));
    let waits_c = waits.clone();
    let handler = accepting_handler(json!({ "name": "秘密回答值", "age": 20 }));
    let resp = handle_elicitation_request(
        &form_params(),
        "sess-q",
        "opencode",
        PermissionMode::Interactive { timeout_secs: 30 },
        Some(&handler),
        Some(&audit),
        Some(&on_event),
        move |on| waits_c.lock().unwrap().push(on),
    )
    .await
    .unwrap();

    assert_eq!(resp["action"], "accept");
    assert_eq!(resp["content"]["name"], "秘密回答值");
    assert_eq!(resp["content"]["age"], 20);
    assert!(resp.get("outcome").is_none());
    assert_eq!(*waits.lock().unwrap(), vec![true, false]);

    // 实时事件：先 pending，再最终带 action
    let evs = seen.lock().unwrap().clone();
    assert!(
        evs.iter()
            .all(|(sid, kind, _)| sid == "sess-q" && kind == "elicitation_request")
    );
    assert!(evs[0].2.contains("\"phase\":\"pending\""));
    let last: Value = serde_json::from_str(&evs.last().unwrap().2).unwrap();
    assert_eq!(last["mode"], "form");
    assert_eq!(last["action"], "accept");
    assert_eq!(last["message"], "请输入你的名字");
    // 用户填写的原文值绝不能出现在审计 / 事件里
    assert!(!evs.iter().any(|(_, _, p)| p.contains("秘密回答值")));

    let rows = audit.session_events("sess-q", 50);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].kind, "elicitation_request");
    let payload: Value = serde_json::from_str(&rows[0].payload).unwrap();
    assert_eq!(payload["mode"], "form");
    assert_eq!(payload["action"], "accept");
    assert_eq!(payload["message"], "请输入你的名字");
    assert!(!rows[0].payload.contains("秘密回答值"));

    let _ = std::fs::remove_file(&db);
}

#[tokio::test]
async fn decline_and_cancel_return_matching_protocol_shapes() {
    let decline: ElicitationHandler =
        Arc::new(|_p| Box::pin(async { ElicitationAnswer::decline("用户无法回答") }));
    let resp = handle_elicitation_request(
        &form_params(),
        "s1",
        "ag",
        PermissionMode::Interactive { timeout_secs: 30 },
        Some(&decline),
        None,
        None,
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(resp, json!({ "action": "decline" }));

    let cancel: ElicitationHandler =
        Arc::new(|_p| Box::pin(async { ElicitationAnswer::cancel("用户取消请求") }));
    let resp = handle_elicitation_request(
        &form_params(),
        "s1",
        "ag",
        PermissionMode::Interactive { timeout_secs: 30 },
        Some(&cancel),
        None,
        None,
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(resp, json!({ "action": "cancel" }));
}

#[tokio::test]
async fn reject_all_mode_auto_declines_without_calling_handler() {
    let called = Arc::new(AtomicBool::new(false));
    let called_c = called.clone();
    let handler: ElicitationHandler = Arc::new(move |_p| {
        called_c.store(true, AtomicOrdering::SeqCst);
        Box::pin(async { ElicitationAnswer::accept(Some(json!({ "name": "x" }))) })
    });
    let waits: Arc<StdMutex<Vec<bool>>> = Arc::new(StdMutex::new(Vec::new()));
    let waits_c = waits.clone();
    let resp = handle_elicitation_request(
        &form_params(),
        "s1",
        "ag",
        PermissionMode::RejectAll,
        Some(&handler),
        None,
        None,
        move |on| waits_c.lock().unwrap().push(on),
    )
    .await
    .unwrap();
    assert_eq!(resp, json!({ "action": "decline" }));
    assert!(
        !called.load(AtomicOrdering::SeqCst),
        "自检模式不得弹窗或调用 handler"
    );
    assert!(waits.lock().unwrap().is_empty(), "自检模式不得进入等待");
}

#[tokio::test]
async fn no_handler_and_unknown_mode_decline_safely() {
    let resp = handle_elicitation_request(
        &form_params(),
        "s1",
        "ag",
        PermissionMode::Interactive { timeout_secs: 30 },
        None,
        None,
        None,
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(resp, json!({ "action": "decline" }));

    let called = Arc::new(AtomicBool::new(false));
    let called_c = called.clone();
    let handler: ElicitationHandler = Arc::new(move |_p| {
        called_c.store(true, AtomicOrdering::SeqCst);
        Box::pin(async { ElicitationAnswer::accept(None) })
    });
    let unknown = json!({ "mode": "future_mode", "message": "未知模式", "foo": 1 });
    let resp = handle_elicitation_request(
        &unknown,
        "s1",
        "ag",
        PermissionMode::Interactive { timeout_secs: 30 },
        Some(&handler),
        None,
        None,
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(resp, json!({ "action": "decline" }));
    assert!(!called.load(AtomicOrdering::SeqCst));
}

#[tokio::test]
async fn invalid_params_and_invalid_accept_content_fail_safely() {
    // 参数非法 → Err（由调用方转 -32602）
    let err = handle_elicitation_request(
        &json!({ "mode": "url", "message": "m", "elicitationId": "e", "url": "javascript:alert(1)" }),
        "s1",
        "ag",
        PermissionMode::Interactive { timeout_secs: 30 },
        None,
        None,
        None,
        |_| {},
    )
    .await
    .unwrap_err();
    assert!(err.contains("http/https"));

    // accept 但 content 不符合 schema → 降级 decline，不把非法内容发给 Agent
    let handler = accepting_handler(json!({ "name": "x", "age": 999 }));
    let resp = handle_elicitation_request(
        &form_params(),
        "s1",
        "ag",
        PermissionMode::Interactive { timeout_secs: 30 },
        Some(&handler),
        None,
        None,
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(resp, json!({ "action": "decline" }));
}

#[tokio::test]
async fn timeout_auto_cancels_never_accepts() {
    let handler: ElicitationHandler = Arc::new(|_p| {
        Box::pin(async {
            tokio::time::sleep(Duration::from_secs(5)).await;
            ElicitationAnswer::accept(Some(json!({ "name": "late" })))
        })
    });
    let started = std::time::Instant::now();
    let resp = handle_elicitation_request(
        &form_params(),
        "s1",
        "ag",
        PermissionMode::Interactive { timeout_secs: 1 },
        Some(&handler),
        None,
        None,
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(resp, json!({ "action": "cancel" }));
    assert!(started.elapsed() < Duration::from_secs(4));
}

#[tokio::test]
async fn url_mode_accept_returns_accept_without_content() {
    let handler = accepting_handler(json!({ "ignored": true }));
    let resp = handle_elicitation_request(
        &url_params(),
        "s1",
        "ag",
        PermissionMode::Interactive { timeout_secs: 30 },
        Some(&handler),
        None,
        None,
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(resp["action"], "accept");
    assert!(resp.get("content").is_none());
}

#[test]
fn shared_client_capabilities_declare_form_and_url() {
    let caps = client_capabilities();
    let el = caps.elicitation.expect("应声明 elicitation 能力");
    assert!(el.form.is_some());
    assert!(el.url.is_some());
    let mut req = InitializeRequest::new(ProtocolVersion::V1);
    apply_client_capabilities(&mut req);
    assert!(req.client_capabilities.elicitation.is_some());
}

#[test]
fn request_method_routing() {
    assert_eq!(
        route_request_method("session/request_permission"),
        RequestRoute::Permission
    );
    assert_eq!(
        route_request_method("elicitation/create"),
        RequestRoute::Elicitation
    );
    assert_eq!(
        route_request_method("fs/read_text_file"),
        RequestRoute::Unknown
    );
    assert_eq!(route_request_method(""), RequestRoute::Unknown);
}
