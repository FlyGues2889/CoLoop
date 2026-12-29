//! 任务编排：派发 / 继续会话 / 重新派发 / 完成 / 提交 / 合并 / 分支操作。

use crate::*;
use crate::commands::branches::commit_state_files;
use crate::commands::gates::verify_acceptance_with_ai;
use coloop_core::checkpoint;
use coloop_core::journal;
/// 继续会话 / 重新派发时可选覆盖的执行配置（Agent 平台、模型、思考强度）。
/// 未传的字段保持任务原值；字符串为空表示改回平台默认。
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TaskRunOverrides {
    agent: Option<String>,
    model: Option<String>,
    #[serde(alias = "thought_config_id")]
    thought_config_id: Option<String>,
    #[serde(alias = "thought_level")]
    thought_level: Option<String>,
    /// 显式重设接力计划：传入非空成员列表即清空旧接力计划并从第 0 回合重新开始；
    /// 未传时保留任务原计划。
    #[serde(default)]
    relay_agents: Option<Vec<crate::collab::CollabMember>>,
}

/// 契约版本校验：任务绑定了契约时，契约必须已审批锁定且版本一致，否则拒绝派发 / 合并
pub(crate) fn contract_check(root: &Path, t: &Task) -> Result<(), String> {
    let Some(cid) = t
        .contract_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Ok(());
    };
    let Some(c) = contract::get(root, cid) else {
        return Err(format!("任务绑定的契约不存在（{cid}），请重新对齐契约后再继续"));
    };
    if !contract::is_locked(&c) {
        return Err(format!(
            "契约《{}》尚未审批锁定，不能派发绑定任务",
            c.title
        ));
    }
    if t.contract_version != c.version {
        return Err(format!(
            "契约《{}》已升级到 v{}，本任务绑定 v{}，请重新对齐后再继续",
            c.title, c.version, t.contract_version
        ));
    }
    Ok(())
}

/// 派发任务：Git 仓库走「一任务一分支 + 独立 worktree」；非 Git 仓库退化为直接在工作区执行。
/// `resume_note = Some(note)` 表示用 `session/load` 在原会话里续聊（note 为可选的补充说明）。
/// `redispatch = true` 表示「带补充说明重新派发」：保留原任务书与上一次回复作为引用，开新会话。
#[allow(clippy::too_many_arguments)]
pub(crate) async fn task_dispatch_impl(
    host: &Host,
    root: String,
    id: String,
    ask_timeout: Option<u64>,
    resume_note: Option<Option<String>>,
    note: Option<String>,
    redispatch: bool,
    pre_reserved: bool,
    overrides: Option<TaskRunOverrides>,
    reuse: Option<String>,
    relay_step: bool,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    if !root_p.is_dir() {
        return Err(format!("项目目录不存在：{}", root_p.display()));
    }
    if CLOSING.load(Ordering::SeqCst) {
        return Err("应用正在关闭，无法派发任务".to_string());
    }
    let reuse_fresh = match reuse.as_deref() {
        None | Some("previous") => false,
        Some("fresh") => true,
        Some(other) => return Err(format!("非法复用范围：{other}（仅 previous / fresh）")),
    };
    let resume_requested = resume_note.is_some();
    let mut resume_note = resume_note;
    let mut note = note;
    let mut redispatch = redispatch;
    let mut t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
    let origin_status = t.status.clone();
    let origin_note = t.note.clone();
    // 接力计划与当前回合：中间回合只落回合检查点与上下文，不跑最终收尾。
    let mut relay_plan = t.relay_plan.clone();
    let relay_cursor = t.relay_index.unwrap_or(0);
    let mut relay_total = relay_plan.as_ref().map(|p| p.len()).unwrap_or(0);
    let mut relay_intermediate = is_relay_intermediate(relay_total, relay_cursor);
    if !pre_reserved && !relay_step && host.running().lock().unwrap().contains_key(&id) {
        return Err("任务正在执行中".to_string());
    }
    let original_agent = t.agent.clone();
    if let Some(ov) = overrides {
        if let Some(a) = ov.agent.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
            t.agent = a.to_string();
        }
        let agent_changed = t.agent.trim() != original_agent.trim();
        if agent_changed {
            // 旧平台的模型与思考强度配置不能沿用到新平台，未显式指定时回退平台默认
            t.model = None;
            t.thought_config_id = None;
            t.thought_level = None;
        }
        if let Some(m) = ov.model {
            let m = m.trim();
            t.model = if m.is_empty() { None } else { Some(m.to_string()) };
        }
        if let Some(level) = ov.thought_level {
            let level = level.trim();
            if level.is_empty() {
                t.thought_level = None;
                t.thought_config_id = None;
            } else {
                t.thought_level = Some(level.to_string());
                if let Some(cfg) = ov.thought_config_id {
                    let cfg = cfg.trim();
                    t.thought_config_id = if cfg.is_empty() { None } else { Some(cfg.to_string()) };
                } else if agent_changed {
                    t.thought_config_id = None;
                }
            }
        } else if let Some(cfg) = ov.thought_config_id {
            let cfg = cfg.trim();
            if t.thought_level.as_deref().map(str::trim).unwrap_or("").is_empty() || cfg.is_empty() {
                t.thought_config_id = None;
            } else {
                t.thought_config_id = Some(cfg.to_string());
            }
        }
        if let Some(members) = ov.relay_agents {
            if !members.is_empty() {
                let plan = crate::collab::validate_relay_plan(&members)?;
                t.relay_plan = Some(plan);
                t.relay_index = Some(0);
                relay_plan = t.relay_plan.clone();
                relay_total = relay_plan.as_ref().map(|p| p.len()).unwrap_or(0);
                relay_intermediate = false;
            }
        }
    }
    let agent_changed = t.agent.trim() != original_agent.trim();
    if resume_requested && agent_changed {
        // 旧 session 属于原平台，切换 Agent 平台后无法再 session/load：
        // 改为在任务原分支上开新会话，并把原任务说明、上一次回复与补充信息一并带入。
        if let Some(extra) = resume_note.take().and_then(|v| v) {
            note = Some(extra);
        }
        resume_note = None;
        redispatch = true;
    }
    let mut resume_mode = resume_note.is_some();
    // 文件回退过但 Agent 会话没法回退：继续会话改为开新会话并带上交接说明（安全回退）
    if resume_mode && checkpoint::is_session_desynced(&root_p, &id) {
        let ck = checkpoint::list(&root_p, &id);
        let extra = resume_note.take().flatten().unwrap_or_default().trim().to_string();
        if reuse_fresh {
            // 全新开始：不带交接说明，只保留用户补充
            note = match note.take().map(|n| n.trim().to_string()).filter(|n| !n.is_empty()) {
                Some(n) if !extra.is_empty() => Some(format!("{extra}\n{n}")),
                Some(n) => Some(n),
                None if !extra.is_empty() => Some(extra),
                None => None,
            };
        } else {
            let mut handoff = format!(
                "注意：此前已把任务文件回退到第 {} 回合结束时的状态。旧会话中包含被撤销回合的内容，不再沿用；请以当前工作区里的文件为准重新确认现状。",
                ck.reverted_turn
            );
            if !extra.is_empty() {
                handoff.push_str(&format!("\n用户补充说明：{extra}"));
            }
            note = Some(match note.take().map(|n| n.trim().to_string()).filter(|n| !n.is_empty()) {
                Some(n) => format!("{handoff}\n{n}"),
                None => handoff,
            });
        }
        resume_mode = false;
        redispatch = true;
    }
    // fresh：全新开始，不续用旧会话、不带旧上下文
    if reuse_fresh && resume_mode {
        resume_mode = false;
        resume_note = None;
        redispatch = true;
    }
    if !resume_mode && taskmeta::get(&root_p, &id).merge_state.is_some() {
        return Err("任务正在解决合并冲突，请先放弃解决冲突或使用「继续会话」让 Agent 继续".to_string());
    }
    if resume_requested {
        if !relay_step
            && !matches!(
                t.status.as_str(),
                "failed" | "terminated" | "review" | "completed" | "merged"
            )
        {
            return Err("只有失败、已终止、待审查、已完成或已合并的任务可以继续会话".to_string());
        }
        if resume_mode && !pre_reserved {
            if t.session_id
                .as_deref()
                .map(|s| s.trim().is_empty())
                .unwrap_or(true)
            {
                return Err("该任务没有可续聊的会话（缺少 session_id），请用「重新派发」".to_string());
            }
            let agent =
                AgentId::parse(&t.agent).ok_or_else(|| format!("任务未指定有效 Agent：{}", t.agent))?;
            if !agent.supports_session_resume() {
                return Err(format!(
                    "{} 不支持恢复历史会话，请改用「重新派发」",
                    agent.display()
                ));
            }
        }
    } else if t.status == "running" && !relay_step {
        return Err("任务正在执行中".to_string());
    }
    if redispatch
        && !relay_step
        && !matches!(
            t.status.as_str(),
            "failed" | "terminated" | "review" | "completed" | "merged"
        )
    {
        return Err(
            "只有失败、已终止、待审查、已完成或已合并的任务可以带补充说明重新派发".to_string(),
        );
    }
    let agent = AgentId::parse(&t.agent).ok_or_else(|| format!("任务未指定有效 Agent：{}", t.agent))?;
    ensure_agent_ready(&agent)?;
    workbuddy_guard(&agent, &root_p)?;

    // 询问分类：只读回答，不修改文件、不涉及板块、不建分支
    let inquiry = taskmeta::is_inquiry_category(&taskmeta::get(&root_p, &id).category);
    // 前置任务校验：引用的任务必须全部已合并或已完成，才允许派发（继续会话 / 切换平台继续不受限，便于处理遗留问题）
    if !inquiry && !resume_requested {
        let all = task::load_tasks(&root_p);
        if let Some(reason) = taskmeta::refs_block_reason(&all, &t) {
            return Err(reason);
        }
        contract_check(&root_p, &t)?;
    }

    // 板块 → 路径沙箱范围（支持多选；兼容旧任务的单个 sector 字段）
    let scan_root = root_p.clone();
    let info = tokio::task::spawn_blocking(move || scan_project(&scan_root))
        .await
        .map_err(|e| format!("扫描项目失败：{e}"))?;
    let mut chosen_ids: Vec<String> = Vec::new();
    let mut scope_dirs: Vec<String> = Vec::new();
    if !inquiry {
        let agent_mode = t.sector_mode == "agent";
        if agent_mode && !t.sector_approved {
            return Err("该任务由 Agent 决定板块：请先让 Agent 评估并审批后再开工".to_string());
        }
        chosen_ids = t.sectors.clone();
        if chosen_ids.is_empty() {
            if let Some(s) = &t.sector {
                if !s.trim().is_empty() {
                    chosen_ids.push(s.clone());
                }
            }
        }
        for sid in &chosen_ids {
            let sec = info
                .sectors
                .iter()
                .find(|s| s.id == *sid)
                .ok_or_else(|| format!("板块不存在：{sid}（请重新选择板块）"))?;
            for d in sec.scope_dirs() {
                if !scope_dirs.contains(&d) {
                    scope_dirs.push(d);
                }
            }
        }
    }
    // 冲突解决会话：把冲突文件所在目录临时追加进沙箱范围（取父目录，根目录文件用 "."）
    let merge_state = if resume_mode && !inquiry {
        taskmeta::get(&root_p, &id).merge_state
    } else {
        None
    };
    let in_resolve = merge_state.is_some();
    if let Some(ms) = &merge_state {
        for f in &ms.conflicts {
            let dir = match f.rsplit_once('/') {
                Some((d, _)) if !d.is_empty() => d.to_string(),
                _ => ".".to_string(),
            };
            if !scope_dirs.contains(&dir) {
                scope_dirs.push(dir);
            }
        }
    }
    // 任务此前经用户批准的额外修改范围：本次派发 / 继续会话一并生效
    if !inquiry {
        for extra in taskmeta::get(&root_p, &id).extra_scopes {
            if !extra.trim().is_empty() && !scope_dirs.iter().any(|x| x.eq_ignore_ascii_case(&extra)) {
                scope_dirs.push(extra);
            }
        }
    }
    t.sectors = chosen_ids.clone();
    t.sector = chosen_ids.first().cloned();
    if inquiry {
        t.sector_mode = "fixed".to_string();
    }

    // 任务分支与 worktree
    let git = is_git_repo(&root_p);
    let (branch, worktree, run_ws) = if inquiry {
        // 询问任务直接在主工作区只读执行：不建分支也不建 worktree
        (None, None, root_p.clone())
    } else if git {
        // 对比批次等入口会并发派发多个任务：建分支 / worktree 必须串行，
        // 否则两个 `git worktree add` 同时写同一仓库的 index / worktrees 元数据会随机失败，
        // 失败的那条候选会停在 draft 状态。锁只覆盖 Git 准备阶段，不阻塞后续会话并发执行。
        let _git_guard = MAIN_GIT_LOCK.lock().await;
        let wt_root = isolation_root(&root_p);
        let (b, wt) = ensure_task_worktree(&root_p, t.sector.as_deref(), &t.id, &wt_root)?;
        // 新 worktree 里没有 .project-os；策略文件从主工作区读取（相对路径一致）
        let _ = std::fs::copy(policy::policy_path(&root_p), policy::policy_path(&wt));
        (Some(b), Some(wt.clone()), wt)
    } else {
        (None, None, root_p.clone())
    };

    // 项目知识库：只注入通用约定 + 本任务所选板块的约定；正文写进 Agent 工作区
    // 询问任务只读：不写任何文件，直接引用主工作区里已有的知识库
    let kb_file = if inquiry {
        None
    } else {
        let mut sector_names: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
        for s in &info.sectors {
            sector_names.insert(s.id.clone(), s.name.clone());
        }
        let kb_scope: Option<&[String]> = if chosen_ids.is_empty() {
            None
        } else {
            Some(chosen_ids.as_slice())
        };
        knowledge::write_prompt_file_for(&root_p, &run_ws, kb_scope, &sector_names)
            .map_err(|e| format!("准备项目知识库失败：{e}"))?
    };
    let contract_file = if inquiry {
        None
    } else if let Some(cid) = t.contract_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        contract::write_prompt_file(&root_p, &run_ws, cid)
            .map_err(|e| format!("准备协作契约失败：{e}"))?
    } else {
        None
    };

    // 先占住执行槽位再落盘 running 状态：避免应用重启回收孤立任务时误伤刚派发的任务
    let cancel = session::CancelToken::with_scopes(scope_dirs.clone());
    let conn = session::ConnectionHandle::new();
    host.running()
        .lock()
        .unwrap()
        .insert(id.clone(), cancel.clone());
    host.connections()
        .lock()
        .unwrap()
        .insert(id.clone(), conn.clone());
    let _running_guard = RunningGuard::new(
        host.clone(),
        host.running(),
        host.connections(),
        id.clone(),
    );

    let prev_error = t.last_error.clone();
    t.status = "running".to_string();
    if !resume_mode {
        t.session_id = None;
    }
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
    t.note = if inquiry {
        Some("询问任务：只读回答，不修改文件、不涉及板块，不建任务分支".to_string())
    } else if git {
        None
    } else {
        Some("当前项目不是 Git 仓库：直接在工作区执行，不建任务分支".to_string())
    };
    t.last_error = None;
    t.knowledge_candidate = None;
    task::upsert_task(&root_p, &t)?;
    let started_ts = chrono::Utc::now().timestamp();
    taskmeta::update(&root_p, &id, |m| {
        m.started_at = started_ts;
        m.ended_at = 0;
        m.archived = false;
        m.archived_at = 0;
    })?;
    // 进入运行态：清掉待审批角标、点亮任务栏进度条并立即通知前端刷新
    host.notify(NoticeOp::ConfirmRemove, NoticeKind::Info, Some(&id), "", "");
    host.notify(NoticeOp::RunningAdd, NoticeKind::Info, Some(&id), "", "");
    emit_task_changed(host, &root_p, "task_running", Some(&id));

    // 组装任务书（同时产出上下文清单 manifest，与 prompt 同函数记录每段注入来源）；接力任务标记 mode=relay
    let manifest_mode = if t.relay_plan.is_some() { "relay" } else { "dispatch" };
    let mut manifest = crate::manifest::ManifestBuilder::new(manifest_mode);
    let brief_text = t.goal.trim().to_string();
    manifest.add(
        crate::manifest::TYPE_TASK_BRIEF,
        "任务书",
        "goal",
        &brief_text,
    );
    let mut prompt = brief_text.clone();
    if inquiry {
        prompt = format!(
            "这是一次只读的询问任务：只回答问题或给出建议，不要修改任何文件，也不要执行会改动文件的命令。\n\n{prompt}"
        );
    }
    if kb_file.is_some() || (inquiry && root_p.join(knowledge::PROMPT_FILE).exists()) {
        let instr = knowledge::prompt_instruction();
        prompt.push_str("\n\n");
        prompt.push_str(&instr);
        manifest.add(
            crate::manifest::TYPE_KNOWLEDGE_HIT,
            "知识库",
            knowledge::PROMPT_FILE,
            &instr,
        );
    }
    if contract_file.is_some() || (inquiry && root_p.join(contract::PROMPT_FILE).exists()) {
        let instr = contract::prompt_instruction();
        prompt.push_str("\n\n");
        prompt.push_str(&instr);
        manifest.add(
            crate::manifest::TYPE_CONTRACT_CLAUSE,
            "协作契约",
            contract::PROMPT_FILE,
            &instr,
        );
    }
    if let Some(clause) = t.contract_clause.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let line = format!(
            "本任务负责的契约条款：{clause}；其他条款由协作组内的其他任务负责，不要越权实现。"
        );
        prompt.push_str(&format!("\n{line}"));
        manifest.add(
            crate::manifest::TYPE_CONTRACT_CLAUSE,
            "契约条款",
            clause,
            &line,
        );
    }
    if !t.acceptance.is_empty() {
        prompt.push_str("\n\n验收标准：\n");
        for a in &t.acceptance {
            prompt.push_str(&format!("- [ ] {}\n", a.text));
        }
    }
    // 引用的旧任务：把标题/状态/目标/分支/备注/错误喂给 Agent，方便一并解决状态异常
    if !t.refs.is_empty() {
        let all = task::load_tasks(&root_p);
        let mut ctx = String::new();
        for rid in &t.refs {
            if let Some(r) = all.iter().find(|x| x.id == *rid) {
                ctx.push_str(&format!(
                    "- [{}] 「{}」 状态：{}\n",
                    r.id,
                    r.title,
                    task::status_label(&r.status)
                ));
                if !r.goal.trim().is_empty() {
                    ctx.push_str(&format!(
                        "  原任务说明：{}\n",
                        r.goal.trim().replace('\n', " ")
                    ));
                }
                if let Some(b) = &r.branch {
                    if !b.trim().is_empty() {
                        ctx.push_str(&format!("  分支：{}\n", b));
                    }
                }
                if let Some(n) = &r.note {
                    if !n.trim().is_empty() {
                        ctx.push_str(&format!("  备注：{}\n", n.replace('\n', " ")));
                    }
                }
                if let Some(e) = &r.last_error {
                    if !e.trim().is_empty() {
                        ctx.push_str(&format!("  上次错误：{}\n", e.replace('\n', " ")));
                    }
                }
                if !r.acceptance.is_empty() {
                    let acc: Vec<String> = r
                        .acceptance
                        .iter()
                        .map(|a| format!("[{}] {}", if a.done { "x" } else { " " }, a.text))
                        .collect();
                    ctx.push_str(&format!("  验收标准：{}\n", acc.join("；")));
                }
            }
        }
        if !ctx.is_empty() {
            let source = t.refs.join(",");
            manifest.add(crate::manifest::TYPE_REF_REPLY, "引用任务", &source, &ctx);
            if inquiry {
                prompt.push_str(&format!("\n关联任务背景（仅供参考）：\n{ctx}"));
            } else {
                prompt.push_str(&format!(
                    "\n关联任务背景（这些旧任务由本任务一并处理，本任务完成后它们会被一并标记为已完成；若存在分支冲突或状态异常请一并修复）：\n{}",
                    ctx
                ));
            }
        }
    }

    let mut prompt = if resume_mode {
        let extra = resume_note
            .clone()
            .flatten()
            .unwrap_or_default()
            .trim()
            .to_string();
        if !extra.is_empty() {
            extra
        } else if matches!(origin_status.as_str(), "completed" | "merged") {
            format!(
                "该任务此前已标记为「{}」，请沿用原会话的上下文继续处理。",
                task::status_label(&origin_status)
            )
        } else {
            let why = prev_error
                .clone()
                .filter(|e| !e.trim().is_empty())
                .unwrap_or_else(|| "上一次执行被中断".to_string());
            format!(
                "上一次执行没有正常完成（{why}）。请沿用原会话的上下文继续完成剩余工作，不要重复已经完成的修改。"
            )
        }
    } else {
        prompt
    };
    if !resume_mode && !reuse_fresh {
        let note_txt = note.clone().unwrap_or_default().trim().to_string();
        if redispatch || !note_txt.is_empty() {
            let prev_reply = t.last_reply.as_deref().unwrap_or("").trim().to_string();
            let block = prev_reply_block(&prev_reply, reuse_fresh);
            if !block.is_empty() {
                manifest.add(
                    crate::manifest::TYPE_PREV_REPLY,
                    "上轮回复",
                    &id,
                    &prev_reply,
                );
                prompt.push_str(&block);
            }
            if !note_txt.is_empty() {
                prompt.push_str("\n用户补充说明：\n");
                prompt.push_str(&note_txt);
                prompt.push('\n');
            } else if redispatch {
                prompt.push_str(
                    "\n请根据原任务说明与上一次回复，继续处理未完成、需要修正或需要补充的内容。\n",
                );
            }
        }
    }
    if !inquiry && !scope_dirs.is_empty() {
        // 首次派发与继续会话都带上当前允许范围与申请入口，AI 可随时调用工具申请额外修改范围
        let scope_note = scope_mcp::prompt_note(&scope_dirs);
        prompt.push_str("\n\n");
        prompt.push_str(&scope_note);
        manifest.add(
            crate::manifest::TYPE_MCP,
            "修改范围工具",
            &scope_dirs.join(","),
            &scope_note,
        );
    }

    let gate = host.gate();
    let key = format!("task:{}", id);
    let unattended = !inquiry && load_unattended(&root_p).iter().any(|x| x == &id);
    let dispatch_meta = taskmeta::get(&root_p, &id);
    let mem_default_preset = memory::load_memory(&root_p).default_permission_preset;
    let (preset_str, _preset_explicit) = taskmeta::resolve_preset(
        dispatch_meta.permission_preset.as_deref(),
        mem_default_preset.as_deref(),
        unattended,
    );
    let permission_preset =
        coloop_core::policy::PermissionPreset::parse(&preset_str).unwrap_or_default();
    let thought = match (
        t.thought_config_id.clone(),
        t.thought_level.clone(),
    ) {
        (Some(id), Some(v)) if !id.trim().is_empty() && !v.trim().is_empty() => Some((id, v)),
        _ => None,
    };
    let ask_secs = memory::resolve_ask_timeout(&root_p, ask_timeout);
    let resume_session = if resume_mode { t.session_id.clone() } else { None };
    let verify_scopes = scope_dirs.clone();
    let verify_model = run_model.clone();
    let verify_ws = worktree.clone().unwrap_or_else(|| root_p.clone());
    let run_kind = if resume_mode {
        "resume"
    } else if redispatch {
        "redispatch"
    } else {
        "dispatch"
    };
    manifest.set_mode(run_kind);
    let agent_id_s = agent.id().to_string();
    let run_model_log = run_model.clone().unwrap_or_default();
    let run_label = if resume_mode {
        let extra = resume_note.clone().flatten().unwrap_or_default();
        let s = taskmeta::goal_summary(extra.trim(), 80);
        if s.is_empty() {
            format!("继续会话 · {}", taskmeta::display_title(&t))
        } else {
            s
        }
    } else if redispatch {
        format!("重新派发 · {}", taskmeta::display_title(&t))
    } else {
        taskmeta::display_title(&t)
    };
    // 事件日志：回合开始
    let _ = journal::append(
        &root_p,
        &journal::NewEvent {
            task_id: id.clone(),
            kind: journal::EV_TURN_STARTED.into(),
            payload: serde_json::json!({
                "kind": run_kind, "agent": agent_id_s, "model": run_model_log, "label": run_label
            }),
            outbox: vec![],
        },
    );
    // 上下文清单：与 prompt 同函数产出，落 dispatch_context 事件供详情页回溯
    let manifest_value = serde_json::to_value(manifest.build(&id))
        .unwrap_or(serde_json::Value::Null);
    let _ = journal::append(
        &root_p,
        &journal::NewEvent {
            task_id: id.clone(),
            kind: journal::EV_DISPATCH_CONTEXT.into(),
            payload: manifest_value,
            outbox: vec![],
        },
    );
    let outcome = dispatch_to_agent(
        host.clone(),
        gate,
        key,
        unattended,
        permission_preset,
        agent.clone(),
        run_ws,
        &root_p,
        prompt,
        run_model,
        thought,
        scope_dirs,
        ask_secs,
        Some(id.clone()),
        resume_session,
        Some(cancel),
        Some(conn),
        inquiry,
    )
    .await;
    // 里程碑 1：模型回合结束（此时尚未提交改动 / 判定状态；先记结果快照，崩溃后据此判断跑到哪）
    let turn_ended_ts = chrono::Utc::now().timestamp();
    let reply_preview: String = outcome.assistant_text.trim().chars().take(500).collect();
    let _ = journal::append(
        &root_p,
        &journal::NewEvent {
            task_id: id.clone(),
            kind: journal::EV_TURN_ENDED.into(),
            payload: serde_json::json!({
                "kind": run_kind, "agent": agent_id_s, "model": run_model_log, "label": run_label,
                "stop_reason": outcome.stop_reason, "error": outcome.error,
                "session_id": outcome.session_id, "reply_preview": reply_preview, "at": turn_ended_ts
            }),
            outbox: vec![],
        },
    );
    if !resume_mode && !outcome.session_id.trim().is_empty() {
        // 新会话已建立：文件与会话的失配就此对齐
        let _ = checkpoint::mark_session_synced(&root_p, &id);
        let _ = taskmeta::update(&root_p, &id, |m| {
            m.session_desynced = false;
            m.reverted_turn = 0;
        });
    }
    // 执行槽位由 _running_guard 在返回时统一移除

    // 冲突解决会话的硬校验：未解决 / 未提交都不能按正常收尾处理
    let mut resolve_error: Option<String> = None;
    if in_resolve {
        if let (Some(_), Some(wt)) = (&branch, &worktree) {
            let un = unmerged_paths(wt);
            if !un.is_empty() || has_unmerged_conflicts(wt) {
                resolve_error = Some(if un.is_empty() {
                    "仍有未解决冲突，请先解决冲突并提交".to_string()
                } else {
                    format!("仍有未解决冲突：{}", un.join("、"))
                });
            } else if merge_head_exists(wt) {
                // Agent 改了但没提交：补一个合并提交
                match finalize_worktree_merge(wt) {
                    Ok(_) => {
                        let _ = taskmeta::update(&root_p, &id, |m| m.merge_state = None);
                    }
                    Err(e) => {
                        resolve_error = Some(format!("生成合并提交失败：{e}"));
                    }
                }
            } else {
                let _ = taskmeta::update(&root_p, &id, |m| m.merge_state = None);
            }
        }
    }

    // 收尾：提交改动、判定状态；知识候选留在任务里（由任务页确认或忽略），不直接写入知识库
    let mut note_parts: Vec<String> = Vec::new();
    let mut changed_files: Vec<String> = Vec::new();
    if inquiry {
        note_parts.push("询问任务：只读回答，不修改文件、不涉及板块".to_string());
    }
    if !git && !inquiry {
        note_parts.push("非 Git 仓库：未建任务分支".to_string());
    }
    let mut committed_ok = false;
    if resolve_error.is_none() && !inquiry {
        if let (Some(b), Some(wt)) = (&branch, &worktree) {
            match commit_task_worktree(&root_p, wt, b, &format!("task({}): {}", t.id, t.title)) {
                Ok(CommitOutcome {
                    note, files, ..
                }) => {
                    committed_ok = true;
                    changed_files = files;
                    note_parts.push(note);
                    if let Some(w) = &t.worktree {
                        note_parts.push(format!("worktree {}", w));
                    }
                }
                Err(e) => note_parts.push(format!("提交改动失败：{e}")),
            }
        }
    }

    // 回合检查点：worktree 快照写进隐藏 git ref（refs/coloop/checkpoints/<id>/<turn>），不新增分支提交
    if resolve_error.is_none() && !inquiry {
        if let Some(wt) = worktree.as_ref() {
            match checkpoint::capture(&checkpoint::CaptureInput {
                root: &root_p,
                worktree: wt,
                task_id: &id,
                kind: run_kind,
                label: &run_label,
                session_id: outcome.session_id.trim(),
                agent: &agent_id_s,
                model: Some(&run_model_log),
                stop_reason: &outcome.stop_reason,
            }) {
                Ok(cp) => {
                    let _ = journal::append(
                        &root_p,
                        &journal::NewEvent {
                            task_id: id.clone(),
                            kind: journal::EV_CHECKPOINT_CAPTURED.into(),
                            payload: serde_json::json!({
                                "turn": cp.turn, "files": cp.files.len(), "added": cp.added,
                                "deleted": cp.deleted, "commit": cp.commit
                            }),
                            outbox: vec![],
                        },
                    );
                }
                Err(_) => {}
            }
        }
    }

    let next_status = if outcome.error.is_some() || resolve_error.is_some() {
        "failed"
    } else if outcome.stop_reason.starts_with("Cancelled") {
        note_parts.push("已取消执行".to_string());
        "terminated"
    } else {
        "review"
    };

    // 执行阶段结束：先把最终状态、回复与错误落盘，立即结束运行态并通知，
    // 后续的主分支同步 / AI 验收 / 知识库收尾不再阻塞状态更新与系统通知
    let candidate = if next_status == "review" && !inquiry {
        Some(task::make_knowledge_candidate(&t.title, &t.goal))
    } else {
        None
    };
    let reply = outcome.assistant_text.trim().to_string();
    let outcome_error = resolve_error.clone().or_else(|| outcome.error.clone());
    let outcome_session = outcome.session_id.clone();
    let mut saved = task::update_task(&root_p, &id, |cur| {
        // 续聊载入失败等情况下没有拿到新会话 id，保留原来的 session_id
        if !outcome_session.trim().is_empty() {
            cur.session_id = Some(outcome_session);
        }
        // 执行期间若已被人工标记完成，结束时保留「已完成」状态，不被自动判定覆盖
        if cur.status != "completed" {
            cur.status = next_status.to_string();
        }
        let manual_note = if cur.status == "completed"
            && cur
                .note
                .as_deref()
                .map(|n| n.contains("手动"))
                .unwrap_or(false)
        {
            cur.note.clone()
        } else {
            None
        };
        let mut parts = note_parts.clone();
        // 已完成 / 已合并任务继续会话：保留原备注，新收尾说明追加在后面
        if matches!(origin_status.as_str(), "completed" | "merged") {
            if let Some(old) = origin_note.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if !parts.iter().any(|p| p.contains(old)) {
                    parts.insert(0, old.to_string());
                }
            }
        }
        if let Some(n) = manual_note {
            if !parts.iter().any(|p| p == &n) {
                parts.push(n);
            }
        }
        cur.note = if parts.is_empty() {
            None
        } else {
            Some(parts.join("；"))
        };
        // 最终回复与改动文件：卡片弹窗直接读这两项；失败 / 终止且无新回复时保留上一次 last_reply，不清空上下文
        cur.last_reply = if reply.is_empty() {
            cur.last_reply.clone()
        } else {
            Some(reply.clone())
        };
        cur.last_error = outcome_error;
        if let Some(c) = &candidate {
            cur.knowledge_candidate = Some(c.clone());
        }
        if !changed_files.is_empty() {
            cur.changed_files = changed_files.clone();
        }
    })?
    .ok_or_else(|| format!("任务不存在或已被删除：{id}"))?;
    let ended_ts = chrono::Utc::now().timestamp();
    let prev_reply = t.last_reply.as_deref().map(str::trim).unwrap_or("").to_string();
    let prev_reply_ts = t.updated_at;
    let prev_status = origin_status.clone();
    let _ = taskmeta::update(&root_p, &id, |m| {
        if !reply.is_empty() {
            let last_kept = m
                .replies
                .last()
                .map(|r| r.text.trim() == prev_reply)
                .unwrap_or(false);
            if !prev_reply.is_empty() && !last_kept {
                let ts = if m.ended_at > 0 { m.ended_at } else { prev_reply_ts };
                m.replies.push(taskmeta::ReplyEntry {
                    text: prev_reply.clone(),
                    ts,
                    status: prev_status.clone(),
                });
            }
            m.replies.push(taskmeta::ReplyEntry {
                text: reply.clone(),
                ts: ended_ts,
                status: next_status.to_string(),
            });
        }
        m.ended_at = ended_ts;
    });
    host.notify(NoticeOp::RunningRemove, NoticeKind::Info, Some(&id), "", "");
    emit_task_changed(host, &root_p, "task_finished", Some(&id));
    let saved_for_notify = task::get_task(&root_p, &id).unwrap_or_else(|| saved.clone());
    notify_status(host, &root_p, &saved_for_notify);

    // 接力中间回合：只落回合检查点、回复与会话上下文，不执行最终收尾 outbox /
    // finalized 事件 / 主分支同步 / AI 验收 / 引用级联 / worktree 清理与结算汇总；
    // 任务保持 running，由后台接力驱动进入下一回合。只有最后一个回合结束才走完整收尾。
    if relay_intermediate && next_status == "review" && !inquiry {
        let _ = task::update_task(&root_p, &id, |cur| {
            cur.status = "running".to_string();
        });
        let mid = task::get_task(&root_p, &id).unwrap_or_else(|| saved.clone());
        let _ = taskmeta::update(&root_p, &id, |m| m.ended_at = 0);
        host.notify(NoticeOp::RunningAdd, NoticeKind::Info, Some(&id), "", "");
        emit_task_changed(host, &root_p, "task_running", Some(&id));
        return Ok(serde_json::json!({
            "task": taskmeta::enrich_task(&root_p, &mid),
            "outcome": outcome,
            "relay": { "intermediate": true, "cursor": relay_cursor, "steps": relay_total }
        }));
    }

    // 里程碑 2：状态已落盘、通知已发出；后续副作用以 outbox 形式与 finalized 事件同事务入队
    let latest_after = task::get_task(&root_p, &id).unwrap_or_else(|| saved.clone());
    let verify_job = next_status == "review" && !inquiry && !latest_after.acceptance.is_empty();
    let mut outbox_jobs: Vec<journal::NewOutbox> = Vec::new();
    if next_status == "review" && committed_ok && branch.is_some() && worktree.is_some() {
        outbox_jobs.push(journal::NewOutbox {
            kind: "sync_main".into(),
            payload: serde_json::json!({ "branch": branch }),
        });
    }
    if verify_job {
        outbox_jobs.push(journal::NewOutbox {
            kind: "verify_acceptance".into(),
            payload: serde_json::json!({}),
        });
    }
    if !inquiry && task::is_done_status(&saved.status) {
        outbox_jobs.push(journal::NewOutbox {
            kind: "cascade_refs".into(),
            payload: serde_json::json!({}),
        });
    }
    if !inquiry && matches!(saved.status.as_str(), "failed" | "terminated" | "completed") {
        outbox_jobs.push(journal::NewOutbox {
            kind: "cleanup_worktree".into(),
            payload: serde_json::json!({}),
        });
    }
    let finalized_event_id = journal::append(
        &root_p,
        &journal::NewEvent {
            task_id: id.clone(),
            kind: journal::EV_FINALIZED.into(),
            payload: serde_json::json!({
                "kind": run_kind, "status": next_status, "saved_status": saved.status,
                "reply_len": reply.chars().count(), "error": saved.last_error,
                "changed_files": changed_files, "committed": committed_ok,
                "turn_ended_at": turn_ended_ts, "finalized_at": chrono::Utc::now().timestamp()
            }),
            outbox: outbox_jobs,
        },
    )
    .unwrap_or(0);
    let pending_jobs: Vec<journal::OutboxItem> = journal::list_outbox(&root_p, &id)
        .unwrap_or_default()
        .into_iter()
        .filter(|o| o.event_id == finalized_event_id && o.status == "pending")
        .collect();
    let mark_job = |kind: &str, ok: bool, msg: &str| {
        if let Some(j) = pending_jobs.iter().find(|o| o.kind == kind) {
            if !ok && journal::is_unclear_failure(kind, msg) {
                // 外部副作用结果不明：标 uncertain，绝不自动重试
                let _ = journal::mark_outbox_uncertain(&root_p, j.id, msg);
            } else {
                let _ = journal::finish_outbox(&root_p, j.id, ok, msg);
            }
        }
    };
    // ---- 以下为耗时的收尾增强：不再影响任务状态与通知的及时性 ----
    let mut extra_note_parts: Vec<String> = Vec::new();

    // 提交后自动并入最新主分支并刷新预检（冲突则记录 merge_state 等 Agent 解决）
    if next_status == "review" && committed_ok {
        if let (Some(b), Some(wt)) = (&branch, &worktree) {
            let sync_res = {
                let _git_guard = MAIN_GIT_LOCK.lock().await;
                let root_s = root_p.clone();
                let b_s = b.clone();
                let wt_s = wt.clone();
                let t_s = t.clone();
                tokio::task::spawn_blocking(move || {
                    gitmaint::sync_task_branch_with_main(&root_s, &t_s, &b_s, &wt_s)
                })
                .await
            };
            match sync_res {
                Ok(sync) if !sync.note.is_empty() => {
                    mark_job("sync_main", true, &sync.note);
                    extra_note_parts.push(sync.note);
                }
                Err(e) => {
                    let msg = format!("自动同步主分支失败：{e}");
                    mark_job("sync_main", false, &msg);
                    extra_note_parts.push(msg);
                }
                _ => mark_job("sync_main", true, "无需同步"),
            }
        }
    }

    // 验收标准逐条核验：任务进入待审查后，让 AI 只读检查实际改动并自行打勾（含手工填写的验收标准）
    let mut verified_acceptance: Option<Vec<task::AcceptanceItem>> = None;
    let mut acceptance_note: Option<String> = None;
    if next_status == "review" && !inquiry {
        let latest = task::get_task(&root_p, &id).unwrap_or_else(|| t.clone());
        if !latest.acceptance.is_empty() {
            let reply_for_verify = outcome.assistant_text.trim().to_string();
            match verify_acceptance_with_ai(
                &root_p,
                agent.clone(),
                &verify_ws,
                verify_scopes,
                verify_model,
                &latest,
                &changed_files,
                &reply_for_verify,
            )
            .await
            {
                Ok(items) => {
                    let total = items.len();
                    let passed = items.iter().filter(|a| a.done).count();
                    let failed: Vec<String> = items
                        .iter()
                        .filter(|a| !a.done)
                        .map(|a| a.text.clone())
                        .collect();
                    acceptance_note = Some(if failed.is_empty() {
                        format!("AI 已逐条验证验收标准：{passed}/{total} 条通过并打勾")
                    } else {
                        format!(
                            "AI 已逐条验证验收标准：{passed}/{total} 条通过；未通过：{}",
                            failed.join("、")
                        )
                    });
                    verified_acceptance = Some(items);
                    mark_job(
                        "verify_acceptance",
                        true,
                        acceptance_note.as_deref().unwrap_or("AI 验收验证完成"),
                    );
                }
                Err(e) => {
                    let msg = format!("AI 验收验证未完成：{e}");
                    mark_job("verify_acceptance", false, &msg);
                    acceptance_note = Some(msg);
                }
            }
        }
    }

    // 验收结果回写：只补充验收勾选与收尾说明，不改状态，也不再发系统通知
    if let Some(n) = &acceptance_note {
        if !extra_note_parts.iter().any(|p| p == n) {
            extra_note_parts.push(n.clone());
        }
    }
    if !extra_note_parts.is_empty() || verified_acceptance.is_some() {
        if let Ok(Some(updated)) = task::update_task(&root_p, &id, |cur| {
            let mut joined = cur.note.clone().unwrap_or_default();
            for p in &extra_note_parts {
                if !joined.contains(p.as_str()) {
                    if !joined.is_empty() {
                        joined.push('；');
                    }
                    joined.push_str(p);
                }
            }
            cur.note = if joined.is_empty() {
                None
            } else {
                Some(joined)
            };
            if let Some(items) = &verified_acceptance {
                cur.acceptance = items.clone();
            }
        }) {
            saved = updated;
        }
    }
    let saved = task::get_task(&root_p, &id).unwrap_or(saved);
    emit_task_changed(host, &root_p, "task_settled", Some(&id));
    // 板块大改：改动文件数 ≥ 5 或占板块文件数 30% 以上，旧约定标为待复核
    if !changed_files.is_empty() {
        let mut big: Vec<String> = vec![];
        for s in &info.sectors {
            let scopes = s.scope_dirs();
            let hits = changed_files
                .iter()
                .filter(|f| {
                    let f = f.replace('\\', "/");
                    scopes.iter().any(|d| {
                        if d == "." {
                            !f.contains('/')
                        } else {
                            f == *d || f.starts_with(&format!("{d}/"))
                        }
                    })
                })
                .count() as u64;
            if hits >= 5 || (hits > 0 && s.files > 0 && hits * 10 >= s.files * 3) {
                big.push(s.id.clone());
            }
        }
        if !big.is_empty() {
            let note = format!(
                "所属板块近期大改（任务 {} 改了 {} 个文件），请复核是否仍适用",
                id,
                changed_files.len()
            );
            let _ = knowledge::mark_sector_for_review(&root_p, &big, &note);
        }
    }
    // 如果任务在执行期间被手动标记完成，结束后补做引用级联（询问任务只读，不改动其它任务）
    if !inquiry && task::is_done_status(&saved.status) {
        match task::cascade_referenced(&root_p, &id) {
            Ok(cascaded) => {
                for c in &cascaded {
                    clear_unattended(&root_p, &c.id);
                }
                notify_cascaded(host, &root_p, &cascaded);
                if !cascaded.is_empty() {
                    emit_task_changed(host, &root_p, "task_cascade", Some(&id));
                }
                mark_job("cascade_refs", true, &format!("级联 {} 个引用任务", cascaded.len()));
            }
            Err(e) => mark_job("cascade_refs", false, &format!("级联引用任务失败：{e}")),
        }
    }
    // 终态任务顺手清理 worktree（改动先落到任务分支，分支保留；冲突解决中跳过）
    if !inquiry && matches!(saved.status.as_str(), "failed" | "terminated" | "completed") {
        match gitmaint::cleanup_terminal_task_worktree(&root_p, &saved) {
            Some(note) => mark_job("cleanup_worktree", true, &note),
            None => mark_job("cleanup_worktree", true, "已检查终态 worktree"),
        }
        // worktree 清理：结束其关联的内嵌终端
        commands::review::kill_task(&root_p.to_string_lossy().to_string(), &saved.id);
    }
    // 兜底：仍未回写结果的 outbox 项标为未执行，避免永远停在 pending
    for j in journal::list_outbox(&root_p, &id)
        .unwrap_or_default()
        .into_iter()
        .filter(|o| o.event_id == finalized_event_id && o.status == "pending")
    {
        let _ = journal::finish_outbox(&root_p, j.id, false, "收尾步骤未执行（条件已变化）");
    }
    let saved = task::get_task(&root_p, &id).unwrap_or(saved);

    Ok(serde_json::json!({
        "task": taskmeta::enrich_task(&root_p, &saved),
        "outcome": outcome,
    }))
}

/// 接力计划：当前步是否应续用既有会话（同 Agent 且有可续用会话、未失切）。
/// 跨 Agent 或会话不属于当前 Agent 时返回 false（开新会话 + 交接 prompt）。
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
    if let Some(members) = relay_agents {
        if !members.is_empty() {
            let plan = crate::collab::validate_relay_plan(&members)?;
            task::update_task(&root_p, &id, |cur| {
                cur.relay_plan = Some(plan);
                cur.relay_index = Some(0);
            })?;
        }
    }
    let out = task_dispatch_impl(host, root, id.clone(), ask_timeout, None, note, false, false, None, None, false).await?;
    maybe_start_relay_continuation(host, &root_p, &id, ask_timeout);
    Ok(out)
}

/// 首回合结束后，若接力计划还有剩余回合且本回合正常完成，后台顺序驱动后续回合。
fn maybe_start_relay_continuation(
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
        let agent = AgentId::parse(&next.agent).ok_or_else(|| format!("未知 Agent：{}", next.agent))?;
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

/// 继续会话：用 session/load 在原会话里续聊（失败 / 终止 / 待审查 / 已完成 / 已合并任务可用，可带补充说明）
/// 可同时覆盖 Agent 平台、模型与思考强度；切换平台时自动改为新会话并带入原任务上下文。
/// `reuse`：`previous`（默认，复用上轮上下文）| `fresh`（全新开始，不带旧回复 / 交接 / 旧分支上下文）。
pub(crate) async fn task_resume(
    host: &Host,
    root: String,
    id: String,
    ask_timeout: Option<u64>,
    note: Option<String>,
    overrides: Option<TaskRunOverrides>,
    reuse: Option<String>,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let out = task_dispatch_impl(
        host,
        root,
        id.clone(),
        ask_timeout,
        Some(note),
        None,
        false,
        false,
        overrides,
        reuse,
        false,
    )
    .await?;
    maybe_start_relay_continuation(host, &root_p, &id, ask_timeout);
    Ok(out)
}

/// 带补充说明重新派发：不支持 session/load 或缺少 session_id 的 Agent 降级路径。
/// 保留原任务书与上一次回复作为引用，带上用户补充说明开新会话；询问类只读任务同样适用并保持只读。
/// 同样支持覆盖 Agent 平台、模型与思考强度。
/// `reuse`：`previous`（默认）| `fresh`（全新开始，不带旧回复 / 交接 / 旧分支上下文）。
pub(crate) async fn task_redispatch(
    host: &Host,
    root: String,
    id: String,
    ask_timeout: Option<u64>,
    note: Option<String>,
    overrides: Option<TaskRunOverrides>,
    reuse: Option<String>,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let out = task_dispatch_impl(
        host,
        root,
        id.clone(),
        ask_timeout,
        None,
        Some(note.unwrap_or_default()),
        true,
        false,
        overrides,
        reuse,
        false,
    )
    .await?;
    maybe_start_relay_continuation(host, &root_p, &id, ask_timeout);
    Ok(out)
}

/// 手动标记任务完成：系统未识别到 Agent 完成时由人工兜底收尾，并级联完成引用的旧任务
pub(crate) async fn task_mark_complete(
    host: &Host,
    root: String,
    id: String,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let emit_root = root_p.clone();
    let tid = id.clone();
    let host_bg = host.clone();
    let enriched =
        tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
            let cur = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
            if cur.status == "running" {
                return Err("任务正在执行中，请先取消执行或等待结束再标记完成".to_string());
            }
            if task::is_done_status(&cur.status) {
                return Err(format!(
                    "任务已是「{}」，无需重复标记完成",
                    task::status_label(&cur.status)
                ));
            }
            let (saved, cascaded) = task::complete_task(&root_p, &id, Some("已手动标记完成"))?;
            clear_unattended(&root_p, &saved.id);
            for c in &cascaded {
                clear_unattended(&root_p, &c.id);
            }
            let _ = gitmaint::cleanup_terminal_task_worktree(&root_p, &saved);
            commands::review::kill_task(&root_p.to_string_lossy().to_string(), &saved.id);
            if !cascaded.is_empty() {
                notify_cascaded(&host_bg, &root_p, &cascaded);
            }
            let saved = task::get_task(&root_p, &saved.id).unwrap_or(saved);
            Ok(taskmeta::enrich_task(&root_p, &saved))
        })
        .await
        .map_err(|e| format!("标记完成失败：{e}"))??;
    host.notify(NoticeOp::ConfirmRemove, NoticeKind::Info, Some(&tid), "", "");
    emit_task_changed(host, &emit_root, "task_completed", Some(&tid));
    Ok(enriched)
}

/// 重放单个收尾 outbox 步骤（仅安全可重试集合内的 failed 步骤）。
async fn replay_outbox(root: &Path, task: &Task, job: &journal::OutboxItem) -> Result<String, String> {
    match job.kind.as_str() {
        "sync_main" => {
            let branch = task
                .branch
                .as_deref()
                .ok_or_else(|| "缺少任务分支，无法同步主分支".to_string())?;
            let wt = task
                .worktree
                .as_deref()
                .map(PathBuf::from)
                .ok_or_else(|| "缺少任务 worktree，无法同步主分支".to_string())?;
            let sync = gitmaint::sync_task_branch_with_main(root, task, branch, &wt);
            Ok(sync.note)
        }
        "verify_acceptance" => {
            let agent = AgentId::parse(&task.agent)
                .ok_or_else(|| format!("任务未指定有效 Agent：{}", task.agent))?;
            let ws = task
                .worktree
                .as_deref()
                .map(PathBuf::from)
                .unwrap_or_else(|| root.to_path_buf());
            let items = verify_acceptance_with_ai(
                root,
                agent,
                &ws,
                task.sectors.clone(),
                task.model.clone(),
                task,
                &task.changed_files,
                task.last_reply.as_deref().unwrap_or(""),
            )
            .await?;
            let total = items.len();
            let passed = items.iter().filter(|a| a.done).count();
            task::update_task(root, &task.id, |cur| cur.acceptance = items.clone())?;
            Ok(format!("AI 已逐条验证验收标准：{passed}/{total} 条通过并打勾"))
        }
        "cascade_refs" => {
            let cascaded = task::cascade_referenced(root, &task.id)?;
            Ok(format!("级联 {} 个引用任务", cascaded.len()))
        }
        "cleanup_worktree" => Ok(gitmaint::cleanup_terminal_task_worktree(root, task)
            .unwrap_or_else(|| "已检查终态 worktree".to_string())),
        other => Err(format!("步骤 {other} 不在安全可重试集合内")),
    }
}

/// 重试安全集合内的 failed 收尾步骤；uncertain / interrupted 步骤绝不自动重试。
pub(crate) async fn task_outbox_retry(
    _host: &Host,
    root: String,
    id: String,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let Some(task) = task::get_task(&root_p, &id) else {
        return Err(format!("任务不存在：{id}"));
    };
    if task.status == "running" {
        return Err("任务正在执行中".to_string());
    }
    let jobs: Vec<journal::OutboxItem> = journal::list_outbox(&root_p, &id)
        .unwrap_or_default()
        .into_iter()
        .filter(|o| o.status == "failed" && journal::is_retryable_kind(&o.kind))
        .collect();
    let mut retried: Vec<String> = Vec::new();
    for job in jobs {
        let outcome = replay_outbox(&root_p, &task, &job).await;
        let ok = outcome.is_ok();
        let msg = outcome.unwrap_or_else(|e| e);
        let _ = journal::finish_outbox(&root_p, job.id, ok, &msg);
        retried.push(job.kind.clone());
    }
    let saved = task::get_task(&root_p, &id).unwrap_or(task);
    let settlement = crate::settlement::derive(&root_p, &saved)
        .map(|s| serde_json::to_value(s).unwrap_or(serde_json::Value::Null))
        .unwrap_or(serde_json::Value::Null);
    Ok(serde_json::json!({ "retried": retried, "settlement": settlement }))
}

/// 人工确认外部副作用结果已生效：写 result_confirmed 事件，结算状态覆盖为 complete。
pub(crate) async fn task_result_confirm(
    _host: &Host,
    root: String,
    id: String,
    note: Option<String>,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let _ = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
    let note = note.unwrap_or_default().trim().to_string();
    journal::append(
        &root_p,
        &journal::NewEvent {
            task_id: id.clone(),
            kind: journal::EV_RESULT_CONFIRMED.into(),
            payload: serde_json::json!({ "note": note }),
            outbox: vec![],
        },
    )?;
    let saved = task::get_task(&root_p, &id).unwrap();
    let settlement = crate::settlement::derive(&root_p, &saved)
        .map(|s| serde_json::to_value(s).unwrap_or(serde_json::Value::Null))
        .unwrap_or(serde_json::Value::Null);
    Ok(serde_json::json!({ "settlement": settlement }))
}

/// 读取任务最近一条上下文清单（manifest）；没有则返回 null。
pub(crate) async fn task_context_manifest(
    root: String,
    id: String,
) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    let _ = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
    Ok(crate::manifest::last_manifest(&root_p, &id).unwrap_or(serde_json::Value::Null))
}

/// 组装「上轮回复引用」prompt 片段。`reuse_fresh` 为 true 时不带上轮回复（返回空串）；
/// 旧回复仍保留在任务历史与 journal 中，只是不进入本次 prompt。
pub(crate) fn prev_reply_block(prev_reply: &str, reuse_fresh: bool) -> String {
    if reuse_fresh {
        return String::new();
    }
    let prev_reply = prev_reply.trim();
    if prev_reply.is_empty() {
        return String::new();
    }
    let excerpt: String = prev_reply.chars().take(4000).collect();
    let mut block = String::from(
        "\n\n此前已有一轮执行。上一次的回复如下（仅作背景引用，请在此基础上继续处理，不要简单重复）：\n",
    );
    block.push_str(&excerpt);
    if prev_reply.chars().count() > 4000 {
        block.push_str("\n…（以上引用已截断）");
    }
    block.push('\n');
    block
}

/// 合并备注：保留已有备注，追加新说明（已包含时不重复追加）
pub(crate) fn append_note_text(existing: Option<&str>, addition: &str) -> String {
    let addition = addition.trim();
    let old = existing.map(str::trim).filter(|s| !s.is_empty());
    match old {
        Some(old) if addition.is_empty() || old.contains(addition) => old.to_string(),
        Some(old) => format!("{old}；{addition}"),
        None => addition.to_string(),
    }
}

/// 提交任务相关改动：任务分支 worktree 里的改动 + 主工作区的项目状态文件（.project-os）
pub(crate) async fn task_commit(
    host: &Host,
    root: String,
    id: String,
) -> Result<serde_json::Value, String> {
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    let emit_root = clean_dir(&root);
    let emit_id = id.clone();
    let out = tokio::task::spawn_blocking(move || {
        let root_p = clean_dir(&root);
        let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        if t.status == "running" {
            return Err("任务执行中，等执行结束再提交".to_string());
        }
        if !is_git_repo(&root_p) {
            return Err("当前项目不是 Git 仓库，无法提交".to_string());
        }
        let mut files: Vec<String> = Vec::new();
        let mut parts: Vec<String> = Vec::new();

        // 1) 任务分支 worktree：把 Agent 改动落到任务分支
        let mut branch_wt: Option<(String, PathBuf)> = None;
        if let (Some(branch), Some(wt)) = (t.branch.clone(), t.worktree.clone()) {
            if Path::new(&wt).is_dir() {
                let c = commit_task_worktree(
                    &root_p,
                    Path::new(&wt),
                    &branch,
                    &format!("task({}): {}", t.id, t.title),
                )?;
                files.extend(c.files.clone());
                parts.push(c.note);
                branch_wt = Some((branch, PathBuf::from(wt)));
            }
        }

        // 2) 主工作区：只提交项目配置文件（运行态文件已忽略，不再产生自动提交）
        let dirty = dirty_paths(&root_p);
        let state_files: Vec<String> = dirty
            .iter()
            .filter(|p| p.starts_with(".project-os/") && !gitmaint::is_runtime_state_path(p))
            .cloned()
            .collect();
        if !state_files.is_empty() {
            let done = commit_paths(
                &root_p,
                &state_files,
                &format!("chore(coloop): 保存项目配置（{}）", t.id),
            )?;
            parts.push(format!("已提交 {} 个项目配置文件", done.len()));
        }

        // 3) 提交后自动并入最新主分支并刷新预检（冲突解决中不自动改分支）
        if let Some((branch, wt)) = &branch_wt {
            if taskmeta::get(&root_p, &id).merge_state.is_none() {
                let out = gitmaint::sync_task_branch_with_main(&root_p, &t, branch, wt);
                if !out.note.is_empty() {
                    parts.push(out.note);
                }
            }
        }

        files.sort();
        files.dedup();
        let left = dirty_paths(&root_p);
        if !left.is_empty() {
            parts.push(format!(
                "主工作区仍有 {} 个未提交改动（{}）",
                left.len(),
                left.iter().take(3).cloned().collect::<Vec<_>>().join("、")
            ));
        }
        if parts.is_empty() {
            parts.push("没有需要提交的改动".to_string());
        }

        if files.is_empty() {
            files = t.changed_files.clone();
        }
        let note = parts.join("；");
        let saved = task::update_task(&root_p, &id, |cur| {
            if !files.is_empty() {
                cur.changed_files = files.clone();
            }
            cur.note = Some(append_note_text(cur.note.as_deref(), &note));
        })?
        .unwrap_or(t);
        Ok(serde_json::json!({
            "task": taskmeta::enrich_task(&root_p, &saved),
            "files": files,
            "note": note,
        }))
    })
    .await
    .map_err(|e| format!("提交失败：{e}"))??;
    emit_task_changed(host, &emit_root, "task_committed", Some(&emit_id));
    Ok(out)
}

#[derive(Debug, Clone, serde::Deserialize, Default)]
pub(crate) struct MergeOpt {
    /// "commit" | "stash" | "abort"（默认 abort）
    #[serde(default)]
    pub(crate) dirty_action: Option<String>,
    #[serde(default)]
    pub(crate) commit_message: Option<String>,
    /// 未配置测试门禁时，用户已在警告弹窗确认“仍然合并”
    #[serde(default)]
    pub(crate) allow_unconfigured_gate: bool,
}

/// 主工作区脏改动与分支改动重叠时的结构化阻断信息
#[derive(Debug, Clone, Serialize, serde::Deserialize, Default)]
pub(crate) struct DirtyBlock {
    overlap: Vec<String>,
    other_dirty: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum MergeErr {
    Text(String),
    Dirty(DirtyBlock),
}

impl From<String> for MergeErr {
    fn from(s: String) -> Self {
        MergeErr::Text(s)
    }
}

impl std::fmt::Display for MergeErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MergeErr::Text(s) => write!(f, "{s}"),
            MergeErr::Dirty(b) => write!(
                f,
                "存在与主分支重叠的未提交改动：{}",
                b.overlap.join("、")
            ),
        }
    }
}

pub(crate) fn dirty_block_of(plan: &MergePlan) -> DirtyBlock {
    let overlap_keys: Vec<String> = plan.overlap.iter().map(|p| path_key(p)).collect();
    let mut other: Vec<String> = Vec::new();
    for e in &plan.dirty {
        let k = path_key(&e.path);
        if !overlap_keys.contains(&k) && !other.iter().any(|p| path_key(p) == k) {
            other.push(e.path.clone());
        }
    }
    DirtyBlock {
        overlap: plan.overlap.clone(),
        other_dirty: other,
    }
}

/// 按合并计划执行合并：不重叠的脏改动直接放行；重叠时按 opt 提交 / 暂存 / 阻断（默认）
pub(crate) fn apply_merge_opt(
    root: &Path,
    branch: &str,
    message: &str,
    opt: &MergeOpt,
) -> Result<MergeResult, MergeErr> {
    let plan = merge_plan(root, branch);
    let action = opt.dirty_action.as_deref().unwrap_or("abort").trim();
    let mut stash_oid: Option<String> = None;
    if !plan.overlap.is_empty() {
        match action {
            "commit" => {
                let msg = opt.commit_message.as_deref().unwrap_or("").trim();
                if msg.is_empty() {
                    return Err(MergeErr::Dirty(dirty_block_of(&plan)));
                }
                commit_paths_as_user(root, &plan.overlap, msg)?;
            }
            "stash" => {
                stash_oid = Some(stash_dirty(root, &format!("coloop pre-merge {branch}"))?);
            }
            _ => return Err(MergeErr::Dirty(dirty_block_of(&plan))),
        }
    }
    match branch_merge(root, branch, message) {
        Ok(mut m) => {
            if let Some(oid) = stash_oid {
                match restore_stash(root, &oid) {
                    Ok(out) if out.conflict => {
                        m.message = format!(
                            "{}；已合并，本地改动保留在 stash@{{0}}，请在主工作区解决",
                            m.message
                        );
                        m.stash = Some(out);
                    }
                    Ok(out) => {
                        m.message = format!("{}；已恢复暂存的本地改动", m.message);
                        m.stash = Some(out);
                    }
                    Err(e) => {
                        m.message = format!("{}；合并成功但恢复本地改动失败：{}", m.message, e);
                        m.stash = Some(StashOutcome {
                            oid,
                            restored: false,
                            conflict: false,
                        });
                    }
                }
            }
            Ok(m)
        }
        Err(e) => {
            if let Some(oid) = stash_oid {
                match restore_stash(root, &oid) {
                    Ok(out) if out.conflict => Err(MergeErr::Text(format!(
                        "合并失败，已回滚：{e}；恢复暂存改动发生冲突，本地改动保留在 stash（oid {oid}）"
                    ))),
                    Ok(_) => Err(MergeErr::Text(format!("合并失败，已回滚：{e}"))),
                    Err(re) => Err(MergeErr::Text(format!(
                        "合并失败，已回滚：{e}；恢复暂存改动失败：{re}；暂存 oid {oid}"
                    ))),
                }
            } else {
                Err(MergeErr::Text(e))
            }
        }
    }
}

#[derive(Serialize)]
pub(crate) struct TaskMergeResult {
    task: Task,
    merge: MergeResult,
    #[serde(default)]
    cascaded: Vec<Task>,
}

/// 合并任务分支到主分支（要求测试门禁通过；本地脏改动按重叠情况处理）；成功后清理 worktree 与分支
pub(crate) async fn task_merge(
    host: &Host,
    root: String,
    id: String,
    opt: Option<MergeOpt>,
) -> Result<serde_json::Value, MergeErr> {
    let root_out = clean_dir(&root);
    let opt = opt.unwrap_or_default();
    let _git_guard = MAIN_GIT_LOCK.lock().await;
    let res = tokio::task::spawn_blocking(move || -> Result<TaskMergeResult, MergeErr> {
        let root_p = clean_dir(&root);
        let mut t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        let branch = t
            .branch
            .clone()
            .ok_or_else(|| "这个任务没有任务分支（未在 Git 仓库中执行）".to_string())?;
        if t.status != "review" {
            return Err(format!("只有「待审查」的任务可以合并（当前：{}）", t.status).into());
        }
        if taskmeta::get(&root_p, &id).merge_state.is_some() {
            return Err("任务正在解决合并冲突，请先完成或放弃冲突解决".to_string().into());
        }
        // 前置任务校验：引用的任务必须全部已合并或已完成
        let all_tasks = task::load_tasks(&root_p);
        if let Some(reason) = taskmeta::refs_block_reason(&all_tasks, &t) {
            return Err(reason.into());
        }
        contract_check(&root_p, &t)?;
        if let Some(reason) = contract_verify::block_reason(&root_p, &t) {
            return Err(reason.into());
        }
        // worktree 里未提交的改动先落到任务分支：否则分支领先 0 提交会被当作「已合并」，
        // 随后清理 worktree 时强制移除，改动全部丢失。补提交后再做测试门禁校验（HEAD 变了门禁需重跑）
        let pending_note = gitmaint::commit_pending_task_worktree(&root_p, &mut t, &branch)?;
        if pending_note.is_some() {
            let _ = task::upsert_task(&root_p, &t);
        }
        // 测试门禁：未配置时须前端确认（allow_unconfigured_gate）后才放行；已配置时未运行、未通过或过期一律拒绝
        if let Some(reason) =
            taskmeta::gate_block_reason(&root_p, &t, &branch, opt.allow_unconfigured_gate)
        {
            return Err(reason.into());
        }
        let skipped_gate = !gate::load_config(&root_p).is_configured();
        let branch_files = if t.changed_files.is_empty() {
            gitmaint::branch_changed_files(&root_p, &branch)
        } else {
            Vec::new()
        };

        // 合并前先把 CoLoop 自己的状态文件提交掉
        let _left = commit_state_files(&root_p, &t.id)?;

        let mut m = apply_merge_opt(
            &root_p,
            &branch,
            &format!("merge task({}): {}", t.id, t.title),
            &opt,
        )?;
        let cleanup_note = cleanup_merged_branch(&root_p, &branch);
        if (m.already_merged || cleanup_note.contains("未能")) && !cleanup_note.is_empty() {
            m.message = format!("{}；{}", m.message, cleanup_note);
        }
        if skipped_gate {
            m.message = format!("{}（测试门禁未配置，已确认跳过）", m.message);
        }
        if let Some(n) = pending_note {
            m.message = format!("{n}；{}", m.message);
        }
        gitmaint::record_task_changed_files(&mut t, branch_files);
        t.status = "merged".to_string();
        t.worktree = None;
        t.note = Some(append_note_text(t.note.as_deref(), &m.message));
        t.updated_at = chrono::Utc::now().timestamp();
        let _ = task::upsert_task(&root_p, &t);
        let _ = taskmeta::update(&root_p, &t.id, |meta| meta.merge_state = None);
        clear_unattended(&root_p, &t.id);
        let cascaded = task::cascade_referenced(&root_p, &t.id).unwrap_or_default();
        for c in &cascaded {
            clear_unattended(&root_p, &c.id);
        }
        Ok(TaskMergeResult {
            task: t,
            merge: m,
            cascaded,
        })
    })
    .await
    .map_err(|e| MergeErr::Text(format!("合并任务失败：{e}")))??;
    notify_cascaded(host, &root_out, &res.cascaded);
    host.notify(NoticeOp::ConfirmRemove, NoticeKind::Info, Some(&res.task.id), "", "");
    for c in &res.cascaded {
        host.notify(NoticeOp::ConfirmRemove, NoticeKind::Info, Some(&c.id), "", "");
    }
    emit_task_changed(host, &root_out, "task_merged", Some(&res.task.id));
    Ok(serde_json::json!({
        "task": taskmeta::enrich_task(&root_out, &res.task),
        "merge": res.merge,
        "cascaded": taskmeta::enrich_tasks_slim(&root_out, &res.cascaded),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prev_reply_block_previous_includes_excerpt_fresh_omits() {
        let reply = "已完成登录页改造，修复了按钮禁用状态。";
        let previous = prev_reply_block(reply, false);
        assert!(previous.contains(reply));
        assert!(previous.contains("上一次的回复"));
        let fresh = prev_reply_block(reply, true);
        assert!(fresh.is_empty());
        // fresh 只是不把旧回复带进本次 prompt，旧回复仍留在任务历史里
        assert_eq!(reply, "已完成登录页改造，修复了按钮禁用状态。");
    }

    #[test]
    fn reuse_mode_rejects_illegal_value() {
        // 复刻 task_dispatch_impl 的复用范围解析口径
        let parse = |reuse: Option<String>| -> Result<bool, String> {
            match reuse.as_deref() {
                None | Some("previous") => Ok(false),
                Some("fresh") => Ok(true),
                Some(other) => Err(format!("非法复用范围：{other}（仅 previous / fresh）")),
            }
        };
        assert!(!parse(None).unwrap());
        assert!(!parse(Some("previous".to_string())).unwrap());
        assert!(parse(Some("fresh".to_string())).unwrap());
        assert!(parse(Some("later".to_string())).is_err());
    }

    #[test]
    fn relay_cursor_advances_until_last_step() {
        assert_eq!(relay_next_cursor(3, 0), Some(1));
        assert_eq!(relay_next_cursor(3, 1), Some(2));
        assert_eq!(relay_next_cursor(3, 2), None);
        assert_eq!(relay_next_cursor(2, 0), Some(1));
        assert_eq!(relay_next_cursor(2, 1), None);
    }

    #[test]
    fn relay_intermediate_only_before_last_step() {
        assert!(is_relay_intermediate(3, 0));
        assert!(is_relay_intermediate(3, 1));
        assert!(!is_relay_intermediate(3, 2));
        assert!(is_relay_intermediate(2, 0));
        assert!(!is_relay_intermediate(2, 1));
        assert!(!is_relay_intermediate(1, 0));
    }

    #[test]
    fn relay_session_reuse_matches_only_same_agent_resumable() {
        // 同 Agent、有会话、支持续用、未失切 → 续用
        assert!(relay_should_reuse_session(
            "opencode",
            "opencode",
            Some("s-1"),
            true,
            false
        ));
        // 跨 Agent → 新会话
        assert!(!relay_should_reuse_session(
            "opencode",
            "workbuddy",
            Some("s-1"),
            true,
            false
        ));
        // 无会话 → 新会话
        assert!(!relay_should_reuse_session(
            "opencode",
            "opencode",
            None,
            true,
            false
        ));
        // 不支持续用 / 已失切 → 新会话
        assert!(!relay_should_reuse_session(
            "opencode",
            "opencode",
            Some("s-1"),
            false,
            false
        ));
        assert!(!relay_should_reuse_session(
            "opencode",
            "opencode",
            Some("s-1"),
            true,
            true
        ));
    }
}

