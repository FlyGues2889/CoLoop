//! 全生命周期集成测试：真实 Host / 路由 / 安全链路 + 临时 git 仓库，
//! 通过 `coloop-mock-acp` 夹件（同包测试二进制，走 stdio JSON-RPC）驱动 Agent。
//!
//! 覆盖：派发 → 权限裁决落审计 → 回合检查点 → journal turn_ended/finalized；
//! 收尾部分失败 / uncertain 结算与重试 / 人工确认；继续会话 fresh/previous；
//! 合并门禁；对比批次与接力；组合预设。
//!
//! 轮询全部使用有上限循环 + 短间隔 sleep，不依赖固定长等待。

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::{json, Value};

use coloop_core::agent::{AgentId, CustomAcpAgent};
use coloop_core::audit::AuditStore;
use coloop_core::check::{AgentCheck, save_check_record};
use coloop_core::journal::{self, NewEvent, NewOutbox};
use coloop_core::task::{self, Task};
use coloop_service::{
    start_server, BindConfig, Host, RpcHost, ServerConfig, ServerHandle,
};
use coloop_service::settlement;

const BIN: &str = env!("CARGO_BIN_EXE_coloop-mock-acp");
const MAX_WAIT: usize = 240;
const POLL: Duration = Duration::from_millis(25);

// ---------- 公共构件 ----------

static TAG_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_tag() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let n = TAG_COUNTER.fetch_add(1, Ordering::SeqCst);
    format!("{}-{}-{}", std::process::id(), nanos, n)
}

fn temp_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("coloop-life-{}", unique_tag()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 整个测试二进制共享的数据目录（审计库 / 自检记录 / 自定义 Agent 登记表）。
/// 登记表来自进程级环境变量，若每个用例各设一个目录会在并发下互相覆盖，
/// 因此进程内只设一次、全用例复用；审计记录按 session_id 过滤，互不串扰。
static SHARED_DIR: OnceLock<PathBuf> = OnceLock::new();

fn ensure_shared_env() -> PathBuf {
    SHARED_DIR
        .get_or_init(|| {
            let dir = std::env::temp_dir().join(format!("coloop-life-shared-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            unsafe { std::env::set_var("COLOOP_AUDIT_DB", dir.join("audit.db")); }
            dir
        })
        .clone()
}

fn git(root: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("git 启动失败：{e}"));
    if !out.status.success() {
        panic!(
            "git {args:?} 失败：{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// 初始化一个带初始提交的临时 git 仓库（含 .project-os 运行态文件）。
fn init_git_repo(root: &Path) {
    std::fs::create_dir_all(root).unwrap();
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["config", "user.name", "tester"]);
    git(root, &["config", "user.email", "tester@local"]);
    std::fs::write(root.join("README.md"), "hello\n").unwrap();
    std::fs::create_dir_all(root.join(".project-os")).unwrap();
    std::fs::write(root.join(".project-os/tasks.json"), "[]\n").unwrap();
    std::fs::write(root.join(".project-os/memory.json"), "{}\n").unwrap();
    std::fs::write(root.join(".project-os/knowledge.json"), "[]\n").unwrap();
    std::fs::write(root.join(".project-os/policy.json"), "{}\n").unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "init"]);
}

/// 登记一个指向 mock 夹件的自定义 ACP Agent，并写入自检记录绕过派发硬门禁。
static REG_LOCK: Mutex<()> = Mutex::new(());

fn register_mock(agent_id: &str, scenario: &str, reply: Option<&str>, extra: &[&str]) {
    ensure_shared_env();
    let _guard = REG_LOCK.lock().unwrap();
    let mut args = vec!["--scenario".to_string(), scenario.to_string()];
    if let Some(r) = reply {
        args.push("--reply".to_string());
        args.push(r.to_string());
    }
    for e in extra {
        args.push(e.to_string());
    }
    let entry = CustomAcpAgent {
        id: agent_id.to_string(),
        display: format!("Mock {}", agent_id),
        bin: BIN.to_string(),
        args,
        login_command: None,
        login_hint: None,
    };
    coloop_core::agent::save_custom_agent(entry).expect("登记 mock Agent 失败");
    let aid = AgentId::parse(agent_id).expect("解析 Agent id");
    save_check_record(
        aid,
        &AgentCheck {
            agent: agent_id.to_string(),
            display: "Mock".to_string(),
            ok: true,
            probes: vec![],
        },
    );
}

/// 启动隔离的测试服务（审计库 / Agent 登记表落在临时目录）。
async fn setup_service() -> (ServerHandle, Host, PathBuf) {
    ensure_shared_env();
    let dir = temp_dir();
    let (tx, _rx) = tokio::sync::broadcast::channel::<coloop_service::HostEvent>(16);
    let host = Host::new(dir.clone(), "life-test".to_string(), tx);
    let mut config = ServerConfig::new(dir.clone(), "0.1.0".to_string(), BindConfig::Loopback);
    config.prefer_port = 0;
    let handle = start_server(Arc::new(host.clone()), config)
        .await
        .expect("启动测试服务失败");
    (handle, host, dir)
}

async fn connect(handle: &ServerHandle) -> common::Ws {
    let mut ws = common::ws_connect(handle.port()).await;
    let welcome = common::auth(&mut ws, handle.token()).await;
    assert_eq!(welcome["op"], "welcome");
    ws
}

async fn rpc(ws: &mut common::Ws, id: u64, method: &str, params: Value) -> Value {
    common::send_msg(ws, json!({ "id": id, "method": method, "params": params })).await;
    // 服务端会先推事件再回响应，按 id 对齐响应，跳过中间事件。
    loop {
        let msg = common::recv_json(ws).await;
        if msg.get("id") == Some(&json!(id)) {
            return msg;
        }
    }
}

/// 断言 RPC 成功并返回 result。
fn ok_result(resp: &Value, what: &str) -> Value {
    assert!(
        resp["ok"].as_bool().unwrap_or(false),
        "{what} 失败：{}",
        resp.get("error").unwrap_or(&Value::Null)
    );
    resp["result"].clone()
}

async fn upsert(ws: &mut common::Ws, root: &str, agent: &str, goal: &str) -> String {
    let id = format!("t-{}", unique_tag());
    let task = json!({
        "id": id,
        "title": goal,
        "goal": goal,
        "agent": agent,
        "category": "新增",
        "status": "draft"
    });
    let resp = rpc(ws, 1, "task_upsert", json!({ "root": root, "task": task })).await;
    let result = ok_result(&resp, "task_upsert");
    result[0]["id"].as_str().unwrap().to_string()
}

/// 轮询任务状态直到进入给定集合。
async fn wait_status(ws: &mut common::Ws, root: &str, id: &str, want: &[&str]) -> Value {
    let mut last = Value::Null;
    for _ in 0..MAX_WAIT {
        let resp = rpc(ws, 2, "task_detail", json!({ "root": root, "id": id })).await;
        last = ok_result(&resp, "task_detail");
        let st = last["status"].as_str().unwrap_or_default();
        if want.iter().any(|w| *w == st) {
            return last;
        }
        tokio::time::sleep(POLL).await;
    }
    panic!("等待任务 {id} 进入 {want:?} 超时；最后状态：{last}");
}

async fn wait_permission(rx: &mut tokio::sync::broadcast::Receiver<coloop_service::HostEvent>) -> String {
    loop {
        match tokio::time::timeout(Duration::from_secs(8), rx.recv()).await {
            Ok(Ok(ev)) if ev.name == "permission-request" => {
                return ev.payload["id"].as_str().unwrap().to_string();
            }
            Ok(Ok(_)) => continue,
            _ => panic!("等待权限请求超时"),
        }
    }
}

async fn answer_permission(ws: &mut common::Ws, id: &str, allow: bool) {
    let resp = rpc(
        ws,
        9,
        "answer_permission",
        json!({ "id": id, "allow": allow, "remember": Value::Null }),
    )
    .await;
    ok_result(&resp, "answer_permission");
}

fn event_kinds(root: &Path, id: &str) -> Vec<String> {
    journal::list_events(root, Some(id), None)
        .unwrap_or_default()
        .into_iter()
        .map(|e| e.kind)
        .collect()
}

fn count_kind(events: &[String], kind: &str) -> usize {
    events.iter().filter(|k| *k == kind).count()
}

/// 有上限轮询直到 journal 中各事件计数达到期望值（收尾事件可能略晚于任务状态落盘）。
async fn wait_events(root: &Path, id: &str, checks: &[(&str, usize)]) {
    for _ in 0..MAX_WAIT {
        let kinds = event_kinds(root, id);
        if checks
            .iter()
            .all(|(k, n)| count_kind(&kinds, k) == *n)
        {
            return;
        }
        tokio::time::sleep(POLL).await;
    }
    let kinds = event_kinds(root, id);
    panic!("journal 事件未达到期望 {checks:?}；实际 {kinds:?}");
}

// ---------- 用例 ----------

/// 1) 正常派发：走到 review，回合检查点与 turn_ended/finalized 都落 journal。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dispatch_normal_reaches_review_with_checkpoints() {
    let reply = "正常回合唯一回复-lifecycle";
    let (handle, _host, data) = setup_service().await;
    let root = data.join("repo");
    init_git_repo(&root);
    let root_s = root.to_string_lossy().to_string();

    register_mock("mock-normal", "normal", Some(reply), &[]);

    let mut ws = connect(&handle).await;
    let id = upsert(&mut ws, &root_s, "mock-normal", "做一个正常任务").await;

    let resp = rpc(
        &mut ws,
        3,
        "task_dispatch",
        json!({ "root": root_s, "id": id, "ask_timeout": 10, "note": Value::Null, "relay_agents": Value::Null }),
    )
    .await;
    ok_result(&resp, "task_dispatch");
    let detail = wait_status(&mut ws, &root_s, &id, &["review", "failed", "terminated"]).await;

    assert_eq!(detail["status"], "review", "派发结果：{detail}");
    assert!(
        detail["last_reply"].as_str().unwrap_or_default().contains(reply),
        "回复不符：{detail}"
    );
    assert!(!detail["session_id"].as_str().unwrap_or_default().is_empty());

    let want = [
        journal::EV_TURN_STARTED,
        journal::EV_TURN_ENDED,
        journal::EV_CHECKPOINT_CAPTURED,
        journal::EV_FINALIZED,
    ];
    let mut kinds = Vec::new();
    for _ in 0..MAX_WAIT {
        kinds = event_kinds(&root, &id);
        if want.iter().all(|k| kinds.contains(&k.to_string())) {
            break;
        }
        tokio::time::sleep(POLL).await;
    }
    for k in want {
        assert!(kinds.contains(&k.to_string()), "缺少事件 {k}：{kinds:?}");
    }
    handle.shutdown();
}

/// 2) 权限 allow / deny 都落审计；两条会话分别可查到对应裁决。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn permission_allow_and_deny_recorded_in_audit() {
    let (handle, host, data) = setup_service().await;
    let root = data.join("repo");
    init_git_repo(&root);
    let root_s = root.to_string_lossy().to_string();

    register_mock("mock-allow", "permission", Some("允许后的回复"), &[]);
    register_mock("mock-deny", "permission", Some("拒绝后的回复"), &[]);

    let main_ws = Arc::new(tokio::sync::Mutex::new(connect(&handle).await));
    let mut ctrl_ws = connect(&handle).await;
    let mut rx = host.subscribe();

    // allow 任务
    let id_allow = {
        let mut w = main_ws.lock().await;
        upsert(&mut w, &root_s, "mock-allow", "允许路径任务").await
    };
    let (root_a, id_a) = (root_s.clone(), id_allow.clone());
    let ws_a = main_ws.clone();
    let jh = tokio::spawn(async move {
        let mut w = ws_a.lock().await;
        rpc(&mut w, 4, "task_dispatch", json!({
            "root": root_a, "id": id_a, "ask_timeout": 10,
            "note": Value::Null, "relay_agents": Value::Null
        })).await
    });
    let perm = wait_permission(&mut rx).await;
    answer_permission(&mut ctrl_ws, &perm, true).await;
    let _ = jh.await.unwrap();
    let detail_allow = wait_status(&mut ctrl_ws, &root_s, &id_allow, &["review", "failed", "terminated"]).await;

    // deny 任务
    let id_deny = upsert(&mut ctrl_ws, &root_s, "mock-deny", "拒绝路径任务").await;
    let (root_d, id_d) = (root_s.clone(), id_deny.clone());
    let ws_d = main_ws.clone();
    let jh = tokio::spawn(async move {
        let mut w = ws_d.lock().await;
        rpc(&mut w, 5, "task_dispatch", json!({
            "root": root_d, "id": id_d, "ask_timeout": 10,
            "note": Value::Null, "relay_agents": Value::Null
        })).await
    });
    let perm = wait_permission(&mut rx).await;
    answer_permission(&mut ctrl_ws, &perm, false).await;
    let _ = jh.await.unwrap();
    let detail_deny = wait_status(&mut ctrl_ws, &root_s, &id_deny, &["review", "failed", "terminated"]).await;

    let audit = AuditStore::open_default().expect("打开审计库");
    let sid_allow = detail_allow["session_id"].as_str().unwrap();
    let sid_deny = detail_deny["session_id"].as_str().unwrap();
    let allow_rows = audit.verdicts(sid_allow);
    let deny_rows = audit.verdicts(sid_deny);
    assert!(
        allow_rows.iter().any(|r| r.decision == "allow"),
        "allow 裁决未落审计：{allow_rows:?}"
    );
    assert!(
        deny_rows.iter().any(|r| r.decision == "deny"),
        "deny 裁决未落审计：{deny_rows:?}"
    );
    handle.shutdown();
}

/// 3) 结算：部分失败 partial；结果不明 uncertain 且不被重试；人工确认后 complete。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn settlement_partial_uncertain_retry_and_confirm() {
    let (handle, _host, data) = setup_service().await;
    let root = data.join("repo");
    init_git_repo(&root);
    let root_s = root.to_string_lossy().to_string();

    // ---- partial：一个成功 + 一个可重试失败 ----
    let t_partial = Task {
        id: "t-partial".into(),
        title: "部分失败".into(),
        goal: "g".into(),
        status: "review".into(),
        ..Default::default()
    };
    task::upsert_task(&root, &t_partial).unwrap();
    journal::append(
        &root,
        &NewEvent {
            task_id: t_partial.id.clone(),
            kind: journal::EV_FINALIZED.into(),
            payload: json!({ "status": "review" }),
            outbox: vec![
                NewOutbox { kind: "sync_main".into(), payload: json!({}) },
                NewOutbox { kind: "verify_acceptance".into(), payload: json!({}) },
            ],
        },
    )
    .unwrap();
    let ob = journal::list_outbox(&root, &t_partial.id).unwrap();
    journal::finish_outbox(&root, ob[0].id, true, "已同步").unwrap();
    journal::finish_outbox(&root, ob[1].id, false, "AI 验收超时").unwrap();
    let s_partial = settlement::derive(&root, &t_partial).unwrap();
    assert_eq!(s_partial.state, "partial");
    assert_eq!(s_partial.done, 1);
    assert_eq!(s_partial.failed, 1);
    assert!(s_partial.retryable);

    // ---- uncertain：外部副作用结果不明，绝不自动重试 ----
    let t_unc = Task {
        id: "t-uncertain".into(),
        title: "结果不明".into(),
        goal: "g".into(),
        status: "review".into(),
        ..Default::default()
    };
    task::upsert_task(&root, &t_unc).unwrap();
    journal::append(
        &root,
        &NewEvent {
            task_id: t_unc.id.clone(),
            kind: journal::EV_FINALIZED.into(),
            payload: json!({ "status": "review" }),
            outbox: vec![
                NewOutbox { kind: "sync_main".into(), payload: json!({}) },
                NewOutbox { kind: "cascade_refs".into(), payload: json!({}) },
            ],
        },
    )
    .unwrap();
    let ob = journal::list_outbox(&root, &t_unc.id).unwrap();
    journal::finish_outbox(&root, ob[0].id, true, "已同步").unwrap();
    journal::mark_outbox_uncertain(&root, ob[1].id, "推送后连接中断，无法确认").unwrap();
    let s_unc = settlement::derive(&root, &t_unc).unwrap();
    assert_eq!(s_unc.state, "uncertain");
    assert_eq!(s_unc.uncertain, 1);
    assert!(!s_unc.retryable);

    // 经 RPC 重试：uncertain 步骤不进重试集合，重试后仍是 uncertain。
    let mut ws = connect(&handle).await;
    let resp = rpc(
        &mut ws,
        6,
        "task_outbox_retry",
        json!({ "root": root_s, "id": t_unc.id }),
    )
    .await;
    let retry_result = ok_result(&resp, "task_outbox_retry");
    assert!(
        retry_result["retried"].as_array().unwrap().is_empty(),
        "uncertain 不应被重试：{retry_result}"
    );
    let s_after = settlement::derive(&root, &t_unc).unwrap();
    assert_eq!(s_after.state, "uncertain");

    // 人工确认后，结算覆盖为 complete。
    let resp = rpc(
        &mut ws,
        7,
        "task_result_confirm",
        json!({ "root": root_s, "id": t_unc.id, "note": "人工确认已生效" }),
    )
    .await;
    let confirmed = ok_result(&resp, "task_result_confirm");
    assert_eq!(confirmed["settlement"]["state"], "complete");
    handle.shutdown();
}

/// 4) 合并门禁：未配置 / 已配置但未通过都阻断； seeded 通过结果时不再阻断。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn merge_gate_blocks_when_unconfigured_or_failed() {
    let (handle, _host, data) = setup_service().await;
    let root = data.join("repo");
    init_git_repo(&root);
    let root_s = root.to_string_lossy().to_string();

    register_mock("mock-gate", "normal", Some("门禁任务回复"), &[]);
    let mut ws = connect(&handle).await;
    let id = upsert(&mut ws, &root_s, "mock-gate", "门禁验证任务").await;
    let _ = rpc(
        &mut ws,
        8,
        "task_dispatch",
        json!({ "root": root_s, "id": id, "ask_timeout": 10, "note": Value::Null, "relay_agents": Value::Null }),
    )
    .await;
    wait_status(&mut ws, &root_s, &id, &["review", "failed", "terminated"]).await;

    // 未配置门禁：不带放行确认必须阻断。
    let blocked = rpc(
        &mut ws,
        10,
        "task_merge",
        json!({ "root": root_s, "id": id, "opt": Value::Null }),
    )
    .await;
    assert_eq!(blocked["ok"], false);
    let err = blocked["error"].as_str().unwrap_or_default();
    assert!(err.contains("门禁"), "阻断原因不符：{err}");

    // 已配置门禁但结果未通过：仍然阻断。
    std::fs::write(
        root.join(".project-os").join("gates.json"),
        json!({ "test_command": "echo ok", "lint_command": "" }).to_string(),
    )
    .unwrap();
    let branch = rpc(&mut ws, 11, "task_detail", json!({ "root": root_s, "id": id }))
        .await;
    let branch = branch["result"]["branch"].as_str().unwrap_or_default().to_string();
    let head = if branch.is_empty() {
        String::new()
    } else {
        let out = std::process::Command::new("git")
            .current_dir(&root)
            .args(["rev-parse", &branch])
            .output()
            .expect("git rev-parse");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    coloop_service::taskmeta::update(&root, &id, |m| {
        m.gate_result = Some(coloop_service::gate::GateResult {
            passed: false,
            head,
            ran_at: 0,
            test: None,
            lint: None,
            note: "门禁未通过".into(),
        });
    })
    .unwrap();
    let blocked2 = rpc(
        &mut ws,
        12,
        "task_merge",
        json!({ "root": root_s, "id": id, "opt": Value::Null }),
    )
    .await;
    assert_eq!(blocked2["ok"], false);
    let err2 = blocked2["error"].as_str().unwrap_or_default();
    assert!(err2.contains("门禁"), "阻断原因不符：{err2}");

    // seeded 通过结果：门禁不再阻断（后续合并步骤是否成功不在本用例范围）。
    coloop_service::taskmeta::update(&root, &id, |m| {
        if let Some(res) = m.gate_result.as_mut() {
            res.passed = true;
            res.note = "门禁通过".into();
        }
    })
    .unwrap();
    let reason = coloop_service::taskmeta::gate_block_reason(
        &root,
        &task::get_task(&root, &id).unwrap(),
        &branch,
        false,
    );
    assert!(reason.is_none(), "门禁通过后不应阻断：{reason:?}");
    handle.shutdown();
}

/// 5) 继续会话：previous 复用原会话；fresh 新会话、不带旧回复，但历史回复仍保留。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn resume_previous_keeps_session_fresh_omits_reply() {
    let reply1 = "第一轮回复-reuse";
    let (handle, _host, data) = setup_service().await;
    let root = data.join("repo");
    init_git_repo(&root);
    let root_s = root.to_string_lossy().to_string();

    register_mock("mock-reuse", "normal", Some(reply1), &[]);
    let mut ws = connect(&handle).await;
    let id = upsert(&mut ws, &root_s, "mock-reuse", "继续会话任务").await;
    rpc(
        &mut ws,
        13,
        "task_dispatch",
        json!({ "root": root_s, "id": id, "ask_timeout": 10, "note": Value::Null, "relay_agents": Value::Null }),
    )
    .await;
    let first = wait_status(&mut ws, &root_s, &id, &["review", "failed", "terminated"]).await;
    let sid_first = first["session_id"].as_str().unwrap().to_string();
    assert!(!sid_first.is_empty());

    // previous：复用原会话。
    let resp = rpc(
        &mut ws,
        14,
        "task_resume",
        json!({ "root": root_s, "id": id, "ask_timeout": 10, "note": Value::Null, "overrides": Value::Null, "reuse": "previous" }),
    )
    .await;
    ok_result(&resp, "task_resume previous");
    let prev = wait_status(&mut ws, &root_s, &id, &["review", "failed", "terminated"]).await;
    assert_eq!(prev["session_id"].as_str().unwrap(), sid_first, "previous 应复用会话");

    // fresh：开新会话，清单里不含上轮回复；历史回复仍在任务历史。
    let resp = rpc(
        &mut ws,
        15,
        "task_resume",
        json!({ "root": root_s, "id": id, "ask_timeout": 10, "note": Value::Null, "overrides": Value::Null, "reuse": "fresh" }),
    )
    .await;
    ok_result(&resp, "task_resume fresh");
    let fresh = wait_status(&mut ws, &root_s, &id, &["review", "failed", "terminated"]).await;
    assert_ne!(
        fresh["session_id"].as_str().unwrap(),
        sid_first,
        "fresh 应开新会话"
    );
    let manifest = coloop_service::manifest::last_manifest(&root, &id).unwrap_or(Value::Null);
    let items = manifest["items"].as_array().cloned().unwrap_or_default();
    assert!(
        !items.iter().any(|i| i["type"].as_str() == Some(coloop_service::manifest::TYPE_PREV_REPLY)),
        "fresh 清单不应包含上轮回复：{manifest}"
    );
    let meta = coloop_service::taskmeta::get(&root, &id);
    assert!(
        meta.replies.iter().any(|r| r.text.contains(reply1)),
        "旧回复应保留在任务历史：{:?}",
        meta.replies
    );
    handle.shutdown();
}

/// 6) 对比模式：建两个候选 → 聚合 → 晋升其一，其余终止。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn compare_batch_index_promote_terminates_others() {
    let (handle, _host, data) = setup_service().await;
    let root = data.join("repo");
    init_git_repo(&root);
    let root_s = root.to_string_lossy().to_string();

    register_mock("mock-a", "normal", Some("候选 A 回复"), &[]);
    register_mock("mock-b", "normal", Some("候选 B 回复"), &[]);

    let mut ws = connect(&handle).await;
    let base = json!({
        "id": format!("t-{}", unique_tag()),
        "title": "对比任务",
        "goal": "对比模式目标",
        "category": "新增",
        "acceptance": []
    });
    let members = json!([
        { "agent": "mock-a", "model": Value::Null, "thought_level": Value::Null },
        { "agent": "mock-b", "model": Value::Null, "thought_level": Value::Null }
    ]);
    let resp = rpc(
        &mut ws,
        16,
        "collab_batch",
        json!({ "root": root_s, "task": base, "members": members, "dispatch": true }),
    )
    .await;
    let batch = ok_result(&resp, "collab_batch");
    let batch_id = batch["batchId"].as_str().unwrap().to_string();
    let candidates: Vec<Value> = serde_json::from_value(batch["tasks"].clone()).unwrap();
    assert_eq!(candidates.len(), 2);

    // 等两个候选都结束。
    for c in &candidates {
        let cid = c["id"].as_str().unwrap();
        wait_status(&mut ws, &root_s, cid, &["review", "failed", "terminated"]).await;
    }

    // 聚合：批次里应能看到两个候选。
    let resp = rpc(&mut ws, 17, "collab_index", json!({ "root": root_s })).await;
    let index = ok_result(&resp, "collab_index");
    let batches = index["batches"].as_array().cloned().unwrap_or_default();
    let mine = batches
        .iter()
        .find(|b| b["batchId"].as_str() == Some(batch_id.as_str()))
        .expect("批次不在聚合结果");
    assert_eq!(mine["tasks"].as_array().unwrap().len(), 2);

    // 晋升第一个候选，其余应被终止。
    let promote_id = candidates[0]["id"].as_str().unwrap().to_string();
    let resp = rpc(
        &mut ws,
        18,
        "collab_promote",
        json!({ "root": root_s, "task_id": promote_id }),
    )
    .await;
    ok_result(&resp, "collab_promote");
    let others: Vec<Value> = serde_json::from_value(
        rpc(&mut ws, 19, "collab_index", json!({ "root": root_s })).await["result"]["batches"].clone(),
    )
    .unwrap_or_default();
    let mine = others
        .iter()
        .find(|b| b["batchId"].as_str() == Some(batch_id.as_str()))
        .expect("晋升后批次仍在");
    let mut other_terminated = true;
    for t in mine["tasks"].as_array().unwrap() {
        if t["id"].as_str() != Some(promote_id.as_str()) {
            other_terminated &= t["status"].as_str() == Some("terminated");
        }
    }
    assert!(other_terminated, "其余候选应已终止：{mine}");
    handle.shutdown();
}

/// 7) 接力模式：两回合顺序推进，最后回合才 finalized；中间回合不执行最终收尾。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn relay_two_turns_finish_only_last_step() {
    let reply1 = "第一轮接力回复";
    let reply2 = "第二轮接力回复";
    let (handle, _host, data) = setup_service().await;
    let root = data.join("repo");
    init_git_repo(&root);
    let root_s = root.to_string_lossy().to_string();

    register_mock("mock-relay-a", "normal", Some(reply1), &[]);
    register_mock("mock-relay-b", "normal", Some(reply2), &[]);

    let mut ws = connect(&handle).await;
    let id = upsert(&mut ws, &root_s, "mock-relay-a", "接力任务").await;
    let relay = json!([
        { "agent": "mock-relay-a", "model": Value::Null, "thought_level": Value::Null },
        { "agent": "mock-relay-b", "model": Value::Null, "thought_level": Value::Null }
    ]);
    let resp = rpc(
        &mut ws,
        20,
        "task_dispatch",
        json!({ "root": root_s, "id": id, "ask_timeout": 10, "note": Value::Null, "relay_agents": relay }),
    )
    .await;
    ok_result(&resp, "task_dispatch relay");
    let final_detail = wait_status(&mut ws, &root_s, &id, &["review", "failed", "terminated"]).await;

    assert_eq!(final_detail["status"], "review");
    assert_eq!(final_detail["relay_index"].as_u64().unwrap(), 1);
    assert!(
        final_detail["last_reply"].as_str().unwrap_or_default().contains(reply2),
        "最后回合回复不符：{final_detail}"
    );

    wait_events(
        &root,
        &id,
        &[
            (&journal::EV_TURN_ENDED.to_string(), 2),
            (&journal::EV_FINALIZED.to_string(), 1),
        ],
    )
    .await;
    let kinds = event_kinds(&root, &id);
    assert_eq!(count_kind(&kinds, journal::EV_TURN_ENDED), 2, "两回合各一条 turn_ended");
    assert_eq!(count_kind(&kinds, journal::EV_FINALIZED), 1, "只有最后回合 finalized");
    handle.shutdown();
}

/// 8) 组合预设：保存 → 列表可用 → 删除。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn combo_save_list_delete() {
    let (handle, _host, data) = setup_service().await;
    let root = data.join("repo");
    init_git_repo(&root);
    let root_s = root.to_string_lossy().to_string();

    register_mock("mock-combo", "normal", Some("组合成员回复"), &[]);

    let mut ws = connect(&handle).await;
    let combo = json!({
        "name": "接力测试组合",
        "members": [
            { "agent": "mock-combo", "model": Value::Null, "thought_level": Value::Null }
        ]
    });
    let resp = rpc(
        &mut ws,
        21,
        "combo_save",
        json!({ "root": root_s, "combo": combo }),
    )
    .await;
    let saved = ok_result(&resp, "combo_save");
    let combo_id = saved["id"].as_str().unwrap().to_string();
    assert!(!combo_id.is_empty());

    let resp = rpc(&mut ws, 22, "combo_list", json!({ "root": root_s })).await;
    let list = ok_result(&resp, "combo_list");
    let views = list["combos"].as_array().cloned().unwrap_or_default();
    assert_eq!(views.len(), 1);
    let member = &views[0]["members"][0];
    assert_eq!(member["available"], Value::Bool(true), "成员可用性：{member}");

    let resp = rpc(
        &mut ws,
        23,
        "combo_delete",
        json!({ "root": root_s, "id": combo_id }),
    )
    .await;
    ok_result(&resp, "combo_delete");
    let resp = rpc(&mut ws, 24, "combo_list", json!({ "root": root_s })).await;
    let empty = ok_result(&resp, "combo_list");
    assert!(empty["combos"].as_array().unwrap().is_empty());
    handle.shutdown();
}
