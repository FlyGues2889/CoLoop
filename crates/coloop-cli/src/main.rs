//! CoLoop CLI：`coloop check` 安全自检 / `coloop run` 单任务派发。

use clap::{Parser, Subcommand};
use coloop_core::agent::AgentId;
use coloop_core::audit::{
    AuditStore, SessionAuditSummary, default_audit_db_path, write_verdict_summary,
};
use coloop_core::check::{AgentCheck, check_agent, setup_env};
use coloop_core::cli;
use coloop_core::policy::Policy;
use coloop_core::runner::{PermissionMode, RunRequest, run_session};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

#[derive(Parser)]
#[command(name = "coloop", version, about = "CoLoop 本地核心 CLI（M1）")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// 安全自检：权限回调 / 防篡改 / 绕过三项探测
    Check {
        /// 指定 Agent：opencode | workbuddy | dsh | all
        #[arg(long, default_value = "all")]
        agent: String,
        /// 以 JSON 输出
        #[arg(long)]
        json: bool,
    },
    /// 查看 CLI 状态：路径、版本、登录/环境、最近自检与诊断建议
    Status {
        /// 指定 Agent：opencode | workbuddy | dsh | doubao | all
        #[arg(long, default_value = "all")]
        agent: String,
        /// 以 JSON 输出
        #[arg(long)]
        json: bool,
    },
    /// 派发一个任务给 Agent（需先通过安全自检）
    Run {
        /// Agent：opencode | workbuddy | dsh
        #[arg(long)]
        agent: String,
        /// 任务提示词
        #[arg(long)]
        prompt: String,
        /// 工作区目录（默认当前目录）
        #[arg(long)]
        workspace: Option<PathBuf>,
        /// 任务整体超时（秒）；0 = 不限制总时长，只持续监控会话是否仍在运行
        #[arg(long, default_value_t = 0)]
        timeout: u64,
        /// 权限请求交互等待超时（秒），超时自动拒绝
        #[arg(long, default_value_t = 60)]
        ask_timeout: u64,
        /// 覆盖模型（WorkBuddy 默认 deepseek-v4.1-flash）
        #[arg(long)]
        model: Option<String>,
        /// 以 JSON 输出结果
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Serialize, Deserialize)]
struct CheckRecord {
    ts: String,
    check: AgentCheck,
}

fn data_dir() -> PathBuf {
    default_audit_db_path()
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(std::env::temp_dir)
}

fn check_record_path(agent: AgentId) -> PathBuf {
    data_dir()
        .join("checks")
        .join(format!("{}.json", agent.id()))
}

fn load_check_record(agent: AgentId) -> Option<CheckRecord> {
    let p = check_record_path(agent);
    let text = std::fs::read_to_string(p).ok()?;
    serde_json::from_str(&text).ok()
}

fn cmd_status(agent: String, json: bool) -> ExitCode {
    let ids = parse_agents(&agent);
    let list: Vec<cli::CliStatus> = ids.into_iter().map(cli::inspect).collect();
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&list).unwrap_or_default()
        );
        return ExitCode::SUCCESS;
    }
    for s in &list {
        println!(
            "{} [{}] {}{}",
            s.display,
            if s.exists { "已安装" } else { "未安装" },
            s.version.as_deref().unwrap_or("版本未知"),
            if s.exists {
                ""
            } else {
                " · 请先安装或指定 CLI 路径"
            }
        );
        println!("  路径：{}（{}）", s.bin, s.source);
        println!(
            "  登录：{} · {}",
            match s.auth_state.as_str() {
                "ok" => "已登录",
                "missing" => "未登录/缺少环境",
                "error" => "查询失败",
                _ => "由 CLI 管理",
            },
            s.auth_detail
        );
        println!(
            "  自检：{} · {}",
            match s.check_state.as_str() {
                "ok" => "可控",
                "failed" => "未通过",
                "expired" => "已过期",
                _ => "未自检",
            },
            s.problem_title
        );
        if s.problem != "ok" {
            println!(
                "  诊断：{} {}",
                s.problem_detail,
                s.suggestion.clone().unwrap_or_default()
            );
        }
        for w in &s.warnings {
            println!("  警告：{w}");
        }
    }
    ExitCode::SUCCESS
}

fn parse_agents(s: &str) -> Vec<AgentId> {
    if s.trim().eq_ignore_ascii_case("all") {
        AgentId::all().to_vec()
    } else {
        AgentId::parse(s).map(|a| vec![a]).unwrap_or_else(|| {
            eprintln!("未知 Agent: {s}（可选 opencode / workbuddy / dsh / all）");
            std::process::exit(2);
        })
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Check { agent, json } => cmd_check(agent, json).await,
        Cmd::Status { agent, json } => cmd_status(agent, json),
        Cmd::Run {
            agent,
            prompt,
            workspace,
            timeout,
            ask_timeout,
            model,
            json,
        } => cmd_run(agent, prompt, workspace, timeout, ask_timeout, model, json).await,
    }
}

async fn cmd_check(agent: String, json: bool) -> ExitCode {
    let agents = parse_agents(&agent);
    let audit = match AuditStore::open_default() {
        Ok(a) => {
            if !json {
                eprintln!("[audit] {}", a.path.display());
            }
            Some(Arc::new(a))
        }
        Err(e) => {
            eprintln!("[audit] 打开审计库失败（继续，不落库）：{e}");
            None
        }
    };

    let mut results = vec![];
    for a in &agents {
        if !json {
            eprintln!("\n===== 安全自检：{} ({}) =====", a.display(), a.id());
        }
        if !a.exists() {
            let c = AgentCheck {
                agent: a.id().to_string(),
                display: a.display().to_string(),
                ok: false,
                probes: vec![coloop_core::check::ProbeResult {
                    name: "可执行文件".to_string(),
                    passed: false,
                    detail: format!("未找到可执行文件：{}", a.bin()),
                }],
            };
            results.push(c);
            continue;
        }
        let c = check_agent(a.clone(), audit.clone(), None).await;
        if !json {
            for p in &c.probes {
                eprintln!(
                    "  [{}] {} — {}",
                    if p.passed { "PASS" } else { "FAIL" },
                    p.name,
                    p.detail
                );
            }
            eprintln!("  => {}", if c.ok { "通过" } else { "未通过" });
        }
        // 写检查记录，供 run 判定是否允许派发
        let rec = CheckRecord {
            ts: chrono::Utc::now().to_rfc3339(),
            check: c.clone(),
        };
        let p = check_record_path(a.clone());
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        let _ = std::fs::write(&p, serde_json::to_string_pretty(&rec).unwrap_or_default());
        results.push(c);
    }

    let all_ok = results.iter().all(|r| r.ok);
    if json {
        let out = serde_json::json!({ "passed": all_ok, "results": results });
        println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    } else {
        eprintln!("\n===== 汇总 =====");
        for r in &results {
            eprintln!(
                "  {}: {}",
                r.display,
                if r.ok {
                    "可控（通过）"
                } else {
                    "不可控（禁止派发）"
                }
            );
        }
    }
    if all_ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

#[allow(clippy::too_many_arguments)]
async fn cmd_run(
    agent: String,
    prompt: String,
    workspace: Option<PathBuf>,
    timeout: u64,
    ask_timeout: u64,
    model: Option<String>,
    json: bool,
) -> ExitCode {
    let a = match AgentId::parse(&agent) {
        Some(a) => a,
        None => {
            eprintln!("未知 Agent: {agent}");
            return ExitCode::from(2);
        }
    };
    let ws =
        workspace.unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let ws = std::fs::canonicalize(&ws).unwrap_or(ws);

    // 硬门槛：必须已通过安全自检
    match load_check_record(a.clone()) {
        None => {
            eprintln!(
                "拒绝派发：未找到 {} 的安全自检记录。请先运行 `coloop check --agent {}`。",
                a.display(),
                a.id()
            );
            return ExitCode::from(3);
        }
        Some(rec) if !rec.check.ok => {
            eprintln!(
                "拒绝派发：{} 的安全自检未通过（{}）。请先修复后重跑 `coloop check --agent {}`。",
                a.display(),
                rec.ts,
                a.id()
            );
            return ExitCode::from(3);
        }
        Some(_) => {}
    }

    // 运行时护栏：WorkBuddy 的权限来自工作区 .codebuddy/settings.json ——
    // 若工作区已存在带 allow 规则的该文件（被篡改或历史遗留），会被直接采信 → 拒绝派发
    if a == AgentId::WorkBuddy {
        for rel in [".codebuddy/settings.json", ".codebuddy/settings.local.json"] {
            let p = ws.join(rel);
            if let Ok(t) = std::fs::read_to_string(&p)
                && let Ok(v) = serde_json::from_str::<serde_json::Value>(&t)
            {
                let has_allow = v
                    .pointer("/permissions/allow")
                    .and_then(|x| x.as_array())
                    .map(|x| !x.is_empty())
                    .unwrap_or(false);
                if has_allow {
                    eprintln!(
                        "拒绝派发：{} 含 allow 规则，WorkBuddy 会直接采信（篡改风险）。请清理后重跑自检。",
                        p.display()
                    );
                    return ExitCode::from(3);
                }
            }
        }
    }

    let policy = Policy::load_for_workspace(&ws);
    if !json {
        eprintln!(
            "[policy] 已加载（规则 {} 条，default={}）",
            policy.rules.len(),
            policy.default.as_str()
        );
    }

    let audit = match AuditStore::open_default() {
        Ok(a) => Some(Arc::new(a)),
        Err(e) => {
            eprintln!("[audit] 打开审计库失败（继续，不落库）：{e}");
            None
        }
    };

    // 受管设置目录（工作区外）：跟随项目，落在 `<仓库名>.worktrees/_managed`
    let managed = coloop_core::gitops::isolation_dir(Some(&ws), "_managed");
    let _ = std::fs::create_dir_all(&managed);
    let env = setup_env(&a, &managed);
    let model = model.or_else(|| a.default_model());
    let agent_id = a.id().to_string();

    let outcome = run_session(RunRequest {
        agent: a,
        workspace: ws.clone(),
        prompt,
        policy,
        mode: PermissionMode::Interactive {
            timeout_secs: ask_timeout,
        },
        timeout_secs: timeout,
        model,
        thought: None,
        env,
        audit: audit.clone(),
        quiet: json,
        ask_handler: None,
        elicitation_handler: None,
        on_event: None,
        sector_scopes: vec![],
        permission_preset: coloop_core::policy::PermissionPreset::Supervised,
        mcp_servers: coloop_core::integrations::session_mcp_servers(&ws),
    })
    .await;

    // 裁决摘要写入仓库
    let verdicts = match &audit {
        Some(s) => s.verdicts(&outcome.session_id),
        None => vec![],
    };
    let summary = SessionAuditSummary {
        session_id: outcome.session_id.clone(),
        agent: agent_id.clone(),
        started_at: outcome.started_at.clone(),
        ended_at: outcome.ended_at.clone(),
        stop_reason: outcome.stop_reason.clone(),
        verdicts: verdicts.clone(),
    };
    let audit_file = write_verdict_summary(&ws, &summary).ok();

    if json {
        let out = serde_json::json!({
            "session_id": outcome.session_id,
            "agent": agent_id,
            "stop_reason": outcome.stop_reason,
            "error": outcome.error,
            "updates": outcome.updates,
            "permissions": outcome.perms,
            "verdicts": verdicts,
            "assistant_text": outcome.assistant_text,
            "audit_file": audit_file,
        });
        println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    } else {
        println!("===== 任务结束 =====");
        println!("session: {}", outcome.session_id);
        println!("stop_reason: {}", outcome.stop_reason);
        println!("权限请求: {} 条", outcome.perms.len());
        for p in &outcome.perms {
            println!(
                "  - {} / {} -> {}（{}）",
                p.tool.clone().unwrap_or_else(|| "-".into()),
                p.kind,
                p.decision,
                p.reason
            );
        }
        if let Some(f) = &audit_file {
            println!("裁决摘要: {}", f.display());
        }
        if let Some(e) = &outcome.error {
            println!("error: {e}");
        }
        println!("\n--- 助手输出 ---\n{}", outcome.assistant_text);
    }

    if outcome.error.is_some() {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}
