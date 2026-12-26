# CoLoop

本地优先的个人多 Agent 协作桌面端。

通过 ACP（Agent Client Protocol）统一接入 OpenCode、WorkBuddy Code、DSH (DeepSeek Harness)、豆包 (Doubao) 四个受管平台，以及 17 个内置通用 ACP 目录条目和任意用户自定义 ACP CLI，以「项目 → 板块 → 任务」组织协作：任务在独立分支与 worktree 中执行，审查后合并；内置 Git 工作台与 MCP 申请通道，日常分支与提交也能在界面里完成。

## 功能

- **地图**：把仓库扫描为「板块」，展示经手 AI、语言构成与板块状态。
- **任务**：分类与标题分开填写（标题留空时取任务说明首行），填写任务书与验收标准，选择 Agent、模型和板块（可多选，不选 = 不限；也可由 Agent 提议板块，经人工审批后开工）。派发后自动建任务分支与 worktree，状态流转为 `draft → awaiting_approval → running → review → merged / completed / terminated / failed`（系统未识别完成时可在任务或分支详情手动「标记完成」），并在「活动」中记录事件流。列表展示分类、目标摘要、改动文件数与耗时，支持关键词搜索、按更新时间 / 创建时间 / 耗时 / 改动文件数 / 分类排序、按状态筛选；执行中的任务可取消，失败、已终止或待审查的任务可在原会话上继续执行；已结束的任务可一键归档，归档后可批量清理。任务可填写引用的前置任务（`refs`），只有前置任务全部已合并或已完成才允许派发与合并，本任务完成时级联把引用的旧任务一并标记完成。任务执行结束或手动提交后，自动把最新主分支并入任务分支、刷新冲突预检并重跑已配置的测试门禁。任务详情按提示词、验收标准、引用 / 关联任务、Agent 信息、涉及板块、工作状态等分区展示，其中工作状态直接列出任务分支与 worktree，并可跳转到分支页查看。
- **回合检查点与运行记录**：每轮执行结束自动快照任务 worktree 到隐藏 git ref（不新增任务分支提交）。任务详情的「回合」页签按回序列出文件改动与增删行数，可展开单回合 diff，也可把文件回退到某回合结束时的状态（任务分支 HEAD 不动；Agent 会话没法回退，回退后标记「会话已失配」，下次继续会话自动开新会话并带交接说明）；同一页签展示运行记录里的「回合结束 → 收尾完成」两个里程碑、收尾 outbox 状态与最近事件，崩溃回收时据此区分收尾未完成与执行中断。详见 [docs/turn-checkpoints-and-journal.md](docs/turn-checkpoints-and-journal.md)。
- **审查页**：待审查任务详情新增「审查」页签，按「本回合 / 全部改动 / 工作区」查看 diff，可在变更文件列表与只读文件树之间切换；内嵌终端在任务 worktree 内开交互式 shell（离开页签保留会话、回来回放缓冲），并可推送分支打开 PR / MR 创建页，或用本机 `gh` 直接创建，链接留在弹窗内可复制。终端为手动开启的本地排障 shell，cwd 限定任务 worktree，不经过 Agent 权限策略与审计。详见 [docs/review-experience.md](docs/review-experience.md)。
- **Git 工作台**：分支页除了按任务分支、其他分支、历史记录分类查看，还提供提交图与提交详情、分支 / 标签引用、工作区状态与文件差异；支持暂存 / 取消暂存 / 丢弃改动、提交、Stash、新建 / 切换 / 重命名 / 删除分支、创建与删除标签、拉取 / 推送远端以及 cherry-pick、revert、reset。合并前先生成合并计划（分支改动、主工作区脏文件、重叠与冲突），重叠时可选提交 / 暂存 / 放弃；有冲突时可在隔离 worktree 中手动解决，或让原任务 Agent 解决，主工作区保持干净。
- **合并门禁**：分支详情可配置检查命令与测试命令，在任务工作区一键运行并查看输出。配置后，合并前必须运行通过，否则拒绝合并；未配置验证命令时，点击合并会先弹警告确认，确认后仍可合并（合并结果备注会记录已跳过）。合并或提交后自动重跑门禁刷新结果。
- **Agent**：按「受管 Agent / 自定义 ACP / 通用 ACP 目录」分组展示各 CLI 的路径来源、版本、登录/环境状态、最近自检与模型；支持「刷新状态」「指定 CLI」（可用文件选择器指定可执行文件与启动参数）与「重置 CLI」（先退出登录：OpenCode 逐个 `auth logout` 已保存凭据、豆包 `auth logout`、DSH 删除 `DEEPSEEK_API_KEY` 用户环境变量；WorkBuddy 与通用 ACP 的登录由 CLI 自身管理不代为退出；随后清除应用侧自检记录、模型缓存、临时探测工作区与自定义路径，不动项目文件）。通用 ACP 目录内置 Claude Agent、Codex、Gemini CLI、GitHub Copilot CLI、Cursor、Qwen Code、Kimi Code、GLM Agent、MiniMax Code、Cline、Kilo、Kiro CLI、Auggie CLI、Amp、Goose、Junie、Qoder CLI 共 17 项，仅在本机已安装时自动发现，也可通过「添加 ACP」登记任意自定义 ACP CLI（支持从目录一键填入启动参数、编辑与删除）；CoLoop 不代为下载或安装。诊断区会把失败翻译为原因与下一步建议（如豆包桌面端冲突、未登录、超时、路径失效），并使用 tertiary 色系提示框。首次使用且没有可控 Agent 时自动打开三步配置向导（检测 CLI → 登录/环境 → 安全自检），也可随时从 Agent 页或设置页打开。自检结果有效期为 7 天，过期后显示「已过期」，需要重新自检才能派发任务。
- **协作组（契约先行）**：左侧导航提供「协作组」独立入口，多 Agent 协作按「先定契约 → 拆分任务 → 分头执行 → 联合验收」推进。主 Agent 先产出方案与结构化契约（接口定义、职责归属、幂等约束、可检断言），人工审批锁定 `v1` 后按条款拆分任务；派发时把契约注入各任务 worktree，板块沙箱保证职责边界；同组任务进入待审查后按条款核对各分支 diff 做联合验收，未通过或契约升版后未对齐的任务禁止合并。
- **知识**：沉淀项目约定，分「待确认」与「已确认」。知识库还会扫描本机各 Agent 的 MCP 与 Skill，汇总成「本机 MCP 与 Skill」段；项目可通过 `.project-os/integrations.json` 把 Skill 复制到任务工作区，并按白名单把 MCP 注入任务会话（不写入密钥）。详见 [docs/knowledge-tools.md](docs/knowledge-tools.md)。
- **设置**：权限确认超时、接入与策略模板、本地存储路径。

### 任务分支与 worktree

- 任务 worktree 只放源码：Cargo 构建产物统一放在仓库外的共享 target 目录（见 `.cargo/config.toml`），前端依赖通过 `node_modules` 目录联接共享主仓库。
- 打开项目时自动清理未登记的残留 worktree；已合并、已完成、已终止、失败等终态任务的 worktree 会自动清理（未落盘改动先落到任务分支，分支保留，便于查看或继续会话，冲突解决中的任务不清理）。

## 安全

- 派发前必须通过 Agent 安全自检（权限回调、防篡改、绕过三项探测），未通过、从未自检或自检已过期一律拒绝。自检与模型探测在独立目录中运行，不写入项目，也不进入 Agent 的会话历史。
- **安全分级**：受管 4 个平台有平台级策略注入与专属自检；通用 ACP（内置目录与自定义）只提供协议级权限回调（`allow_once`）、板块沙箱与审计，不声明平台级防篡改，界面以「通用 ACP」标识区分。
- 策略 `.project-os/policy.json` 按「先命中先生效」裁决 `read` / `edit` / `execute` 等操作，默认 `ask`；`.project-os/**` 与 `.codebuddy/**` 禁止写入；任务还会按所选板块收窄可写路径。
- **额外修改范围申请（MCP）**：非只读任务会启动仅监听 `127.0.0.1` 的内置 scope MCP 服务（带一次性令牌）。Agent 需要改范围外文件时调用 `request_extra_scope(paths, reason)`，桌面端弹窗由用户批准或拒绝；批准后的路径加入本任务及后续继续会话的允许范围，`.project-os`、`.git`、`.codebuddy` 等受保护路径不可申请，未批准前 Agent 不得修改范围外文件。
- **委派子任务（MCP）**：同一个 scope MCP 服务还提供 `delegate_task(title, goal, acceptance?, agent?, reason?, clause_id?)` 工具，Agent 可把一部分工作拆成新任务；新任务先落为草稿，等待用户批准并派发，不会自动执行。委派只允许一层、每个父任务未归档子任务最多 5 个；子任务继承父任务的板块范围与契约绑定。
- 命中 `ask` 的权限请求在界面弹窗确认，超时自动拒绝。任务可选择权限预设（受监督 / 自动接受修改 / 自动 / 完全访问），在预设档位内自动放行对应请求，高危与跨板块仍需确认；策略拒绝规则不被预设越过。
- 取消执行时向 Agent 发送取消请求，超过宽限时间仍未退出则终止其进程；取消后该任务后续的权限请求自动拒绝。上次运行退出时仍在执行的任务，下次打开项目时标为失败并保留会话，可直接继续会话。
- 全量事件与裁决存入本地审计库 `%LOCALAPPDATA%\CoLoop\audit.db`；CLI 派发时另将裁决摘要写入仓库 `.project-os/audit/<session>.json`。
- 桌面端配置了 CSP（`tauri.conf.json` 的 `app.security.csp` / `devCsp`），打包已启用（`bundle.active = true`）。

## 目录

- `crates/coloop-core`：本地核心（ACP 客户端、安全链路、策略、审计、项目扫描、Git 操作、任务与知识存储、集成检测）
- `crates/coloop-service`：本地服务内核（会话编排、权限门、任务元数据、命令路由注册表、HTTP / WebSocket JSON-RPC 传输层）；业务命令与状态都在本 crate，经 `Host` 抽象对外暴露
- `crates/coloop-cli`：命令行 `coloop check` / `coloop run`
- `src-tauri`：Tauri 2 纯壳，只保留窗口控制、关闭拦截、任务栏 / 系统通知、文件选择与本地服务生命周期；业务 RPC 经本地服务 WS 接入，不直接在壳内暴露命令
- `src`：Vue 3 前端
- `docs`：文档

## 开发

依赖 Node.js、pnpm、Rust 与 Tauri 2 环境。

```sh
pnpm install
pnpm tauri dev      # 启动桌面端
pnpm tauri build    # 构建
pnpm build          # 仅构建前端
```

核心库与桌面端测试：

```sh
cargo test --manifest-path crates/coloop-core/Cargo.toml
cargo test --manifest-path crates/coloop-service/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml
```

命令行：

```sh
cargo run --manifest-path crates/coloop-cli/Cargo.toml -- check --agent all
cargo run --manifest-path crates/coloop-cli/Cargo.toml -- run --agent doubao --prompt "任务说明" --workspace <项目目录>
```

Agent 的可执行文件与参数可用 `COLOOP_<ID>_BIN`、`COLOOP_<ID>_ARGS` 覆盖（如 `COLOOP_DOUBAO_BIN`）。

## 本地数据

- 应用数据：`%LOCALAPPDATA%\CoLoop\`（`audit.db`、`checks/`、`worktrees/`、`managed/`、`models/`、`_probe/`、`_check/`）
- 项目内（随 Git 版本化的项目配置）：`.project-os/policy.json`（权限策略）、`.project-os/sectors.json`（自定义板块）、`.project-os/integrations.json`（可选，MCP / Skill 联动配置）、`.project-os/contracts.json`（协作契约）
- 项目内（运行态文件，只留本地，已加入 `.gitignore`，不随任务自动提交）：`.project-os/tasks.json`、`.project-os/memory.json`、`.project-os/knowledge.json`、`.project-os/knowledge.md`、`.project-os/contract.md`、`.project-os/contract-verify.json`、`.project-os/task-meta.json`（任务分类、标题摘要、归档、起止时间、门禁结果、合并预检与冲突状态）、`.project-os/gates.json`（测试门禁命令）、`.project-os/unattended.json`（旧版无人值守放行任务，兼容读取并映射为「完全访问」预设）、`.project-os/map-snapshots.json`（地图扫描快照）、`.project-os/skills/`、`.project-os/exports/`、`.project-os/audit/`、`.project-os/checkpoints.json`（回合检查点）、`.project-os/journal.db`（事件日志与 outbox）

打开旧仓库时，CoLoop 会自动把被跟踪的运行态文件 `git rm --cached` 取消跟踪，补齐 `.gitignore` 规则并提交一次，工作区文件保持不变。

数据格式与规则见 [docs/task-control-and-gates.md](docs/task-control-and-gates.md)、[docs/turn-checkpoints-and-journal.md](docs/turn-checkpoints-and-journal.md)、[docs/knowledge-tools.md](docs/knowledge-tools.md)、[docs/git-dirty-and-conflict-handling.md](docs/git-dirty-and-conflict-handling.md)，版本变更见 [CHANGELOG.md](CHANGELOG.md)。

## 许可证

[MIT](LICENSE)