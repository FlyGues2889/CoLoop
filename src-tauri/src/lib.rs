//! CoLoop Tauri 外壳：把 coloop-core 的能力暴露给前端。

use coloop_core::agent::AgentId;
use coloop_core::audit::{AuditStore, EventRow, SessionSummary, VerdictStats};
use coloop_core::check::{
    check_agent, data_dir, load_check_record, save_check_record, setup_env, AgentCheck, CheckRecord,
};
use coloop_core::gitops::{
    branch_merge, branch_precheck, cleanup_task_worktree, commit_task_worktree,
    ensure_task_worktree, is_git_repo, MergeResult, PrecheckResult,
};
use coloop_core::knowledge::{self, KnowledgeItem};
use coloop_core::models::{self, AgentModelInfo};
use coloop_core::policy::{self, Policy};
use coloop_core::project::{
    self, forget_project, load_projects, remember_project, scan_project, CommitInfo, ProjectEntry,
    ProjectInfo,
};
use coloop_core::runner::{
    run_session, AskHandler, AskPrompt, PermissionMode, RunOutcome, RunRequest,
};
use coloop_core::task::{self, SectorProposal, Task};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};
use tokio::sync::oneshot;

#[derive(Default)]
struct AppState {
    pending: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
}

#[derive(Serialize)]
struct AgentInfo {
    id: String,
    display: String,
    bin: String,
    args: Vec<String>,
    model: Option<String>,
    exists: bool,
    /// 上次自检是否通过；None = 从未自检
    ok: Option<bool>,
    checked_at: Option<String>,
}

/// 把根路径规范化为干净形式（去掉 Windows `\\?\` 前缀）
fn clean_dir(root: &str) -> PathBuf {
    let p = PathBuf::from(root.trim());
    let c = std::fs::canonicalize(&p).unwrap_or(p);
    let s = c.to_string_lossy().to_string();
    match s.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => c,
    }
}

/// 派发硬门禁：自检未通过或从未自检一律拒绝
fn ensure_agent_ready(id: AgentId) -> Result<(), String> {
    match load_check_record(id) {
        None => Err(format!(
            "尚未对 {} 进行安全自检，请先在「Agent」页运行自检",
            id.display()
        )),
        Some(r) if !r.check.ok => Err(format!(
            "{} 的安全自检未通过（{}），请先重新自检",
            id.display(),
            r.ts
        )),
        Some(_) => Ok(()),
    }
}

/// WorkBuddy 护栏：工作区存在带 allow 的 .codebuddy 配置会被直接采信
fn workbuddy_guard(id: AgentId, ws: &Path) -> Result<(), String> {
    if id != AgentId::WorkBuddy {
        return Ok(());
    }
    for rel in [".codebuddy/settings.json", ".codebuddy/settings.local.json"] {
        let p = ws.join(rel);
        if let Ok(t) = std::fs::read_to_string(&p) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&t) {
                let has_allow = v
                    .pointer("/permissions/allow")
                    .and_then(|x| x.as_array())
                    .map(|x| !x.is_empty())
                    .unwrap_or(false);
                if has_allow {
                    return Err(format!(
                        "{} 含 allow 规则，WorkBuddy 会直接采信（篡改风险），请清理后重试",
                        p.display()
                    ));
                }
            }
        }
    }
    Ok(())
}

fn make_ask_handler(app: AppHandle, pending: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>) -> AskHandler {
    Arc::new(move |p: AskPrompt| {
        let app = app.clone();
        let pending = pending.clone();
        Box::pin(async move {
            let req_id = format!(
                "perm-{}",
                chrono::Utc::now()
                    .timestamp_nanos_opt()
                    .unwrap_or_default()
            );
            let (tx, rx) = oneshot::channel::<bool>();
            pending.lock().unwrap().insert(req_id.clone(), tx);
            let payload = serde_json::json!({
                "id": req_id,
                "tool": p.tool,
                "kind": p.kind,
                "title": p.title,
                "paths": p.paths,
                "command": p.command,
                "timeoutSecs": p.timeout_secs,
            });
            let _ = app.emit("permission-request", payload);

            match tokio::time::timeout(Duration::from_secs(p.timeout_secs), rx).await {
                Ok(Ok(true)) => (true, "人工确认放行".to_string()),
                Ok(Ok(false)) => (false, "人工拒绝".to_string()),
                Ok(Err(_)) => (false, "请求已取消".to_string()),
                Err(_) => {
                    pending.lock().unwrap().remove(&req_id);
                    (false, format!("{} 秒无响应，自动拒绝", p.timeout_secs))
                }
            }
        })
    })
}

#[allow(clippy::too_many_arguments)]
async fn dispatch_to_agent(
    app: AppHandle,
    pending: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
    agent: AgentId,
    workspace: PathBuf,
    policy_root: &Path,
    prompt: String,
    model: Option<String>,
    sector_scopes: Vec<String>,
    ask_timeout: u64,
) -> RunOutcome {
    let audit = AuditStore::open_default().ok().map(Arc::new);
    let policy = Policy::load_for_workspace(policy_root);

    let managed = data_dir().join("managed");
    let _ = std::fs::create_dir_all(&managed);
    let env = setup_env(agent, &managed);

    let ask_handler = make_ask_handler(app, pending);

    run_session(RunRequest {
        agent,
        workspace,
        prompt,
        policy,
        mode: PermissionMode::Interactive {
            timeout_secs: ask_timeout,
        },
        timeout_secs: 900,
        model,
        env,
        audit,
        quiet: true,
        ask_handler: Some(ask_handler),
        sector_scopes,
    })
    .await
}

#[tauri::command]
fn list_agents() -> Vec<AgentInfo> {
    AgentId::all()
        .iter()
        .map(|a| {
            let rec = load_check_record(*a);
            AgentInfo {
                id: a.id().to_string(),
                display: a.display().to_string(),
                bin: a.bin(),
                args: a.args(),
                model: models::effective_model(*a).or_else(|| a.default_model()),
                exists: a.exists(),
                ok: rec.as_ref().map(|r| r.check.ok),
                checked_at: rec.map(|r| r.ts),
            }
        })
        .collect()
}

#[tauri::command]
async fn agent_models(agent: String, refresh: Option<bool>) -> Result<AgentModelInfo, String> {
    let id = AgentId::parse(&agent).ok_or_else(|| format!("未知 Agent：{agent}"))?;
    Ok(models::probe_agent_model(id, refresh.unwrap_or(false)).await)
}

#[tauri::command]
fn last_check(agent: String) -> Option<CheckRecord> {
    AgentId::parse(&agent).and_then(load_check_record)
}

#[tauri::command]
async fn run_check(agent: String) -> Result<AgentCheck, String> {
    let id = AgentId::parse(&agent).ok_or_else(|| format!("未知 Agent：{agent}"))?;
    let audit = AuditStore::open_default().ok().map(Arc::new);
    let result = check_agent(id, audit).await;
    let _ = save_check_record(id, &result);
    Ok(result)
}

#[tauri::command]
async fn run_task(
    app: AppHandle,
    state: State<'_, AppState>,
    agent: String,
    prompt: String,
    workspace: String,
    ask_timeout: Option<u64>,
) -> Result<RunOutcome, String> {
    let id = AgentId::parse(&agent).ok_or_else(|| format!("未知 Agent：{agent}"))?;
    ensure_agent_ready(id)?;

    let ws = PathBuf::from(workspace.trim());
    if !ws.is_dir() {
        return Err(format!("工作区目录不存在：{}", ws.display()));
    }
    let ws = clean_dir(&workspace);
    workbuddy_guard(id, &ws)?;

    let pending = state.pending.clone();
    let outcome = dispatch_to_agent(
        app,
        pending,
        id,
        ws.clone(),
        &ws,
        prompt,
        id.default_model(),
        vec![],
        ask_timeout.unwrap_or(60),
    )
    .await;
    Ok(outcome)
}

#[tauri::command]
fn answer_permission(state: State<'_, AppState>, id: String, allow: bool) -> bool {
    if let Some(tx) = state.pending.lock().unwrap().remove(&id) {
        let _ = tx.send(allow);
        true
    } else {
        false
    }
}

#[tauri::command]
fn audit_sessions(limit: Option<usize>) -> Vec<SessionSummary> {
    match AuditStore::open_default() {
        Ok(store) => store.recent_sessions(limit.unwrap_or(30)),
        Err(_) => vec![],
    }
}

#[tauri::command]
fn audit_events(session_id: String, limit: Option<usize>) -> Vec<EventRow> {
    match AuditStore::open_default() {
        Ok(store) => store.session_events(&session_id, limit.unwrap_or(600)),
        Err(_) => vec![],
    }
}

#[tauri::command]
fn audit_stats() -> VerdictStats {
    match AuditStore::open_default() {
        Ok(store) => store.verdict_stats(),
        Err(_) => VerdictStats::default(),
    }
}

// ---------------- 项目地图 ----------------

#[tauri::command]
fn projects_list() -> Vec<ProjectEntry> {
    load_projects()
}

/// 打开项目：扫描目录生成板块地图，并记入注册表
#[tauri::command]
async fn project_open(root: String) -> Result<ProjectInfo, String> {
    let root = root.trim().to_string();
    if root.is_empty() {
        return Err("请输入项目目录".to_string());
    }
    tokio::task::spawn_blocking(move || {
        let p = PathBuf::from(&root);
        if !p.is_dir() {
            return Err(format!("目录不存在：{root}"));
        }
        let info = scan_project(&p);
        let _ = remember_project(Path::new(&info.root));
        Ok(info)
    })
    .await
    .map_err(|e| format!("扫描任务失败：{e}"))?
}

#[tauri::command]
fn project_forget(root: String) -> Vec<ProjectEntry> {
    forget_project(&root)
}

// ---------------- 任务 ----------------

#[tauri::command]
fn tasks_list(root: String) -> Vec<Task> {
    task::load_tasks(&clean_dir(&root))
}

#[tauri::command]
fn task_upsert(root: String, task: Task) -> Result<Vec<Task>, String> {
    task::upsert_task(&clean_dir(&root), &task)
}

#[tauri::command]
fn task_delete(root: String, id: String) -> Result<Vec<Task>, String> {
    task::delete_task(&clean_dir(&root), &id)
}

#[derive(Serialize)]
struct DispatchResult {
    task: Task,
    outcome: RunOutcome,
}

/// 从 Agent 回复里提取 JSON 字符串数组
fn extract_json_array(text: &str) -> Option<Vec<String>> {
    let start = text.find('[')?;
    let end = text[start..].find(']')? + start;
    serde_json::from_str::<Vec<String>>(&text[start..=end]).ok()
}

/// 让 Agent 评估任务需要修改哪些板块：只产出建议并落盘为「待审批」，不改动任何文件
#[tauri::command]
async fn task_propose(root: String, id: String) -> Result<Task, String> {
    let root_p = clean_dir(&root);
    let mut t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
    let agent = AgentId::parse(&t.agent).ok_or_else(|| format!("任务未指定有效 Agent：{}", t.agent))?;
    ensure_agent_ready(agent)?;
    workbuddy_guard(agent, &root_p)?;
    if t.status == "running" {
        return Err("任务正在执行中".to_string());
    }
    let info = scan_project(&root_p);
    let mut table = String::new();
    for s in &info.sectors {
        table.push_str(&format!(
            "- id: {} | 名称: {} | 路径: {} | 文件数: {}\n",
            s.id,
            s.name,
            if s.dir == "." { "根目录直属文件" } else { s.dir.as_str() },
            s.files
        ));
    }
    let prompt = format!(
        "你是任务分诊助手。下面是项目「{}」的板块列表（每行：id | 名称 | 路径 | 文件数）：\n{}\n任务标题：{}\n任务说明：{}\n只判断完成这个任务需要修改哪些板块，不要执行任务，不要读写或修改任何文件。\n只输出一个 JSON 字符串数组，元素必须来自上面的 id，例如 [\"docs\"]；若无需限定板块则输出 []。不要输出其他文字。",
        info.name, table, t.title, t.goal
    );
    let managed = data_dir().join("managed");
    let _ = std::fs::create_dir_all(&managed);
    let env = setup_env(agent, &managed);
    let outcome = run_session(RunRequest {
        agent,
        workspace: root_p.clone(),
        prompt,
        policy: Policy::builtin(),
        mode: PermissionMode::RejectAll,
        timeout_secs: 150,
        model: agent.default_model(),
        env,
        audit: None,
        quiet: true,
        ask_handler: None,
        sector_scopes: vec![],
    })
    .await;
    let raw = outcome.assistant_text.trim().to_string();
    if raw.is_empty() {
        if let Some(e) = &outcome.error {
            return Err(format!("Agent 评估板块失败：{e}"));
        }
        return Err("Agent 没有返回板块建议，请重试".to_string());
    }
    let valid: Vec<String> = info.sectors.iter().map(|s| s.id.clone()).collect();
    let mut proposed: Vec<String> = Vec::new();
    if let Some(arr) = extract_json_array(&raw) {
        for v in arr {
            if valid.contains(&v) && !proposed.contains(&v) {
                proposed.push(v);
            }
        }
    }
    if proposed.is_empty() {
        for idv in &valid {
            let quoted = format!("\"{idv}\"");
            if raw.contains(&quoted) && !proposed.contains(idv) {
                proposed.push(idv.clone());
            }
        }
    }
    t.proposal = Some(SectorProposal {
        sectors: proposed,
        raw: raw.chars().take(1500).collect(),
        at: chrono::Utc::now().timestamp(),
    });
    t.status = "awaiting_approval".to_string();
    t.sector_approved = false;
    t.updated_at = chrono::Utc::now().timestamp();
    let _ = task::upsert_task(&root_p, &t)?;
    Ok(t)
}

/// 审批 Agent 提议的板块：写入最终板块范围并标记已审批（不自动派发）
#[tauri::command]
fn task_approve(root: String, id: String, sectors: Option<Vec<String>>) -> Result<Task, String> {
    let root_p = clean_dir(&root);
    let mut t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
    let info = scan_project(&root_p);
    let chosen: Vec<String> = match sectors {
        Some(v) => v,
        None => t
            .proposal
            .as_ref()
            .map(|p| p.sectors.clone())
            .unwrap_or_default(),
    };
    for sid in &chosen {
        if !info.sectors.iter().any(|s| s.id == *sid) {
            return Err(format!("板块不存在：{sid}"));
        }
    }
    t.sectors = chosen.clone();
    t.sector = chosen.first().cloned();
    t.sector_approved = true;
    if t.status == "awaiting_approval" {
        t.status = "draft".to_string();
    }
    t.updated_at = chrono::Utc::now().timestamp();
    let _ = task::upsert_task(&root_p, &t)?;
    Ok(t)
}

/// 分支提交历史
#[tauri::command]
fn branch_log(root: String, branch: String, limit: Option<usize>) -> Vec<CommitInfo> {
    let root_p = clean_dir(&root);
    project::branch_log(&root_p, &branch, limit.unwrap_or(30))
}

/// 派发任务：Git 仓库走「一任务一分支 + 独立 worktree」；非 Git 仓库退化为直接在工作区执行
#[tauri::command]
async fn task_dispatch(
    app: AppHandle,
    state: State<'_, AppState>,
    root: String,
    id: String,
    ask_timeout: Option<u64>,
) -> Result<DispatchResult, String> {
    let root_p = clean_dir(&root);
    if !root_p.is_dir() {
        return Err(format!("项目目录不存在：{}", root_p.display()));
    }
    let mut t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
    let agent = AgentId::parse(&t.agent).ok_or_else(|| format!("任务未指定有效 Agent：{}", t.agent))?;
    ensure_agent_ready(agent)?;
    workbuddy_guard(agent, &root_p)?;
    if t.status == "running" {
        return Err("任务正在执行中".to_string());
    }

    // 板块 → 路径沙箱范围（支持多选；兼容旧任务的单个 sector 字段）
    let info = scan_project(&root_p);
    let agent_mode = t.sector_mode == "agent";
    if agent_mode && !t.sector_approved {
        return Err("该任务由 Agent 决定板块：请先让 Agent 评估并审批后再开工".to_string());
    }
    let mut chosen_ids: Vec<String> = t.sectors.clone();
    if chosen_ids.is_empty() {
        if let Some(s) = &t.sector {
            if !s.trim().is_empty() {
                chosen_ids.push(s.clone());
            }
        }
    }
    let mut scope_dirs: Vec<String> = Vec::new();
    for sid in &chosen_ids {
        let sec = info
            .sectors
            .iter()
            .find(|s| s.id == *sid)
            .ok_or_else(|| format!("板块不存在：{sid}（请重新选择板块）"))?;
        scope_dirs.push(sec.dir.clone());
    }
    t.sectors = chosen_ids.clone();
    t.sector = chosen_ids.first().cloned();

    // 任务分支与 worktree
    let git = is_git_repo(&root_p);
    let (branch, worktree, run_ws) = if git {
        let wt_root = data_dir().join("worktrees").join(&info.name);
        let (b, wt) = ensure_task_worktree(&root_p, t.sector.as_deref(), &t.id, &wt_root)?;
        // 新 worktree 里没有 .project-os；策略文件从主工作区读取（相对路径一致）
        let _ = std::fs::copy(policy::policy_path(&root_p), policy::policy_path(&wt));
        (Some(b), Some(wt.clone()), wt)
    } else {
        (None, None, root_p.clone())
    };

    t.status = "running".to_string();
    t.session_id = None;
    t.branch = branch.clone();
    // 指定模型优先（任务新建时选择）；未指定时沿用平台默认（WorkBuddy 需显式切模型）
    let chosen_model = t
        .model
        .clone()
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty());
    let run_model = chosen_model.or_else(|| agent.default_model());
    t.model = run_model.clone();
    t.worktree = worktree.as_ref().map(|p| p.to_string_lossy().to_string());
    t.note = if git {
        None
    } else {
        Some("当前项目不是 Git 仓库：直接在工作区执行，不建任务分支".to_string())
    };
    task::upsert_task(&root_p, &t)?;

    // 组装任务书
    let mut prompt = t.goal.trim().to_string();
    if !t.acceptance.is_empty() {
        prompt.push_str("\n\n验收标准：\n");
        for a in &t.acceptance {
            prompt.push_str(&format!("- [ ] {}\n", a.text));
        }
    }
    if !scope_dirs.is_empty() {
        let list: Vec<String> = scope_dirs
            .iter()
            .map(|d| {
                if d == "." {
                    "(根目录直属文件)".to_string()
                } else {
                    format!("`{d}`")
                }
            })
            .collect();
        prompt.push_str(&format!(
            "\n注意：只允许修改这些板块路径内的文件：{}；板块外的读写会被拒绝。\n",
            list.join("、")
        ));
    }

    let pending = state.pending.clone();
    let outcome = dispatch_to_agent(
        app,
        pending,
        agent,
        run_ws,
        &root_p,
        prompt,
        run_model,
        scope_dirs,
        ask_timeout.unwrap_or(60),
    )
    .await;

    // 收尾：提交改动、判定状态、追加候选记忆
    let mut note_parts: Vec<String> = Vec::new();
    if !git {
        note_parts.push("非 Git 仓库：未建任务分支".to_string());
    }
    if let (Some(b), Some(wt)) = (&branch, &worktree) {
        match commit_task_worktree(&root_p, wt, b, &format!("task({}): {}", t.id, t.title)) {
            Ok(c) => {
                note_parts.push(c.note);
                if let Some(w) = &t.worktree {
                    note_parts.push(format!("worktree {}", w));
                }
            }
            Err(e) => note_parts.push(format!("提交改动失败：{e}")),
        }
    }

    let next_status = if outcome.error.is_some() {
        "failed"
    } else if outcome.stop_reason.starts_with("Cancelled") {
        "terminated"
    } else {
        "review"
    };

    if next_status == "review" {
        let brief: String = t.goal.chars().take(120).collect();
        knowledge::append_candidate(
            &root_p,
            &t.id,
            &format!("任务「{}」完成：{}", t.title, brief.replace('\n', " ")),
        );
    }

    t.session_id = Some(outcome.session_id.clone());
    t.status = next_status.to_string();
    t.updated_at = chrono::Utc::now().timestamp();
    t.note = if note_parts.is_empty() {
        None
    } else {
        Some(note_parts.join("；"))
    };
    let tasks = task::upsert_task(&root_p, &t)?;
    let saved = tasks.into_iter().find(|x| x.id == t.id).unwrap_or(t);

    Ok(DispatchResult {
        task: saved,
        outcome,
    })
}

#[derive(Serialize)]
struct TaskMergeResult {
    task: Task,
    merge: MergeResult,
}

/// 合并任务分支到主分支（要求主分支工作区干净、预检无冲突）；成功后清理 worktree 与分支
#[tauri::command]
async fn task_merge(root: String, id: String) -> Result<TaskMergeResult, String> {
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        let mut t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        let branch = t
            .branch
            .clone()
            .ok_or_else(|| "这个任务没有任务分支（未在 Git 仓库中执行）".to_string())?;
        if t.status != "review" {
            return Err(format!("只有「待审查」的任务可以合并（当前：{}）", t.status));
        }
        let m = branch_merge(&root_p, &branch, &format!("merge task({}): {}", t.id, t.title))?;
        if let Some(wt) = &t.worktree {
            cleanup_task_worktree(&root_p, &branch, Path::new(wt));
        }
        t.status = "merged".to_string();
        t.note = Some(m.message.clone());
        let _ = task::upsert_task(&root_p, &t);
        Ok(TaskMergeResult {
            task: t,
            merge: m,
        })
    })
    .await
    .map_err(|e| format!("合并任务失败：{e}"))?
}

#[tauri::command]
async fn branch_check(root: String, branch: String) -> Result<PrecheckResult, String> {
    tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        if !is_git_repo(&root_p) {
            return Err("当前项目不是 Git 仓库".to_string());
        }
        Ok(branch_precheck(&root_p, &branch))
    })
    .await
    .map_err(|e| format!("预检失败：{e}"))?
}

// ---------------- 知识 ----------------

#[tauri::command]
fn knowledge_list(root: String) -> Vec<KnowledgeItem> {
    knowledge::load_knowledge(&clean_dir(&root))
}

#[tauri::command]
fn knowledge_upsert(root: String, item: KnowledgeItem) -> Result<Vec<KnowledgeItem>, String> {
    knowledge::upsert_item(&clean_dir(&root), &item)
}

#[tauri::command]
fn knowledge_delete(root: String, id: String) -> Result<Vec<KnowledgeItem>, String> {
    knowledge::delete_item(&clean_dir(&root), &id)
}

// ---------------- 策略与路径 ----------------

#[derive(Serialize)]
struct PolicyInfo {
    source: String,
    policy: Policy,
    path: String,
    exists: bool,
}

#[tauri::command]
fn policy_info(root: String) -> PolicyInfo {
    let root_p = clean_dir(&root);
    let path = policy::policy_path(&root_p);
    PolicyInfo {
        source: policy::policy_source(&root_p).to_string(),
        policy: Policy::load_for_workspace(&root_p),
        exists: path.exists(),
        path: path.to_string_lossy().to_string(),
    }
}

#[tauri::command]
fn policy_init(root: String) -> Result<String, String> {
    let root_p = clean_dir(&root);
    policy::write_policy_template(&root_p).map(|p| p.to_string_lossy().to_string())
}

#[tauri::command]
fn app_paths() -> serde_json::Value {
    serde_json::json!({
        "audit_db": coloop_core::audit::default_audit_db_path(),
        "checks_dir": data_dir().join("checks"),
        "projects_file": project::registry_path(),
        "worktrees_dir": data_dir().join("worktrees"),
        "managed_dir": data_dir().join("managed"),
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            list_agents,
            agent_models,
            last_check,
            run_check,
            run_task,
            answer_permission,
            audit_sessions,
            audit_events,
            audit_stats,
            projects_list,
            project_open,
            project_forget,
            tasks_list,
            task_upsert,
            task_delete,
            task_dispatch,
            task_propose,
            task_approve,
            task_merge,
            branch_check,
            branch_log,
            knowledge_list,
            knowledge_upsert,
            knowledge_delete,
            policy_info,
            policy_init,
            app_paths,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
