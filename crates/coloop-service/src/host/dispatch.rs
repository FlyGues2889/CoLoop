use super::guards::ConfirmGuard;
use super::handlers::{make_ask_handler, make_elicitation_handler};
use super::helpers::{clean_dir, ensure_agent_ready, load_unattended, workbuddy_guard};
use super::state::{Host, PendingScope, PermGate, SCOPE_CONTROL, ScopeControlInfo};
use super::*;
use crate::protocol::{HostEvent, RpcHost};
use crate::session;
use crate::taskmeta;
use chrono::Utc;
use coloop_core::agent::AgentId;
use coloop_core::audit::AuditStore;
use coloop_core::check::setup_env;
use coloop_core::journal;
use coloop_core::policy::Policy;
use coloop_core::runner::{
    AskAnswer, AskHandler, AskPrompt, ElicitationAnswer, ElicitationAnswerKind, ElicitationHandler,
    EventHandler, RunOutcome, RunRequest,
};
use coloop_core::scope_mcp;
use coloop_core::task::{self, Task};
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;
use tokio::sync::broadcast;
#[allow(clippy::too_many_arguments)]
pub async fn dispatch_to_agent(
    host: Host,
    gate: Arc<Mutex<PermGate>>,
    key: String,
    unattended: bool,
    permission_preset: coloop_core::policy::PermissionPreset,
    agent: AgentId,
    workspace: PathBuf,
    policy_root: &Path,
    prompt: String,
    model: Option<String>,
    thought: Option<(String, String)>,
    sector_scopes: Vec<String>,
    ask_timeout: u64,
    task_id: Option<String>,
    resume: Option<String>,
    cancel: Option<session::CancelToken>,
    conn: Option<session::ConnectionHandle>,
    read_only: bool,
) -> RunOutcome {
    let audit = AuditStore::open_default().ok().map(Arc::new);
    let policy = Policy::load_for_workspace(policy_root);

    let managed = coloop_core::gitops::isolation_dir(Some(policy_root), "_managed");
    let _ = std::fs::create_dir_all(&managed);
    let env = setup_env(&agent, &managed);

    if unattended && !read_only {
        gate.lock().unwrap().unlimited.insert(
            key.clone(),
            "无人值守模式：自动放行所有操作，不再询问".to_string(),
        );
    }
    // 只读任务（询问）：除策略自动放行的只读操作外，其余权限请求一律拒绝，不改文件也不弹窗
    let ask_handler: AskHandler = if read_only {
        Arc::new(|p: AskPrompt| {
            Box::pin(async move {
                let what = p.title.trim().to_string();
                AskAnswer::deny(if what.is_empty() {
                    "询问任务只读：不修改文件".to_string()
                } else {
                    format!("询问任务只读：不修改文件（{what}）")
                })
            })
        })
    } else {
        make_ask_handler(host.clone(), gate.clone(), task_id.clone(), key.clone())
    };
    // 结构化提问：只读询问 / 无人值守同样等待人工回答，不自动代答
    let elicitation_handler: ElicitationHandler = make_elicitation_handler(
        host.clone(),
        gate.clone(),
        task_id.clone(),
        key.clone(),
        cancel.clone(),
    );

    // 执行过程实时推给前端：工具调用 / 思考 / 回复 / 用量 / 权限裁决
    let on_event: Option<EventHandler> = task_id.clone().map(|tid| {
        let host_ev = host.clone();
        Arc::new(move |sid: &str, kind: &str, payload: &str| {
            host_ev.emit(
                "task-event",
                serde_json::json!({
                    "taskId": tid,
                    "sessionId": sid,
                    "kind": kind,
                    "payload": payload,
                    "ts": Utc::now().to_rfc3339(),
                }),
            );
        }) as EventHandler
    });

    #[allow(clippy::type_complexity)]
    let on_session: Option<Arc<dyn Fn(&str) + Send + Sync>> = task_id.as_ref().map(|tid| {
        let root_p = policy_root.to_path_buf();
        let tid = tid.clone();
        let saved = Arc::new(Mutex::new(Option::<String>::None));
        Arc::new(move |sid: &str| {
            let sid = sid.trim();
            if sid.is_empty() {
                return;
            }
            let mut last = saved.lock().unwrap();
            if last.as_deref() == Some(sid) {
                return;
            }
            *last = Some(sid.to_string());
            let _ = task::update_task(&root_p, &tid, |cur| {
                if cur.session_id.as_deref() != Some(sid) {
                    cur.session_id = Some(sid.to_string());
                }
            });
        }) as Arc<dyn Fn(&str) + Send + Sync>
    });

    // 非只读任务都注入内置 coloop MCP 服务，向 AI 暴露「申请额外修改范围」工具；
    // 没有板块范围限制时调用会直接返回“无需申请”，不弹窗
    let mut mcp_servers = if read_only {
        Vec::new()
    } else {
        coloop_core::integrations::session_mcp_servers(policy_root)
    };
    if !read_only
        && let (Some(info), Some(tid), Ok(exe)) = (
            SCOPE_CONTROL.get(),
            task_id.as_deref(),
            std::env::current_exe(),
        )
    {
        mcp_servers.push(scope_mcp::server(
            &exe,
            policy_root,
            tid,
            &info.addr,
            &info.token,
            ask_timeout,
        ));
    }

    let outcome = session::run_session_ext(
        RunRequest {
            agent,
            workspace,
            prompt,
            policy,
            mode: coloop_core::runner::PermissionMode::Interactive {
                timeout_secs: ask_timeout,
            },
            timeout_secs: 0,
            model,
            thought,
            env,
            audit,
            quiet: true,
            ask_handler: Some(ask_handler),
            elicitation_handler: Some(elicitation_handler),
            on_event,
            sector_scopes,
            permission_preset,
            mcp_servers,
        },
        resume,
        cancel,
        conn,
        on_session,
    )
    .await;
    // 会话结束：清掉本会话的无限制标记，下次派发重新按正常流程确认
    gate.lock().unwrap().unlimited.remove(&key);
    outcome
}

// ---------- 回答挂起请求 ----------

/// 只读询问任务（旧 `run_task` 命令）：在指定工作区派发一次受限会话，返回会话结果。
pub async fn run_task(
    host: &Host,
    agent: String,
    prompt: String,
    workspace: String,
    ask_timeout: Option<u64>,
) -> Result<RunOutcome, String> {
    let id = AgentId::parse(&agent).ok_or_else(|| format!("未知 Agent：{agent}"))?;
    ensure_agent_ready(&id)?;

    let ws = PathBuf::from(workspace.trim());
    if !ws.is_dir() {
        return Err(format!("工作区目录不存在：{}", ws.display()));
    }
    let ws = clean_dir(&workspace);
    workbuddy_guard(&id, &ws)?;

    let gate = host.gate();
    let timeout = coloop_core::memory::resolve_ask_timeout(&ws, ask_timeout);
    let key = format!("ws:{}", ws.display());
    let outcome = dispatch_to_agent(
        host.clone(),
        gate,
        key,
        false,
        coloop_core::policy::PermissionPreset::Supervised,
        id.clone(),
        ws.clone(),
        &ws,
        prompt,
        id.default_model(),
        None,
        vec![],
        timeout,
        None,
        None,
        None,
        None,
        false,
    )
    .await;
    Ok(outcome)
}

/// 回答人工提问：返回是否成功投递；已回答 / 已超时 / 已取消时安全返回 false，不重复作答
pub fn answer_elicitation(host: &Host, id: String, action: String, content: Option<Value>) -> bool {
    let Some(kind) = ElicitationAnswerKind::parse(&action) else {
        return false;
    };
    let accept_content = if kind == ElicitationAnswerKind::Accept {
        match content {
            None | Some(serde_json::Value::Null) => Some(serde_json::json!({})),
            Some(v @ serde_json::Value::Object(_)) => Some(v),
            Some(_) => return false,
        }
    } else {
        None
    };
    let Some(entry) = host.gate().lock().unwrap().elicit_pending.remove(&id) else {
        return false;
    };
    let ans = match kind {
        ElicitationAnswerKind::Accept => ElicitationAnswer::accept(accept_content),
        ElicitationAnswerKind::Decline => ElicitationAnswer::decline("用户无法回答"),
        ElicitationAnswerKind::Cancel => ElicitationAnswer::cancel("用户取消请求"),
    };
    entry.tx.send(ans).is_ok()
}

pub fn answer_scope_request(host: &Host, id: String, allow: bool) -> bool {
    let entry = host.gate().lock().unwrap().scope_pending.remove(&id);
    match entry {
        Some(e) => e.tx.send(allow).is_ok(),
        None => false,
    }
}

pub fn answer_permission(host: &Host, id: String, allow: bool, remember: Option<bool>) -> bool {
    let gate_arc = host.gate();
    let mut gate = gate_arc.lock().unwrap();
    let Some(entry) = gate.pending.remove(&id) else {
        return false;
    };
    let remember = remember.unwrap_or(false);
    if allow && remember {
        gate.unlimited.insert(
            entry.key.clone(),
            "本会话无限制：自动放行所有操作，不再询问".to_string(),
        );
    }
    drop(gate);
    let ans = if allow {
        if remember {
            AskAnswer {
                allow: true,
                remember: true,
                reason: "本会话无限制：自动放行所有操作，不再询问".to_string(),
            }
        } else {
            AskAnswer::allow_once()
        }
    } else {
        AskAnswer::deny("人工拒绝")
    };
    let _ = entry.tx.send(ans);
    true
}

// ---------- 内置 MCP 控制通道 ----------

fn scope_control_reply(approved: bool, message: impl Into<String>, scopes: &[String]) -> Value {
    serde_json::json!({
        "approved": approved,
        "message": message.into(),
        "scopes": scopes,
    })
}

/// 启动内置 MCP 控制通道：AI 申请额外修改范围 / 委派子任务时经由本机回环通道回调桌面端弹窗审批。
pub fn start_scope_control(host: &Host) -> Result<(), String> {
    let listener =
        TcpListener::bind(("127.0.0.1", 0)).map_err(|e| format!("绑定控制通道失败：{e}"))?;
    let addr = listener
        .local_addr()
        .map_err(|e| format!("读取控制通道地址失败：{e}"))?
        .to_string();
    let token = format!(
        "{:016x}{:08x}",
        Utc::now().timestamp_nanos_opt().unwrap_or_default() as u64,
        std::process::id()
    );
    SCOPE_CONTROL
        .set(ScopeControlInfo {
            addr: addr.clone(),
            token: token.clone(),
        })
        .ok();
    let host = host.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { break };
            let host = host.clone();
            let token = token.clone();
            std::thread::spawn(move || {
                handle_scope_control_conn(stream, &host, &token);
            });
        }
    });
    Ok(())
}

fn handle_scope_control_conn(mut stream: TcpStream, host: &Host, token: &str) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut reader = match stream.try_clone() {
        Ok(s) => BufReader::new(s),
        Err(_) => return,
    };
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let reply = match serde_json::from_str::<scope_mcp::ScopeControlRequest>(line.trim()) {
        Ok(req) if req.token() == token => match &req {
            scope_mcp::ScopeControlRequest::Scope(s) => handle_scope_request(host, s),
            scope_mcp::ScopeControlRequest::Delegate(d) => handle_delegate_request(host, d),
        },
        Ok(_) => scope_control_reply(false, "控制令牌无效", &[]),
        Err(e) => scope_control_reply(false, format!("请求格式错误：{e}"), &[]),
    };
    let mut out = serde_json::to_string(&reply).unwrap_or_default();
    out.push('\n');
    let _ = stream.write_all(out.as_bytes());
    let _ = stream.flush();
}

fn handle_scope_request(host: &Host, req: &scope_mcp::ScopeRequest) -> Value {
    let root = clean_dir(&req.project_root);
    if req.task_id.trim().is_empty() {
        return scope_control_reply(false, "缺少任务标识，无法申请额外修改范围", &[]);
    }
    let Some(task) = task::get_task(&root, &req.task_id) else {
        return scope_control_reply(false, "任务不存在或已被删除", &[]);
    };
    let Some(cancel) = host.running().lock().unwrap().get(&req.task_id).cloned() else {
        return scope_control_reply(false, "任务当前不在执行中，无法申请额外修改范围", &[]);
    };
    let workspace = task
        .worktree
        .as_ref()
        .map(PathBuf::from)
        .filter(|w| w.is_dir())
        .unwrap_or_else(|| root.clone());
    let current = cancel.scopes();
    let (needed, rejected, rejected_note) =
        match scope_mcp::precheck_scope_request(&workspace, &current, &req.paths) {
            scope_mcp::ScopePrecheck::NothingRequested { message, .. } => {
                return scope_control_reply(false, message, &current);
            }
            scope_mcp::ScopePrecheck::NoRestriction { message, .. } => {
                return scope_control_reply(true, message, &current);
            }
            scope_mcp::ScopePrecheck::AlreadyInScope { message, .. } => {
                return scope_control_reply(true, message, &current);
            }
            scope_mcp::ScopePrecheck::NeedsApproval {
                needed,
                rejected,
                rejected_note,
            } => (needed, rejected, rejected_note),
        };

    let key = format!("task:{}", req.task_id);
    let persist = |extra: &[String]| {
        let _ = taskmeta::update(&root, &req.task_id, |m| {
            scope_mcp::merge_extra_scopes(&mut m.extra_scopes, extra);
        });
    };

    // 无人值守 / 本会话无限制：本会话本来就会放行跨范围操作，直接告知 AI 无需申请，不静默写入任务范围
    let preset_full = taskmeta::resolve_preset(
        taskmeta::get(&root, &req.task_id)
            .permission_preset
            .as_deref(),
        coloop_core::memory::load_memory(&root)
            .default_permission_preset
            .as_deref(),
        load_unattended(&root).iter().any(|x| x == &req.task_id),
    )
    .0 == taskmeta::PRESET_FULL;
    if let Some(reason) = host.gate().lock().unwrap().unlimited.get(&key).cloned() {
        return scope_control_reply(
            true,
            format!(
                "{}，本会话内可以直接修改这些路径，无需额外申请（本次不会改动任务的允许修改范围）。{rejected_note}",
                reason
            ),
            &current,
        );
    }
    if preset_full {
        return scope_control_reply(
            true,
            format!(
                "权限预设为「完全访问」：可以直接修改这些路径，无需额外申请（本次不会改动任务的允许修改范围）。{rejected_note}"
            ),
            &current,
        );
    }

    let timeout_secs = scope_mcp::normalize_timeout_secs(req.timeout_secs);
    let req_id = format!(
        "scope-{}",
        Utc::now().timestamp_nanos_opt().unwrap_or_default()
    );
    let (tx, rx) = mpsc::channel::<bool>();
    host.gate().lock().unwrap().scope_pending.insert(
        req_id.clone(),
        PendingScope {
            tx,
            key: key.clone(),
        },
    );

    let reason = req.reason.trim().to_string();
    let conn = host
        .connections()
        .lock()
        .unwrap()
        .get(&req.task_id)
        .cloned();
    if let Some(c) = &conn {
        c.begin_wait_input();
    }
    let path_text = needed.join("、");
    let short: String = format!(
        "{path_text}（{}）",
        if reason.is_empty() {
            "未说明原因"
        } else {
            &reason
        }
    )
    .chars()
    .take(180)
    .collect();
    let _confirm_guard = ConfirmGuard::new(host, &req_id);
    taskbar_notify(
        host,
        NoticeKind::Confirm,
        Some(&req_id),
        "CoLoop · 申请额外修改范围",
        &short,
    );
    let payload = serde_json::json!({
        "id": req_id,
        "taskId": req.task_id,
        "taskTitle": taskmeta::display_title(&task),
        "paths": needed,
        "rejected": rejected,
        "reason": reason,
        "currentScopes": current,
        "timeoutSecs": timeout_secs,
    });
    host.emit("scope-request", payload);

    let decision = scope_mcp::await_scope_decision(&rx, Duration::from_secs(timeout_secs));
    if let Some(c) = &conn {
        c.end_wait_input();
    }
    host.gate().lock().unwrap().scope_pending.remove(&req_id);
    let decision = if decision == scope_mcp::ScopeDecision::Approved && cancel.is_cancelled() {
        scope_mcp::ScopeDecision::Cancelled
    } else {
        decision
    };
    let outcome = scope_mcp::resolve_scope_decision(&current, &needed, decision);
    match decision {
        scope_mcp::ScopeDecision::Approved => {
            let all = cancel.add_scopes(&outcome.added);
            persist(&outcome.added);
            if let Ok(store) = AuditStore::open_default() {
                let sid = conn
                    .as_ref()
                    .map(|c| c.snapshot().session_id)
                    .unwrap_or_default();
                let agent = conn
                    .as_ref()
                    .map(|c| c.snapshot().agent)
                    .unwrap_or_default();
                store.record_event(
                    &sid,
                    &agent,
                    "scope_request",
                    &serde_json::json!({
                        "decision": "allow",
                        "paths": needed,
                        "reason": reason,
                        "scopes": all,
                    })
                    .to_string(),
                );
            }
            scope_control_reply(
                true,
                format!(
                    "用户已批准额外修改范围：{}。这些路径已加入本任务的允许修改范围（后续继续会话同样有效），当前允许范围：{}。现在可以继续修改这些路径。{rejected_note}",
                    needed.join("、"),
                    all.join("、")
                ),
                &all,
            )
        }
        scope_mcp::ScopeDecision::Denied => scope_control_reply(
            false,
            format!(
                "用户拒绝了额外修改范围申请。请不要修改当前范围外的文件；继续在现有范围内完成，或向用户说明为什么需要这些路径后再次申请。{rejected_note}"
            ),
            &current,
        ),
        scope_mcp::ScopeDecision::TimedOut => scope_control_reply(
            false,
            format!(
                "{} 秒内未收到用户决定，已自动拒绝额外修改范围申请。请不要修改当前范围外的文件。{rejected_note}",
                timeout_secs
            ),
            &current,
        ),
        scope_mcp::ScopeDecision::Cancelled => scope_control_reply(
            false,
            format!("任务已取消，申请已作废。请不要修改当前范围外的文件。{rejected_note}"),
            &current,
        ),
    }
}

fn handle_delegate_request(host: &Host, req: &scope_mcp::DelegateControlRequest) -> Value {
    let root = clean_dir(&req.project_root);
    if req.task_id.trim().is_empty() {
        return scope_control_reply(false, "缺少任务标识，无法委派子任务", &[]);
    }
    let Some(parent) = task::get_task(&root, &req.task_id) else {
        return scope_control_reply(false, "父任务不存在或已被删除", &[]);
    };
    let parent_meta = taskmeta::get(&root, &parent.id);
    let known_agents: Vec<String> = AgentId::all().iter().map(|a| a.id().to_string()).collect();
    match delegate_create(&root, &parent, &parent_meta, &req.delegate, &known_agents) {
        Ok(child) => {
            let _ = journal::append(
                &root,
                &journal::NewEvent {
                    task_id: child.id.clone(),
                    kind: journal::EV_TASK_DELEGATED.into(),
                    payload: serde_json::json!({
                        "child_id": child.id,
                        "parent_id": parent.id,
                        "title": child.title,
                    }),
                    outbox: vec![],
                },
            );
            emit_task_changed(host, &root, journal::EV_TASK_DELEGATED, Some(&child.id));
            let display = taskmeta::display_title(&child);
            taskbar_notify(
                host,
                NoticeKind::Done,
                Some(&child.id),
                "CoLoop · Agent 委派了新任务",
                &display,
            );
            let message = format!(
                "已创建草稿子任务「{}」（{}），状态为草稿，等待用户批准并派发；请不要假设它已开始执行，你可以继续完成父任务中不依赖它的部分。",
                display, child.id
            );
            scope_control_reply(true, message, &[])
        }
        Err(e) => scope_control_reply(false, e, &[]),
    }
}

/// 委派创建子任务：校验层级 / 数量 / Agent / 条款，继承父任务板块与契约字段，落盘草稿子任务。
/// 不接触 Host，便于单测。
pub fn delegate_create(
    root: &Path,
    parent: &Task,
    parent_meta: &taskmeta::TaskMeta,
    input: &scope_mcp::DelegateInput,
    known_agents: &[String],
) -> Result<Task, String> {
    if taskmeta::is_inquiry_category(&parent_meta.category) {
        return Err("询问类只读任务不能委派子任务".to_string());
    }
    if parent_meta.parent_id.is_some() {
        return Err("只允许一层委派：当前任务本身已是子任务，不能再委派子任务".to_string());
    }
    let all = task::load_tasks(root);
    let all_meta = taskmeta::load_all(root);
    let children = all
        .iter()
        .filter(|t| {
            all_meta
                .get(&t.id)
                .map(|m| m.parent_id.as_deref() == Some(parent.id.as_str()) && !m.archived)
                .unwrap_or(false)
        })
        .count();
    if children >= scope_mcp::MAX_DELEGATE_CHILDREN {
        return Err(format!(
            "每个父任务最多委派 {} 个子任务",
            scope_mcp::MAX_DELEGATE_CHILDREN
        ));
    }
    // Agent：空沿用父任务；非空必须是已知 Agent
    let agent = match input.agent.as_deref().filter(|s| !s.is_empty()) {
        Some(a) => {
            let id = AgentId::parse(a).ok_or_else(|| {
                format!("未知 Agent：{}；可用 Agent：{}", a, known_agents.join("、"))
            })?;
            if !known_agents.iter().any(|x| x == id.id()) {
                return Err(format!(
                    "未知 Agent：{}；可用 Agent：{}",
                    a,
                    known_agents.join("、")
                ));
            }
            id.id().to_string()
        }
        None => parent.agent.clone(),
    };
    // 条款：仅父任务绑定契约时生效，校验条款存在；父任务无契约则忽略 clause_id
    let mut contract_clause = parent.contract_clause.clone();
    if let Some(clause) = input.clause_id.as_deref().filter(|s| !s.is_empty())
        && let Some(cid) = parent.contract_id.as_deref()
    {
        let contract = coloop_core::contract::get(root, cid)
            .ok_or_else(|| "父任务绑定的契约不存在".to_string())?;
        if !contract.clauses.iter().any(|c| c.id == clause) {
            return Err(format!("契约条款 {} 不存在", clause));
        }
        contract_clause = Some(clause.to_string());
    }
    let acceptance = input
        .acceptance
        .iter()
        .map(|text| task::AcceptanceItem {
            text: text.clone(),
            done: false,
            note: None,
        })
        .collect();
    let child = Task {
        id: String::new(),
        title: input.title.clone(),
        goal: input.goal.clone(),
        acceptance,
        acceptance_mode: "manual".to_string(),
        agent,
        model: parent.model.clone(),
        thought_config_id: parent.thought_config_id.clone(),
        thought_level: parent.thought_level.clone(),
        sector: parent.sector.clone(),
        sectors: parent.sectors.clone(),
        sector_mode: parent.sector_mode.clone(),
        sector_approved: parent.sector_approved,
        proposal: parent.proposal.clone(),
        status: "draft".to_string(),
        contract_id: parent.contract_id.clone(),
        contract_version: parent.contract_version,
        contract_clause,
        ..Default::default()
    };
    let list = task::upsert_task(root, &child)?;
    let saved = list
        .first()
        .cloned()
        .ok_or_else(|| "保存子任务失败".to_string())?;
    let parent_category =
        taskmeta::effective_category(&parent.title, &parent_meta.category).unwrap_or_default();
    taskmeta::update(root, &saved.id, |m| {
        m.parent_id = Some(parent.id.clone());
        m.delegate_reason = input.reason.clone();
        m.category = parent_category;
    })?;
    Ok(saved)
}

/// 自检工作区隔离目录（派发 / 询问任务之外的探测复用）。
pub fn isolation_dir(workspace: Option<&Path>, name: &str) -> PathBuf {
    coloop_core::gitops::isolation_dir(workspace, name)
}

impl RpcHost for Host {
    fn dispatch(
        &self,
        method: &str,
        params: Value,
        _role: crate::protocol::Role,
    ) -> Result<Value, crate::protocol::RpcError> {
        crate::routes::dispatch(self, method, params)
    }

    fn subscribe(&self) -> broadcast::Receiver<HostEvent> {
        self.inner.events.subscribe()
    }

    fn local_only(&self, method: &str) -> bool {
        crate::routes::local_only(method)
    }
}
