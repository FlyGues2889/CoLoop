use crate::*;
pub(crate) fn extract_json_array(text: &str) -> Option<Vec<String>> {
    let start = text.find('[')?;
    let end = text[start..].find(']')? + start;
    serde_json::from_str::<Vec<String>>(&text[start..=end]).ok()
}

/// 解析模型回复里的 JSON 字符串数组（兼容 markdown 代码块与对象数组）
pub(crate) fn parse_string_array(raw: &str) -> Option<Vec<String>> {
    let start = raw.find('[')?;
    let end = raw.rfind(']')?;
    if end < start {
        return None;
    }
    let slice = &raw[start..=end];
    if let Ok(v) = serde_json::from_str::<Vec<String>>(slice) {
        return Some(v);
    }
    if let Ok(v) = serde_json::from_str::<Vec<serde_json::Value>>(slice) {
        let out: Vec<String> = v
            .iter()
            .filter_map(|x| {
                x.as_str().map(|s| s.to_string()).or_else(|| {
                    x.get("text")
                        .and_then(|t| t.as_str())
                        .map(|s| s.to_string())
                })
            })
            .collect();
        if !out.is_empty() {
            return Some(out);
        }
    }
    None
}

/// 选一个可用于只读辅助生成（验收标准 / 门禁命令）的 Agent：优先指定 Agent，否则第一个已就绪的
pub(crate) fn pick_helper_agent(root: &Path, preferred: Option<&str>) -> Option<AgentId> {
    if let Some(id) = preferred.and_then(AgentId::parse)
        && id.exists()
        && ensure_agent_ready(&id).is_ok()
        && workbuddy_guard(&id, root).is_ok()
    {
        return Some(id);
    }
    AgentId::all()
        .into_iter()
        .find(|a| a.exists() && ensure_agent_ready(a).is_ok() && workbuddy_guard(a, root).is_ok())
}

pub(crate) async fn run_helper_prompt(
    root: &Path,
    agent: AgentId,
    workspace: &Path,
    prompt: String,
    timeout_secs: u64,
) -> Result<String, String> {
    let managed = isolation_dir(Some(root), "_managed");
    let _ = std::fs::create_dir_all(&managed);
    let env = setup_env(&agent, &managed);
    let model = agent.default_model();
    let outcome = run_session(RunRequest {
        agent,
        workspace: workspace.to_path_buf(),
        prompt,
        policy: Policy::builtin(),
        mode: PermissionMode::RejectAll,
        timeout_secs,
        model,
        thought: None,
        env,
        audit: None,
        quiet: true,
        ask_handler: None,
        elicitation_handler: None,
        on_event: None,
        sector_scopes: vec![],
        permission_preset: coloop_core::policy::PermissionPreset::Supervised,
        mcp_servers: vec![],
    })
    .await;
    let text = outcome.assistant_text.trim().to_string();
    if text.is_empty() {
        Err(outcome
            .error
            .filter(|e| !e.trim().is_empty())
            .unwrap_or_else(|| "AI 没有返回内容".to_string()))
    } else {
        Ok(text)
    }
}

/// 设置任务的权限预设（`supervised | accept_edits | auto | full`）。
/// 新预设取代旧的「无人值守」独立开关；运行中的任务下次派发生效。
pub(crate) async fn task_set_permission_preset(
    host: &Host,
    root: String,
    id: String,
    preset: String,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let parsed = if taskmeta::valid_preset(&preset) {
        coloop_core::policy::PermissionPreset::parse(&preset).unwrap()
    } else {
        return Err(format!("未知权限预设：{preset}"));
    };
    let running = task::get_task(&root_p, &id)
        .map(|t| t.status == "running")
        .unwrap_or(false);
    let _meta = taskmeta::update(&root_p, &id, |m| {
        m.permission_preset = Some(parsed.as_str().to_string());
    })?;
    // 新预设取代旧的无人值守开关，不再保留旧标记
    clear_unattended(&root_p, &id);
    emit_task_changed(host, &root_p, "task_preset", Some(&id));
    let mut v = taskmeta::enrich_task(
        &root_p,
        &task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?,
    );
    if running && let Some(o) = v.as_object_mut() {
        o.insert(
            "preset_effect_note".into(),
            serde_json::json!("任务正在执行中，新预设将在下次派发生效"),
        );
    }
    Ok(v)
}

pub(crate) fn fallback_acceptance(category: &str, title: &str, goal: &str) -> Vec<String> {
    let summary = taskmeta::goal_summary(goal, 42);
    let subject = if !summary.is_empty() {
        summary.clone()
    } else if !title.trim().is_empty() {
        title.trim().to_string()
    } else {
        "任务说明中的全部要求".to_string()
    };
    let mut out: Vec<String> = Vec::new();
    match category.trim() {
        "修复" => out.push("原问题不再复现，相关行为恢复正常".to_string()),
        "新增" => out.push("新增功能按任务说明可用，且不影响既有功能".to_string()),
        "删除" => out.push("待删除内容已彻底移除，无残留引用或死代码".to_string()),
        "优化" => out.push("优化目标达成，原有行为保持兼容".to_string()),
        "重构" => out.push("重构后外部行为等价，接口与约定保持不变".to_string()),
        "文档" => out.push("文档内容与当前实现一致，表述清晰完整".to_string()),
        _ => out.push(format!("完成：{subject}")),
    }
    if !out[0].contains(&subject) && !summary.is_empty() {
        out.insert(0, format!("完成：{subject}"));
    }
    out.push("改动范围与任务说明一致，未引入无关修改".to_string());
    out.push("相关检查或测试通过，无新增明显问题".to_string());
    out
}

/// 让 AI 生成任务验收标准（默认用于新建任务；无可用 Agent 时退回本地模板）
pub(crate) async fn task_acceptance_generate(
    root: String,
    category: String,
    title: String,
    goal: String,
    sectors: Option<Vec<String>>,
    agent: Option<String>,
) -> Result<Vec<String>, String> {
    let root_p = clean_dir(&root);
    if goal.trim().is_empty() && title.trim().is_empty() {
        return Ok(Vec::new());
    }
    let scan_root = root_p.clone();
    let info = tokio::task::spawn_blocking(move || scan_project(&scan_root))
        .await
        .map_err(|e| format!("扫描项目失败：{e}"))?;
    let sector_names: Vec<String> = sectors
        .unwrap_or_default()
        .iter()
        .filter_map(|id| {
            info.sectors
                .iter()
                .find(|s| &s.id == id)
                .map(|s| s.name.clone())
        })
        .collect();
    let prompt = format!(
        "你是任务验收标准生成助手。请根据下面的任务信息，写出 3-6 条可以逐条验证、简洁明确的验收标准（每条一句话，避免空话）。\n项目：{}\n分类：{}\n标题：{}\n任务说明：\n{}\n涉及板块：{}\n只输出一个 JSON 字符串数组，例如 [\"...\",\"...\"]，不要输出其他文字。",
        info.name,
        category.trim(),
        title.trim(),
        goal.trim(),
        if sector_names.is_empty() {
            "整个项目".to_string()
        } else {
            sector_names.join("、")
        }
    );
    let mut items: Vec<String> = Vec::new();
    if let Some(ag) = pick_helper_agent(&root_p, agent.as_deref())
        && let Ok(raw) = run_helper_prompt(&root_p, ag, &root_p, prompt, 90).await
    {
        if let Some(arr) = parse_string_array(&raw) {
            for x in arr {
                let t = x
                    .trim()
                    .trim_start_matches(['-', '*', '•', ' '])
                    .trim()
                    .to_string();
                if t.chars().count() >= 2 && !items.contains(&t) && items.len() < 6 {
                    items.push(t);
                }
            }
        } else {
            for line in raw.lines() {
                let t = line
                    .trim()
                    .trim_start_matches(['-', '*', '•', ' '])
                    .split_once('、')
                    .map(|(_, b)| b.trim().to_string())
                    .unwrap_or_else(|| {
                        line.trim()
                            .trim_start_matches(['-', '*', '•', ' '])
                            .to_string()
                    });
                let t = t
                    .trim_start_matches(|c: char| c.is_ascii_digit())
                    .trim_start_matches(['.', '、', ')', '）', ' '])
                    .trim()
                    .to_string();
                if t.chars().count() >= 4 && !items.contains(&t) && items.len() < 6 {
                    items.push(t);
                }
            }
        }
    }
    if items.is_empty() {
        items = fallback_acceptance(&category, &title, &goal);
    }
    Ok(items)
}

/// 从 AI 回复中提取契约 JSON 对象
pub(crate) fn parse_acceptance_verdicts(
    raw: &str,
    len: usize,
) -> Option<Vec<(bool, Option<String>)>> {
    let start = raw.find('[')?;
    let end = raw.rfind(']')?;
    if end < start {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(&raw[start..=end]).ok()?;
    let arr = v.as_array()?;
    let mut slots: Vec<Option<(bool, Option<String>)>> = vec![None; len];
    for (i, item) in arr.iter().enumerate() {
        let idx = item
            .get("index")
            .and_then(|x| x.as_u64())
            .map(|n| n.saturating_sub(1) as usize)
            .unwrap_or(i);
        let passed = item
            .get("passed")
            .or_else(|| item.get("done"))
            .or_else(|| item.get("ok"))
            .and_then(|x| x.as_bool())?;
        let note = item
            .get("reason")
            .or_else(|| item.get("note"))
            .and_then(|x| x.as_str())
            .map(|s| s.trim().chars().take(140).collect::<String>())
            .filter(|s| !s.is_empty());
        if idx < len {
            slots[idx] = Some((passed, note));
        }
    }
    if slots.iter().any(|x| x.is_none()) {
        return None;
    }
    Some(slots.into_iter().map(|x| x.unwrap()).collect())
}

/// 让 AI 逐条验证验收标准并返回打勾结果（只读检查工作区，不改文件）
#[allow(clippy::too_many_arguments)]
pub(crate) async fn verify_acceptance_with_ai(
    root: &Path,
    agent: AgentId,
    workspace: &Path,
    scopes: Vec<String>,
    model: Option<String>,
    task: &Task,
    changed_files: &[String],
    last_reply: &str,
) -> Result<Vec<task::AcceptanceItem>, String> {
    let mut list = String::new();
    for (i, a) in task.acceptance.iter().enumerate() {
        list.push_str(&format!("{}. {}\n", i + 1, a.text));
    }
    let files = if changed_files.is_empty() {
        "（无改动文件记录）".to_string()
    } else {
        changed_files.join("、")
    };
    let reply_brief: String = last_reply.trim().chars().take(1200).collect();
    let prompt = format!(
        "你是验收审查助手。请只读检查当前工作区的实际改动，严格逐条核验下列验收标准是否已经满足；不要修改任何文件。\n任务标题：{}\n任务说明：\n{}\n改动文件：{}\n执行时最终回复：\n{}\n验收标准（共 {} 条）：\n{}\n请逐条给出是否通过及简短依据。只输出一个 JSON 数组，每个元素格式 {{\"index\":1,\"passed\":true,\"reason\":\"...\"}}，index 从 1 开始，不要输出其他文字。",
        if task.title.trim().is_empty() {
            task.id.as_str()
        } else {
            task.title.trim()
        },
        task.goal.trim(),
        files,
        reply_brief,
        task.acceptance.len(),
        list
    );
    let managed = isolation_dir(Some(root), "_managed");
    let _ = std::fs::create_dir_all(&managed);
    let env = setup_env(&agent, &managed);
    let model = model.or_else(|| agent.default_model());
    let outcome = run_session(RunRequest {
        agent,
        workspace: workspace.to_path_buf(),
        prompt,
        policy: Policy::builtin(),
        mode: PermissionMode::RejectAll,
        timeout_secs: 120,
        model,
        thought: None,
        env,
        audit: None,
        quiet: true,
        ask_handler: None,
        elicitation_handler: None,
        on_event: None,
        sector_scopes: scopes,
        permission_preset: coloop_core::policy::PermissionPreset::Supervised,
        mcp_servers: vec![],
    })
    .await;
    let raw = outcome.assistant_text.trim().to_string();
    if raw.is_empty() {
        return Err(outcome
            .error
            .filter(|e| !e.trim().is_empty())
            .unwrap_or_else(|| "AI 没有返回验收结果".to_string()));
    }
    let verdicts = parse_acceptance_verdicts(&raw, task.acceptance.len())
        .ok_or_else(|| "AI 返回的验收结果无法解析".to_string())?;
    Ok(task
        .acceptance
        .iter()
        .zip(verdicts)
        .map(|(a, (passed, note))| task::AcceptanceItem {
            text: a.text.clone(),
            done: passed,
            note,
        })
        .collect())
}
