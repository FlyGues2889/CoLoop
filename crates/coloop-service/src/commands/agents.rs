//! Agent 相关命令：列表、ACP 目录/自定义登记、模型探测、自检与 CLI 配置。

use crate::*;

pub(crate) fn list_agents(root: Option<String>) -> Vec<AgentInfo> {
    AgentId::all()
        .iter()
        .map(|a| {
            let rec = load_check_record(a.clone());
            let expired = rec
                .as_ref()
                .is_some_and(|r| r.check.ok && check_record_expired(r));
            AgentInfo {
                id: a.id().to_string(),
                display: a.display().to_string(),
                bin: a.bin(),
                args: a.args(),
                model: models::effective_model(a.clone()).or_else(|| a.default_model()),
                exists: a.exists(),
                ok: rec.as_ref().map(|r| r.check.ok && !check_record_expired(r)),
                checked_at: rec.map(|r| r.ts),
                expired,
                managed: a.is_managed(),
                supports_session_resume: a.supports_session_resume(),
                checkpoints: checkpoints_for(a, &root),
            }
        })
        .collect()
}

/// 四段检查点：CLI 已发现 / 自检通过 / 模型探测可用 / 最近一次真实任务成功。
/// 顺序固定，数据来自真实记录；无记录时给 unknown，不臆造通过状态。
fn checkpoints_for(a: &AgentId, root: &Option<String>) -> Vec<Checkpoint> {
    vec![
        cli_discovered(a),
        self_check(a),
        model_probe(a),
        recent_task(a, root),
    ]
}

fn cli_discovered(a: &AgentId) -> Checkpoint {
    if a.exists() {
        Checkpoint {
            id: "cli_discovered".into(),
            label: "CLI 已发现".into(),
            status: "pass".into(),
            detail: format!("已发现：{}", a.bin()),
            fix: FixAction {
                label: "无需处理".into(),
                action: "none".into(),
            },
        }
    } else {
        Checkpoint {
            id: "cli_discovered".into(),
            label: "CLI 已发现".into(),
            status: "fail".into(),
            detail: format!("未发现 CLI：{}", a.bin()),
            fix: FixAction {
                label: "安装或配置 CLI".into(),
                action: "install".into(),
            },
        }
    }
}

fn self_check(a: &AgentId) -> Checkpoint {
    let Some(rec) = load_check_record(a.clone()) else {
        return Checkpoint {
            id: "self_check".into(),
            label: "自检通过".into(),
            status: "unknown".into(),
            detail: "尚未自检".into(),
            fix: FixAction {
                label: "运行自检".into(),
                action: "check".into(),
            },
        };
    };
    if !rec.check.ok {
        let failed: Vec<String> = rec
            .check
            .probes
            .iter()
            .filter(|p| !p.passed)
            .map(|p| p.name.clone())
            .collect();
        let detail = if failed.is_empty() {
            "自检未通过".to_string()
        } else {
            format!("自检未通过：{}", failed.join("、"))
        };
        return Checkpoint {
            id: "self_check".into(),
            label: "自检通过".into(),
            status: "fail".into(),
            detail,
            fix: FixAction {
                label: "重新自检".into(),
                action: "check".into(),
            },
        };
    }
    if check_record_expired(&rec) {
        return Checkpoint {
            id: "self_check".into(),
            label: "自检通过".into(),
            status: "fail".into(),
            detail: format!("自检已过期（{}）", rec.ts),
            fix: FixAction {
                label: "重新自检".into(),
                action: "check".into(),
            },
        };
    }
    Checkpoint {
        id: "self_check".into(),
        label: "自检通过".into(),
        status: "pass".into(),
        detail: format!("自检通过（{}）", rec.ts),
        fix: FixAction {
            label: "无需处理".into(),
            action: "none".into(),
        },
    }
}

fn model_probe(a: &AgentId) -> Checkpoint {
    match models::load_cached_model(a.clone()) {
        Some(c) if c.ok => {
            let model = c
                .label
                .clone()
                .or_else(|| c.model.clone())
                .unwrap_or_else(|| "未知模型".into());
            Checkpoint {
                id: "model_probe".into(),
                label: "模型探测可用".into(),
                status: "pass".into(),
                detail: format!("模型：{model}（探测于 {}）", c.probed_at),
                fix: FixAction {
                    label: "无需处理".into(),
                    action: "none".into(),
                },
            }
        }
        Some(c) => Checkpoint {
            id: "model_probe".into(),
            label: "模型探测可用".into(),
            status: "fail".into(),
            detail: if c.note.trim().is_empty() {
                "模型探测不可用".to_string()
            } else {
                c.note.trim().chars().take(160).collect()
            },
            fix: FixAction {
                label: "探测模型".into(),
                action: "models".into(),
            },
        },
        None => Checkpoint {
            id: "model_probe".into(),
            label: "模型探测可用".into(),
            status: "fail".into(),
            detail: "尚未探测模型".into(),
            fix: FixAction {
                label: "探测模型".into(),
                action: "models".into(),
            },
        },
    }
}

fn recent_task(a: &AgentId, root: &Option<String>) -> Checkpoint {
    let Some(t) = recent_task_for(a, root) else {
        return Checkpoint {
            id: "recent_task".into(),
            label: "最近一次真实任务成功".into(),
            status: "unknown".into(),
            detail: "尚无真实任务记录".into(),
            fix: FixAction {
                label: "新建任务".into(),
                action: "task".into(),
            },
        };
    };
    let title = if t.title.trim().is_empty() {
        t.id.clone()
    } else {
        t.title.clone()
    };
    match t.status.as_str() {
        "completed" | "merged" | "review" => Checkpoint {
            id: "recent_task".into(),
            label: "最近一次真实任务成功".into(),
            status: "pass".into(),
            detail: format!("最近任务「{title}」已完成"),
            fix: FixAction {
                label: "无需处理".into(),
                action: "none".into(),
            },
        },
        "failed" | "terminated" => {
            let err = t
                .last_error
                .as_deref()
                .unwrap_or("未知原因")
                .trim()
                .chars()
                .take(120)
                .collect::<String>();
            Checkpoint {
                id: "recent_task".into(),
                label: "最近一次真实任务成功".into(),
                status: "fail".into(),
                detail: format!("最近任务「{title}」失败：{err}"),
                fix: FixAction {
                    label: "查看并重派任务".into(),
                    action: "task".into(),
                },
            }
        }
        _ => Checkpoint {
            id: "recent_task".into(),
            label: "最近一次真实任务成功".into(),
            status: "unknown".into(),
            detail: format!("最近任务「{title}」仍在执行中"),
            fix: FixAction {
                label: "无需处理".into(),
                action: "none".into(),
            },
        },
    }
}

/// 该 Agent 最近一条非草稿 / 待审批任务；不传项目根时遍历已记住的项目。
fn recent_task_for(a: &AgentId, root: &Option<String>) -> Option<Task> {
    let roots: Vec<PathBuf> = match root {
        Some(r) if !r.trim().is_empty() => vec![clean_dir(r)],
        _ => project::load_projects()
            .into_iter()
            .map(|p| PathBuf::from(p.root))
            .collect(),
    };
    let mut best: Option<Task> = None;
    for r in roots {
        if !r.is_dir() {
            continue;
        }
        for t in task::load_tasks(&r) {
            if t.agent != a.id() {
                continue;
            }
            if matches!(t.status.as_str(), "draft" | "awaiting_approval") {
                continue;
            }
            let take = match &best {
                Some(b) => t.updated_at > b.updated_at,
                None => true,
            };
            if take {
                best = Some(t);
            }
        }
    }
    best
}

pub(crate) fn acp_catalog_list() -> Vec<coloop_core::agent::AcpAgentSummary> {
    coloop_core::agent::acp_catalog()
}

pub(crate) fn acp_custom_save(
    agent: coloop_core::agent::CustomAcpAgent,
) -> Result<coloop_core::agent::CustomAcpAgent, String> {
    coloop_core::agent::save_custom_agent(agent)
}

pub(crate) fn acp_custom_delete(id: String) -> Result<bool, String> {
    coloop_core::agent::delete_custom_agent(&id)
}

pub(crate) async fn agent_models(
    agent: String,
    refresh: Option<bool>,
    root: Option<String>,
) -> Result<AgentModelInfo, String> {
    // 探测工作区固定放在应用数据目录（不传项目根），不落进项目 worktrees，避免污染项目与 Agent 历史
    let _ = root;
    let id = AgentId::parse(&agent).ok_or_else(|| format!("未知 Agent：{agent}"))?;
    Ok(models::probe_agent_model(id, refresh.unwrap_or(false), None).await)
}

pub(crate) fn last_check(agent: String) -> Option<CheckRecord> {
    AgentId::parse(&agent).and_then(load_check_record)
}

pub(crate) async fn run_check(agent: String, root: Option<String>) -> Result<AgentCheck, String> {
    // 自检工作区固定放在应用数据目录（不传项目根），不落进项目 worktrees，避免污染项目与 Agent 历史
    let _ = root;
    let id = AgentId::parse(&agent).ok_or_else(|| format!("未知 Agent：{agent}"))?;
    let audit = AuditStore::open_default().ok().map(Arc::new);
    let result = check_agent(id.clone(), audit, None).await;
    let _ = save_check_record(id.clone(), &result);
    Ok(result)
}

/// CLI 状态中心：可执行文件 / 版本 / 登录或环境 / 最近自检 / 诊断建议
pub(crate) async fn cli_status(agent: Option<String>) -> Result<Vec<CliStatus>, String> {
    let only = match agent {
        Some(a) => Some(AgentId::parse(&a).ok_or_else(|| format!("未知 Agent：{a}"))?),
        None => None,
    };
    tokio::task::spawn_blocking(move || match only {
        Some(a) => vec![cli::inspect(a)],
        None => cli::inspect_all(),
    })
    .await
    .map_err(|e| format!("读取 CLI 状态失败：{e}"))
}

/// 保存界面里的自定义 CLI 路径/参数；bin 为空表示恢复自动检测
pub(crate) async fn cli_override_save(
    agent: String,
    bin: Option<String>,
    args: Option<String>,
) -> Result<CliStatus, String> {
    let id = AgentId::parse(&agent).ok_or_else(|| format!("未知 Agent：{agent}"))?;
    tokio::task::spawn_blocking(move || {
        coloop_core::agent::set_override(&id, bin, args)?;
        Ok::<CliStatus, String>(cli::inspect(id.clone()))
    })
    .await
    .map_err(|e| format!("保存 CLI 配置失败：{e}"))?
}

/// 彻底重置某个 Agent 的 CLI：退出登录/清除凭据，再清理自检记录、模型缓存、临时工作区与自定义路径
pub(crate) async fn cli_reset(agent: String, root: Option<String>) -> Result<ResetReport, String> {
    let id = AgentId::parse(&agent).ok_or_else(|| format!("未知 Agent：{agent}"))?;
    let root_p = root
        .map(|r| clean_dir(&r))
        .filter(|p| !p.as_os_str().is_empty());
    tokio::task::spawn_blocking(move || cli::reset(id, root_p.as_deref()))
        .await
        .map_err(|e| format!("重置 CLI 失败：{e}"))
}

/// 结束某个 Agent 残留或冲突的后台进程，便于重新自检 / 派发
pub(crate) async fn cli_restart_processes(agent: String) -> Result<ProcessRestartReport, String> {
    let id = AgentId::parse(&agent).ok_or_else(|| format!("未知 Agent：{agent}"))?;
    tokio::task::spawn_blocking(move || cli::restart_processes(id))
        .await
        .map_err(|e| format!("重启相关进程失败：{e}"))?
}

/// 在白名单范围内一键安装 CLI（支持可选自定义绝对安装目录）
pub(crate) async fn cli_install(
    agent: String,
    target_dir: Option<String>,
) -> Result<cli::InstallReport, String> {
    let id = AgentId::parse(&agent).ok_or_else(|| format!("未知 Agent：{agent}"))?;
    let dir = target_dir
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    tokio::task::spawn_blocking(move || cli::install(id, dir.as_deref()))
        .await
        .map_err(|e| format!("安装 CLI 失败：{e}"))?
}

#[derive(Serialize)]
pub(crate) struct AgentInfo {
    id: String,
    display: String,
    bin: String,
    args: Vec<String>,
    model: Option<String>,
    exists: bool,
    /// 上次自检是否通过且仍在有效期内；None = 从未自检
    ok: Option<bool>,
    checked_at: Option<String>,
    /// 上次自检曾通过但已过期，需要重新自检
    expired: bool,
    /// 是否受管平台（有平台级策略注入与专属自检）；通用 ACP 为 false
    managed: bool,
    /// 是否支持用 session/load 恢复历史会话（静态不支持或探测结果不支持均为 false）
    supports_session_resume: bool,
    /// 四段接入检查点（顺序固定：cli_discovered / self_check / model_probe / recent_task）
    checkpoints: Vec<Checkpoint>,
}

/// 单段检查点：状态 + 修复动作。
#[derive(Serialize)]
pub(crate) struct Checkpoint {
    id: String,
    label: String,
    /// pass | fail | unknown
    status: String,
    detail: String,
    fix: FixAction,
}

#[derive(Serialize)]
pub(crate) struct FixAction {
    label: String,
    /// rescan | check | models | task | install | none
    action: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "coloop-agents-cp-{}-{}-{nanos}",
            tag,
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_task(id: &str, title: &str, agent: &AgentId, status: &str, updated_at: i64) -> Task {
        Task {
            id: id.into(),
            title: title.into(),
            agent: agent.id().to_string(),
            status: status.into(),
            updated_at,
            ..Default::default()
        }
    }

    #[test]
    fn checkpoints_four_segments_in_fixed_order() {
        for a in AgentId::all() {
            let cps = checkpoints_for(&a, &None);
            let ids: Vec<&str> = cps.iter().map(|c| c.id.as_str()).collect();
            assert_eq!(
                ids,
                vec!["cli_discovered", "self_check", "model_probe", "recent_task"]
            );
            for c in &cps {
                assert!(
                    ["pass", "fail", "unknown"].contains(&c.status.as_str()),
                    "非法状态：{}",
                    c.status
                );
                assert!(
                    ["rescan", "check", "models", "task", "install", "none"]
                        .contains(&c.fix.action.as_str()),
                    "非法修复动作：{}",
                    c.fix.action
                );
            }
        }
    }

    #[test]
    fn recent_task_picks_latest_real_task_and_flags_fail() {
        let root = temp_root("task");
        let agent = AgentId::OpenCode;
        let t1 = make_task("t-1", "早期完成", &agent, "completed", 100);
        let mut t2 = make_task("t-2", "最近失败", &agent, "failed", 200);
        t2.last_error = Some("构建失败".into());
        // 草稿不计入最近任务统计。
        let t3 = make_task("t-3", "草稿", &agent, "draft", 300);
        task::save_tasks(&root, &[t1, t2, t3]).unwrap();

        let cp = recent_task(&agent, &Some(root.to_string_lossy().to_string()));
        assert_eq!(cp.id, "recent_task");
        assert_eq!(cp.status, "fail");
        assert_eq!(cp.fix.action, "task");
        assert!(cp.detail.contains("最近失败"));
        assert!(cp.detail.contains("构建失败"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn recent_task_unknown_without_records() {
        let root = temp_root("empty");
        let cp = recent_task(
            &AgentId::WorkBuddy,
            &Some(root.to_string_lossy().to_string()),
        );
        assert_eq!(cp.status, "unknown");
        assert_eq!(cp.fix.action, "task");
        let _ = std::fs::remove_dir_all(&root);
    }
}
