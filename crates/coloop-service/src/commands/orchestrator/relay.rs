use super::*;
use crate::*;
pub(crate) fn relay_should_reuse_session(
    current_agent: &str,
    step_agent: &str,
    session_id: Option<&str>,
    supports_resume: bool,
    desynced: bool,
) -> bool {
    current_agent == step_agent
        && session_id.map(|s| !s.trim().is_empty()).unwrap_or(false)
        && supports_resume
        && !desynced
}

/// 接力游标推进：返回下一回合下标；已到最后一步返回 `None`。
pub(crate) fn relay_next_cursor(plan_len: usize, cursor: u32) -> Option<u32> {
    let next = cursor as usize + 1;
    if next < plan_len {
        Some(next as u32)
    } else {
        None
    }
}

/// 接力中间回合判定：计划 ≥2 步且当前游标不是最后一步。
/// 中间回合只落回合检查点与上下文，不执行最终收尾 outbox / finalized / 结算。
pub(crate) fn is_relay_intermediate(total: usize, cursor: u32) -> bool {
    total > 1 && (cursor as usize) + 1 < total
}

/// 派发任务（新会话），可带可选补充说明 `note`；`relay_agents` 非空时为接力模式。
pub(crate) async fn task_dispatch(
    host: &Host,
    root: String,
    id: String,
    ask_timeout: Option<u64>,
    note: Option<String>,
    relay_agents: Option<Vec<crate::collab::CollabMember>>,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    if let Some(members) = relay_agents
        && !members.is_empty()
    {
        let plan = crate::collab::validate_relay_plan(&members)?;
        task::update_task(&root_p, &id, |cur| {
            cur.relay_plan = Some(plan);
            cur.relay_index = Some(0);
        })?;
    }
    let out = task_dispatch_impl(
        host,
        root,
        id.clone(),
        ask_timeout,
        None,
        note,
        false,
        false,
        None,
        None,
        false,
    )
    .await?;
    maybe_start_relay_continuation(host, &root_p, &id, ask_timeout);
    Ok(out)
}

/// 首回合结束后，若接力计划还有剩余回合且本回合正常完成，后台顺序驱动后续回合。
pub(crate) fn maybe_start_relay_continuation(
    host: &Host,
    root_p: &Path,
    id: &str,
    ask_timeout: Option<u64>,
) {
    let Some(task) = task::get_task(root_p, id) else {
        return;
    };
    let Some(plan) = task.relay_plan.clone() else {
        return;
    };
    let cursor = task.relay_index.unwrap_or(0);
    // 中间回合结束后任务保持 running；最后一回合结束为 review。两种状态都允许续跑接力。
    if !matches!(task.status.as_str(), "running" | "review") {
        return;
    }
    if relay_next_cursor(plan.len(), cursor).is_none() {
        return;
    }
    let host_c = host.clone();
    let root_s = root_p.to_string_lossy().to_string();
    let id_s = id.to_string();
    tokio::spawn(async move {
        let _ = relay_continue(&host_c, &root_s, &id_s, ask_timeout).await;
    });
}

/// 接力后台驱动：从 `relay_index` 顺序跑剩余回合；任一回合失败 / 取消即停止。
async fn relay_continue(
    host: &Host,
    root: &str,
    id: &str,
    ask_timeout: Option<u64>,
) -> Result<(), String> {
    loop {
        let Some(cur) = task::get_task(Path::new(root), id) else {
            return Ok(());
        };
        let Some(plan) = cur.relay_plan.clone() else {
            return Ok(());
        };
        let cursor = cur.relay_index.unwrap_or(0);
        // 中间回合结束后为 running；最后一回合结束为 review；其余终态停止接力。
        if !matches!(cur.status.as_str(), "running" | "review") {
            return Ok(());
        }
        if relay_next_cursor(plan.len(), cursor).is_none() {
            return Ok(());
        }
        let next = &plan[(cursor + 1) as usize];
        let agent =
            AgentId::parse(&next.agent).ok_or_else(|| format!("未知 Agent：{}", next.agent))?;
        let reuse = relay_should_reuse_session(
            &cur.agent,
            &next.agent,
            cur.session_id.as_deref(),
            agent.supports_session_resume(),
            taskmeta::get(Path::new(root), id).session_desynced,
        );
        // 落下一步执行配置：先把游标推进到下一回合，impl 据此判定本回合是中间还是最后一回合。
        task::update_task(Path::new(root), id, |t| {
            t.agent = next.agent.clone();
            t.model = next.model.clone();
            t.thought_level = next.thought_level.clone();
            t.thought_config_id = next.thought_config_id.clone();
            t.relay_index = Some(cursor + 1);
        })?;
        let resume_note = if reuse { Some(None) } else { None };
        let redispatch = !reuse;
        let outcome = task_dispatch_impl(
            host,
            root.to_string(),
            id.to_string(),
            ask_timeout,
            resume_note,
            None,
            redispatch,
            false,
            None,
            None,
            true,
        )
        .await;
        if outcome.is_err() {
            return Ok(());
        }
        // 回合结束后推进游标（impl 失败会把任务落 failed/terminated，下一轮循环自动退出）
        let next_cursor = cursor + 1;
        let _ = task::update_task(Path::new(root), id, |t| {
            t.relay_index = Some(next_cursor);
        });
    }
}
