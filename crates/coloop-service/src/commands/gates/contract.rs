use super::acceptance::{extract_json_array, pick_helper_agent, run_helper_prompt};
use crate::*;
pub(crate) fn parse_contract_json(raw: &str) -> Option<serde_json::Value> {
    let s = raw.trim();
    let start = s.find('{')?;
    let end = s.rfind('}')?;
    if end <= start {
        return None;
    }
    serde_json::from_str(&s[start..=end]).ok()
}

/// 列出项目协作契约
pub(crate) fn contract_list(root: String) -> Vec<Contract> {
    crate::contract::load(&clean_dir(&root))
}

/// 让主 Agent 先产出方案与结构化契约（只读生成草稿，不自动锁定）
pub(crate) async fn contract_generate(
    root: String,
    title: String,
    goal: String,
    agent: Option<String>,
) -> Result<Contract, String> {
    let root_p = clean_dir(&root);
    let prompt = format!(
        "你是多 Agent 协作的方案与契约设计助手。请基于下面的需求，先定清楚接口、职责归属与幂等约束，再产出一份可供多个 Agent 分头执行的契约。\n\
要求：\n\
1. 明确接口定义（数据格式、字段、调用方式），避免两侧各自假设；\n\
2. 每条职责只归属一个角色，注明由哪个角色负责，其他角色不得重复实现；\n\
3. 写出可逐条机器或人工核验的断言，尤其要防止重复处理（如重复加水印、重复计数）；\n\
4. 契约用中文，简洁可执行，不空谈。\n\
需求名称：{}\n需求说明：\n{}\n\
只输出一个 JSON 对象，格式：{{\"title\":\"契约名称\",\"goal\":\"目标摘要\",\"body\":\"Markdown 方案正文（含接口定义、职责归属、幂等约束）\",\"clauses\":[{{\"title\":\"条款标题\",\"owner\":\"职责归属角色\",\"assertion\":\"可检断言\"}}]}}，不要输出其他文字。",
        title.trim(),
        goal.trim()
    );
    let ag = pick_helper_agent(&root_p, agent.as_deref())
        .ok_or_else(|| "没有可用的 Agent 生成契约，请先在 Agent 页完成自检".to_string())?;
    let raw = run_helper_prompt(&root_p, ag, &root_p, prompt, 120).await?;
    let v = parse_contract_json(&raw)
        .ok_or_else(|| "AI 未返回可解析的契约 JSON，请手工填写方案与条款".to_string())?;
    let clauses: Vec<coloop_core::contract::Clause> = v
        .get("clauses")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .enumerate()
                .map(|(i, c)| coloop_core::contract::Clause {
                    id: format!("C{}", i + 1),
                    title: c
                        .get("title")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    owner: c
                        .get("owner")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    assertion: c
                        .get("assertion")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                })
                .collect()
        })
        .unwrap_or_default();
    let body = v
        .get("body")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    if body.trim().is_empty() && clauses.is_empty() {
        return Err("AI 生成的契约缺少方案正文与条款，请手工补充".to_string());
    }
    let out = Contract {
        id: String::new(),
        title: v
            .get("title")
            .and_then(|x| x.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(title.trim())
            .to_string(),
        goal: v
            .get("goal")
            .and_then(|x| x.as_str())
            .unwrap_or(goal.trim())
            .to_string(),
        body,
        clauses,
        ..Default::default()
    };
    // 只返回生成草稿，不落盘：用户在契约弹窗确认并点击保存时，才由 contract_save 写入
    Ok(out)
}

fn cleanup_removed_task_artifacts(root_p: &Path, removed_ids: &[String]) {
    let root_s = root_p.to_string_lossy().to_string();
    for tid in removed_ids {
        clear_unattended(root_p, tid);
        let _ = taskmeta::remove(root_p, tid);
        commands::review::kill_task(&root_s, tid);
    }
}

/// 保存契约草稿，或对已锁定契约修改后升版保存；升版后顺带清理旧版本遗留的未执行任务
pub(crate) async fn contract_save(
    host: &Host,
    root: String,
    item: Contract,
) -> Result<Vec<Contract>, String> {
    let root_p = clean_dir(&root);
    let emit_root = root_p.clone();
    let (list, removed_ids) =
        tokio::task::spawn_blocking(move || -> Result<(Vec<Contract>, Vec<String>), String> {
            let item_id = item.id.trim().to_string();
            let old_version = if item_id.is_empty() {
                None
            } else {
                crate::contract::get(&root_p, &item_id).map(|c| c.version)
            };
            let list = crate::contract::upsert(&root_p, &item)?;
            let mut removed_ids = Vec::new();
            if let Some(old) = old_version
                && let Some(saved) = list.iter().find(|c| c.id == item_id)
                && saved.version != old
            {
                contract_verify::remove_result(&root_p, &saved.id);
                if saved.version > old {
                    // 升版后旧版本草稿 / 待审批任务无法再派发，直接清理，避免重新拆分时残留旧任务
                    removed_ids = task::delete_stale_unexecuted_for_contract(
                        &root_p,
                        &saved.id,
                        saved.version,
                    )?;
                    cleanup_removed_task_artifacts(&root_p, &removed_ids);
                }
            }
            Ok((list, removed_ids))
        })
        .await
        .map_err(|e| format!("保存契约失败：{e}"))??;
    for tid in &removed_ids {
        host.notify(NoticeOp::ConfirmRemove, NoticeKind::Info, Some(tid), "", "");
    }
    if !removed_ids.is_empty() {
        emit_task_changed(host, &emit_root, "task_deleted_many", None);
    }
    Ok(list)
}

/// 按契约当前版本清理旧版本遗留的未执行任务（草稿 / 待审批），返回最新任务列表
pub(crate) async fn contract_prune_stale_tasks(
    host: &Host,
    root: String,
    id: String,
) -> Result<Vec<serde_json::Value>, String> {
    let root_p = clean_dir(&root);
    let emit_root = root_p.clone();
    let cid = id.trim().to_string();
    if cid.is_empty() {
        return Err("契约 id 不能为空".to_string());
    }
    let (list, removed_ids) = tokio::task::spawn_blocking(
        move || -> Result<(Vec<serde_json::Value>, Vec<String>), String> {
            let c =
                crate::contract::get(&root_p, &cid).ok_or_else(|| format!("契约不存在：{cid}"))?;
            let keep_version = c.version.max(1);
            let removed_ids =
                task::delete_stale_unexecuted_for_contract(&root_p, &cid, keep_version)?;
            cleanup_removed_task_artifacts(&root_p, &removed_ids);
            let list = taskmeta::enrich_tasks_slim(&root_p, &task::load_tasks(&root_p));
            Ok((list, removed_ids))
        },
    )
    .await
    .map_err(|e| format!("清理旧版任务失败：{e}"))??;
    for tid in &removed_ids {
        host.notify(NoticeOp::ConfirmRemove, NoticeKind::Info, Some(tid), "", "");
    }
    if !removed_ids.is_empty() {
        emit_task_changed(host, &emit_root, "task_deleted_many", None);
    }
    Ok(list)
}

/// 人工审批并锁定契约版本
pub(crate) fn contract_approve(
    root: String,
    id: String,
    version: Option<u32>,
) -> Result<Contract, String> {
    let root_p = clean_dir(&root);
    let out = crate::contract::approve(&root_p, id.trim(), version)?;
    contract_verify::remove_result(&root_p, &out.id);
    Ok(out)
}

pub(crate) async fn contract_delete(
    host: &Host,
    root: String,
    id: String,
) -> Result<Vec<Contract>, String> {
    let root_p = clean_dir(&root);
    let emit_root = root_p.clone();
    let cid = id.trim().to_string();
    if cid.is_empty() {
        return Err("契约 id 不能为空".to_string());
    }
    let (list, removed_ids) =
        tokio::task::spawn_blocking(move || -> Result<(Vec<Contract>, Vec<String>), String> {
            if crate::contract::get(&root_p, &cid).is_none() {
                return Err(format!("契约不存在：{cid}"));
            }
            // 删除协作组时一并清理它下面尚未执行的任务（草稿 / 待审批），已开始执行的任务保留
            let removed_ids = task::delete_unexecuted_for_contract(&root_p, &cid)?;
            let root_s = root_p.to_string_lossy().to_string();
            for tid in &removed_ids {
                clear_unattended(&root_p, tid);
                let _ = taskmeta::remove(&root_p, tid);
                commands::review::kill_task(&root_s, tid);
            }
            let list = crate::contract::delete(&root_p, &cid)?;
            contract_verify::remove_result(&root_p, &cid);
            Ok((list, removed_ids))
        })
        .await
        .map_err(|e| format!("删除契约失败：{e}"))??;
    for tid in &removed_ids {
        host.notify(NoticeOp::ConfirmRemove, NoticeKind::Info, Some(tid), "", "");
    }
    if !removed_ids.is_empty() {
        emit_task_changed(host, &emit_root, "task_deleted_many", None);
    }
    Ok(list)
}

/// 读取契约最近一次联合验收结果（未验收返回 null）
pub(crate) fn contract_verify_get(
    root: String,
    id: String,
) -> Option<contract_verify::VerifyResult> {
    contract_verify::load_all(&clean_dir(&root)).remove(&id)
}

/// 联合验收：按契约条款逐条核对同组任务分支的 diff，结果落盘并参与合并阻断
pub(crate) async fn contract_verify(
    root: String,
    id: String,
    agent: Option<String>,
) -> Result<contract_verify::VerifyResult, String> {
    let root_p = clean_dir(&root);
    let c = crate::contract::get(&root_p, id.trim())
        .ok_or_else(|| format!("契约不存在：{}", id.trim()))?;
    if !crate::contract::is_locked(&c) {
        return Err("契约尚未审批锁定，不能联合验收".to_string());
    }
    if c.clauses.is_empty() {
        return Err("契约没有可检条款，无法联合验收".to_string());
    }
    let all = task::load_tasks(&root_p);
    let group: Vec<&Task> = all
        .iter()
        .filter(|t| t.contract_id.as_deref().map(str::trim) == Some(c.id.as_str()))
        .collect();
    if group.is_empty() {
        return Err("该契约还没有绑定任务".to_string());
    }
    let pending: Vec<String> = group
        .iter()
        .filter(|t| t.status == "draft" || t.status == "running")
        .map(|t| t.id.clone())
        .collect();
    if !pending.is_empty() {
        return Err(format!("还有任务未进入待审查：{}", pending.join("、")));
    }

    let mut clauses_text = String::new();
    for cl in &c.clauses {
        clauses_text.push_str(&format!(
            "- {} {}（归属：{}）：{}\n",
            cl.id,
            cl.title,
            if cl.owner.is_empty() {
                "未指定"
            } else {
                cl.owner.as_str()
            },
            cl.assertion
        ));
    }
    let mut diffs = String::new();
    let mut heads: HashMap<String, String> = HashMap::new();
    let mut task_ids: Vec<String> = Vec::new();
    for t in &group {
        let Some(b) = t.branch.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        task_ids.push(t.id.clone());
        heads.insert(
            b.to_string(),
            coloop_core::gitops::rev_parse(&root_p, b).unwrap_or_default(),
        );
        let diff = coloop_core::gitops::branch_diff(&root_p, b, 6000);
        diffs.push_str(&format!(
            "\n### 任务 {}「{}」· 负责条款 {} · 分支 {}\n```diff\n{}\n```\n",
            t.id,
            if t.title.trim().is_empty() {
                t.id.as_str()
            } else {
                t.title.trim()
            },
            t.contract_clause.as_deref().unwrap_or("未指定"),
            b,
            if diff.is_empty() {
                "（无 diff）"
            } else {
                diff.as_str()
            }
        ));
    }
    if diffs.is_empty() {
        return Err("组内任务均无任务分支，无法联合验收".to_string());
    }
    let prompt = format!(
        "你是多 Agent 协作的契约联合验收助手。请只读对照契约条款与各任务分支的实际 diff，严格逐条核验；不要修改任何文件，不要推测未出现在 diff 中的实现。\n\
契约《{}》v{}\n方案正文：\n{}\n条款：\n{}\n各任务分支改动：{}\n\
请只输出一个 JSON 数组，每个元素对应一条条款（顺序与上面一致），格式 [{{\"id\":\"C1\",\"passed\":true,\"reason\":\"简短依据，注明对应文件\"}}]，不要输出其他文字。",
        c.title, c.version, c.body, clauses_text, diffs
    );
    let ag = pick_helper_agent(&root_p, agent.as_deref())
        .ok_or_else(|| "没有可用的 Agent 执行联合验收，请先在 Agent 页完成自检".to_string())?;
    let raw = run_helper_prompt(&root_p, ag, &root_p, prompt, 180).await?;
    let verdicts = contract_verify::parse_verdicts(&raw, c.clauses.len())
        .ok_or_else(|| "AI 返回的联合验收结果无法解析".to_string())?;
    let clauses: Vec<contract_verify::ClauseVerdict> = c
        .clauses
        .iter()
        .zip(verdicts)
        .map(|(cl, (passed, reason))| contract_verify::ClauseVerdict {
            id: cl.id.clone(),
            title: cl.title.clone(),
            owner: cl.owner.clone(),
            assertion: cl.assertion.clone(),
            passed,
            reason,
        })
        .collect();
    let passed = clauses.iter().all(|x| x.passed);
    let res = contract_verify::VerifyResult {
        contract_id: c.id.clone(),
        version: c.version,
        passed,
        ran_at: chrono::Utc::now().timestamp(),
        task_ids,
        heads,
        clauses,
        note: if passed {
            "全部契约条款通过".to_string()
        } else {
            "存在未通过的契约条款".to_string()
        },
    };
    contract_verify::save_result(&root_p, &res)?;
    Ok(res)
}

pub(crate) async fn task_propose(
    host: &Host,
    root: String,
    id: String,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
    let agent =
        AgentId::parse(&t.agent).ok_or_else(|| format!("任务未指定有效 Agent：{}", t.agent))?;
    ensure_agent_ready(&agent)?;
    workbuddy_guard(&agent, &root_p)?;
    if t.status == "running" {
        return Err("任务正在执行中".to_string());
    }
    if taskmeta::is_inquiry_category(&taskmeta::get(&root_p, &id).category) {
        return Err("询问任务只读回答，不涉及板块，无需评估".to_string());
    }
    let scan_root = root_p.clone();
    let info = tokio::task::spawn_blocking(move || scan_project(&scan_root))
        .await
        .map_err(|e| format!("扫描项目失败：{e}"))?;
    let mut table = String::new();
    for s in &info.sectors {
        let dirs: Vec<String> = s
            .scope_dirs()
            .iter()
            .map(|d| {
                if d == "." {
                    ".\\（根目录文件）".to_string()
                } else {
                    d.clone()
                }
            })
            .collect();
        table.push_str(&format!(
            "- id: {} | 名称: {} | 路径: {} | 文件数: {}\n",
            s.id,
            s.name,
            dirs.join("、"),
            s.files
        ));
    }
    let prompt = format!(
        "你是任务分诊助手。下面是项目「{}」的板块列表（每行：id | 名称 | 路径 | 文件数）：\n{}\n任务标题：{}\n任务说明：{}\n只判断完成这个任务需要修改哪些板块，不要执行任务，不要读写或修改任何文件。\n只输出一个 JSON 字符串数组，元素必须来自上面的 id，例如 [\"docs\"]；若无需限定板块则输出 []。不要输出其他文字。",
        info.name, table, t.title, t.goal
    );
    let managed = isolation_dir(Some(&root_p), "_managed");
    let _ = std::fs::create_dir_all(&managed);
    let env = setup_env(&agent, &managed);
    let model = agent.default_model();
    let outcome = run_session(RunRequest {
        agent,
        workspace: root_p.clone(),
        prompt,
        policy: Policy::builtin(),
        mode: PermissionMode::RejectAll,
        timeout_secs: 150,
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
    let saved = task::update_task(&root_p, &id, |cur| {
        cur.proposal = Some(SectorProposal {
            sectors: proposed,
            raw: raw.chars().take(1500).collect(),
            at: chrono::Utc::now().timestamp(),
        });
        cur.status = "awaiting_approval".to_string();
        cur.sector_approved = false;
    })?
    .ok_or_else(|| format!("任务不存在：{id}"))?;
    host.notify(NoticeOp::ConfirmAdd, NoticeKind::Confirm, Some(&id), "", "");
    emit_task_changed(host, &root_p, "task_proposed", Some(&id));
    notify_status(host, &root_p, &saved);
    Ok(taskmeta::enrich_task(&root_p, &saved))
}

/// 审批 Agent 提议的板块：写入最终板块范围并标记已审批（不自动派发）
pub(crate) async fn task_approve(
    host: &Host,
    root: String,
    id: String,
    sectors: Option<Vec<String>>,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let emit_root = root_p.clone();
    let tid = id.clone();
    let saved = tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let mut t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        if taskmeta::is_inquiry_category(&taskmeta::get(&root_p, &id).category) {
            // 询问任务不涉及板块：审批不写入任何板块，直接回到草稿
            t.sectors.clear();
            t.sector = None;
            t.sector_mode = "fixed".to_string();
            t.sector_approved = false;
            t.proposal = None;
            if t.status == "awaiting_approval" {
                t.status = "draft".to_string();
            }
            t.updated_at = chrono::Utc::now().timestamp();
            let _ = task::upsert_task(&root_p, &t)?;
            return Ok(taskmeta::enrich_task(&root_p, &t));
        }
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
        Ok(taskmeta::enrich_task(&root_p, &t))
    })
    .await
    .map_err(|e| format!("审批任务失败：{e}"))??;
    host.notify(
        NoticeOp::ConfirmRemove,
        NoticeKind::Info,
        Some(&tid),
        "",
        "",
    );
    emit_task_changed(host, &emit_root, "task_approved", Some(&tid));
    Ok(saved)
}
