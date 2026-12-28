// 路由表由 scripts/gen_routes.py 自动生成，请勿手改。

pub static ROUTES: &[Route] = &[
    Route {
        spec: RouteSpec { name: "answer_scope_request", module: "root", params: &[RouteParam { name: "id", ts: "string" }, RouteParam { name: "allow", ts: "boolean" }], result: "boolean", doc: "", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::host::answer_scope_request(host, crate::routes::need_str(&params, "id")?, crate::routes::need_bool(&params, "allow")?);
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "answer_elicitation", module: "root", params: &[RouteParam { name: "id", ts: "string" }, RouteParam { name: "action", ts: "string" }, RouteParam { name: "content", ts: "unknown | null" }], result: "boolean", doc: "回答人工提问：返回是否成功投递；已回答 / 已超时 / 已取消时安全返回 false，不重复作答", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::host::answer_elicitation(host, crate::routes::need_str(&params, "id")?, crate::routes::need_str(&params, "action")?, crate::routes::opt_value(&params, "content")?);
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "run_task", module: "root", params: &[RouteParam { name: "agent", ts: "string" }, RouteParam { name: "prompt", ts: "string" }, RouteParam { name: "workspace", ts: "string" }, RouteParam { name: "ask_timeout", ts: "number | null" }], result: "unknown", doc: "", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::host::run_task(host, crate::routes::need_str(&params, "agent")?, crate::routes::need_str(&params, "prompt")?, crate::routes::need_str(&params, "workspace")?, crate::routes::opt_u64(&params, "ask_timeout")?.map(|v| v as u64)).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "answer_permission", module: "root", params: &[RouteParam { name: "id", ts: "string" }, RouteParam { name: "allow", ts: "boolean" }, RouteParam { name: "remember", ts: "boolean | null" }], result: "boolean", doc: "", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::host::answer_permission(host, crate::routes::need_str(&params, "id")?, crate::routes::need_bool(&params, "allow")?, crate::routes::opt_bool(&params, "remember")?);
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "list_agents", module: "agents", params: &[RouteParam { name: "root", ts: "string | null" }], result: "unknown[]", doc: "Agent 列表；每项含四段接入检查点（cli_discovered / self_check / model_probe / recent_task）", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::agents::list_agents(crate::routes::opt_str(&params, "root")?);
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "acp_catalog_list", module: "agents", params: &[], result: "unknown[]", doc: "", local_only: false },
        handler: |_host, _params| Box::pin(async move {
        let out = crate::commands::agents::acp_catalog_list();
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "acp_custom_save", module: "agents", params: &[RouteParam { name: "agent", ts: "unknown" }], result: "unknown", doc: "", local_only: true },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::agents::acp_custom_save(crate::routes::need_deser::<coloop_core::agent::CustomAcpAgent>(&params, "agent")?).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "acp_custom_delete", module: "agents", params: &[RouteParam { name: "id", ts: "string" }], result: "unknown", doc: "", local_only: true },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::agents::acp_custom_delete(crate::routes::need_str(&params, "id")?).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "agent_models", module: "agents", params: &[RouteParam { name: "agent", ts: "string" }, RouteParam { name: "refresh", ts: "boolean | null" }, RouteParam { name: "root", ts: "string | null" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::agents::agent_models(crate::routes::need_str(&params, "agent")?, crate::routes::opt_bool(&params, "refresh")?, crate::routes::opt_str(&params, "root")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "last_check", module: "agents", params: &[RouteParam { name: "agent", ts: "string" }], result: "unknown | null", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::agents::last_check(crate::routes::need_str(&params, "agent")?);
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "run_check", module: "agents", params: &[RouteParam { name: "agent", ts: "string" }, RouteParam { name: "root", ts: "string | null" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::agents::run_check(crate::routes::need_str(&params, "agent")?, crate::routes::opt_str(&params, "root")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "cli_status", module: "agents", params: &[RouteParam { name: "agent", ts: "string | null" }], result: "unknown", doc: "CLI 状态中心：可执行文件 / 版本 / 登录或环境 / 最近自检 / 诊断建议", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::agents::cli_status(crate::routes::opt_str(&params, "agent")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "cli_override_save", module: "agents", params: &[RouteParam { name: "agent", ts: "string" }, RouteParam { name: "bin", ts: "string | null" }, RouteParam { name: "args", ts: "string | null" }], result: "unknown", doc: "保存界面里的自定义 CLI 路径/参数；bin 为空表示恢复自动检测", local_only: true },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::agents::cli_override_save(crate::routes::need_str(&params, "agent")?, crate::routes::opt_str(&params, "bin")?, crate::routes::opt_str(&params, "args")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "cli_reset", module: "agents", params: &[RouteParam { name: "agent", ts: "string" }, RouteParam { name: "root", ts: "string | null" }], result: "unknown", doc: "彻底重置某个 Agent 的 CLI：退出登录/清除凭据，再清理自检记录、模型缓存、临时工作区与自定义路径", local_only: true },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::agents::cli_reset(crate::routes::need_str(&params, "agent")?, crate::routes::opt_str(&params, "root")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "cli_restart_processes", module: "agents", params: &[RouteParam { name: "agent", ts: "string" }], result: "unknown", doc: "结束某个 Agent 残留或冲突的后台进程，便于重新自检 / 派发", local_only: true },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::agents::cli_restart_processes(crate::routes::need_str(&params, "agent")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "audit_sessions", module: "audit", params: &[RouteParam { name: "limit", ts: "number | null" }], result: "unknown[]", doc: "", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::audit::audit_sessions(host, crate::routes::opt_u64(&params, "limit")?.map(|v| v as usize)).await;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "audit_events", module: "audit", params: &[RouteParam { name: "session_id", ts: "string" }, RouteParam { name: "limit", ts: "number | null" }], result: "unknown[]", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::audit::audit_events(crate::routes::need_str(&params, "session_id")?, crate::routes::opt_u64(&params, "limit")?.map(|v| v as usize));
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_connection_status", module: "audit", params: &[], result: "unknown[]", doc: "仅读取当前运行中任务的连接状态（不写事件）", local_only: false },
        handler: |host, _params| Box::pin(async move {
        let out = crate::commands::audit::task_connection_status(host, );
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_check_connection", module: "audit", params: &[], result: "unknown[]", doc: "主动检测运行中任务的 Agent 连接：返回状态并把检测事件写入会话事件流", local_only: false },
        handler: |host, _params| Box::pin(async move {
        let out = crate::commands::audit::task_check_connection(host, );
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "audit_stats", module: "audit", params: &[], result: "unknown", doc: "", local_only: false },
        handler: |_host, _params| Box::pin(async move {
        let out = crate::commands::audit::audit_stats();
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "branch_merge_plan", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "branch", ts: "string" }], result: "unknown", doc: "合并前计划：提交状态文件后计算分支改动、脏文件、重叠与冲突（只读，不改主工作区文件）", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::branch_merge_plan(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "branch")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "branch_merge_run", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "branch", ts: "string" }, RouteParam { name: "opt", ts: "unknown | null" }], result: "unknown", doc: "合并任意分支到主分支：按合并计划处理脏改动，冲突预检不通过则拒绝", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::branches::branch_merge_run(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "branch")?, crate::routes::opt_deser::<crate::commands::orchestrator::MergeOpt>(&params, "opt")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_resolve_conflict", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }, RouteParam { name: "ask_timeout", ts: "number | null" }], result: "unknown", doc: "让任务原来的 Agent 在任务 worktree 里解决与主分支的合并冲突（沿用原会话续聊）", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::branches::task_resolve_conflict(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?, crate::routes::opt_u64(&params, "ask_timeout")?.map(|v| v as u64)).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_resolve_state", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }], result: "unknown", doc: "任务冲突解决进度：已解决 x / y 与剩余未解决文件", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::task_resolve_state(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_abort_resolve", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }], result: "unknown", doc: "放弃解决冲突：停止仍在运行的 Agent，执行 merge --abort 并清空 merge_state", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::branches::task_abort_resolve(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "branch_resolve_open", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "branch", ts: "string" }], result: "unknown", doc: "普通分支：在临时 worktree 里合并主分支留下冲突，供手动解决（不碰主工作区）", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::branch_resolve_open(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "branch")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "branch_resolve_state", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "branch", ts: "string" }], result: "unknown", doc: "分支的冲突解决进度（实时读 worktree 的未解决路径）", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::branch_resolve_state(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "branch")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "branch_resolve_close", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "branch", ts: "string" }], result: "unknown", doc: "关闭普通分支的临时解决 worktree：先放弃合并，再移除临时 worktree（不碰任务 worktree）", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::branch_resolve_close(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "branch")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "branch_delete_run", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "branch", ts: "string" }, RouteParam { name: "force", ts: "boolean | null" }], result: "unknown", doc: "删除分支（先移除它的 worktree）；关联任务置为已终止", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::branches::branch_delete_run(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "branch")?, crate::routes::opt_bool(&params, "force")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "branch_mark_complete", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "branch", ts: "string" }], result: "unknown", doc: "手动标记分支完成：把分支关联的任务置为已完成，并级联完成它引用的旧任务", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::branches::branch_mark_complete(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "branch")?).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "branch_check", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "branch", ts: "string" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::branch_check(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "branch")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "repo_refs", module: "branches", params: &[RouteParam { name: "root", ts: "string" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::repo_refs(crate::routes::need_str(&params, "root")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "repo_state", module: "branches", params: &[RouteParam { name: "root", ts: "string" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::repo_state(crate::routes::need_str(&params, "root")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "commit_graph", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "rev_range", ts: "string | null" }, RouteParam { name: "limit", ts: "number | null" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::commit_graph(crate::routes::need_str(&params, "root")?, crate::routes::opt_str(&params, "rev_range")?, crate::routes::opt_u64(&params, "limit")?.map(|v| v as usize)).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "commit_detail", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "hash", ts: "string" }, RouteParam { name: "file", ts: "string | null" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::commit_detail(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "hash")?, crate::routes::opt_str(&params, "file")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "file_diff", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "path", ts: "string" }, RouteParam { name: "staged", ts: "boolean | null" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::file_diff(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "path")?, crate::routes::opt_bool(&params, "staged")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "stage_paths", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "paths", ts: "string[]" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::stage_paths(crate::routes::need_str(&params, "root")?, crate::routes::need_vec_str(&params, "paths")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "unstage_paths", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "paths", ts: "string[]" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::unstage_paths(crate::routes::need_str(&params, "root")?, crate::routes::need_vec_str(&params, "paths")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "discard_paths", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "paths", ts: "string[]" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::discard_paths(crate::routes::need_str(&params, "root")?, crate::routes::need_vec_str(&params, "paths")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "commit_staged", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "message", ts: "string" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::commit_staged(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "message")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "stash_push", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "message", ts: "string | null" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::stash_push(crate::routes::need_str(&params, "root")?, crate::routes::opt_str(&params, "message")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "stash_pop", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "ref", ts: "string | null" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::stash_pop(crate::routes::need_str(&params, "root")?, crate::routes::opt_str(&params, "ref")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "stash_drop", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "ref", ts: "string | null" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::stash_drop(crate::routes::need_str(&params, "root")?, crate::routes::opt_str(&params, "ref")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "tag_create", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "name", ts: "string" }, RouteParam { name: "target", ts: "string | null" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::tag_create(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "name")?, crate::routes::opt_str(&params, "target")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "tag_delete", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "name", ts: "string" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::tag_delete(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "name")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "branch_create", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "name", ts: "string" }, RouteParam { name: "start", ts: "string | null" }, RouteParam { name: "checkout", ts: "boolean | null" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::branch_create(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "name")?, crate::routes::opt_str(&params, "start")?, crate::routes::opt_bool(&params, "checkout")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "branch_switch", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "name", ts: "string" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::branch_switch(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "name")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "branch_rename", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "old_name", ts: "string" }, RouteParam { name: "new_name", ts: "string" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::branch_rename(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "old_name")?, crate::routes::need_str(&params, "new_name")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "git_fetch", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "remote", ts: "string | null" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::git_fetch(crate::routes::need_str(&params, "root")?, crate::routes::opt_str(&params, "remote")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "git_pull", module: "branches", params: &[RouteParam { name: "root", ts: "string" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::git_pull(crate::routes::need_str(&params, "root")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "git_push", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "branch", ts: "string | null" }, RouteParam { name: "set_upstream", ts: "boolean | null" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::git_push(crate::routes::need_str(&params, "root")?, crate::routes::opt_str(&params, "branch")?, crate::routes::opt_bool(&params, "set_upstream")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "cherry_pick", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "hash", ts: "string" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::cherry_pick(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "hash")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "revert", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "hash", ts: "string" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::revert(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "hash")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "git_reset", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "hash", ts: "string" }, RouteParam { name: "mode", ts: "string | null" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::git_reset(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "hash")?, crate::routes::opt_str(&params, "mode")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "branch_log", module: "branches", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "branch", ts: "string" }, RouteParam { name: "limit", ts: "number | null" }], result: "unknown[]", doc: "分支提交历史", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::branches::branch_log(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "branch")?, crate::routes::opt_u64(&params, "limit")?.map(|v| v as usize));
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "gate_config_get", module: "gates", params: &[RouteParam { name: "root", ts: "string" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::gates::gate_config_get(crate::routes::need_str(&params, "root")?);
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "gate_config_save", module: "gates", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "config", ts: "unknown" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::gates::gate_config_save(crate::routes::need_str(&params, "root")?, crate::routes::need_deser::<crate::gate::GateConfig>(&params, "config")?).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_run_gates", module: "gates", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }], result: "unknown", doc: "在任务 worktree 里执行已配置的 lint / test 命令，结果存进任务元数据", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::gates::task_run_gates(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_unattended_list", module: "gates", params: &[RouteParam { name: "root", ts: "string" }], result: "string[]", doc: "读取项目中启用无人值守模式的任务 id 列表", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::gates::task_unattended_list(crate::routes::need_str(&params, "root")?);
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_unattended_set", module: "gates", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }, RouteParam { name: "on", ts: "boolean" }], result: "unknown", doc: "设置任务是否启用无人值守模式（默认允许所有操作、不询问，直到任务完成）", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::gates::task_unattended_set(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?, crate::routes::need_bool(&params, "on")?).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_set_permission_preset", module: "gates", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }, RouteParam { name: "preset", ts: "string" }], result: "unknown", doc: "设置任务的权限预设（`supervised | accept_edits | auto | full`）。 新预设取代旧的「无人值守」独立开关；运行中的任务下次派发生效。", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::gates::task_set_permission_preset(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?, crate::routes::need_str(&params, "preset")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_acceptance_generate", module: "gates", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "category", ts: "string" }, RouteParam { name: "title", ts: "string" }, RouteParam { name: "goal", ts: "string" }, RouteParam { name: "sectors", ts: "string[] | null" }, RouteParam { name: "agent", ts: "string | null" }], result: "unknown", doc: "让 AI 生成任务验收标准（默认用于新建任务；无可用 Agent 时退回本地模板）", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::gates::task_acceptance_generate(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "category")?, crate::routes::need_str(&params, "title")?, crate::routes::need_str(&params, "goal")?, crate::routes::opt_vec_str(&params, "sectors")?, crate::routes::opt_str(&params, "agent")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "contract_list", module: "gates", params: &[RouteParam { name: "root", ts: "string" }], result: "unknown[]", doc: "列出项目协作契约", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::gates::contract_list(crate::routes::need_str(&params, "root")?);
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "contract_generate", module: "gates", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "title", ts: "string" }, RouteParam { name: "goal", ts: "string" }, RouteParam { name: "agent", ts: "string | null" }], result: "unknown", doc: "让主 Agent 先产出方案与结构化契约（只读生成草稿，不自动锁定）", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::gates::contract_generate(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "title")?, crate::routes::need_str(&params, "goal")?, crate::routes::opt_str(&params, "agent")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "contract_save", module: "gates", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "item", ts: "unknown" }], result: "unknown", doc: "保存契约草稿，或对已锁定契约修改后升版保存", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::gates::contract_save(host, crate::routes::need_str(&params, "root")?, crate::routes::need_deser::<coloop_core::contract::Contract>(&params, "item")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "contract_approve", module: "gates", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }, RouteParam { name: "version", ts: "number | null" }], result: "unknown", doc: "人工审批并锁定契约版本", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::gates::contract_approve(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?, crate::routes::opt_u64(&params, "version")?.map(|v| v as u32)).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "contract_delete", module: "gates", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }], result: "unknown", doc: "", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::gates::contract_delete(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "contract_prune_stale_tasks", module: "gates", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }], result: "unknown[]", doc: "按契约当前版本清理旧版本遗留的未执行任务（草稿 / 待审批），返回最新任务列表", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::gates::contract_prune_stale_tasks(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "contract_verify_get", module: "gates", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }], result: "unknown | null", doc: "读取契约最近一次联合验收结果（未验收返回 null）", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::gates::contract_verify_get(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?);
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "contract_verify", module: "gates", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }, RouteParam { name: "agent", ts: "string | null" }], result: "unknown", doc: "联合验收：按契约条款逐条核对同组任务分支的 diff，结果落盘并参与合并阻断", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::gates::contract_verify(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?, crate::routes::opt_str(&params, "agent")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "gate_config_generate", module: "gates", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "agent", ts: "string | null" }, RouteParam { name: "task_id", ts: "string | null" }], result: "unknown", doc: "让 AI 根据项目结构生成分支验证命令（lint / test），默认用于门禁配置", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::gates::gate_config_generate(crate::routes::need_str(&params, "root")?, crate::routes::opt_str(&params, "agent")?, crate::routes::opt_str(&params, "task_id")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_propose", module: "gates", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }], result: "unknown", doc: "让 Agent 评估任务需要修改哪些板块：只产出建议并落盘为「待审批」，不改动任何文件", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::gates::task_propose(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_approve", module: "gates", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }, RouteParam { name: "sectors", ts: "string[] | null" }], result: "unknown", doc: "审批 Agent 提议的板块：写入最终板块范围并标记已审批（不自动派发）", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::gates::task_approve(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?, crate::routes::opt_vec_str(&params, "sectors")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "integrations_shared", module: "knowledge", params: &[RouteParam { name: "force", ts: "boolean | null" }], result: "unknown", doc: "共享 MCP / Skill 列表：默认返回启动时后台探测的缓存，force = true 时重新扫描本机所有 Agent 平台", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::knowledge::integrations_shared(host, crate::routes::opt_bool(&params, "force")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "knowledge_list", module: "knowledge", params: &[RouteParam { name: "root", ts: "string" }], result: "unknown[]", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::knowledge::knowledge_list(crate::routes::need_str(&params, "root")?);
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "knowledge_upsert", module: "knowledge", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "item", ts: "unknown" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::knowledge::knowledge_upsert(crate::routes::need_str(&params, "root")?, crate::routes::need_deser::<coloop_core::knowledge::KnowledgeItem>(&params, "item")?).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "knowledge_delete", module: "knowledge", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::knowledge::knowledge_delete(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "memory_get", module: "knowledge", params: &[RouteParam { name: "root", ts: "string" }], result: "unknown", doc: "读取项目记忆：新建任务时回填 Agent / 模型 / 思考强度 / 板块 / 权限超时等上次的选择", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::knowledge::memory_get(crate::routes::need_str(&params, "root")?);
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "memory_save", module: "knowledge", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "patch", ts: "unknown" }], result: "unknown", doc: "局部更新项目记忆（缺省字段不改，空串表示清空），返回最新记忆", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::knowledge::memory_save(crate::routes::need_str(&params, "root")?, crate::routes::need_deser::<coloop_core::memory::MemoryPatch>(&params, "patch")?).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_knowledge_confirm", module: "knowledge", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }, RouteParam { name: "kind", ts: "string | null" }], result: "unknown", doc: "在任务内确认知识候选：以规范（norm）或共识（consensus）写入知识库，并清空候选", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::knowledge::task_knowledge_confirm(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?, crate::routes::opt_str(&params, "kind")?).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_knowledge_dismiss", module: "knowledge", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }], result: "unknown", doc: "在任务内忽略知识候选", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::knowledge::task_knowledge_dismiss(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_dispatch", module: "orchestrator", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }, RouteParam { name: "ask_timeout", ts: "number | null" }, RouteParam { name: "note", ts: "string | null" }, RouteParam { name: "relay_agents", ts: "unknown | null" }], result: "unknown", doc: "派发任务（新会话），可带可选补充说明 `note`；`relay_agents` 为有序接力成员列表（≥2），同任务 / 同 worktree 顺序回合", local_only: false },
        handler: |host, params| Box::pin(async move {
        let relay_agents = crate::routes::opt_deser::<Vec<crate::collab::CollabMember>>(&params, "relay_agents")?;
        let out = crate::commands::orchestrator::task_dispatch(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?, crate::routes::opt_u64(&params, "ask_timeout")?.map(|v| v as u64), crate::routes::opt_str(&params, "note")?, relay_agents).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_resume", module: "orchestrator", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }, RouteParam { name: "ask_timeout", ts: "number | null" }, RouteParam { name: "note", ts: "string | null" }, RouteParam { name: "overrides", ts: "unknown | null" }, RouteParam { name: "reuse", ts: "string | null" }], result: "unknown", doc: "继续会话：用 session/load 在原会话里续聊（失败 / 终止 / 待审查 / 已完成 / 已合并任务可用，可带补充说明） 可同时覆盖 Agent 平台、模型与思考强度；切换平台时自动改为新会话并带入原任务上下文。 reuse: previous（默认）| fresh（全新开始，不带旧回复 / 交接 / 旧分支上下文）。", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::orchestrator::task_resume(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?, crate::routes::opt_u64(&params, "ask_timeout")?.map(|v| v as u64), crate::routes::opt_str(&params, "note")?, crate::routes::opt_deser::<crate::commands::orchestrator::TaskRunOverrides>(&params, "overrides")?, crate::routes::opt_str(&params, "reuse")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_redispatch", module: "orchestrator", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }, RouteParam { name: "ask_timeout", ts: "number | null" }, RouteParam { name: "note", ts: "string | null" }, RouteParam { name: "overrides", ts: "unknown | null" }, RouteParam { name: "reuse", ts: "string | null" }], result: "unknown", doc: "带补充说明重新派发：不支持 session/load 或缺少 session_id 的 Agent 降级路径。 保留原任务书与上一次回复作为引用，带上用户补充说明开新会话；询问类只读任务同样适用并保持只读。 同样支持覆盖 Agent 平台、模型与思考强度。 reuse: previous（默认）| fresh（全新开始，不带旧回复 / 交接 / 旧分支上下文）。", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::orchestrator::task_redispatch(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?, crate::routes::opt_u64(&params, "ask_timeout")?.map(|v| v as u64), crate::routes::opt_str(&params, "note")?, crate::routes::opt_deser::<crate::commands::orchestrator::TaskRunOverrides>(&params, "overrides")?, crate::routes::opt_str(&params, "reuse")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_outbox_retry", module: "orchestrator", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }], result: "unknown", doc: "重试安全集合内的 failed 收尾步骤；uncertain / interrupted 步骤绝不自动重试。返回 retried 步骤与最新 settlement", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::orchestrator::task_outbox_retry(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_result_confirm", module: "orchestrator", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }, RouteParam { name: "note", ts: "string | null" }], result: "unknown", doc: "人工确认外部副作用结果已生效：写 result_confirmed 事件，结算状态覆盖为 complete", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::orchestrator::task_result_confirm(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?, crate::routes::opt_str(&params, "note")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_context_manifest", module: "orchestrator", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }], result: "unknown", doc: "读取任务最近一条上下文清单（manifest）；没有则返回 null", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::orchestrator::task_context_manifest(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "combo_list", module: "combo", params: &[RouteParam { name: "root", ts: "string" }], result: "unknown", doc: "列出全部 Agent 组合预设；成员带可用性探测（available / reason）", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let combos = crate::combo::list(std::path::Path::new(crate::routes::need_str(&params, "root")?.as_str()));
        let out = serde_json::json!({ "combos": combos });
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "combo_save", module: "combo", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "combo", ts: "unknown" }], result: "unknown", doc: "保存组合（同 id 更新；id 为空时生成）；名称 2–20 字、成员非空、按规范化成员集合去重", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let root = crate::routes::need_str(&params, "root")?;
        let combo: crate::combo::Combo = crate::routes::need_deser(&params, "combo")?;
        let out = crate::combo::save(std::path::Path::new(&root), combo).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "combo_delete", module: "combo", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }], result: "unknown", doc: "删除组合；返回 { deleted: true }", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let root = crate::routes::need_str(&params, "root")?;
        let id = crate::routes::need_str(&params, "id")?;
        let out = crate::combo::delete(std::path::Path::new(&root), &id).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(serde_json::json!({ "deleted": out })).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "collab_batch", module: "collab", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "task", ts: "unknown" }, RouteParam { name: "members", ts: "unknown" }, RouteParam { name: "dispatch", ts: "boolean | null" }], result: "unknown", doc: "创建对比批次：每位成员生成一个候选任务（独立分支 / worktree，共享任务书 / 板块 / 验收）；dispatch=true 并发派发，false 仅建草稿", local_only: false },
        handler: |host, params| Box::pin(async move {
        let root = crate::routes::need_str(&params, "root")?;
        let task = crate::routes::need_value(&params, "task")?;
        let members = crate::routes::need_deser::<Vec<crate::collab::CollabMember>>(&params, "members")?;
        let dispatch = crate::routes::opt_bool(&params, "dispatch")?.unwrap_or(false);
        let out = crate::collab::create_batch(host, &root, task, members, dispatch).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "collab_index", module: "collab", params: &[RouteParam { name: "root", ts: "string" }], result: "unknown", doc: "列出全部对比批次及候选任务（含 settlement / agent / model），按最新创建倒序", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let root = crate::routes::need_str(&params, "root")?;
        let out = crate::collab::batch_index(&root).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "collab_promote", module: "collab", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "task_id", ts: "string" }], result: "unknown", doc: "晋升候选为主任务：其余候选终止并清理 worktree", local_only: false },
        handler: |host, params| Box::pin(async move {
        let root = crate::routes::need_str(&params, "root")?;
        let task_id = crate::routes::need_str(&params, "task_id")?;
        let out = crate::collab::promote(host, &root, &task_id).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "collab_batch_cancel", module: "collab", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "batch_id", ts: "string" }], result: "unknown", doc: "整批终止：终止未结束候选并清理 worktree", local_only: false },
        handler: |host, params| Box::pin(async move {
        let root = crate::routes::need_str(&params, "root")?;
        let batch_id = crate::routes::need_str(&params, "batch_id")?;
        let out = crate::collab::cancel_batch(host, &root, &batch_id).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_mark_complete", module: "orchestrator", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }], result: "unknown", doc: "手动标记任务完成：系统未识别到 Agent 完成时由人工兜底收尾，并级联完成引用的旧任务", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::orchestrator::task_mark_complete(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_commit", module: "orchestrator", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }], result: "unknown", doc: "提交任务相关改动：任务分支 worktree 里的改动 + 主工作区的项目状态文件（.project-os）", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::orchestrator::task_commit(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_merge", module: "orchestrator", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }, RouteParam { name: "opt", ts: "unknown | null" }], result: "unknown", doc: "合并任务分支到主分支（要求测试门禁通过；本地脏改动按重叠情况处理）；成功后清理 worktree 与分支", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::orchestrator::task_merge(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?, crate::routes::opt_deser::<crate::commands::orchestrator::MergeOpt>(&params, "opt")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "projects_list", module: "projects", params: &[], result: "unknown[]", doc: "", local_only: false },
        handler: |_host, _params| Box::pin(async move {
        let out = crate::commands::projects::projects_list();
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "project_open", module: "projects", params: &[RouteParam { name: "root", ts: "string" }], result: "unknown", doc: "打开项目：扫描目录生成板块地图，并记入注册表； 顺带回收上次进程退出后遗留的 running 任务，保证重启后任务可继续会话 / 关闭", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::projects::project_open(host, crate::routes::need_str(&params, "root")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "project_forget", module: "projects", params: &[RouteParam { name: "root", ts: "string" }], result: "unknown[]", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::projects::project_forget(crate::routes::need_str(&params, "root")?);
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "sector_config_get", module: "projects", params: &[RouteParam { name: "root", ts: "string" }], result: "unknown", doc: "读取自定义板块配置（.project-os/sectors.json）", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::projects::sector_config_get(crate::routes::need_str(&params, "root")?);
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "sector_config_save", module: "projects", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "config", ts: "unknown" }], result: "unknown", doc: "保存自定义板块配置，返回最新项目地图", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::projects::sector_config_save(crate::routes::need_str(&params, "root")?, crate::routes::need_deser::<coloop_core::project::SectorConfig>(&params, "config")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "map_export", module: "projects", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "kind", ts: "string" }, RouteParam { name: "content", ts: "string" }], result: "unknown", doc: "导出一份项目地图文本（markdown / svg）到 .project-os/exports/，返回写入路径", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::projects::map_export(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "kind")?, crate::routes::need_str(&params, "content")?).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_review_diff", module: "review", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }, RouteParam { name: "scope", ts: "string" }, RouteParam { name: "turn", ts: "number | null" }, RouteParam { name: "path", ts: "string | null" }], result: "unknown", doc: "评审 diff：`scope` 为 `turn`（本回合，可选回合号）/ `all`（全部改动）/ `worktree`（工作区）； 传 `path` 时只返回该文件的 diff 与文件条目。", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::review::task_review_diff(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?, crate::routes::need_str(&params, "scope")?, crate::routes::opt_u64(&params, "turn")?.map(|v| v as u32), crate::routes::opt_str(&params, "path")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_review_tree", module: "review", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }, RouteParam { name: "path", ts: "string | null" }], result: "unknown", doc: "只读列目录：返回 `{ path, entries: [{ name, kind, size }], truncated }`。", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::review::task_review_tree(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?, crate::routes::opt_str(&params, "path")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_review_file", module: "review", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }, RouteParam { name: "path", ts: "string" }], result: "unknown", doc: "读取单文件内容（≤512KB，二进制只回大小与标记）。", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::review::task_review_file(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?, crate::routes::need_str(&params, "path")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_terminal_open", module: "review", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }, RouteParam { name: "cols", ts: "number | null" }, RouteParam { name: "rows", ts: "number | null" }], result: "unknown", doc: "打开（或复用）任务 worktree 内的交互式终端。", local_only: true },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::review::task_terminal_open(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?, crate::routes::opt_u64(&params, "cols")?.map(|v| v as u16), crate::routes::opt_u64(&params, "rows")?.map(|v| v as u16)).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_terminal_write", module: "review", params: &[RouteParam { name: "terminal_id", ts: "string" }, RouteParam { name: "data", ts: "string" }], result: "unknown", doc: "向终端写入数据（base64 编码的字节）。", local_only: true },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::review::task_terminal_write(crate::routes::need_str(&params, "terminal_id")?, crate::routes::need_str(&params, "data")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_terminal_resize", module: "review", params: &[RouteParam { name: "terminal_id", ts: "string" }, RouteParam { name: "cols", ts: "number" }, RouteParam { name: "rows", ts: "number" }], result: "unknown", doc: "调整终端窗口尺寸。", local_only: true },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::review::task_terminal_resize(crate::routes::need_str(&params, "terminal_id")?, crate::routes::need_u64(&params, "cols")? as u16, crate::routes::need_u64(&params, "rows")? as u16).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_terminal_close", module: "review", params: &[RouteParam { name: "terminal_id", ts: "string" }], result: "unknown", doc: "关闭终端会话并清理子进程。", local_only: true },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::review::task_terminal_close(crate::routes::need_str(&params, "terminal_id")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_terminal_attach", module: "review", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }], result: "unknown", doc: "回到审查页签时恢复已有的终端会话（含 200KB 环形缓冲回放）。", local_only: true },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::review::task_terminal_attach(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_pr_prepare", module: "review", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }], result: "unknown", doc: "准备创建 PR：分支 / 基准 / 远端 / 平台 / 领先提交数 / gh 可用性 / 创建页链接与默认文案。", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::review::task_pr_prepare(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_pr_push_open", module: "review", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }, RouteParam { name: "title", ts: "string" }, RouteParam { name: "body", ts: "string" }], result: "unknown", doc: "推送分支并返回打开 PR 创建页的链接（浏览器由前端 `openUrl` 打开）。", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::review::task_pr_push_open(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?, crate::routes::need_str(&params, "title")?, crate::routes::need_str(&params, "body")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_pr_create_gh", module: "review", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }, RouteParam { name: "title", ts: "string" }, RouteParam { name: "body", ts: "string" }], result: "unknown", doc: "用本机 `gh` 直接创建 PR（body 走 stdin，60 秒超时）。", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::review::task_pr_create_gh(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?, crate::routes::need_str(&params, "title")?, crate::routes::need_str(&params, "body")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "policy_info", module: "settings", params: &[RouteParam { name: "root", ts: "string" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::settings::policy_info(crate::routes::need_str(&params, "root")?);
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "policy_init", module: "settings", params: &[RouteParam { name: "root", ts: "string" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::settings::policy_init(crate::routes::need_str(&params, "root")?).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "app_paths", module: "settings", params: &[RouteParam { name: "root", ts: "string | null" }], result: "unknown", doc: "", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::settings::app_paths(crate::routes::opt_str(&params, "root")?);
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "diagnostics_export", module: "diagnostics", params: &[RouteParam { name: "root", ts: "string | null" }], result: "unknown", doc: "生成脱敏诊断包 JSON（版本 / 系统 / 监听地址 / WS 事件 / 失败 outbox / Agent 摘要 / 日志尾部），返回 { path, size, createdAt }", local_only: true },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::diagnostics::diagnostics_export(host, crate::routes::opt_str(&params, "root")?).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "tasks_list", module: "tasks", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "limit", ts: "number | null" }, RouteParam { name: "offset", ts: "number | null" }], result: "unknown", doc: "任务列表摘要；limit / offset 缺省返回全量（向后兼容）", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::tasks::tasks_list(crate::routes::need_str(&params, "root")?, crate::routes::opt_u64(&params, "limit")?, crate::routes::opt_u64(&params, "offset")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "tasks_export_json", module: "tasks", params: &[RouteParam { name: "root", ts: "string" }], result: "unknown", doc: "导出任务与元数据为 JSON 文件，返回 { path, count }", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::tasks::tasks_export_json(crate::routes::need_str(&params, "root")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_detail", module: "tasks", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }], result: "unknown", doc: "按需拉取单个任务完整详情（含回复历史 / 最近回复 / 知识候选）；列表接口不再返回这些重型字段，详情页与弹窗需要时调用本命令", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::tasks::task_detail(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_upsert", module: "tasks", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "task", ts: "unknown" }], result: "unknown", doc: "", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::tasks::task_upsert(host, crate::routes::need_str(&params, "root")?, crate::routes::need_value(&params, "task")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_delete", module: "tasks", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }], result: "unknown", doc: "", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::tasks::task_delete(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_archive", module: "tasks", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "ids", ts: "string[]" }, RouteParam { name: "archived", ts: "boolean" }], result: "unknown", doc: "", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::tasks::task_archive(host, crate::routes::need_str(&params, "root")?, crate::routes::need_vec_str(&params, "ids")?, crate::routes::need_bool(&params, "archived")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_archive_finished", module: "tasks", params: &[RouteParam { name: "root", ts: "string" }], result: "unknown", doc: "一键归档所有已结束的任务（已合并 / 已完成 / 已终止 / 执行失败）", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::tasks::task_archive_finished(host, crate::routes::need_str(&params, "root")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_delete_many", module: "tasks", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "ids", ts: "string[]" }], result: "unknown", doc: "批量清理任务：只允许删除已归档且未在执行中的任务", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::tasks::task_delete_many(host, crate::routes::need_str(&params, "root")?, crate::routes::need_vec_str(&params, "ids")?).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_recover_orphans", module: "tasks", params: &[RouteParam { name: "root", ts: "string" }], result: "unknown", doc: "启动 / 打开项目时回收孤立任务：上次进程退出后仍停在 running 的任务标为失败； 同时做一次运行中任务的连接检测（刷新任务页即可在活动 / 对话里看到是否已重新连接）", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::tasks::task_recover_orphans(host, crate::routes::need_str(&params, "root")?).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_cancel", module: "tasks", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }], result: "unknown", doc: "取消正在执行的任务：向 Agent 发 session/cancel（由 session 执行器处理）， 若任务不在本进程执行（孤立 running）则直接按已终止回收", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::tasks::task_cancel(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_interject", module: "tasks", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }, RouteParam { name: "text", ts: "string" }], result: "unknown", doc: "任务执行中插话：补充指令立即注入当前会话（打断当前回合，在同一上下文里继续完成）", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::tasks::task_interject(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?, crate::routes::need_str(&params, "text")?).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_checkpoints", module: "turns", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }], result: "unknown", doc: "某任务的回合检查点（无记录时返回空结构）", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::turns::task_checkpoints(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_checkpoint_diff", module: "turns", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }, RouteParam { name: "turn", ts: "number" }], result: "unknown", doc: "某个回合相对上一回合的 diff 文本", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::turns::task_checkpoint_diff(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?, crate::routes::need_u64(&params, "turn")? as u32).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_checkpoint_revert", module: "turns", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }, RouteParam { name: "turn", ts: "number" }], result: "unknown", doc: "回退到第 `turn` 回合结束时的文件状态。  安全约束（在改动任何文件之前校验，任一不满足直接拒绝）： - 任务不在执行中、不在解决合并冲突； - 任务 worktree 仍存在、没有未解决冲突、没有未提交改动； - 快照对象仍在对象库", local_only: false },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::turns::task_checkpoint_revert(host, crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?, crate::routes::need_u64(&params, "turn")? as u32).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "task_journal", module: "turns", params: &[RouteParam { name: "root", ts: "string" }, RouteParam { name: "id", ts: "string" }, RouteParam { name: "limit", ts: "number | null" }], result: "unknown", doc: "任务的事件日志 + outbox 收尾任务 + 两个里程碑的时间点", local_only: false },
        handler: |_host, params| Box::pin(async move {
        let out = crate::commands::turns::task_journal(crate::routes::need_str(&params, "root")?, crate::routes::need_str(&params, "id")?, crate::routes::opt_u64(&params, "limit")?.map(|v| v as usize)).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    // 以下远程接入命令的 Rust 函数名与契约命令名不同（remote_get / remote_set / pair_start / devices / revoke），
    // 生成脚本按命令名匹配不到签名，这里按旧表手工保留绑定。
    Route {
        spec: RouteSpec { name: "service_remote_get", module: "remote", params: &[], result: "unknown", doc: "读取远程接入偏好与当前监听状态（总开关 / 监听方式 / 网卡 IP / 端口 / 实际监听地址 / 可访问地址）", local_only: true },
        handler: |host, _params| Box::pin(async move {
        let out = crate::commands::remote::remote_get(host).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "service_remote_set", module: "remote", params: &[RouteParam { name: "enabled", ts: "boolean" }, RouteParam { name: "mode", ts: "string" }, RouteParam { name: "ip", ts: "string" }, RouteParam { name: "port", ts: "number" }], result: "unknown", doc: "保存并应用远程接入配置：持久化偏好并重绑监听", local_only: true },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::remote::remote_set(host, crate::routes::need_bool(&params, "enabled")?, crate::routes::need_str(&params, "mode")?, crate::routes::need_str(&params, "ip")?, crate::routes::need_u64(&params, "port")? as u16).await.map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "service_pair_start", module: "remote", params: &[], result: "unknown", doc: "生成 6 位配对码（5 分钟有效、一次性）；远程未开启时拒绝", local_only: true },
        handler: |host, _params| Box::pin(async move {
        let out = crate::commands::remote::pair_start(host).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "service_devices", module: "remote", params: &[], result: "unknown[]", doc: "列出已配对设备（设备名 / 首次连接 / 最近连接 / 来源 IP，时间戳为毫秒）", local_only: true },
        handler: |host, _params| Box::pin(async move {
        let out = crate::commands::remote::devices(host).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
    Route {
        spec: RouteSpec { name: "service_device_revoke", module: "remote", params: &[RouteParam { name: "id", ts: "string" }], result: "boolean", doc: "撤销设备：删除令牌并踢掉活动 WebSocket 连接", local_only: true },
        handler: |host, params| Box::pin(async move {
        let out = crate::commands::remote::revoke(host, crate::routes::need_str(&params, "id")?).map_err(crate::routes::internal_err)?;
        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)
        }),
    },
];
