# 回合检查点、运行日志与代码组织

整理 0.4.0 引入的三块底层机制：按回合的检查点与安全回退、事件日志 + outbox 收尾编排、后端模块拆分与前后端 RPC 契约。适用于排查「为什么回退后要开新会话」「收尾步骤为什么失败」「为什么多了 `rpcContract.generated.js`」这类问题。

## 回合检查点与安全回退

每轮 Agent 执行结束时，`task_dispatch_impl` 在任务提交之后调用 `coloop_core::checkpoint::capture`，把任务 worktree 的当前文件状态快照成一个隐藏提交，挂到 `refs/coloop/checkpoints/<任务 id>/<回合>`。它不新增任务分支提交，也不移动 HEAD；用临时 `GIT_INDEX_FILE` 读 `HEAD`、`add -A`、再剔除 `.project-os` 临时文件（`git rm --cached --ignore-unmatch`）后 `write-tree`，所以即使这些运行态文件曾被历史提交跟踪，也不会混进快照。

- **存储**：`.project-os/checkpoints.json`（忽略规则见 `gitmaint::RUNTIME_IGNORE_RULES`）。每个任务记录 `turns[]`、`session_desynced`、`reverted_turn` / `reverted_at`。
- **每条检查点**：`turn`、`refname`、`commit`、`tree`、`base_tree`（上一回合快照树，首回合为捕获时 HEAD 的树）、`head`、`at`、`kind`（`dispatch` / `resume` / `redispatch`）、`label`、`session_id`、`agent`、`model`、`stop_reason`、`files[]`（`path` / `status` A-M-D / `added` / `deleted`）、`added` / `deleted`、`reverted_at`。
- **单回合差异**：`diff_turn` 对 `base_tree..tree` 出 patch（上限 300k 字符，超出截断并附提示）。
- **回退**：`revert(root, worktree, task_id, turn)` 先完成全部校验（worktree 存在、无未解决冲突、没有未提交改动、快照对象仍在对象库），再 `git read-tree --reset -u <tree>` 把工作区与暂存区恢复到该回合结束时的状态。任务分支 HEAD 不动，回退出来的差异以未提交改动的形式留在任务分支工作区里；更晚回合的检查点记录与隐藏 ref 一并删除，目标回合标上 `reverted_at`。
- **会话失配**：Agent 的对话无法回退，所以回退后 `session_desynced = true`。下一次「继续会话」时，编排层检测到失配会把 `resume_mode` 转成新会话，并注入交接说明（「注意：此前已把任务文件回退到第 N 回合结束时的状态……」）；新会话一旦拿到 `session_id`，失配标记与 `TaskMeta` 中的对应字段就会被清掉。
- **任务删除**：`forget_task` 删除记录并 `update-ref -d` 清掉该任务的隐藏引用。

桌面端命令（`src-tauri/src/commands/turns.rs`）：

| 命令 | 作用 |
|---|---|
| `task_checkpoints(root, id)` | 任务的检查点列表与失配状态 |
| `task_checkpoint_diff(root, id, turn)` | 单个回合的 diff 文本（300k 上限） |
| `task_checkpoint_revert(app, root, id, turn)` | 先校验任务不在执行中、不在解决冲突、不是询问任务、worktree 还在，再调用 `checkpoint::revert`，同步 `TaskMeta`，写 `checkpoint_reverted` 事件并通知前端；返回最新任务与检查点 |
| `task_journal(root, id, limit)` | 任务的事件日志、outbox 收尾步骤、两个里程碑时间与 pending / failed 数量 |

前端在任务详情的「回合」页签展示（`src/components/tasks/TaskTurnsPanel.vue` + `src/composables/useTaskTurns.js`）：最新回合在上，可展开单回合差异或发起回退确认；回退确认弹窗会写明「任务分支 HEAD 不动」与「会话失配、下次继续会话开新会话」。任务的 `checkpoint_turns` 字段由 `taskmeta::enrich_task(s)` 注入（列表用 `checkpoint::turn_counts` 只读一次存储文件），任务跑过、有检查点或会话失配时才出现「回合」页签。

## 事件日志与收尾 outbox

每个用到事件日志或 outbox 的项目在 `.project-os/journal.db`（SQLite，WAL）维护两张表：`events`（id、ts、task_id、kind、payload）与 `outbox`（id、event_id、task_id、kind、payload、status、attempts、created_at、done_at、result）。`journal::append` 在同一个事务里写事件与随事件产生的 outbox 行，所以「发生了什么」与「还要做什么」不会出现只写了一半的情况。

事件种类：

| kind | 写入时机 |
|---|---|
| `turn_started` | 派发 / 继续会话 / 重新派发真正调用 Agent 之前，payload 含 `kind`、`label`、`model` |
| `turn_ended` | Agent 回合返回后立刻写入（不等收尾），payload 含 `stop_reason`、`error`、`session_id`、`reply_preview`、`label`、`at` |
| `checkpoint_captured` | 成功后写入，payload 含 `turn`、`files`、`added`、`deleted` |
| `finalized` | 冲突校验、提交、状态更新、通知与所有收尾步骤执行后写入，同一事务里按条件排入 outbox |
| `checkpoint_reverted` | 回退成功，payload 含 `turn`、`remaining_turns` |
| `orphan_recovered` | 打开项目回收上次退出时仍为 `running` 的孤儿任务，payload 含 `reason`、`had_turn_ended`、`stop_reason`、`journal_event_id` |

两个里程碑分开记：「provider 回合结束」（`turn_ended`）只代表模型这次返回了；「收尾完成」（`finalized`）代表提交、状态流转、通知、同步主分支、AI 验收、级联引用任务、清理 worktree 这一串都跑过。崩溃恢复看日志判断：`journal::unfinalized_tasks` 找出最后一条生命周期事件是 `turn_ended` 的任务，`recover_orphans` 据此把孤儿任务的 `last_error` 区分为「回合已结束、收尾未完成」与「执行中被打断」，并先调用 `interrupt_pending_outbox` 把遗留的 pending 收尾步骤标成 `interrupted`。

outbox 步骤（`finalized` 时按条件生成）：

| kind | 条件 | 动作 |
|---|---|---|
| `sync_main` | 待审查且提交成功、分支与 worktree 还在 | `sync_task_branch_with_main` |
| `verify_acceptance` | 待审查、非询问任务、有验收标准 | `verify_acceptance_with_ai` |
| `cascade_refs` | 已完成 | `cascade_referenced` |
| `cleanup_worktree` | 失败 / 已终止 / 已完成 | `cleanup_terminal_task_worktree` |

每个步骤跑完通过 `finish_outbox(id, ok, result)` 回写 `done` / `failed` 与结果说明；条件在收尾过程中发生变化而没执行的步骤，最后统一标为 `failed`（「收尾步骤未执行（条件已变化）」），不会永远悬在 pending。前端「运行记录」卡片把 `turn_ended_at` 与 `finalized_at` 两个时间点并排展示，并列出最近的 outbox 状态与事件。

## 后端拆分、RPC 契约与 Provider 注册表

- **`src-tauri/src/lib.rs` 拆分**：原先 5000 多行的单文件按领域拆进 `src-tauri/src/commands/`：`agents`、`audit`、`projects`、`tasks`、`gates`、`orchestrator`、`branches`、`knowledge`、`settings`、`turns`。`lib.rs` 只保留状态定义、托盘 / 窗口 / 事件桥接、`tauri::generate_handler!` 注册与几个根命令（`app_ready`、`run_task`、`answer_permission`、`answer_scope_request`、`answer_elicitation`）。跨模块共享的内部函数（`apply_merge_opt`、`contract_check`、`task_dispatch_impl`、`commit_state_files`、`verify_acceptance_with_ai`、`recover_orphans` 等）以 `pub(crate)` 暴露。
- **RPC 契约**：`src-tauri/src/rpc_contract.rs` 扫描 `src-tauri/src` 下所有 `#[tauri::command]`，把命令名、参数与返回类型（Rust 类型映射为 TS 风格类型）渲染到 `src/lib/rpcContract.generated.js`（`RPC_COMMANDS`、`RPC_COMMAND_LIST`、`RPC_SPECS`）。测试 `rpc_contract_is_up_to_date` 在普通 `cargo test` 下断言生成文件与源码一致，新增 / 改名 / 改签名命令后需运行：

  ```sh
  cd src-tauri
  COLOOP_UPDATE_RPC_CONTRACT=1 cargo test --lib rpc_contract
  ```

  前端 `invokeRpc(name, args)`（`src/lib/rpc.js`）先按 `RPC_COMMANDS` 白名单校验再调用 `invoke`，拼错命令名会在开发期直接报错。
- **Provider Driver / Adapter 注册表**（`crates/coloop-core/src/provider.rs`）：`ProviderDriver` 描述一个 Agent 平台的展示名、来源（受管 / 内置目录 / 自定义）、防篡改能力、是否支持 `session/load` 续接、默认可执行文件、默认参数、默认模型、登录命令与提示；`ProviderAdapter` 是两个实现的统一入口——`ManagedProvider`（`opencode` / `workbuddy` / `dsh` / `doubao` 的画像；`dsh` 不支持续接，`workbuddy` 默认模型 `deepseek-v4.1-flash`）与 `GenericAcpProvider`（内置通用 ACP 目录、自定义 ACP、未知 id）。`agent.rs` 里原本散落的 `is_managed` / `supports_session_resume` / `default_bin` / `default_args` / `default_model` / `login_command` / `login_hint` 改为委托 `provider::driver_of`，`provider::registry()` 供列表展示。