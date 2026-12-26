# CoLoop 借鉴 T3 Code 剩余四项（4–7）实施方案

> 状态：待 Fly 批准后实施。项 1–3 已完成：回合 checkpoint + 安全回退、事件日志 + outbox、`lib.rs` 拆分 + RPC 契约 + Provider 注册表。

## 0. 现状基线（只列与这四项相关的）

- **权限**：`.project-os/policy.json`（`default` + 有序 `rules`），内置策略 read 放行、其余 ask，`.project-os/**` / `.codebuddy/**` 拒绝；`policy::dangerous_reason()` 标出高危命令、删除/移除类操作、写 `.git` 内部；判定在 `session.rs` 权限请求回调里：`evaluate` → 板块沙箱 → ask 弹窗（`PermissionDialog.vue`，含「本会话无限制」）。另有任务级「无人值守」（`.project-os/unattended.json`）：`dispatch_to_agent` 写入 `gate.unlimited`，全部放行（含高危、跨板块）。
- **scope MCP**：非只读任务注入内置 MCP（`scope_mcp::server`，同一个 exe 以 `--scope-mcp` 拉起走 stdio），目前只有 `request_extra_scope` 一个工具；通过本机控制通道（127.0.0.1 随机端口 + `COLOOP_CONTROL_TOKEN`）回调桌面端 `handle_scope_request`，批准后写 `taskmeta.extra_scopes` 并更新取消令牌的实时范围。
- **评审**：任务详情现有 回复 / 概览 / 工作 / 回合 四个页签。「工作」只有改动文件名、实时进度和验收结果；diff 能力在 Git 工作台（`BranchChangesPanel.vue`：暂存/未暂存分组 + 单文件 diff）和「回合」页（逐回合 diff）；任务分支相对主分支的 `branch_diff` 只在 Git 工作台；没有任务内文件树、终端、创建 PR（`git_push/fetch/pull` 已有，`gh` / PR 相关代码为 0）。
- **外壳与前端**：110 个 `#[tauri::command]` 在 `src-tauri/src/commands/*`（8 个文件共 29 处 `AppHandle`、28 处 `State<AppState>`），`lib.rs` 1458 行；前端 79 处 `invoke(`（20 个文件直接 import `@tauri-apps/api/core`）、6 处 `listen(`，`src/lib/rpc.js` 已有一层 `invokeRpc`（5 处在用）。Tauri 专属：`pick_cli_file`、`pick_project_folder`（rfd 对话框）、`tauri-plugin-opener`；任务栏/托盘/系统通知在 `taskbar.rs` / `sysnotify.rs`，业务事件靠 `app.emit`（`task-changed`、`task-event`、`permission-request`、`scope-request`、`elicitation-request/resolved`、`boot-progress` 等）。`session.rs` 本身已经通过闭包解耦，没有任何 `AppHandle` 引用，服务化成本可控。

## 1. 总览与实施顺序

| 编号 | 改动 | 主要落点 | 规模 | 新增依赖 |
|---|---|---|---|---|
| 4 | 权限预设（4 档，映射到底层 policy） | `coloop-core::policy` + `session.rs` + 任务表单/安全页/权限弹窗 | 中 | 无 |
| 6 | scope MCP 增加 `delegate_task` 委派工具 | `scope_mcp.rs` + `lib.rs` 控制通道 + taskmeta + 任务列表/详情 | 中 | 无 |
| 7 | 评审体验：审查页（范围 diff / 文件面板 / 内嵌终端 / 创建 PR） | `commands/review.rs` + `TaskReviewPanel` 等前端组件 | 大 | `portable-pty`、`@xterm/xterm`、`@xterm/addon-fit` |
| 5 | Tauri 纯客户端 + 核心本地服务（5A 服务化内核 / 5B 本地 WS + 前端桥 / 5C 远程配对） | 新 crate `coloop-service`、`src-tauri` 瘦身、前端 `src/lib/service.js` 桥 | 很大 | `tokio-tungstenite`、`sha2`、`hex`、`rand`、`rust-embed` |

**顺序：4 → 6 → 7 → 5。** 4/6/7 不动传输层，先拿可见价值；5 放最后一次性把前端 `invoke/listen` 换成服务桥，避免把 4/6/7 的新命令再适配两遍。每项做完都跑 `cargo test`（core / src-tauri）+ `pnpm build` + 更新 CHANGELOG/README/docs。

---

## 2. 项 4：权限预设

### 2.1 四档语义（映射到底层 policy，不改写 `policy.json`）

| 预设 | 行为 | 与现状关系 |
|---|---|---|
| **Supervised 受监督**（默认） | 工作区内 read 放行，其余一律询问；高危、跨板块都问 | 等同现状默认 |
| **Auto-accept edits 自动接受修改** | 工作区内、已选板块内的普通 edit 自动放行；execute / fetch / other 仍问；高危仍问；跨板块仍问 | 新增 |
| **Auto 自动** | 工作区内 read / edit / execute / fetch 的非高危请求全部自动放行；高危仍问；跨板块仍问 | 新增（≈ 去掉高危豁免的「本会话无限制」） |
| **Full access 完全访问** | 全部自动放行（含高危、跨板块，范围申请直接回复「无需申请」） | 等同现有「无人值守」；**不设为默认**（不照搬 T3 的 Full access 默认） |

**判定顺序**（写死为纯函数，可单测）：
1. 路径在工作区外 → 硬拒绝（策略不能放开）。
2. 知识库 / Skill 只读 → 放行（现状）。
3. `policy.evaluate` 命中 `deny` → 永远拒绝（预设不能越过项目策略的拒绝规则）；命中 `allow` → 放行。
4. 结果为 `ask` 时套预设：`accept_edits` 仅 `kind == edit && danger.is_none()` 放行；`auto` 仅 `danger.is_none()` 放行；`full` 无条件放行。
5. 板块沙箱：跨板块在 `supervised / accept_edits / auto` 下仍弹窗（弹窗注明当前预设，提醒可升级 Full）；只有 `full`（及现有 `unlimited`）自动放行跨板块。
6. `allow_all`（弹窗里选的「本会话无限制」）语义不变。
7. 审计 reason 带上预设名，如「权限预设：自动放行（edit）」。

### 2.2 数据与代码

- `crates/coloop-core/src/policy.rs`：
  - `pub enum PermissionPreset { Supervised, AcceptEdits, Auto, Full }`（serde `snake_case`：`supervised | accept_edits | auto | full`），`parse(&str)`、`as_str()`、`label()`、`hint()`。
  - 纯函数 `pub fn preset_allows(preset, info: &PermissionInfo, danger: Option<&str>) -> bool`；再抽一个 `pub fn decide_with_preset(policy, preset, info, danger, sector_outside, allow_all, reject_all) -> (String, String)` 把 `session.rs` 1059–1123 行的裁决逻辑搬进 core（session 只管锁与弹窗），方便对四档 × 各种情况做表驱动单测。
- `crates/coloop-core/src/runner.rs`：`RunRequest` 新增 `pub permission_preset: PermissionPreset`（`#[serde(default)]` = Supervised）→ `session.rs` 存进 `PermState`，裁决处调用 `decide_with_preset`。
- `crates/coloop-core/src/memory.rs`：`ProjectMemory` / `MemoryPatch` 新增 `default_permission_preset: Option<String>`（项目默认档，`memory_save` 直接可用）。
- `src-tauri/src/taskmeta.rs`：`TaskMeta` 新增 `permission_preset: Option<String>`（单独指定时才写）；`enrich_task(s)` 注入 `permission_preset`（生效档位：显式值 → 旧 unattended=true 映射 `full` → 项目默认 → `supervised`）与 `permission_preset_explicit: bool`。
- `src-tauri/src/commands/orchestrator.rs`：`run_kind` 计算处按上面规则求出生效档位，传给 `dispatch_to_agent` → `RunRequest.permission_preset`；`unattended` 继续保留 `gate.unlimited` 不动（新旧两套最终都表现为「全部放行」）。
- `handle_scope_request`：`full`（或 `unlimited`）时直接回「无需申请」，其余预设照旧弹窗。
- 新命令：`task_set_permission_preset(root: String, id: String, preset: String) -> Result<Value, String>`（校验枚举、写 taskmeta、运行中任务注明「下次派发生效」、`emit_task_changed(..., "task_preset", id)`；返回最新任务）。`task_unattended_set` 保留兼容，内部等同设 `full` / 清空。
- `rpc_contract` 重新生成（新增 1 个命令）。

### 2.3 UI 方案（参考现有 M3E 风格）

- **任务表单**（`src/components/tasks/TaskFormFields.vue` 中现在放 `TaskUnattendedField.vue` 的位置，新建/编辑共用）：替换成「权限预设」分段选择（复用现有 chip / `m3e-segmented-button` 形态：`shield`、`edit_document`、`bolt`、`lock_open` 四个 icon + 短名），下方一行动态 supporting text 显示当前档位完整说明；删除原「无人值守」独立开关（`useTaskEditing.js` 的 `toggleUnattended` 改为写预设：新建时 `memory_save({ defaultPermissionPreset })`，已有任务调用 `task_set_permission_preset`）。
- **任务详情「概览」**：在 交付 / 分支 / Worktree 信息块加「权限预设」一行 + `StatusChip`（非 Supervised 时高亮），点击弹出同款单选 `AppDialog` 修改（复用同一 v-model 片段）。
- **`SecurityView.vue`**：在「策略文件」列表上方新增「权限预设」卡片：项目默认档位选择器 + 四档说明列表（icon / 名称 / 映射规则 / 提示），底部一行「项目策略里的拒绝规则与高危确认不会被预设越过」。`policy.json` 原样作为高级规则展示，不写预设进去。
- **`PermissionDialog.vue`**：标题副文案加「当前预设：自动」；当预设是 `accept_edits / auto` 且请求 `dangerous` 时，提示改为「高危操作仍需人工确认（当前预设不放行高危）」；「本会话无限制」按钮保留。
- **`TaskList.vue`**：卡片右上角仅在非 Supervised 时显示一个小 icon chip（tooltip 档位名），不挤占标题。

### 2.4 测试与验收

- core 单测：四档 × {普通 read / 普通 edit / execute / 高危命令 / 跨板块 / `.project-os` 写入 / 工作区外 / allow_all} 表驱动；`policy.evaluate` 的 deny 不被任何预设覆盖。
- taskmeta 兼容：旧 `task-meta.json` 无新字段时默认值正确。
- 手测：新建任务默认 Supervised；切 Auto 后普通命令不弹窗、`rm -rf` 之类仍弹窗；切 Full 后不弹；老无人值守任务在详情显示 Full access，再次保存后迁移为显式 `full`。

---

## 3. 项 6：scope MCP 委派工具 `delegate_task`

### 3.1 工具契约

- 工具名：`delegate_task`（与 `request_extra_scope` 并列，同一个 `--scope-mcp` 进程）。
- 描述：「把一部分工作拆成一个新任务，交给另一个（或同一个）Agent 执行；新任务先进入草稿，等待用户在 CoLoop 中确认并派发，不会立即执行。」
- `inputSchema`：
  - `title: string`（必填，≤ 60 字）——子任务标题；
  - `goal: string`（必填，10–4000 字）——子任务任务书；
  - `acceptance: string[]`（可选，≤ 8 条，每条 ≤ 200 字）——验收标准；
  - `agent: string`（可选，Agent id，默认同当前任务）；
  - `reason: string`（可选，≤ 300 字）——为什么拆、和父任务的关系；
  - `clause_id: string`（可选，协作组条款 id）——仅在父任务带 `contract_id` 时生效，会校验条款存在。
- 不提供路径参数：子任务直接继承父任务的板块范围（父无板块限制则子也无），避免 Agent 借委派给自己扩权。

### 3.2 控制通道与处理流程

- `crates/coloop-core/src/scope_mcp.rs`：控制请求从单一 `ScopeControlRequest` 扩展为带 `op` 的枚举（`#[serde(tag = "op", rename_all = "snake_case")]`：`scope`（旧字段兼容，缺省即 scope）/ `delegate`），共用同一端口与 `COOLOOP_CONTROL_TOKEN`；`call_tool_with` 按 `tools/call` 的 `name` 分流；`ScopeControlClient` 增加 `delegate()`；返回文本直接作为工具结果给 Agent（成功/各类拒绝原因均为可读中文，便于 Agent 调整重试）。
- `src-tauri/src/lib.rs` 控制通道的 HTTP 分发增加 `delegate` 分支 → `handle_delegate_request`（项 5 之后平移进 `coloop-service`）：
  1. 校验 token；父任务必须存在、不是询问/只读任务。
  2. 限制：父任务 `parent_id` 非空 → 拒绝（只允许一层委派，防止递归）；父任务名下未归档子任务 ≥ 5 → 拒绝；标题/goal 裁剪并校验长度；`acceptance` 截断到 8 条。
  3. `agent` 校验：空则继承父任务；非空须为已知 Agent id，否则报错并附可用 id 列表。
  4. 生成 `Task`：`task::new_task_id()`、`status = "draft"`、`title / goal / acceptance`（转 `AcceptanceItem`）、`agent`、`sectors` 继承父任务、`sector_mode` 继承、`contract_id / contract_clause` 继承（`clause_id` 覆盖时校验契约里有这条款）。
  5. `taskmeta::update`：写 `parent_id = 父任务 id`、`delegate_reason`、`category` 继承父任务分类。
  6. `journal::append` 新事件 `task_delegated`（payload：`child_id`、`parent_id`、`title`）；`emit_task_changed(..., "task_delegated", 子任务 id)`；`notice` 系统通知「CoLoop · Agent 委派了新任务」。
  7. 返回给 Agent 的文本：新任务标题、短 id、状态草稿、「等待用户批准并派发，请不要假设它已开始执行；你可以继续完成父任务中不依赖它的部分」。

### 3.3 数据与 UI

- `src-tauri/src/taskmeta.rs`：`parent_id: Option<String>`、`delegate_reason: String`；`enrich_tasks` 一次性构建 id→任务映射，注入 `parent_id`、`parent_title`、`delegated: bool`。
- `src/components/tasks/TaskList.vue`：卡片标题旁小 chip「委派」(`account_tree` icon)，tooltip 显示「由 #父任务 委派：reason」；`TaskDetail.vue` 概览加「来源任务」一行，点击切到父任务（用现有选中逻辑）。
- `TasksView.vue`：收到 `task-changed`（reason `task_delegated`）时除刷新列表外 `showSnackbar("Agent 委派了新任务：<标题>")`（遵循 Snackbar 统一规则）。
- `TaskTurnsPanel.vue` 运行记录事件名映射加 `task_delegated → 委派子任务`。
- 协作组：继承 `contract_id` 的子任务自然出现在 `ContractView.vue` 的契约任务列表里；列表行加「由 #父任务 委派」小字，不改契约结构。

### 3.4 测试与验收

- `scope_mcp` 单测：`tools/list` 返回两个工具及参数 schema；`delegate` 参数解析/长度校验；控制请求序列化；工具调用被拒/成功时的文本。
- 控制端单测：正常创建草稿子任务并继承字段；二层委派被拒；第 6 个子任务被拒；非法 agent 报错；询问父任务被拒；指定 `clause_id` 存在/不存在。
- 手测：给一个有板块限制的任务发派发，让 Agent 调用 `delegate_task` → 桌面收到通知、任务列表出现草稿子任务、详情能跳到父任务、契约视图可见；在该子任务里再要求委派 → 工具返回拒绝说明。

---

## 4. 项 7：评审体验（审查页 / 文件 / 终端 / PR）

### 4.1 任务详情新「审查」页签

页签顺序：回复（有回复时）/ 概览 / 工作 / **审查** / 回合（有回合时）。显示条件：任务有 worktree、或 branch、或 `changed_files` 非空。切到该页签才懒加载（同 `useTaskTurns` 的 `detailTab` watch 模式）。

```
┌ 审查 ────────────────────────────────────────────────────────────┐
│ [ 本回合 | 全部改动 | 工作区 ]        [刷新]  [创建 PR]            │
│ ┌ 左栏 ─────────┐ ┌ 右栏 ───────────────────────────────────────┐ │
│ │ [变更文件|文件]│ │  DiffViewer（选中文件的 diff）               │ │
│ │ M  a.ts +3 −1 │ │                                             │ │
│ │ A  b.rs +20   │ │  空态：「这一范围没有文件改动」                │ │
│ │ ├ src/ui/     │ │                                             │ │
│ │ └ README.md   │ │                                             │ │
│ └───────────────┘ └────────────────────────────────────────────┘ │
│ ▸ [终端]  task worktree 内的交互式终端（可折叠抽屉，高 260–320px） │
└──────────────────────────────────────────────────────────────────┘
```

- **范围分段**（`m3e-list variant="segmented"` 或现有 segmented 按钮风格）：
  - 本回合：默认最新一回合；已有回合时旁边给一个小下拉选哪一回合，diff 复用 `task_checkpoint_diff` / `checkpoint::diff_turn`。
  - 全部改动：任务分支相对主分支 merge-base 的整体 diff（新 gitops 函数），文件列表带状态与增删行数。
  - 工作区：worktree 里未提交改动（暂存 / 未暂存分组标签，参考 `BranchChangesPanel` 的分组与图标）。
- **左栏文件面板**：顶部分段「变更文件 (N) / 文件」。
  - 变更文件：`m3e-list-item` 行（状态 icon：`edit` / `add` / `remove` + `baseName` + 增删数字），选中态跟随；点选只在右栏拉该文件 diff。
  - 文件：worktree 只读文件树（懒加载目录，跳过 `.git`、`.project-os`），点文件右栏显示只读内容（等宽、行号、>512KB 或二进制给提示）；顶部面包屑返回上级。
- **响应式**：`grid-template-columns: minmax(220px, 280px) 1fr`；容器宽度 < 980px 时上下堆叠（文件列表最大高 220px 滚动）。终端抽屉始终占满页签宽度。
- **终端抽屉**：工具条显示 worktree 路径、shell 名、清除/重开按钮；正文 xterm，主题吃 M3 变量（背景 `--surface-container-lowest`、前景 `--on-surface`、光标 `--primary`）；切任务/离开页签后后端会话保留，回来重放 200KB 环形缓冲；worktree 被清理或任务删除时自动关闭并提示。
- **创建 PR 弹窗**（`TaskPrDialog.vue`，`AppDialog` `max-width: 560px`，header 用 `.dlg-title/.dlg-sub`）：顶部「源分支 → 目标分支」chips + 远端名；可编辑标题（默认任务标题）与正文（默认生成：任务目标 + 验收清单 checkbox + 变更文件摘要 + 最近提交列表）；主按钮「推送并打开创建页」、次按钮「用 gh 直接创建」（仅检测到 `gh` 且已登录时出现）；无远端时弹窗内联提示「先为仓库配置远端」并禁用按钮；成功后把链接显示在弹窗里可复制。

### 4.2 后端命令

新增 `src-tauri/src/commands/review.rs`（项 5 时随其余模块迁入 `coloop-service`），注册进 handler 并重生成契约：

| 命令 | 说明 |
|---|---|
| `task_review_diff(root, id, scope, turn?, path?)` | 返回 `{ scope, base, head, files: [{ path, status, added, deleted, staged? }], diff, note }`；传 `path` 时 `diff` 只含该文件（未传则合并 diff，上限 300k） |
| `task_review_tree(root, id, path?)` | `{ path, entries: [{ name, kind: "dir"\|"file", size }], truncated }`，只读列目录，路径经 canonicalize 校验必须在 worktree 内（防 `..` / 链接穿越） |
| `task_review_file(root, id, path)` | `{ path, size, binary, truncated, content }`；内容上限 512KB；二进制只回大小 |
| `task_terminal_open(root, id, cols, rows)` | `{ terminalId, cwd, shell }`；复用该任务已有终端或新建（`portable-pty`，worktree 为 cwd，Windows `powershell.exe -NoLogo`，Unix `$SHELL`） |
| `task_terminal_write(terminalId, data)` / `task_terminal_resize(terminalId, cols, rows)` / `task_terminal_close(terminalId)` | 写入 base64 字节 / 调整尺寸 / 结束进程并清理 |
| `task_terminal_attach(root, id)` | `{ terminal?: { terminalId, buffer, alive } }` 回到页签时恢复 |
| `task_pr_prepare(root, id)` | `{ branch, base, remote, host: "github"\|"gitlab"\|"other", ahead, hasUpstream, supported, ghAvailable, compareUrl, defaultTitle, defaultBody }` |
| `task_pr_push_open(root, id, title, body)` | 校验非主分支、存在远端；`git_push(root, Some(branch), true)`；返回 `{ url, pushed }`（GitHub `…/compare/{base}...{branch}?expand=1&title=&body=`，GitLab `…/-/merge_requests/new?merge_request[source_branch]=…`，其它 host 给远端网页地址）；打开浏览器由前端 `openUrl` 负责 |
| `task_pr_create_gh(root, id, title, body)` | `gh pr create --base … --head … --title …`（body 走 stdin），60s 超时；返回 `{ url }` 或明确错误（未安装 / 未登录 / 无权限） |

- 终端输出不走 RPC 请求，走事件：`task-terminal-output` `{ terminalId, data(base64), seq }`、`task-terminal-exit` `{ terminalId, code }`；终端会话表放 `AppState`（项 5 后在 `Host`），应用退出 / 任务删除 / worktree 清理（`cleanup_terminal_task_worktree` 处）统一 kill。
- gitops 新增助手：`branch_diff_range(root, branch, base, max_chars)`（返回文件 numstat/name-status + unified diff，base 取 `merge_base(主分支, branch)`；主分支 = 主仓库当前分支，回退探测 `main/master`）、`worktree_changes(root, worktree)`（porcelain + staged/unstaged 分组）、`parse_remote_host(url)`、`compare_url(remote, host, base, branch, title, body)`（纯函数可测）。`task_pr_prepare` 用 `gh auth status`（缓存 60 秒）判断 `ghAvailable`。
- 终端安全边界：由用户手动在工作台打开，cwd 限定在任务 worktree，以当前用户身份运行、不经过 Agent 权限策略与审计（在 docs 写清楚）；远程连接（项 5）调用 `task_terminal_*` 一律拒绝。

### 4.3 前端文件与样式

- 新增 `src/composables/useTaskReview.js`：scope、选中文件、diff/文件树缓存、终端会话引用（`terminalId`、`onEvent` 订阅）、PR 弹窗状态。
- 新增组件（放 `src/components/tasks/`）：
  - `TaskReviewPanel.vue`：工具条 + 双栏 + 终端抽屉；`inject(TASK_PAGE)` 取 `sel / detailTab / baseName / ago / showError` 等。
  - `TaskReviewFiles.vue`：变更文件列表 / 文件树两态。
  - `TaskTerminalDrawer.vue`：xterm 挂载、`Resize` 尺寸同步、事件订阅、重连 attach。
  - `TaskPrDialog.vue`：创建 PR 弹窗。
- `TasksView.vue` 新增 `hasReview` computed 传入 `useTaskDetail`；`useTaskDetail.js` 的 `detailTabs` 加 `work` 之后、`turns` 之前的 `review` 一项，并 watch 失效时回落 `overview`；`TaskDetail.vue` 加 `<m3e-tab-panel v-if="hasReview" id="task-tab-review" class="detail-panel scroll-y"><TaskReviewPanel /></m3e-tab-panel>`。
- 样式沿用全局 `.tab-block / .file-chip / .quiet / .tiny / .mono` 与 token（`--surface-container-lowest/-low/-container`、`--primary`、`--ok`、`--error`、`--r-md`、`--well`）；xterm CSS 单独引入而不污染全局。

### 4.4 测试与验收

- gitops 单测：`compare_url`（github/gitlab/other/SSH 与 HTTPS 远端 URL）、`branch_diff_range` 文件列表与 merge-base、worktree changes 分组；`parse_remote_host`。
- review 路径校验单测：`..`、绝对路径、跨盘符、符号链接逃逸被拒。
- `task_pr_prepare` 在无远端仓库返回 `supported=false`；有远端（本地裸仓库模拟）时 compareUrl 正确、`task_pr_push_open` 推送成功（用临时 bare repo 测试，不联网）。
- 契约重生成；`pnpm build`；手测：已有任务三范围切换、点文件树看源码、开终端跑 `git status`、无远端时 PR 按钮禁用。

---

## 5. 项 5：Tauri 纯客户端 + 核心本地服务（5A / 5B / 5C）

### 5.1 目标架构

```
┌──────────── Tauri 壳 (coloop.exe) ─────────────┐      ┌──── 浏览器 / 远程设备 ────┐
│ 窗口 / 托盘 / 任务栏 / 系统通知 / 文件对话框     │      │  同一套 Vue SPA (dist)    │
└───────────────┬────────────────────────────────┘      └────────────┬─────────────┘
                │ 进程内启动 + 订阅 notice 事件                       │ HTTP / WebSocket
                ▼                                                   ▼
      ┌──────────────────── crates/coloop-service ─────────────────────┐
      │ Host（状态 / 权限门 / 运行表） · 业务模块（commands / session /   │
      │ orchestrator / taskmeta / gate …） · 事件总线 · 路由注册表 ·     │
      │ 本地服务：GET /v1/identity、WS /v1/rpc、静态页、配对             │
      └───────────────────────────────────────────────────────────────┘
```

### 5.2 5A：服务化内核（业务行为不变）

- 新 crate `crates/coloop-service`（lib），依赖原样搬自 `src-tauri`（`coloop-core`、`agent-client-protocol`、`tokio`、`rusqlite`、`chrono` 等）。
- **搬迁清单**：`src-tauri/src/{session.rs, gate.rs, gitmaint.rs, taskmeta.rs, contract_verify.rs}`、`src-tauri/src/commands/*`（9 个模块 + 新增 `review.rs`）、`lib.rs` 中的 `PermGate / PendingPerm / PendingScope / PendingElicit / AppState / SCOPE_CONTROL 与 scope 控制 HTTP 服务 / dispatch_to_agent / make_ask_handler / make_elicitation_handler / handle_scope_request（含新增 delegate）/ load_unattended 等 / emit_task_changed / RunningGuard / ConfirmGuard`、`rpc_contract.rs`。`coloop-core` 保持纯库不动。
- **`Host` 替代 `AppHandle` / `State<AppState>`**：
  ```rust
  pub struct Host {
      pub state: AppState,                       // gate / running / connections / maintained / integrations
      events: tokio::sync::broadcast::Sender<HostEvent>,
      pub service_id: String,
      pub data_dir: PathBuf,
  }
  pub struct HostEvent { pub name: String, pub payload: serde_json::Value }
  impl Host { pub fn emit(&self, name: &str, payload: Value); pub fn notify(&self, payload: Value); }
  ```
  - 命令签名从 `(app: AppHandle, state: State<'_, AppState>, root: String, …)` 改成 `(host: &Host, root: String, …)`；`app.emit(...)` → `host.emit(...)`，**事件名与 payload 完全不变**。
  - `taskbar_center(&app)` / `notify_status` / `notify_cascaded` 改为发 `notice` 事件（`{ op: "confirm_add" | "confirm_remove" | "running_add" | "running_remove" | "toast", kind, tag, title, body }`）；`taskbar.rs` / `sysnotify.rs` 留在壳里，壳订阅 `Host.events` 后调用原方法，角标去重/焦点判断逻辑不动。
- **壳保留**：`src-tauri/src/{main.rs, lib.rs（大幅瘦身）, taskbar.rs, sysnotify.rs, gate? → 注意 gate.rs 是合并门禁配置不是权限门，迁去 service}`、窗口无边框控制与关闭拦截、`tauri-plugin-opener`、rfd 文件选择（`pick_cli_file`、`pick_project_folder`）、新增 `service_info`（返回 `{ port, token, protocol, serviceId }`）。`main.rs` 的 `--scope-mcp` 分支不变（MCP 子进程仍是同一个 exe）。
- **路由注册表**（`crates/coloop-service/src/routes.rs`）：`macro_rules! define_routes!` 逐条声明
  `tasks_list(root: String) -> Vec<Value> => commands::tasks::tasks_list`，宏展开出：
  - `dispatch(method, params: Value) -> Result<Value, String>`：按参数名取 JSON（兼容 snake_case 与 camelCase，因为 Tauri v2 前端习惯传 camelCase），缺参返回「缺少参数 `x`」；无 AppHandle/State/WebviewWindow 参数的约 108 个方法进表，`pick_*` 两个留壳。
  - `ROUTES: &[RouteSpec]`（`name`、`params` 名与 TS 类型、`result` 类型、`local_only` 标志），供契约生成和远程权限判断用。
  - 初版条目用一次性 Python 脚本从现有 110 个函数签名生成，避免手抄。
- **契约迁移**：`rpc_contract.rs` 改为读 `ROUTES` 渲染 `src/lib/rpcContract.generated.js`（导出 `RPC_COMMANDS / RPC_COMMAND_LIST / RPC_SPECS` 结构保持），`rpc_contract_is_up_to_date` 与 `COLOOP_UPDATE_RPC_CONTRACT=1` 用法不变；删除旧源码扫描逻辑。

### 5.3 5B：本地 WebSocket JSON-RPC 服务 + 前端纯客户端

- **协议**（`tokio-tungstenite`，HTTP 手写解析或共享同一 tokio listener）：
  - `GET /v1/identity`（免认证）：`{"app":"CoLoop","protocol":1,"serviceId":"<随机 16 hex>","version":"0.4.0"}`；客户端先校验身份再发凭据（T3 的做法）。
  - `WS /v1/rpc`：连上后 5 秒内必须发送 `{"op":"auth","token":"…"}`；成功回 `{"op":"welcome","protocol":1,"role":"local"|"remote"}` 并开始推事件，失败 `close(4001)`。请求 `{"id":1,"method":"tasks_list","params":{…}}` → 响应 `{"id":1,"ok":true,"result":…}` / `{"id":1,"ok":false,"error":"…","code":"bad_request"|"forbidden"|"unauthorized"|"not_found"|"internal"}`；事件 `{"event":"task-changed","payload":{…}}`（与旧事件同名同结构）。每连接并发处理请求、按 id 回写；单帧上限 32MB；未认证只允许 `auth` / `ping`。
  - 监听与令牌：默认 `127.0.0.1:45871`（占用则用 `0` 让系统分配），启动后写 `%LOCALAPPDATA%\CoLoop\service.json` `{ port, token(32 hex 随机), pid, protocol, startedAt }`；Tauri 前端通过壳命令 `service_info` 取得 `{port, token}`，不读磁盘。
  - `tauri.conf.json`：`connect-src` 增加 `ws://127.0.0.1:* http://127.0.0.1:*`（devCsp 同改）。
- **前端桥**（新 `src/lib/service.js`）：
  - `initService()`：在 Tauri 内用 `@tauri-apps/api/core` 的 `invoke("service_info")` 取地址与令牌；在浏览器内用 `location.origin` + `localStorage.coloopDeviceToken`（远程配对，见 5C）。建立 WS、`auth`、拿到 `welcome`；自动重连（0.5s → 8s 指数退避，重连后重新 auth，期间请求直接 reject「本地服务未连接」并触发一次全局重连提示）；`call(method, params)`、`onEvent(name, handler)`（多订阅分发）。
  - 兼容门面：`src/lib/tauri.js` 导出 `invoke(method, args)` → `call`，特判壳命令 `service_info / pick_cli_file / pick_project_folder` 走原 Tauri invoke；`src/lib/events.js` 导出 `listen(name, handler)` → `onEvent`（返回 `{ then(unlisten) }` 风格以兼容现有 `await listen(...)` 用法）。用脚本批量替换 20 个文件的 `@tauri-apps/api/core` / `@tauri-apps/api/event` import；`src/lib/rpc.js` 的 `invokeRpc` 改走 `call`（白名单仍由生成契约校验）。
  - `App.vue`：启动时 `await initService()` 后再做首屏加载；失败显示整页「正在连接 CoLoop 本地服务」+ 重试按钮；重连成功通知各视图刷新（发 `coloop:reconnected` window 事件，`useProjectScan` / `useTaskLive` 监听后重新拉取）。
  - `openUrl`：Tauri 环境继续 `@tauri-apps/plugin-opener`，浏览器环境 `window.open(url, "_blank")`（封装到 `src/lib/platform.js`）。
  - 壳的事件桥：业务事件不再 `app.emit` 给前端，只有壳自己消费 `notice`。窗口关闭拦截、托盘、任务栏进度与角标沿用现有代码，从 `Host` 读状态。
- **启动时序**：`setup()` 中 `Host::new()` → `service::start(host.clone(), BindConfig)` 得 `ServerHandle { port, token, service_id }` 存 Tauri State → 窗口加载前端 → 前端 `service_info` → WS。
- **测试**：service 集成测试（临时端口起服务，用 tungstenite 客户端测 identity、未认证被拒、错令牌关闭 4001、auth 成功 welcome、调用 `tasks_list` 参数绑定/缺参错误、事件订阅收到 `task-changed`）；路由表覆盖所有旧 `#[tauri::command]`（除 `pick_*`）；`pnpm build`。

### 5.4 5C：远程接入与配对（默认关闭）

- **设置界面**（`SettingsView.vue` 新增「远程接入」分段，偏好写 `%LOCALAPPDATA%\CoLoop\remote.json`）：
  - 总开关「允许其他设备访问」，默认关；监听方式单选：`仅本机 127.0.0.1`（默认）/ `局域网 0.0.0.0` / `指定网卡 IP`（列出本机非回环 IPv4 及网卡名，Tailscale 网卡会出现在列表里）；端口默认 45871。
  - 「生成配对码」：`service_pair_start`（`local_only`）→ `{ code: "6 位数字", expiresAt, urls: ["http://192.168.x.x:45871", …] }`；界面显示大号等宽配对码 + 地址复制按钮；配对码一次性、5 分钟过期、连续 5 次输错作废。
  - 已配对设备列表（`service_devices`、`service_device_revoke`，均 `local_only`）：设备名、首次/最近连接、来源 IP、移除；撤销后断开该设备的活动 WS 并删除令牌。
- **远程浏览器访问**：
  - 服务在 `/` 托管前端静态资源：`rust-embed` 编译期嵌入 `../dist`（`pnpm build` 已在前）；`cargo test` 期间 `dist` 存在即可；开发时不带前端构建时回退读 `<repo>/dist` 目录，不存在则 `/` 返回说明页。SPA 路由回退 `index.html`。
  - SPA 在浏览器环境启动：无 `localStorage.coloopDeviceToken` → 显示配对页（6 位码 + 设备名）→ `POST /v1/pair { code, deviceName }` → `{ token }`（随机 32 hex；服务端只存 SHA-256 哈希 + 元信息到 `%LOCALAPPDATA%\CoLoop\devices.json`）→ 存 localStorage → 进入正常界面（全部业务 RPC 通过同源 WS，事件同桌面）。
  - 限流：`/v1/pair` 每 IP 每分钟 10 次、全局连续失败 5 次锁 5 分钟；配对只在远程监听已开启时可用。
- **权限模型**：`role = "local"`（service.json 主令牌）或 `"remote"`（设备令牌）；`RouteSpec.local_only` 方法（`service_pair_start`、`service_devices`、`service_device_revoke`、`task_terminal_*`、`chat/cli 重置类管理方法`）远程调用返回 `forbidden`；其余业务方法与桌面一致。多个已认证客户端同时收到事件与弹窗请求，应答先到先得（与现有 gate 语义一致）。
- **WebSocket 握手校验**：浏览器请求 `Origin` 必须是同源（`http://<本机或局域网 IP>:<port>` / `http://localhost:1420` dev）或 `tauri://localhost`；非同源拒绝。
- **明确不做**：公网中继/服务器、移动原生 App、多用户账号。Tailscale 通过系统网卡/绑定指定 IP 使用，docs 给步骤。
- **验收**：默认关闭时仅 127.0.0.1 监听；开启局域网后另一台设备浏览器打开 → 配对 → 看到项目与任务列表，可查看 diff、响应权限/范围/提问弹窗；错码/过期/超次被拒；撤销设备后被踢下线；远程调 `task_terminal_open` 返回 forbidden；桌面端完全不受影响。

---

## 6. 实施节奏、验证与风险

1. **项 4** → `cargo test --manifest-path crates\coloop-core\Cargo.toml --lib` + `src-tauri` 测试 + 契约重生成 + `pnpm build`；更新 CHANGELOG/docs（策略文档补充预设说明）。
2. **项 6** → 上述测试 + 手动 delegate 流程；docs 补充 MCP 工具说明。
3. **项 7** → 上述测试 + 契约重生成 + 手动审查页/终端/PR；docs 新 `docs/review-experience.md`（或并入现有）。
4. **项 5** → 5A 先 `cargo check/test` 全绿 → 5B 全量冒烟（项目打开/扫描、任务 CRUD、派发/审批/合并/冲突、三类弹窗、回合页、审查页与终端、日志、设置）+ service 集成测试 → 5C 双设备手测；docs 新 `docs/local-service-and-remote.md`，CHANGELOG 记入 `0.5.0`（或 0.4.0 下一节）。

**风险与退路**：

- **项 5 改动面最大**：策略是「只搬家、不改业务」——`AppHandle/State` 只换成 `Host`，命令逻辑逐字保留；迁移按模块推进，每迁完一个 crate `cargo check`；命令表脚本生成减少手误。若中途失控，未提交前可按项回滚（先做完 4/6/7 并各自验证，再动 5）。
- **新依赖需要联网**：`tokio-tungstenite / sha2 / portable-pty / rust-embed`（crates.io）与 `@xterm/xterm / @xterm/addon-fit`（npm）。若某一步网络不可用：5B 退化为 HTTP POST + SSE（`EventSource` 浏览器原生，免 WS 依赖）；终端退化为「命令输出面板」（非交互）；PR 走 compare URL 不受影响。遇到阻碍我会先报你确认再换路。
- **正在运行的 `tauri dev`**：Rust 文件变动会让它频繁重编重启，实施前建议先关掉它；联调时我再按需启动。
- **契约文件**：每加/改一条 RPC 都要 `COLOOP_UPDATE_RPC_CONTRACT=1 cargo test --lib rpc_contract` 重生成，不设该环境变量时测试必须通过。
- **性能**：`task_review_diff` 在「全部改动」下全量 diff 上限 300k、单文件 diff 按需拉取；`task_review_tree/file` 有大小与路径校验上限；终端输出 base64 每帧限制大小防止单帧超限。

---

## 7. 需要你拍板的决策点

1. **项 4**：默认 `Supervised`，老「无人值守」数据视为 `Full access`，任务表单用四档预设替换原来的「无人值守」独立开关（不再单独展示）——可以吗？
2. **项 6**：Agent 委派出的子任务一律是**草稿**，等你派发，不自动执行；只允许委派一层，每个父任务最多 5 个子任务——接受吗？
3. **项 7 PR**：采用「推送分支 + 打开 GitHub/GitLab 的创建 PR 页（预填标题正文）」为主，本机有 `gh` 且已登录时额外提供「用 gh 直接创建」；不保存任何 Git 托管平台 token——同意吗？
4. **项 7 终端**：引入 `portable-pty` + `@xterm/xterm`（真实内嵌终端，Windows 走 ConPTY）——同意引这两个依赖吗？
5. **项 5 远程**：按 5C 的范围做（默认关闭；仅本机 / 局域网 / 指定网卡 IP + 6 位配对码 + 浏览器访问；不做公网中继和手机 App）——够用吗？