use super::contract::TaskRunOverrides;
use super::dispatch_scope::compute_scope_dirs;
use super::*;
use crate::*;
use coloop_core::checkpoint;
use coloop_core::journal;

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
            t.model = if m.is_empty() {
                None
            } else {
                Some(m.to_string())
            };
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
                    t.thought_config_id = if cfg.is_empty() {
                        None
                    } else {
                        Some(cfg.to_string())
                    };
                } else if agent_changed {
                    t.thought_config_id = None;
                }
            }
        } else if let Some(cfg) = ov.thought_config_id {
            let cfg = cfg.trim();
            if t.thought_level
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
                || cfg.is_empty()
            {
                t.thought_config_id = None;
            } else {
                t.thought_config_id = Some(cfg.to_string());
            }
        }
        if let Some(members) = ov.relay_agents
            && !members.is_empty()
        {
            let plan = crate::collab::validate_relay_plan(&members)?;
            t.relay_plan = Some(plan);
            t.relay_index = Some(0);
            relay_plan = t.relay_plan.clone();
            relay_total = relay_plan.as_ref().map(|p| p.len()).unwrap_or(0);
            relay_intermediate = false;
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
        let extra = resume_note
            .take()
            .flatten()
            .unwrap_or_default()
            .trim()
            .to_string();
        if reuse_fresh {
            // 全新开始：不带交接说明，只保留用户补充
            note = match note
                .take()
                .map(|n| n.trim().to_string())
                .filter(|n| !n.is_empty())
            {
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
            note = Some(
                match note
                    .take()
                    .map(|n| n.trim().to_string())
                    .filter(|n| !n.is_empty())
                {
                    Some(n) => format!("{handoff}\n{n}"),
                    None => handoff,
                },
            );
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
    if !resume_mode && !pre_reserved && taskmeta::get(&root_p, &id).merge_state.is_some() {
        return Err(
            "任务正在解决合并冲突，请先放弃解决冲突或使用「继续会话」让 Agent 继续".to_string(),
        );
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
                return Err(
                    "该任务没有可续聊的会话（缺少 session_id），请用「重新派发」".to_string(),
                );
            }
            let agent = AgentId::parse(&t.agent)
                .ok_or_else(|| format!("任务未指定有效 Agent：{}", t.agent))?;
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
    let agent =
        AgentId::parse(&t.agent).ok_or_else(|| format!("任务未指定有效 Agent：{}", t.agent))?;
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
    let (chosen_ids, scope_dirs, in_resolve) = compute_scope_dirs(
        &root_p,
        &id,
        &mut t,
        inquiry,
        resume_mode || pre_reserved,
        &info,
    )?;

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
        let mut sector_names: std::collections::BTreeMap<String, String> =
            std::collections::BTreeMap::new();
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
    } else if let Some(cid) = t
        .contract_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        crate::contract::write_prompt_file(&root_p, &run_ws, cid)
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
    let _running_guard =
        RunningGuard::new(host.clone(), host.running(), host.connections(), id.clone());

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
    let mut manifest = crate::manifest::ManifestBuilder::new(if t.relay_plan.is_some() {
        "relay"
    } else {
        "dispatch"
    });
    let prompt = build_dispatch_prompt(
        &t,
        &id,
        inquiry,
        kb_file.is_some(),
        contract_file.is_some(),
        &root_p,
        resume_mode,
        &resume_note,
        &origin_status,
        prev_error.as_deref(),
        note.as_deref(),
        reuse_fresh,
        redispatch,
        &scope_dirs,
        &mut manifest,
    );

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
    let thought = match (t.thought_config_id.clone(), t.thought_level.clone()) {
        (Some(id), Some(v)) if !id.trim().is_empty() && !v.trim().is_empty() => Some((id, v)),
        _ => None,
    };
    let ask_secs = memory::resolve_ask_timeout(&root_p, ask_timeout);
    let resume_session = if resume_mode {
        t.session_id.clone()
    } else {
        None
    };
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
    let manifest_value =
        serde_json::to_value(manifest.build(&id)).unwrap_or(serde_json::Value::Null);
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
    if in_resolve && let (Some(_), Some(wt)) = (&branch, &worktree) {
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
    if resolve_error.is_none()
        && !inquiry
        && let (Some(b), Some(wt)) = (&branch, &worktree)
    {
        match commit_task_worktree(&root_p, wt, b, &format!("task({}): {}", t.id, t.title)) {
            Ok(CommitOutcome { note, files, .. }) => {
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

    // 回合检查点：worktree 快照写进隐藏 git ref（refs/coloop/checkpoints/<id>/<turn>），不新增分支提交
    if resolve_error.is_none()
        && !inquiry
        && let Some(wt) = worktree.as_ref()
        && let Ok(cp) = checkpoint::capture(&checkpoint::CaptureInput {
            root: &root_p,
            worktree: wt,
            task_id: &id,
            kind: run_kind,
            label: &run_label,
            session_id: outcome.session_id.trim(),
            agent: &agent_id_s,
            model: Some(&run_model_log),
            stop_reason: &outcome.stop_reason,
        })
    {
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
    let saved = task::update_task(&root_p, &id, |cur| {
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
        if matches!(origin_status.as_str(), "completed" | "merged")
            && let Some(old) = origin_note
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            && !parts.iter().any(|p| p.contains(old))
        {
            parts.insert(0, old.to_string());
        }
        if let Some(n) = manual_note
            && !parts.iter().any(|p| p == &n)
        {
            parts.push(n);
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
    let prev_reply = t
        .last_reply
        .as_deref()
        .map(str::trim)
        .unwrap_or("")
        .to_string();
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
                let ts = if m.ended_at > 0 {
                    m.ended_at
                } else {
                    prev_reply_ts
                };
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
    let saved = finalize_side_effects(
        host,
        &root_p,
        &id,
        branch.clone(),
        worktree.clone(),
        &t,
        saved,
        next_status,
        committed_ok,
        inquiry,
        &changed_files,
        verify_ws,
        verify_scopes,
        verify_model,
        agent.clone(),
        &outcome,
        &pending_jobs,
        finalized_event_id,
        &info,
    )
    .await;

    Ok(serde_json::json!({
        "task": taskmeta::enrich_task(&root_p, &saved),
        "outcome": outcome,
    }))
}
