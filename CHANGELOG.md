# 更新日志

## 未发布

### 新变化

- **服务化内核（5A）**：业务模块、命令、状态、事件、scope 控制通道与任务栏通知桥从 `src-tauri` 迁入新 crate `crates/coloop-service`；`src-tauri` 瘦身为纯壳，只保留窗口显隐居中、关闭拦截、任务栏 / 系统通知、文件选择与本地服务生命周期。新增 `Host` 抽象（持有权限门 / 运行表 / 连接表 / 集成探测等状态与事件广播通道，替代旧 `AppHandle` / `State<AppState>`），业务命令签名改为 `(host: &Host, …)`，事件名与 payload 完全不变。引入路由注册表 `ROUTES`（`routes.rs` + 生成的 `routes_table.rs`）：`dispatch` 按名取参并同时兼容 snake_case / camelCase 键，`local_only` 标记本机专属方法；契约生成改读 `ROUTES` 渲染 `src/lib/rpcContract.generated.js`，`COLOOP_UPDATE_RPC_CONTRACT=1 cargo test rpc_contract` 用法不变。壳在 `setup` 阻塞启动本地服务（默认回环 `127.0.0.1:45871`，占用则系统分配），新增壳命令 `service_info` 返回 `{ port, token, protocol, serviceId }`；业务事件经 WS 推前端，`notice` 事件由壳订阅后映射回原任务栏中心方法。命令逻辑逐字保留，未改业务行为；5C 远程接入设置命令与对应界面不在本次范围。
- **权限预设四档**：把任务「无人值守」独立开关替换为「受监督 / 自动接受修改 / 自动 / 完全访问」四档权限预设，映射到底层 policy 裁决，不改写 `policy.json`。core 提供 `PermissionPreset` 纯判定与表驱动单测；任务元数据记录生效档位，旧无人值守数据映射为完全访问；新增命令 `task_set_permission_preset`，权限弹窗、派发确认与任务详情展示当前预设，安全页可设项目默认预设。旧 `task_unattended_set / list` 命令保留兼容。
- **审查页（评审体验）**：任务详情新增「审查」页签，按「本回合 / 全部改动 / 工作区」三档查看 diff，左栏在变更文件列表与只读文件树之间切换；内嵌终端抽屉在任务 worktree 内开交互式 shell（离开页签保留会话、回来回放缓冲），支持推送分支并打开 PR / MR 创建页，或检测到本机 `gh` 且已登录时直接创建，成功链接留在弹窗内可复制。新增命令 `task_review_diff`、`task_review_tree`、`task_review_file`、`task_terminal_open` / `write` / `resize` / `close` / `attach`、`task_pr_prepare`、`task_pr_push_open`、`task_pr_create_gh`。终端为用户手动开启的本地排障 shell，cwd 限定任务 worktree，不经过 Agent 权限策略与审计；任务删除、worktree 清理与应用退出时统一结束子进程。
- **本地服务前端桥（项 5 前端部分）**：业务 RPC 与事件不再直连 Tauri 原生命令，统一走本地服务 WebSocket `/v1/rpc`。新增 `src/lib/service.js`（WS JSON-RPC 客户端：鉴权握手、请求/响应、事件分发、0.5s→8s 指数退避自动重连、浏览器配对换令牌）、`src/lib/tauri.js`（invoke 门面：壳命令白名单 `service_info` / `pick_cli_file` / `pick_project_folder` / `app_ready` 走原生，其余走服务桥）、`src/lib/events.js`（listen 门面，兼容 `await listen(...)` 写法）、`src/lib/platform.js`（环境判断与跨环境 `openUrl`）；`rpc.js` 契约白名单校验不变，透传改走门面。启动先等服务桥连上再加载首屏，失败整页显示连接中/重试，浏览器无令牌时显示 6 位码 + 设备名配对页；重连成功派发 `coloop:reconnected`，项目扫描与任务实时面板自动刷新。所有遮罩（连接中/失败/配对页/启动加载/弹窗）都保留顶部自绘标题栏可拖动与操作，遮罩只覆盖标题栏以下区域；`service_info` 未注册（旧壳/正在重编译）时失败页给出中文提示并保留原始错误详情。新增幂等批量改写脚本 `scripts/apply-service-bridge.mjs`（合并并行改动后统一执行，把 `@tauri-apps/api/core` / `event` 导入替换为门面）。详见 [docs/local-service-and-remote.md](docs/local-service-and-remote.md)。

- **scope MCP 委派工具 `delegate_task`**：非只读任务的内置 MCP 新增 `delegate_task` 工具，Agent 可把一部分工作拆成新任务交给另一个（或同一个）Agent；新任务先进入草稿，等待用户在 CoLoop 中确认并派发，不自动执行。控制通道请求按 `op` 区分 `scope` / `delegate`，兼容旧版无 `op` 的范围申请格式。委派只允许一层（父任务本身已是子任务则拒绝），每个父任务名下未归档子任务最多 5 个；子任务继承父任务的板块范围与契约绑定，Agent 可沿用父任务或指定已知 Agent。任务列表 / 详情 / 协作组行显示委派来源，任务详情可点击跳转父任务，事件日志新增 `task_delegated` 记录。
- **回合检查点与安全回退**：每轮 Agent 执行结束自动把任务 worktree 快照到隐藏 git ref（`refs/coloop/checkpoints/<任务>/<回合>`，记录存 `.project-os/checkpoints.json`），不新增任务分支提交。任务详情新增「回合」页签：按回序列出各回合的文件改动与增删行数，可展开单回合 diff，也可把文件回退到某个回合结束时的状态（`read-tree --reset -u`，任务分支 HEAD 不动，回退差异留在工作区；更晚回合的检查点删除）。Agent 对话无法回退，回退后任务标记「会话已失配」，下次「继续会话」自动改开新会话并带入交接说明。新增命令 `task_checkpoints`、`task_checkpoint_diff`、`task_checkpoint_revert`、`task_journal`。
- **运行事件日志与收尾 outbox**：项目内 `.project-os/journal.db`（SQLite）记录 `turn_started` / `turn_ended` / `checkpoint_captured` / `finalized` / `checkpoint_reverted` / `orphan_recovered` 事件，并在同一事务里为非致命收尾步骤排 outbox（同步主分支、AI 验收、级联引用任务、清理 worktree）。「provider 回合结束」与「收尾完成」拆成两个里程碑：回合结束立刻落日志，收尾各步骤逐个回写 done / failed；崩溃重启回收孤儿任务时区分「回合已结束、收尾未完成」与「执行中被打断」，遗留的 pending 步骤标为 interrupted。前端「回合」页签同时展示运行记录（两个里程碑时间、outbox 状态与最近事件）。
- **后端模块拆分与 RPC 契约**：`src-tauri/src/lib.rs` 从 5000 余行拆为按领域划分的 `src-tauri/src/commands/*`（agents、audit、projects、tasks、gates、orchestrator、branches、knowledge、settings、turns）与 `rpc_contract`。新增 `rpc_contract` 测试扫描全部 `#[tauri::command]` 生成 `src/lib/rpcContract.generated.js`，`cargo test` 校验生成文件与源码同步；前端 `invokeRpc` 先按白名单校验命令名。
- **Provider Driver / Adapter 注册表**：`coloop-core::provider` 统一描述各 Agent 平台画像（展示名、来源、防篡改、是否支持会话续接、默认 CLI / 参数 / 模型、登录命令与提示），`ManagedProvider`（opencode / workbuddy / dsh / doubao）与 `GenericAcpProvider`（内置通用目录 / 自定义 / 未知）实现同一 `ProviderAdapter` 接口，`agent.rs` 改为委托注册表。
- **协作组（契约先行）**：左侧导航新增「协作组」独立入口，按「主 Agent 出方案与契约 → 人工审批锁定 → 按条款拆分任务 → 分头执行 → 联合验收」推进。契约存于 `.project-os/contracts.json`，含接口定义、职责归属、幂等约束与可检断言；派发时注入工作区 `.project-os/contract.md` 并绑定版本，契约升版或联合验收未通过时拒绝派发 / 合并。
- **多平台 ACP 与自定义 ACP 登记**：AgentId 从 4 个受管枚举扩展为动态注册表，内置 Claude Agent、Codex、Gemini CLI、GitHub Copilot CLI、Cursor、Qwen Code、Kimi Code、GLM Agent、MiniMax Code、Cline、Kilo、Kiro CLI、Auggie CLI、Amp、Goose、Junie、Qoder CLI 共 17 个通用 ACP 目录条目（仅在本机已安装时自动发现，不代为下载安装），并支持在 Agent 页添加、编辑、删除任意自定义 ACP CLI；Agent 页按「受管 / 自定义 / 通用目录」分组，配置向导默认只列受管与已安装项。通用 ACP 与受管平台以「通用 ACP」标识区分，仅提供协议级权限回调、板块沙箱与审计，不声明平台级防篡改。
- **ACP 结构化提问（elicitation）**：Agent 发来的 `elicitation/create` 不再被误当作权限请求处理，也不会产生权限裁决。支持表单（文本、数字、整数、布尔、单选、多选，含必填、默认值、范围与长度校验）和 URL 两种模式；非标准参数或非法 `content` 会被安全拒绝，未知方法返回 JSON-RPC `-32601`。
- **提问等待与弹窗队列**：提问挂起时通知前端并弹系统通知「CoLoop · 提问待回答」，实时面板显示「等待你的回答」及摘要；权限确认、范围申请与提问弹窗按到达顺序串行展示。超时自动 `cancel`，自检模式自动 `decline`，任务取消 / 会话结束 / 进程退出时立即取消挂起提问。审计仅记录模式、`message` 摘要与最终动作，不保存用户填写内容。
- **纯文字追问降级**：不支持 `session/load` 或缺少会话 ID 的 Agent 可「带补充说明重新派发」，保留原任务说明与上次回复作为引用；重新派发失败或终止时不清空上一次回复。
- **远程接入设置界面（项 5 前端部分）**：设置页新增「远程」分组，总开关默认关闭，监听方式可选仅本机 / 局域网 / 指定网卡 IP（下拉列本机网卡地址），端口 1–65535，保存并应用后展示当前监听地址与可访问地址（可复制）；远程开启后可生成 6 位等宽配对码，附有效期倒计时与访问地址。已配对设备列表展示设备名、首次 / 最近连接时间与来源 IP，支持二次确认移除并即时踢下线。详见 [docs/local-service-and-remote.md](docs/local-service-and-remote.md)。
- **远程接入后端命令（项 5 后端部分）**：落地 `service_remote_get` / `service_remote_set` / `service_pair_start` / `service_devices` / `service_device_revoke`，均标记 `local_only`。监听偏好（总开关 / 监听方式 / 网卡 IP / 端口）持久化到数据目录 `remote.json`，服务启动时按偏好应用初始监听；`service_remote_set` 校验端口与网卡 IP 后落盘并重绑，重绑失败回滚偏好。下拉网卡列表枚举本机非回环 IPv4 与网卡名（Windows `GetAdaptersAddresses` / Unix `getifaddrs`）；访问地址按当前绑定方式生成。配对码返回毫秒过期时间，设备列表时间戳为毫秒；撤销设备删除令牌并踢掉活动 WebSocket 连接。

### 优化与修补

- **启动加载器露出标题栏**：全局加载器改为只覆盖标题栏以下区域，启动期间仍可拖动窗口与最小化 / 最大化 / 关闭。
- **弹窗遮罩露出标题栏且标题栏可操作**：所有 `AppDialog` 弹窗（`m3e-dialog` 走 `<dialog>.showModal()`）注入 shadowRoot 样式，让对话框与自绘遮罩 scrim 从标题栏下沿开始，不再盖住标题栏；由于 showModal 打开期间对话框以外的文档内容 inert，`App.vue` 在 document 捕获阶段按坐标兜底——模态弹窗打开且按在标题栏区域时仍可拖动窗口与最小化 / 最大化 / 关闭，弹窗本身交互不受影响。
- **侧边栏徽标与运行指示合并**：任务与分支计数徽标改为跟在标签文字后内联排布，不再以绝对定位挂在导航项右上角并向外溢出；任务运行中状态合并进任务徽标（呼吸点 + tooltip 说明执行中数量与未完成总数），每个导航项最多保留一个提示元素。
- **任务栏通知角标不再用点阵字**：覆盖图标数字改用系统 Segoe UI Semibold 灰度抗锯齿渲染（2× 超采样后盒式滤波降采样），按墨迹包围盒居中；`9+` 使用更小字号避免撑出圆面，无法取得 GDI 字形时才回退原 3×5 点阵。

### 文档与验证

- 新增 [docs/turn-checkpoints-and-journal.md](docs/turn-checkpoints-and-journal.md)，说明回合检查点与回退、事件日志与 outbox 收尾编排、后端模块拆分 / RPC 契约 / Provider 注册表。`checkpoints.json`、`journal.db` 加入运行态忽略规则。
- 新增 [docs/acp-elicitation.md](docs/acp-elicitation.md)，说明请求分流、校验上限、等待与取消、前端交互、能力声明与降级流程。
- 新增 [docs/review-experience.md](docs/review-experience.md)，说明审查页三档 diff、文件树、内嵌终端、PR / MR 创建流程与终端安全边界。
- `cargo test --manifest-path crates/coloop-core/Cargo.toml`（含本地 mock ACP Agent 的 `elicitation/create` 端到端往返测试）、`cargo test --lib --manifest-path src-tauri/Cargo.toml` 与 `pnpm build` 均通过；真实 OpenCode / WorkBuddy / DSH / 豆包 的结构化提问与桌面界面交互未人工实测。
- 契约先行与联合验收补充 `contract.rs`、`contract_verify.rs` 与策略放行单测；`cargo test`（core 87 + 集成 1、src-tauri 27）、`cargo check` 与 `pnpm build` 均通过；真实多 Agent 派发与联合验收的端到端桌面流程未人工实测。

## 0.3.0 — 2026-12-22

### 新变化

- **Git 工作台**：分支页从只读分支列表升级为完整 Git 工作台。支持提交图与提交详情、分支与标签引用、工作区状态与文件差异；可暂存 / 取消暂存 / 丢弃改动、提交、Stash、新建 / 切换 / 重命名 / 删除分支、创建与删除标签、拉取 / 推送远端，以及 cherry-pick、revert、reset。合并前先出合并计划（分支改动、主工作区脏文件、重叠与冲突），重叠时支持提交 / 暂存 / 放弃；冲突分支可在隔离 worktree 中手动解决，或交给原任务 Agent 解决，主工作区保持干净。
- **额外修改范围申请（MCP）**：每个非只读任务会带一个仅监听本机的内置 scope MCP 服务。Agent 需要改动任务范围外的文件时，可调用 `request_extra_scope` 发起申请，桌面端弹窗由用户批准或拒绝；批准后的路径加入本任务及后续继续会话的允许范围，受保护路径（`.project-os`、`.git`、`.codebuddy` 等）不可申请。
- **知识库联动本机 MCP 与 Skill**：知识库可扫描各 Agent 已配置的 MCP 与 Skill，汇总成「本机 MCP 与 Skill」段写进 `.project-os/knowledge.md`；项目可用 `.project-os/integrations.json` 复制 Skill 到任务工作区，并按白名单把 MCP 注入任务会话，凭据字段不落盘。
- **运行态文件移出版本控制**：`tasks.json`、`memory.json`、`knowledge.json`、`knowledge.md`、`task-meta.json`、`gates.json`、`unattended.json`、`map-snapshots.json`、`skills/`、`exports/`、`audit/` 统一加入 `.gitignore`，不再随任务提交产生自动提交。打开旧仓库时自动执行迁移：`git rm --cached` 取消跟踪、补全 `.gitignore` 规则并提交一次，本地文件原样保留。
- **合并门禁与前置任务校验（后端强制）**：配置了检查 / 测试命令后必须运行通过，且结果对应的提交就是任务分支当前 HEAD；未配置命令时改为弹出警告确认，确认「仍然合并」后可继续合并（只跳过“未配置”，不能跳过已配置后的未运行 / 未通过 / 过期检查）。任务引用的前置任务（`refs`）必须全部已合并或已完成，否则派发与合并都会被后端拒绝。
- **提交后自动同步主分支并刷新预检**：任务执行结束自动提交或手动提交后，后端自动把最新主分支并入任务分支，刷新冲突预检并自动重跑已配置的测试门禁；并入出现冲突时放弃合并、记录 `merge_state` 与冲突文件，交给「让 Agent 解决冲突」流程。
- **终态任务 worktree 清理**：已合并、已完成、已终止、失败的任务在任务结束或下次打开项目时自动清理 worktree；未落盘的改动先落到任务分支，分支保留，冲突解决中的任务不清理。

### 优化与修补

- **任务详情分支信息**：任务详情「工作状态」里的分支、worktree 与「在分支页查看」改为普通行展示，不再在 `supporting-text` 插槽内嵌套列表条目，避免嵌套 item 的样式与层级问题。

### 文档与配置

- 桌面端、前端包与 `src-tauri` 版本升至 0.3.0；`Cargo.toml`、`package.json` 补充 MIT 许可证声明，仓库新增 `LICENSE`。
- `tauri.conf.json` 启用 `bundle.active`，补齐生产 / 开发环境 CSP（不再为 `null`），并补充应用分类与描述。
- README 覆盖 Git 工作台、内置 MCP 申请、知识库 MCP / Skill 联动、合并门禁与运行态文件规则；[docs/task-control-and-gates.md](docs/task-control-and-gates.md) 同步更新门禁判定、前置任务、自动同步与清理规则。

> Rust 侧 `cargo test --lib`（含运行态迁移、自动同步 / 重跑门禁、冲突记录、终态清理测试）已通过；前端未改动，桌面窗口内的界面交互未重新做人工回归。

## 0.2.0

### 新变化

- **任务分类与标题分开**：分类单独选择或自定义，标题可以留空（默认取任务说明首行）。旧任务读出时自动拆出分类与摘要标题，列表里不再满屏都是「优化」「修复」。
- **任务搜索与排序**：任务列表可按关键词搜索分类、标题、说明、Agent、分支与板块；可按最近更新、最新创建、耗时最长、改动最多或分类排序，筛选新增「已归档」。
- **任务摘要**：列表每项显示分类标签、标题、目标摘要（与标题不重复时）、改动文件数与执行耗时，不点开也能分辨是哪一条。
- **归档与批量清理**：已结束的任务可一键归档，单个任务可归档或取消归档；在「已归档」视图里可一次清空已归档记录。执行中的任务不会被归档或清理。
- **取消执行**：执行中的任务可点击「取消执行」。Agent 在宽限时间内没有停下时强制结束进程，任务标为「已终止」并保留会话。
- **继续会话**：失败、已终止或待审查的任务可沿用原会话继续执行，可附带一句补充说明，不必从头重跑。
- **执行中插话**：任务执行过程中可在工作区直接补充要求，打断当前回合后在同一会话上下文里继续完成，不必先取消再重派。
- **中断任务自动回收**：应用退出或重启后，上次仍在执行的任务在打开项目时标为失败并提示可继续会话；不在当前进程中执行的任务也可直接取消。
- **合并测试门禁**：分支详情可配置检查命令与测试命令，在任务工作区一键运行并查看输出。配置后，只有最近一次运行通过、且测试之后任务分支没有新提交，才允许合并。
- **自检有效期**：Agent 自检结果 7 天内有效。过期后显示「已过期」并阻止派发，重新自检即可恢复。

### 优化与修补

- **任务分支存储瘦身**：仓库根 `.cargo/config.toml` 让主仓库、各 crate 与所有任务 worktree 共用一份 Cargo target 目录（`E:/demo/tauri/Coloop.target`），dev 配置只保留行级调试信息且依赖不生成调试信息；门禁命令以 `CARGO_INCREMENTAL=0` 执行，超时放宽到 900 秒。新建任务 worktree 时若依赖清单与主工作区一致，用 `node_modules` 目录联接共享前端依赖；清理 worktree 前先摘掉联接，目录删不掉时清掉构建产物，打开项目时自动清理 `<仓库>.worktrees` 下未登记的残留目录。
- **探测不再污染会话历史**：Agent 自检与模型探测改在应用数据目录下的独立工作区运行，不再写入项目目录，也不进入 Agent 的会话历史。
- **标记完成保护**：执行中的任务不能手动标记完成，已合并或已完成的任务不能重复标记。
- **交互细节**：所有文本框关闭自动补全与拼写检查；搜索框聚焦不再叠加方框；Snackbar 改用大圆角；无人值守开关随项目记忆保存，说明收进图标提示；界面文案统一精简。
- **文档与版本**：桌面端版本升至 0.2.0；README 同步更新，新增 [docs/task-control-and-gates.md](docs/task-control-and-gates.md) 说明元数据格式、任务控制流程与门禁规则。

> 前端已通过 `vite build`，Rust 侧通过 `cargo check` 与单元测试。桌面窗口内的界面交互、以及真实 Agent 的取消与续聊流程尚未逐项人工回归，待验证。
