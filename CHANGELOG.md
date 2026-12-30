# 更新日志

## v0.4.0 — 2026-12-29

### 发布工程、质量门禁与自动更新闭环

- **版本号与发布门禁**：新增 `scripts/bump-version.mjs`，把版本号同步到 `package.json`、`src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json`、`src-tauri/Cargo.lock`（仅 coloop 包，不碰依赖版本）四处，支持 `--check` 校验一致性；新增 `scripts/check-release.mjs`，发布前校验 tag（`v<semver>`）与四处版本一致、CHANGELOG 对应段落非空。
- **Release 工作流（draft → 校验 → publish）**：release.yml 改为 tag 推送触发 → 版本 / CHANGELOG 校验 → 前端构建与单测、三 crate `cargo check` / `cargo test` 与 RPC 契约同步校验 → 构建单文件 exe；先创建 draft release 上传 exe 与 `.sha256`，再回读 GitHub API 核对资产名（`CoLoop-<版本>-windows-x64.exe`）、下载资产摘要与正文首行 `sha256`，全部通过才转为正式发布；任一步失败删除 draft 与临时产物，不留半成品。
- **自动更新加固**：替换脚本生成拆为纯函数并做路径安全引用；替换前备份当前 exe、等待旧进程退出、move 覆盖失败重试；失败时回滚备份、启动旧版、弹出可见错误提示并写 `%TEMP%\coloop-update.log`；补充 sha256 提取、新旧判定、下载哈希校验与取消清理的单元测试。
- **仓库卫生与体积门禁**：`scripts/check-file-size.mjs` 单文件行数门禁（Rust / 前端 ≤ 800 行）；`scripts/check-repo-hygiene.mjs` 扫描本机路径、本机用户名与凭据 / token 泄露；日志与诊断包脱敏，`.cargo` 配置保持本机本地化、不入库。

### 代码拆分、测试基座与 CI 加固

- **单文件 ≤ 800 行治理**：拆分 core（gitops/integrations/project/runner/elicitation/scope_mcp/cli/task/agent/policy）与 service（taskmeta/branches/review/gates/host/session/orchestrator）超长模块，并把 dispatch 的板块范围计算抽为独立 helper；`scripts/check-file-size.mjs` 当前扫描 441 个源码文件全部 ≤ 800 行。
- **格式与静态检查清零**：四个 crate（coloop-core / coloop-service / coloop-cli / src-tauri）均通过 `cargo fmt -- --check` 与 `cargo clippy --all-targets -- -D warnings`；CI 的 Rust job 新增 fmt、clippy 与 src-tauri check/test 步骤。
- **前端测试与 e2e**：Vitest 承接旧 110 条用例并新增 29 条组件单测（共 20 文件 139 用例）；覆盖率门槛 lines 10 / functions 7 / statements 10 / branches 9，CI 改为执行 `pnpm test:unit:coverage`；新增 Playwright Chromium 4 条 mock 冒烟（外壳导航、懒加载分页、命令面板、任务详情与审查/回合空态）并接入 CI。
- **仓库卫生与可移植性**：`scripts/check-repo-hygiene.mjs` 全仓 0 命中；Git 安装路径改由 `ProgramFiles` 环境变量推导；自定义 ACP Agent 配置改为临时文件原子替换写入，避免并发读取截断；移除跟踪的 `.cargo/config.toml` 并提供 `.cargo/config.toml.example`；新增 `.github/PULL_REQUEST_TEMPLATE.md`。
- **Rust 补测、并发加固与覆盖率门禁**：补齐 `task_db`（含 WAL 并发与旧 JSON 迁移，顺手把 SQLite 写事务统一为 `BEGIN IMMEDIATE` 消除并发读→写锁死）、`gitops::tests_3`（分支/标签/暂存/cherry-pick/revert/reset/本地 bare 远端）、`lifecycle_resilience`（运行中取消 / 崩溃断连 / 权限超时 / 孤儿回收）与 `src-tauri::sysnotify` 单测；`verify-release-assets.mjs` 改走 `RELEASE_ID` + API `asset.url` 回读校验 draft 资产并补本地 HTTP 单测；CI 接入 `cargo-llvm-cov` 行覆盖率不降门禁（core ≥ 65% / service `--lib` ≥ 25% / src-tauri `--lib` ≥ 35%）。
- **Rust 测试稳定性**：生命周期 mock ACP 集成测试串行执行，避免共享进程级环境/登记表并发干扰；修复 `wait_retry` 不循环告警并补全拆分后的可见性与导入。

### 本次 11 项改造（v3 提效与多 Agent 协作）

- **CI 门禁与 bundle 预算**：新增 `.github/workflows/ci.yml`，push / PR 到 main 时前端跑 `pnpm build`、前端单测 `pnpm test:unit` 与 bundle 预算检查（`scripts/bundle-report.mjs --check`，入口 JS / CSS gzip 与单 chunk 超预算即失败）；Rust 侧三个 crate 分别跑 `cargo check` / `cargo test`，并执行 `rpc_contract` 同步校验、diff 生成的 `src/lib/rpcContract.generated.js` 防漂移；release.yml 构建前补测试步骤。
- **SQLite 任务存储与迁移 / 导出**：任务与 task-meta 统一落 SQLite（`.project-os/coloop.db`，WAL），按行更新、事务写入、索引与分页查询，去掉旧的全局锁全量读写；旧 `tasks.json` / `task-meta.json` 启动自动迁移，归档作为列记录；保留 JSON 导出命令 `tasks_export_json`。
- **首屏拆包与大视图治理**：协作组 / 分支 / 知识库 / Agent / 设置等非首屏视图改为 `defineAsyncComponent` 懒加载；超长视图拆为子组件与 composable；xterm、markdown 等重依赖按需加载；长任务 / 归档列表接入虚拟滚动；`scripts/bundle-report.mjs` 输出首屏与 chunk 清单并接入 CI 预算门禁。
- **settlement 结算状态与 outbox uncertain / retry / confirm**：任务派生结算状态 `complete / partial / interrupted / uncertain`，来源为 journal 最近一条 `finalized` 事件关联的 outbox，只读不写回任务存储；outbox 新增 `uncertain` 状态（`sync_main`、`cleanup_worktree` 等外部副作用结果不明时使用，禁止自动重试）。新增命令 `task_outbox_retry`（仅重试安全集合内的 failed 步骤）与 `task_result_confirm`（写 `result_confirmed` 事件，结算覆盖为 complete）；全部消费方统一展示，文案含「取消只停调度、不撤销已发生动作」。判定与优先级口径见 [docs/task-control-and-gates.md](docs/task-control-and-gates.md)。
- **对比 / 接力轻量模式**：对比模式一次派发生成 N 个候选任务（独立分支 + worktree，共享任务书 / 板块 / 验收），择优晋升为主任务、其余终止并清理 worktree；接力模式在同一任务、同一 worktree 按有序 Agent 列表顺序执行回合，后一位拿到前一位回复，每回合落检查点与 journal。命令：`collab_batch` / `collab_index` / `collab_promote` / `collab_batch_cancel`；状态机与边界详见 [docs/collab-modes-and-combos.md](docs/collab-modes-and-combos.md)。
- **Agent 组合预设**：`.project-os/agent-combos.json` 随 Git 版本化，按成员集合去重、名称 2–20 字、不携带权限预设；命令 `combo_list` / `combo_save` / `combo_delete`，成员可用性前后端一致探测，不可用显示「当前不可用」及原因，派发、编辑、协作组拆任务、重派等入口均可一键填入。
- **继续任务复用范围 reuse**：`task_resume` / `task_redispatch` 新增 `reuse: "previous" | "fresh"`（默认 `previous`）；`fresh` 不带上次回复、交接说明与旧分支上下文，旧回复仍保留在历史与 journal 中。
- **任务上下文清单 manifest**：组装 dispatch prompt 的同一函数产出上下文清单（任务书、契约条款、知识 / 记忆命中、引用任务回复、上轮回复、MCP / Skill 注入来源），覆盖全部派发路径并写 journal `dispatch_context` 事件；新增命令 `task_context_manifest`，任务详情新增「上下文」小节。
- **Agent 四段检查点与 `/` 命令面板**：`list_agents` 每个 Agent 输出固定四段检查点（CLI 已发现 / 自检通过 / 模型探测可用 / 最近一次真实任务成功），数据来自真实记录，每段带状态与修复动作；全局 `/` 命令面板（新建任务、运行自检、切换项目 / 页面、刷新、导出诊断包等），回车仅填入 / 定位，再次确认才执行。
- **Mock ACP 集成测试与前端单测**：新增可配置 mock ACP CLI 夹件，走与真实 Agent 相同的 runner 与安全链路入口，集成测试覆盖派发 → 权限 → 检查点 → 收尾部分失败 → 继续会话 fresh / previous → 合并门禁 → 对比 / 接力 → 组合；前端用内置 `node --test` 跑 13 个用例文件共 **111** 个用例（taskRules、taskDraft、usageSummary、formReveal、settlement、combos、commandPalette、agentCheckpoints、collabModes 等）；手工回归清单见 [docs/manual-regression.md](docs/manual-regression.md)。
- **滚动日志与诊断包**：滚动日志写 `%LOCALAPPDATA%\CoLoop\logs\`（单文件上限 2MB、保留 5 个滚动归档），收编零散 `eprintln!`，panic 经 hook 落盘；新增命令 `diagnostics_export` 生成脱敏诊断包（版本、系统、监听地址不含令牌、WS 重连记录、最近失败 outbox、Agent 检查点摘要、日志尾部），设置页与连接失败页提供导出入口。

### 新变化

- **服务化内核（5A）**：业务模块、命令、状态、事件、scope 控制通道与任务栏通知桥从 `src-tauri` 迁入新 crate `crates/coloop-service`；`src-tauri` 瘦身为纯壳，只保留窗口显隐居中、关闭拦截、任务栏 / 系统通知、文件选择与本地服务生命周期。新增 `Host` 抽象（持有权限门 / 运行表 / 连接表 / 集成探测等状态与事件广播通道，替代旧 `AppHandle` / `State<AppState>`），业务命令签名改为 `(host: &Host, …)`，事件名与 payload 完全不变。引入路由注册表 `ROUTES`（`routes.rs` + 生成的 `routes_table.rs`）：`dispatch` 按名取参并同时兼容 snake_case / camelCase 键，`local_only` 标记本机专属方法；契约生成改读 `ROUTES` 渲染 `src/lib/rpcContract.generated.js`，`COLOOP_UPDATE_RPC_CONTRACT=1 cargo test rpc_contract` 用法不变。壳在 `setup` 阻塞启动本地服务（默认回环 `127.0.0.1:45871`，占用则系统分配），新增壳命令 `service_info` 返回 `{ port, token, protocol, serviceId }`；业务事件经 WS 推前端，`notice` 事件由壳订阅后映射回原任务栏中心方法。命令逻辑逐字保留，未改业务行为（5C 远程接入命令与设置界面另见下方条目）。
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

- **任务分支存储瘦身**：仓库根本地 `.cargo/config.toml`（不入库，模板见 `.cargo/config.toml.example`）让主仓库、各 crate 与所有任务 worktree 共用一份本机 Cargo target 目录，dev 配置只保留行级调试信息且依赖不生成调试信息；门禁命令以 `CARGO_INCREMENTAL=0` 执行，超时放宽到 900 秒。新建任务 worktree 时若依赖清单与主工作区一致，用 `node_modules` 目录联接共享前端依赖；清理 worktree 前先摘掉联接，目录删不掉时清掉构建产物，打开项目时自动清理 `<仓库>.worktrees` 下未登记的残留目录。
- **探测不再污染会话历史**：Agent 自检与模型探测改在应用数据目录下的独立工作区运行，不再写入项目目录，也不进入 Agent 的会话历史。
- **标记完成保护**：执行中的任务不能手动标记完成，已合并或已完成的任务不能重复标记。
- **交互细节**：所有文本框关闭自动补全与拼写检查；搜索框聚焦不再叠加方框；Snackbar 改用大圆角；无人值守开关随项目记忆保存，说明收进图标提示；界面文案统一精简。
- **文档与版本**：桌面端版本升至 0.2.0；README 同步更新，新增 [docs/task-control-and-gates.md](docs/task-control-and-gates.md) 说明元数据格式、任务控制流程与门禁规则。

> 前端已通过 `vite build`，Rust 侧通过 `cargo check` 与单元测试。桌面窗口内的界面交互、以及真实 Agent 的取消与续聊流程尚未逐项人工回归，待验证。
