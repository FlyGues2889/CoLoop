//! 用本地 Python mock Agent 对 `elicitation/create` 做一次端到端往返：
//! 客户端声明能力 → initialize → session/new → session/prompt →
//! 未知方法 -32601 → form 提问 accept → url 提问 accept → elicitation/complete 通知。

use coloop_core::agent::AgentId;
use coloop_core::audit::AuditStore;
use coloop_core::policy::Policy;
use coloop_core::runner::{
    ElicitationAnswer, ElicitationHandler, ElicitationPrompt, PermissionMode, RunRequest,
    run_session,
};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// 找可用的 Python 解释器：Windows CI 上可能只有 `py -3` 或 `python3`，
/// 本机常见的是 `python`，逐个探测而不假定一定叫 python。
fn find_python() -> (String, Vec<String>) {
    for candidate in ["python", "python3"] {
        if std::process::Command::new(candidate)
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
            return (candidate.to_string(), Vec::new());
        }
    }
    if std::process::Command::new("py")
        .args(["-3", "--version"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
    {
        return ("py".to_string(), vec!["-3".to_string()]);
    }
    panic!("测试需要 PATH 中可用的 Python（python / python3 / py -3）来运行 mock ACP Agent");
}

#[tokio::test]
async fn elicitation_roundtrip_with_mock_agent() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let fixture = manifest
        .join("tests")
        .join("fixtures")
        .join("mock_acp_agent.py");
    assert!(
        fixture.is_file(),
        "缺少 mock fixture: {}",
        fixture.display()
    );

    let root = std::env::temp_dir().join(format!("coloop-elicit-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let workspace = root.join("ws");
    std::fs::create_dir_all(&workspace).unwrap();
    let transcript_path = root.join("transcript.json");
    let audit_path = root.join("audit.sqlite");
    let audit = Arc::new(AuditStore::open(&audit_path).expect("打开审计库"));

    // 用环境变量覆盖 OpenCode 可执行文件与参数，让 run_session 拉起 mock Agent
    // （本文件只有一个测试，环境变量改动不会与其他测试并发冲突）
    unsafe {
        let (python, prefix_args) = find_python();
        let mut opencode_args = prefix_args;
        opencode_args.push(fixture.to_string_lossy().to_string());
        std::env::set_var("COLOOP_OPENCODE_BIN", python);
        std::env::set_var("COLOOP_OPENCODE_ARGS", opencode_args.join("\n"));
    }

    let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(vec![]));
    let seen_handler = seen.clone();
    let handler: ElicitationHandler = Arc::new(move |p: ElicitationPrompt| {
        let seen = seen_handler.clone();
        Box::pin(async move {
            seen.lock().unwrap().push(p.mode.clone());
            if p.mode == "form" {
                ElicitationAnswer::accept(Some(json!({
                    "name": "fly-secret-name",
                    "count": 3,
                    "confirm": true,
                    "env": "prod"
                })))
            } else {
                ElicitationAnswer::accept(None)
            }
        })
    });

    let events: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(vec![]));
    let events_cb = events.clone();
    let outcome = run_session(RunRequest {
        agent: AgentId::OpenCode,
        workspace: workspace.clone(),
        prompt: "请完成部署配置".to_string(),
        policy: Policy::builtin(),
        mode: PermissionMode::Interactive { timeout_secs: 20 },
        timeout_secs: 30,
        model: None,
        thought: None,
        env: vec![(
            "MOCK_ACP_TRANSCRIPT".to_string(),
            transcript_path.to_string_lossy().to_string(),
        )],
        audit: Some(audit.clone()),
        quiet: true,
        ask_handler: None,
        elicitation_handler: Some(handler),
        on_event: Some(Arc::new(move |_sid, kind, payload| {
            events_cb
                .lock()
                .unwrap()
                .push((kind.to_string(), payload.to_string()));
        })),
        sector_scopes: vec![],
        permission_preset: coloop_core::policy::PermissionPreset::Supervised,
        mcp_servers: vec![],
    })
    .await;

    unsafe {
        std::env::remove_var("COLOOP_OPENCODE_BIN");
        std::env::remove_var("COLOOP_OPENCODE_ARGS");
    }

    assert!(outcome.error.is_none(), "会话出错: {:?}", outcome.error);
    assert_eq!(outcome.session_id, "mock-session-1");
    assert_eq!(
        *seen.lock().unwrap(),
        vec!["form".to_string(), "url".to_string()]
    );

    // mock 侧记录
    let text = std::fs::read_to_string(&transcript_path).expect("读取 mock transcript");
    let t: Value = serde_json::from_str(&text).expect("解析 transcript");
    assert_eq!(t["initialized"], true);

    // 客户端能力声明：form + url
    let el = &t["clientCapabilities"]["elicitation"];
    assert!(el.is_object(), "未声明 elicitation 能力: {el}");
    assert!(el["form"].is_object(), "未声明 form 能力: {el}");
    assert!(el["url"].is_object(), "未声明 url 能力: {el}");

    // 未知方法 → -32601
    assert_eq!(t["unknownError"]["code"], -32601);

    // form accept：content 为校验后的协议类型
    assert_eq!(t["formResponse"]["action"], "accept");
    assert_eq!(t["formResponse"]["content"]["name"], "fly-secret-name");
    assert_eq!(t["formResponse"]["content"]["count"], 3);
    assert_eq!(t["formResponse"]["content"]["confirm"], true);
    assert_eq!(t["formResponse"]["content"]["env"], "prod");

    // url accept：无 content
    assert_eq!(t["urlResponse"]["action"], "accept");
    assert!(t["urlResponse"].get("content").is_none());
    assert_eq!(t["completeSent"], true);

    // 前端事件流：pending/final elicitation_request + elicitation_complete
    let evs = events.lock().unwrap();
    let elicit_events: Vec<&(String, String)> = evs
        .iter()
        .filter(|(k, _)| k == "elicitation_request")
        .collect();
    assert!(elicit_events.len() >= 4, "事件不足: {evs:?}");
    assert!(
        elicit_events
            .iter()
            .any(|(_, p)| p.contains("\"phase\":\"pending\""))
    );
    assert!(
        evs.iter()
            .any(|(k, p)| k == "elicitation_complete" && p.contains("mock-url-1"))
    );
    assert!(!evs.iter().any(|(k, _)| k == "permission_request"));

    // 审计：kind=elicitation_request，且不含用户填写的原文值
    let rows = audit.session_events("mock-session-1", 100);
    let audit_elicit: Vec<_> = rows
        .iter()
        .filter(|r| r.kind == "elicitation_request")
        .collect();
    assert!(
        !audit_elicit.is_empty(),
        "缺少 elicitation_request 审计记录"
    );
    assert!(
        audit_elicit
            .iter()
            .any(|r| r.payload.contains("\"action\":\"accept\""))
    );
    for r in &rows {
        assert!(
            !r.payload.contains("fly-secret-name"),
            "审计不应记录用户填写的敏感值: {}",
            r.payload
        );
    }

    let _ = std::fs::remove_dir_all(&root);
}
