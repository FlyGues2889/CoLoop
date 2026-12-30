//! 韧性生命周期集成测试：真实 Host / WS RPC / 安全链路 + `coloop-mock-acp` 夹件。
//!
//! 覆盖：
//! 1. 运行中取消（`task_cancel` 解锁等待中的权限并终止会话，落 `terminated`）；
//! 2. Agent 进程崩溃断连（`crash` 场景，任务落 `failed` 且不泄漏运行表）；
//! 3. 权限等待超时（`ask_timeout` 到期自动拒绝并记录审计，不挂起）；
//! 4. 崩溃重启孤儿回收（区分「执行中被打断」与「回合已结束但收尾未完成」、外部副作用 outbox 标 `uncertain` / 内部步骤标 `interrupted`，以及对孤儿任务调用 `task_cancel`）。

mod common;

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use coloop_core::audit::AuditStore;
use coloop_core::journal::{self, NewEvent, NewOutbox};
use coloop_core::task::{self, Task};
use coloop_service::{RpcHost, ServerHandle};

use common::{init_git_repo, register_mock, setup_service, unique_tag};

/// 串行锁：避免与共享审计库 / mock 登记表并发串扰。
static RESILIENCE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
const MAX_WAIT: usize = 400;
const POLL: Duration = Duration::from_millis(25);

async fn connect(handle: &ServerHandle) -> common::Ws {
    let mut ws = common::ws_connect(handle.port()).await;
    let welcome = common::auth(&mut ws, handle.token()).await;
    assert_eq!(welcome["op"], "welcome");
    ws
}

async fn rpc(ws: &mut common::Ws, id: u64, method: &str, params: Value) -> Value {
    common::send_msg(ws, json!({ "id": id, "method": method, "params": params })).await;
    loop {
        let msg = common::recv_json(ws).await;
        if msg.get("id") == Some(&json!(id)) {
            return msg;
        }
    }
}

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

async fn wait_status(ws: &mut common::Ws, root: &str, id: &str, want: &[&str]) -> Value {
    let mut last = Value::Null;
    for _ in 0..MAX_WAIT {
        let resp = rpc(ws, 2, "task_detail", json!({ "root": root, "id": id })).await;
        last = ok_result(&resp, "task_detail");
        let st = last["status"].as_str().unwrap_or_default();
        if want.contains(&st) {
            return last;
        }
        tokio::time::sleep(POLL).await;
    }
    panic!("等待任务 {id} 进入 {want:?} 超时；最后状态：{last}");
}

async fn wait_permission(
    rx: &mut tokio::sync::broadcast::Receiver<coloop_service::HostEvent>,
) -> String {
    loop {
        match tokio::time::timeout(Duration::from_secs(30), rx.recv()).await {
            Ok(Ok(ev)) if ev.name == "permission-request" => {
                return ev.payload["id"].as_str().unwrap().to_string();
            }
            Ok(Ok(_)) | Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
            _ => panic!("等待权限请求超时"),
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancel_running_task_unblocks_permission_and_terminates() {
    let _guard = RESILIENCE_LOCK.lock().await;
    let agent = format!("mock-cancel-{}", unique_tag());
    register_mock(&agent, "permission", Some("不应完成"), &[]);

    let (handle, host, dir) = setup_service().await;
    let repo = dir.join("repo");
    init_git_repo(&repo);
    let root = repo.to_string_lossy().into_owned();

    let mut events = host.subscribe();
    let mut dispatch_ws = connect(&handle).await;
    let mut ctrl_ws = connect(&handle).await;
    let tid = upsert(&mut ctrl_ws, &root, &agent, "运行中取消测试").await;

    let root_bg = root.clone();
    let tid_bg = tid.clone();
    let jh = tokio::spawn(async move {
        rpc(
            &mut dispatch_ws,
            10,
            "task_dispatch",
            json!({ "root": root_bg, "id": tid_bg, "ask_timeout": 30 }),
        )
        .await
    });

    // 等到权限弹窗到达，证明会话正在运行且已阻塞等待
    let _perm_id = wait_permission(&mut events).await;

    let c = rpc(
        &mut ctrl_ws,
        11,
        "task_cancel",
        json!({ "root": root, "id": tid }),
    )
    .await;
    let cancel_msg = ok_result(&c, "task_cancel");
    assert!(cancel_msg.as_str().unwrap_or("").contains("取消"));

    let _ = jh.await.unwrap();
    let detail = wait_status(&mut ctrl_ws, &root, &tid, &["terminated"]).await;
    assert_eq!(detail["status"], "terminated");
    assert!(
        !host.running().lock().unwrap().contains_key(&tid),
        "取消后运行表不应残留任务"
    );

    handle.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn crash_disconnect_marks_task_failed_and_clears_running() {
    let _guard = RESILIENCE_LOCK.lock().await;
    let agent = format!("mock-crash-{}", unique_tag());
    register_mock(&agent, "crash", None, &[]);

    let (handle, host, dir) = setup_service().await;
    let repo = dir.join("repo");
    init_git_repo(&repo);
    let root = repo.to_string_lossy().into_owned();

    let mut ws = connect(&handle).await;
    let tid = upsert(&mut ws, &root, &agent, "崩溃断连测试").await;

    let r = rpc(
        &mut ws,
        20,
        "task_dispatch",
        json!({ "root": root, "id": tid, "ask_timeout": 10 }),
    )
    .await;
    ok_result(&r, "task_dispatch");

    let detail = wait_status(&mut ws, &root, &tid, &["failed"]).await;
    assert_eq!(detail["status"], "failed");
    assert!(
        !detail["last_error"].as_str().unwrap_or("").is_empty(),
        "崩溃失败应记录错误信息：{detail}"
    );
    assert!(
        !host.running().lock().unwrap().contains_key(&tid),
        "崩溃后运行表不应残留任务"
    );

    handle.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn permission_timeout_auto_denies_and_records_audit() {
    let _guard = RESILIENCE_LOCK.lock().await;
    let agent = format!("mock-timeout-{}", unique_tag());
    register_mock(&agent, "permission", Some("超时后继续结束"), &[]);

    let (handle, host, dir) = setup_service().await;
    let repo = dir.join("repo");
    init_git_repo(&repo);
    let root = repo.to_string_lossy().into_owned();

    let mut events = host.subscribe();
    let mut dispatch_ws = connect(&handle).await;
    let mut ctrl_ws = connect(&handle).await;
    let tid = upsert(&mut ctrl_ws, &root, &agent, "权限等待超时测试").await;

    let root_bg = root.clone();
    let tid_bg = tid.clone();
    let jh = tokio::spawn(async move {
        rpc(
            &mut dispatch_ws,
            30,
            "task_dispatch",
            json!({ "root": root_bg, "id": tid_bg, "ask_timeout": 10 }),
        )
        .await
    });

    // 确认收到权限请求但不应答，等待 10s 自动超时拒绝
    let _perm_id = wait_permission(&mut events).await;
    let _ = jh.await.unwrap();

    let detail = wait_status(&mut ctrl_ws, &root, &tid, &["review", "failed"]).await;
    let sid = detail["session_id"].as_str().unwrap_or("").to_string();
    assert!(!sid.is_empty(), "应记录会话 id：{detail}");

    let store = AuditStore::open_default().expect("打开审计库");
    let verdicts = store.verdicts(&sid);
    assert!(
        verdicts
            .iter()
            .any(|v| v.decision == "deny" && v.reason.contains("无响应")),
        "审计应记录超时自动拒绝：{verdicts:?}"
    );

    handle.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

fn seed_orphan_running_task(root: &Path, id: &str, with_turn_ended: bool) {
    let t = Task {
        id: id.into(),
        title: format!("孤儿 {id}"),
        goal: "模拟上次重启遗留".into(),
        agent: "opencode".into(),
        status: "running".into(),
        session_id: Some(format!("sid-{id}")),
        ..Default::default()
    };
    task::upsert_task(root, &t).unwrap();

    if with_turn_ended {
        journal::append(
            root,
            &NewEvent {
                task_id: id.into(),
                kind: journal::EV_TURN_ENDED.into(),
                payload: json!({ "stop_reason": "end_turn" }),
                outbox: vec![],
            },
        )
        .unwrap();
    } else {
        journal::append(
            root,
            &NewEvent {
                task_id: id.into(),
                kind: journal::EV_TURN_STARTED.into(),
                payload: json!({}),
                outbox: vec![
                    NewOutbox {
                        kind: "sync_main".into(),
                        payload: json!({}),
                    },
                    NewOutbox {
                        kind: "verify_acceptance".into(),
                        payload: json!({}),
                    },
                ],
            },
        )
        .unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn orphan_recovery_and_orphan_cancel_behave_consistently() {
    let _guard = RESILIENCE_LOCK.lock().await;
    let (handle, _host, dir) = setup_service().await;
    let repo = dir.join("repo");
    init_git_repo(&repo);
    let root = repo.to_string_lossy().into_owned();

    let id_mid = format!("t-mid-{}", unique_tag());
    let id_unfin = format!("t-unfin-{}", unique_tag());
    let id_cancel = format!("t-ocancel-{}", unique_tag());

    seed_orphan_running_task(&repo, &id_mid, false);
    seed_orphan_running_task(&repo, &id_unfin, true);

    let mut ws = connect(&handle).await;

    let resp = rpc(&mut ws, 40, "task_recover_orphans", json!({ "root": root })).await;
    ok_result(&resp, "task_recover_orphans");

    // 1. 回合被打断的孤儿任务：标 failed，外部副作用 outbox 标 uncertain、内部步骤标 interrupted
    let mid = task::get_task(&repo, &id_mid).unwrap();
    assert_eq!(mid.status, "failed");
    assert!(
        mid.last_error.as_deref().unwrap_or("").contains("中断"),
        "mid err: {:?}",
        mid.last_error
    );
    let mid_events = journal::list_events(&repo, Some(&id_mid), None).unwrap();
    let mid_rec = mid_events
        .iter()
        .find(|e| e.kind == journal::EV_ORPHAN_RECOVERED)
        .expect("应写 orphan_recovered 事件");
    assert_eq!(mid_rec.payload["had_turn_ended"], json!(false));

    let outbox = journal::list_outbox(&repo, &id_mid).unwrap();
    assert_eq!(outbox.len(), 2);
    let sync_item = outbox.iter().find(|o| o.kind == "sync_main").unwrap();
    let verify_item = outbox
        .iter()
        .find(|o| o.kind == "verify_acceptance")
        .unwrap();
    assert_eq!(sync_item.status, "uncertain");
    assert_eq!(verify_item.status, "interrupted");

    // 2. 回合已结束但收尾未完成的孤儿任务：标 failed，had_turn_ended = true
    let unfin = task::get_task(&repo, &id_unfin).unwrap();
    assert_eq!(unfin.status, "failed");
    assert!(
        unfin
            .last_error
            .as_deref()
            .unwrap_or("")
            .contains("回合已结束但收尾未完成"),
        "unfin err: {:?}",
        unfin.last_error
    );
    let unfin_events = journal::list_events(&repo, Some(&id_unfin), None).unwrap();
    let unfin_rec = unfin_events
        .iter()
        .find(|e| e.kind == journal::EV_ORPHAN_RECOVERED)
        .expect("应写 orphan_recovered 事件");
    assert_eq!(unfin_rec.payload["had_turn_ended"], json!(true));

    // 3. 对孤立 running 任务直接调用 task_cancel：按孤立任务终止落 terminated
    seed_orphan_running_task(&repo, &id_cancel, false);
    let c = rpc(
        &mut ws,
        41,
        "task_cancel",
        json!({ "root": root, "id": id_cancel }),
    )
    .await;
    let c_msg = ok_result(&c, "task_cancel orphan");
    assert!(c_msg.as_str().unwrap_or("").contains("孤立"));
    let cancelled = task::get_task(&repo, &id_cancel).unwrap();
    assert_eq!(cancelled.status, "terminated");

    handle.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}
