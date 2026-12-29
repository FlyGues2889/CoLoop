# 任务控制与合并门禁

说明 0.2.0 起任务扩展元数据、取消 / 恢复 / 继续会话、测试门禁、Agent 自检有效期与探测隔离的规则；0.3.0 起补充运行态文件移出版本控制、前置任务校验、提交后自动同步主分支与预检、终态 worktree 清理；后续版本补充任务结算状态 settlement、outbox uncertain 与人工重试 / 确认、继续会话复用范围、上下文清单 manifest、Agent 四段检查点与日志诊断包。适用于排查“为什么不能合并 / 为什么要求重新自检 / 任务状态为什么变了”这类问题。

## 任务扩展元数据

任务的基础字段仍由 `coloop-core` 写入 `.project-os/tasks.json`。新增字段不进该文件，而是按任务 id 存在 `.project-os/task-meta.json`，读取任务时再合并进返回结果。

| 字段 | 类型 | 含义 |
|---|---|---|
| `category` | string | 任务分类，预设：修复、新增、删除、优化、重构、文档，也可自定义 |
| `archived` / `archived_at` | bool / 秒级时间戳 | 是否归档及归档时间 |
| `started_at` / `ended_at` | 秒级时间戳 | 最近一次派发或继续会话的开始与结束时间，用于计算耗时 |
| `gate_result` | object \| null | 最近一次测试门禁结果，结构见下文 |
| `merge_state` | object \| null | 任务分支与主分支冲突待解决时记录 `main_head`、冲突文件与开始时间；完成后清空 |
| `precheck` | object \| null | 最近一次自动同步主分支后刷新的合并预检（目标分支、是否无冲突、冲突文件与说明） |

### 分类与标题的拆分规则

- 新建或编辑时保存的 `title` 若不是预设分类名，按标题原样使用。
- `title` 为空、等于「未命名任务」或仍是预设分类名（含旧数据里的「增加功能」）时，标题取任务说明压缩空白后的前 30 个字符，超出加省略号；任务说明也为空时退回分类名。
- 旧数据兼容：`tasks.json` 里 `title` 恰好是预设分类名（修复、新增、增加功能、删除、优化、重构、文档），且元数据里没有 `category` 时，分类取该名字（「增加功能」记为「新增」），标题按上一条从任务说明派生。旧文件不需要手工迁移，下一次保存该任务时写回新结构。

### 运行态文件与自动迁移

`tasks.json`、`memory.json`、`knowledge.json`、`knowledge.md`、`task-meta.json`、`gates.json`、`unattended.json`、`map-snapshots.json`、`skills/`、`exports/`、`audit/` 由 CoLoop 自身反复改写，属于本机运行状态：统一写入 `.gitignore`，不随任务自动提交，也不参与合并前的状态文件提交。

打开旧仓库时，`project_open` 会自动执行一次迁移：

1. 列出 `.project-os/` 下仍被 Git 跟踪的运行态文件，执行 `git rm --cached` 取消跟踪（本地文件原样保留）。
2. 把缺少的忽略规则补进仓库根 `.gitignore`。
3. 用一个提交（`chore(coloop): 运行态文件移出版本控制`）落下迁移结果；暂存区已有其它改动时跳过并保持现状，避免误提交用户内容。

迁移是幂等的：已迁移的仓库再次打开不会再产生提交。`policy.json`、`sectors.json`、`integrations.json` 属于项目配置，仍随 Git 版本化。

## 任务取消、孤立回收与继续会话

### 取消执行

前提：任务状态为 `running`。

1. 点击「取消执行」后，若任务由当前进程派发，后端向 Agent 发送 `session/cancel` 通知，并拒绝该任务当前挂起的权限请求、清掉它的无人值守批量放行标记。
2. Agent 在 10 秒宽限时间内自行退出则正常收尾；超时仍未退出，终止其进程。
3. 取消后任务状态为 `terminated`，`last_error` 为空，备注追加「已取消执行」，`session_id` 保留。
4. 若任务不在当前进程中执行（例如上次运行遗留的孤立任务），直接标为 `terminated` 并备注「任务不在执行中，已按孤立任务终止」。

取消不是回滚：任务分支和 worktree 里已产生的改动保留。

### 孤立任务回收

应用退出或重启时，正在执行的任务没有机会写入结束状态。打开项目时，任务页会调用 `task_recover_orphans`：

- 当前进程正在执行的任务不受影响。
- 其余状态为 `running` 的任务改为 `failed`，`last_error` 写「应用退出或重启，执行被中断（可重新派发或继续会话）」，并记录 `ended_at`。

### 继续会话

前提：任务有 `session_id`，状态为 `failed`、`terminated` 或 `review`，且当前没有在执行或处理中。

- 继续会话时先通过 ACP `session/load` 载入原会话（Agent 需在能力声明中支持 `load_session`），再发送续聊指令：用户在弹窗里填写的补充说明；未填写时取上次的 `last_error`，再没有则用「上一次执行被中断」。
- 续聊指令之后附上原任务说明，避免 Agent 丢掉上下文。
- 原 `session_id` 保留；只有 Agent 返回新的会话 id 时才覆盖。
- 状态流转与派发一致：进入 `running`，结束后按结果落在 `review` / `failed` / `terminated` 等状态。

## 权限预设

任务的自动放行程度由权限预设控制，四档：

| 档位 | 行为 |
| --- | --- |
| 受监督（`supervised`，默认） | 工作区内读取放行，其余一律询问；高危、跨板块都问 |
| 自动接受修改（`accept_edits`） | 工作区内普通修改自动放行；命令、网络等仍询问，高危、跨板块仍问 |
| 自动（`auto`） | 读取 / 修改 / 命令 / 网络的非高危请求自动放行；高危、跨板块仍问 |
| 完全访问（`full`） | 全部自动放行（含高危、跨板块），范围申请直接回复无需申请 |

- 裁决顺序：项目策略硬规则（`deny` 永远拒绝，预设不能越过）→ 板块沙箱 → 预设档位。
- 生效档位：任务显式预设 > 旧无人值守任务（映射 `full`）> 项目默认预设（`memory.json` 的 `default_permission_preset`）> 受监督。
- 预设只影响 `ask` 裁决，不改写 `.project-os/policy.json`；会话内「本会话无限制」与自检模式语义保持不变。
- 旧 `.project-os/unattended.json` 仅兼容读取，界面不再提供独立的无人值守开关；新命令 `task_set_permission_preset` 把档位写入任务元数据。

## 合并测试门禁

### 配置

在分支详情的「配置命令」里填写，或直接编辑 `.project-os/gates.json`：

```json
{
  "lint_command": "pnpm lint",
  "test_command": "pnpm test"
}
```

- 两项都可选，至少填一项即启用门禁；都留空或 `gates.json` 不存在表示**未配置门禁**：点击合并会先弹出警告确认，确认「仍然合并」后可继续合并；取消则停在待审查。
- 保存时会去掉首尾空白。

### 运行

在分支详情点击「运行测试」，后端在任务 worktree（不存在时退回项目根目录）依次执行：

1. `lint_command`（检查）
2. `test_command`（测试）

规则：

- Windows 下用 `cmd /D /S /C <命令>` 执行，其它平台用 `sh -c <命令>`。
- 每条命令都以 `CARGO_INCREMENTAL=0` 执行，任务分支的门禁不产生增量编译缓存（主仓库手动开发不受影响）。
- 单条命令超时 900 秒，超时后终止进程并记为未通过。
- 两条命令都会执行，不会因检查失败跳过测试。
- 每条命令保留退出码、耗时与输出尾部最多 3000 个字符（截断处在开头加 `…`）。
- 任务执行中（`running`）不能运行门禁。
- 每次运行都记录当时任务分支的 HEAD 提交。

### 结果

结果写入 `task-meta.json` 的 `gate_result`：

```json
{
  "passed": true,
  "head": "9f2c1e…",
  "ran_at": 1797700000,
  "lint": { "command": "pnpm lint", "passed": true, "exit_code": 0, "output": "", "duration_ms": 1840, "timed_out": false },
  "test": { "command": "pnpm test", "passed": true, "exit_code": 0, "output": "…", "duration_ms": 9120, "timed_out": false },
  "note": "lint 通过（1.8s）；test 通过（9.1s）"
}
```

未配置的命令对应字段为 `null`。

### 合并判定

合并（包括任务合并与分支合并）前检查以下条件；已配置命令时任一不满足即拒绝并返回原因：

| 情况 | 结果 |
|---|---|
| 未配置门禁（`gates.json` 缺失或检查 / 测试命令都为空） | 前端先弹警告确认：确认「仍然合并」后放行（请求带 `allow_unconfigured_gate: true`），取消则拒绝 |
| 已配置命令，但从未运行 | 拒绝：尚未运行 |
| 最近一次运行未通过 | 拒绝：附 `note` |
| 运行时记录的 HEAD 与任务分支当前 HEAD 不同（或记录为空） | 拒绝：结果已过期，需重新运行 |
| 最近一次运行通过且 HEAD 一致 | 放行 |

门禁对所有任务分支合并生效，包括没有领先提交（无改动）的分支；后端在 `task_merge` 与 `branch_merge_run` 里都做同样校验。`allow_unconfigured_gate` 只对「完全未配置」生效，不能跳过已配置命令后的未运行 / 未通过 / 过期检查；确认跳过后合并结果的备注会记录「测试门禁未配置，已确认跳过」。

分支列表与分支详情在检测到门禁状态时同步显示「未配置 / 尚未运行 / 未通过 / 已通过」；已配置但尚未运行或未通过时禁用合并按钮，未配置时按钮可点并弹警告确认。

### 前置任务校验（refs）

任务的 `refs` 视为前置任务。后端在以下两处校验，任一前置任务不是 `merged` / `completed`（或 id 不存在）即拒绝并列出未完成项：

- **派发 / 重新派发**（`task_dispatch`）：新派发前校验；询问类只读任务不校验；「继续会话」不受限，便于处理已存在任务的遗留问题。
- **合并**（`task_merge`、`branch_merge_run` 中关联了任务的分支）：合并前校验。

本任务合并或标记完成后，仍按原规则把 `refs` 引用的任务级联标记为已完成。

### 提交后自动并入主分支并刷新预检

任务执行结束自动提交（`task_dispatch` 收尾）或手动提交（`task_commit`）后，后端自动执行：

1. 用 `git merge-base --is-ancestor` 判断任务分支是否已包含最新主分支；已包含则跳过合并。
2. 未包含时在任务 worktree 中并入主分支（`git merge <主分支>`，无冲突时产生合并提交，分支不再漂移）。
3. 重新计算合并预检并写入 `task-meta.json` 的 `precheck`，同时清掉旧的 `merge_state`。
4. 已配置测试门禁时自动在任务 worktree 重跑检查 / 测试命令并更新 `gate_result`（分支 HEAD 未变且上次已通过时不重复跑）。
5. 并入出现冲突时放弃合并、工作区保持干净，记录 `merge_state`（主分支 HEAD 与冲突文件），返回提示交由「让 Agent 解决冲突」流程处理；此时任务分支未更新，预检不会标记通过。

## 任务分支的磁盘占用

任务分支与 worktree 只存放源码，构建产物与依赖统一共享，避免每个任务分支各存一份：

- 仓库根本地 `.cargo/config.toml`（不入库，模板见 `.cargo/config.toml.example`）可把 `target-dir` 指向本机共享目录，主仓库、三个 crate 与所有任务 worktree 共用同一份 Cargo 编译缓存。
- 三个 Cargo 清单的 `[profile.dev]` 使用 `debug = "line-tables-only"`，`[profile.dev.package."*"]` 使用 `debug = 0`，缩小共享 target 体积。
- 新建（或复用）任务 worktree 时，如果主仓库有 `node_modules` 且 worktree 的 `package.json`、`pnpm-lock.yaml` 与主工作区一致，会在 worktree 里建 `node_modules` 目录联接指向主仓库，前端依赖零复制。
- 合并或删除分支前先摘掉 `node_modules` 联接；worktree 目录被占用删不掉时，清掉其中的本地 `target` 与 `node_modules` 再摘离分支。
- 打开项目时扫描 `<仓库>.worktrees`，移除未登记在 `git worktree list` 的残留目录（执行中的任务目录与 `_managed` / `_probe` / `_check` 不动）。
- **终态任务 worktree 清理**：状态为 `merged` / `completed` / `terminated` / `failed` 的任务，在任务结束回流、孤立任务回收、手动标记完成、合并成功以及下次打开项目时自动清理 worktree。清理前先把未落盘改动提交到任务分支（提交信息 `task(<id>): <标题>（终态快照）`），worktree 移除后**保留任务分支**；存在未解决冲突或 `merge_state` 时跳过；目录暂被占用时清掉构建产物并摘离分支，同时在任务备注里记录结果。

## Agent 自检有效期与探测隔离

### 有效期

- 安全自检记录的有效期为 7 天。
- 超过 7 天、或记录时间无法解析时按过期处理：Agent 列表显示「已过期」，`ok` 为 `false`、`expired` 为 `true`；派发或继续会话会被拒绝，并提示到「Agent」页重新自检。
- 重新自检通过后立即恢复可用。

### 探测隔离

- 自检（`_check`）与模型探测（`_probe`）的工作目录不再建在项目目录下，改为应用数据目录 `%LOCALAPPDATA%\CoLoop\_probe`、`%LOCALAPPDATA%\CoLoop\_check`。
- 项目目录不会因为自检多出临时文件；探测产生的会话也不进入 Agent 的常规会话历史。

## 协作契约与联合验收

多 Agent 协作按「先定契约 → 拆分任务 → 分头执行 → 联合验收」推进，契约数据与规则如下：

- **契约存储**：`.project-os/contracts.json` 随 Git 版本化，含 `title`、`goal`、`body`（Markdown 方案正文）、`clauses`（`id` / `title` / `owner` / `assertion`）、`version`、`status`（`draft` / `locked`）。
- **审批锁定**：草稿经人工审批后锁定为 `v1`；已锁定契约的标题、目标、方案正文或条款有变更时必须升版保存（编辑弹窗「保存并升版」），不允许原地改写；版本变化后清除该契约旧的联合验收结果。
- **任务绑定**：任务的 `contract_id`、`contract_version`、`contract_clause` 存在 `.project-os/tasks.json`。派发时校验契约已锁定且版本一致，并把契约正文写进任务 worktree 的 `.project-os/contract.md`（与 `knowledge.md` 同为只读注入文件，不计入任务改动、不受板块沙箱阻断）；任务书只包含一句阅读指引与负责条款号。
- **联合验收**：同组任务均无草稿 / 执行中任务后，按契约各条款核对任务分支相对主分支合并基准的 diff，逐条输出通过与否及依据，结果写入 `.project-os/contract-verify.json`（含各分支 HEAD 与验收时的契约版本）。
- **合并阻断**：契约未锁定、版本不一致、联合验收未通过、联合验收结果版本与当前契约版本不一致，或分支在验收后有新提交时，拒绝派发 / 合并；契约升版后，绑定旧版本的任务需重新对齐并重新运行联合验收。

## 任务结算状态 settlement

### 判定口径

结算状态由只读 journal 的派生函数计算，任务列表 enrich、启动孤儿回收与崩溃恢复共用同一判定（`settlement::derive`）；结算字段加在返回结果上，不写回任务存储。

- 进行中任务（`running` / `draft` / `awaiting_approval`）不出结算状态（`null`）。
- 取该任务最近一条 `finalized` 事件及其事务内关联的 outbox 行（`outbox.event_id` 对齐）：
  - 无 `finalized` 且任务已终态（`failed` / `terminated` / `merged` / `completed`）→ `interrupted`；其余仍在流转 → `null`。
  - 任意 outbox 行 `uncertain` → `uncertain`；
  - 任意行 `interrupted`，或存在 pending 且非运行中 → `interrupted`；
  - 有 failed 且有 done → `partial`；全部 failed 也按 `partial` 处理；
  - 全部 done、或 finalized 没有 outbox 行 → `complete`。
- `result_confirmed`：`finalized` 之后存在 `result_confirmed` 事件 → 状态覆盖为 `complete` 且 `confirmed: true`。
- 优先级：confirmed > uncertain > interrupted > partial > complete。

### 返回结构

| 字段 | 含义 |
|---|---|
| `state` | `complete` / `partial` / `interrupted` / `uncertain` |
| `confirmed` | 是否经人工确认（存在 `result_confirmed` 事件） |
| `total` / `done` / `failed` / `interrupted` / `uncertain` / `pending` | 各状态步骤计数 |
| `retryable` | 存在 failed 且步骤属于安全可重试集合（`sync_main`、`verify_acceptance`、`cascade_refs`、`cleanup_worktree`）；uncertain / interrupted 不计入 |
| `confirmable` | `state != complete`，即还可人工确认 |
| `items` | 各步骤 `kind` / `status` / `result`；列表摘要（slim 版本）省略 `items` |

### 文案与消费方

| state | 文案 |
|---|---|
| `complete` | 已完成收尾 |
| `partial` | 部分完成：有步骤失败 |
| `interrupted` | 被中断：有未完成步骤 |
| `uncertain` | 结果不明：外部操作可能已生效，需人工确认 |

结算提示统一带说明「取消只停调度、不撤销已发生动作」；消费方覆盖任务列表 chip、侧栏 / 导航徽标、任务栏通知、DetailNotice、TaskTurnsPanel、ActivityView 审计条目。

## outbox uncertain 与人工重试 / 确认

### uncertain 状态

outbox 状态集合为 `pending | done | failed | interrupted | uncertain`：

- 外部副作用类步骤（`sync_main`、`cleanup_worktree`）中断或超时、无法确认外部操作是否已生效时标 `uncertain`（`mark_outbox_uncertain`），不标 failed。
- uncertain 步骤不进待执行队列，也绝不被当作 failed 自动重试；内部步骤（验收、级联）可重复执行，标 `interrupted`。

### 命令

| 命令 | 行为 |
|---|---|
| `task_outbox_retry(root, id)` | 仅重放安全集合内的 failed 步骤；uncertain / interrupted 不碰；返回 `retried` 步骤与最新 settlement |
| `task_result_confirm(root, id, note?)` | 人工确认外部副作用结果已生效，追加 `result_confirmed` 事件（payload `{ note }`），结算覆盖为 complete；返回最新 settlement |

两个入口放在 DetailNotice / TaskTurnsPanel 的结算提示区。

## 继续会话复用范围（reuse）

- `task_resume` / `task_redispatch` 增加可选参数 `reuse: "previous" | "fresh"`，默认 `previous`；未知值报错。
- `previous`：沿用原口径（上次回复、交接说明、旧分支上下文）。
- `fresh`：不带上轮回复（`last_reply` / 引用回复）、交接说明（handoff / note 中的旧摘要）、旧分支上下文（旧 changed_files / 旧会话不续用 `session/load`）；旧回复仍留在 replies 记录与 journal。
- 接力任务：`fresh` 时丢弃上一回合回复；继续会话 / 重新派发从 `relay_index` 续跑剩余回合。所有弹窗与批量 / 右键入口默认 `previous`。

## 任务上下文清单 manifest

- 组装 dispatch prompt 的同一函数产出 manifest，覆盖 `task_dispatch` / `task_resume` / `task_redispatch` / relay / collab_batch 候选 / 协作组拆任务派发全部路径。
- manifest 结构：`taskId`、`ts`、`mode`（`dispatch | resume | redispatch | relay | collab_candidate`）、`items`（`type`：`task_brief` / `contract_clause` / `knowledge_hit` / `memory_hit` / `ref_reply` / `prev_reply` / `mcp` / `skill`；含 `label`、`source`、`chars`、`summary`）、`totalChars`。
- manifest 写 journal `dispatch_context` 事件（payload 即 manifest）；命令 `task_context_manifest(root, id)` 读取最近一条，无则返回 `null`。任务详情「上下文」小节按时间、模式、条目类型 / 标签 / 来源 / 字符数 / 摘要展示。

## Agent 四段检查点

`list_agents` 为每个 Agent 输出固定顺序的四段检查点，数据来自真实记录；每段带 `status`（`pass` / `fail` / `unknown`）、`detail` 与 `fix`（`label` + `action`：`install` / `rescan` / `check` / `models` / `task` / `none`）：

| 段 | id | 判定口径 |
|---|---|---|
| CLI 已发现 | `cli_discovered` | Agent CLI 路径存在 |
| 自检通过 | `self_check` | 自检记录 ok 且未过期；过期 → fail，修复动作为重新自检 |
| 模型探测可用 | `model_probe` | models 缓存 / 探测结果存在可用模型 |
| 最近一次真实任务成功 | `recent_task` | 最近一条非草稿任务执行成功（completed / merged / review 视为成功，failed / terminated 视为失败，无记录为 unknown） |

AgentsView 按四段展示状态色点、detail 与修复按钮；fix 按钮按 action 调用 run_check / agent_models / cli_status / 新建任务等对应流程。

## 日志与诊断包

- **滚动日志**：`%LOCALAPPDATA%\CoLoop\logs\coloop.log`（其他平台回退 XDG_STATE_HOME 或 temp_dir）；单文件上限 2MB、保留 5 个滚动归档。`init_logging()` 幂等安装 panic hook，panic 消息与位置落盘后仍调用上一个 hook（默认 stderr 输出）；crates 与 src-tauri 下零散 `eprintln!` 收编到日志宏，CLI 面向用户的 stdout 输出保留。
- **诊断包** `diagnostics_export(root?)`：写到应用数据目录 `diagnostics/coloop-diagnostics-<ts>.json`，返回 `{ path, size, createdAt }`。内容含版本、系统信息、监听地址（仅 IP:端口，不含令牌 / 设备令牌 / 配对码）、WS 重连记录、最近失败 outbox（脱敏）、Agent 检查点摘要、日志尾部（≤200 行）；`token` / `secret` / `password` / `api_key` / `authorization` / `bearer` 等键与 32 位以上 hex 长串打码。设置页与连接失败页提供导出入口，结果用 Snackbar 显示保存路径。

## 常见问题

**合并时提示“未配置测试门禁”**
现在会弹出警告确认：确认「仍然合并」即可跳过验证继续合并；希望合并前自动验证，就到分支详情填写检查 / 测试命令并点「运行测试」，通过后后续合并不再弹警告。若之后代码又有新提交，需要再运行一次（自动同步主分支产生的合并提交也会触发自动重跑）。

**合并按钮是灰的，提示“前置任务未完成”**
任务引用了尚未合并或完成的前置任务。先完成并合并前置任务，或在任务编辑里移除引用；合并前与派发前后端都会校验。

**配置了命令但任务详情看不到“运行测试”**
只有关联了任务的分支才显示门禁操作。先在任务页给任务派发并产生分支。

**取消后任务还是 running**
后端最多等待 10 秒宽限时间后强制结束进程；界面会轮询任务列表直到状态落定。若刷新页面后仍停在 `running`，重新打开项目会触发孤立任务回收。

**继续会话报 Agent 不支持加载会话**
该 Agent 没有声明 `load_session` 能力，无法续聊原会话；改用「重新派发」，会从原任务说明新开会话。

**结算显示「结果不明」，怎么办**
外部副作用步骤（如同步主分支、清理 worktree）结果不明时标 uncertain，不会自动重试。先人工核对外部操作是否已生效：已生效点「确认结果」（`task_result_confirm`）覆盖为完成；确有失败步骤且属于安全集合时点「重试失败步骤」（`task_outbox_retry`）；uncertain 步骤本身不会被自动重放。

**继续会话想不带旧上下文**
续聊 / 重新派发时选择「全新开始」（`reuse: "fresh"`）：不带上轮回复、交接说明与旧分支上下文，旧回复仍保留在历史里；默认「复用上次结果」（`previous`）。