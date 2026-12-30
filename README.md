# CoLoop

[![CI](https://github.com/FlyGues2889/CoLoop/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/FlyGues2889/CoLoop/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)

本地优先的个人多 Agent 协作平台，提供桌面端与 CLI 两个入口，共用同一套本地核心。

通过 ACP（Agent Client Protocol）统一接入 4 个受管平台、17 个内置通用 ACP 目录条目与任意自定义 ACP CLI，以「项目 → 板块 → 任务」组织协作：任务在独立分支与 worktree 中执行，审查后合并；内置 Git 工作台与 MCP 申请通道，日常分支与提交也能在界面里完成。

## 桌面端与 CLI

CoLoop 分为两个入口，共享 `crates/coloop-core` 本地核心（ACP 客户端、安全链路、策略、审计、项目扫描、Git 操作、任务与知识存储）：

| 入口 | 形态 | 定位 | 文档位置 |
| :--- | :--- | :--- | :--- |
| 桌面端 | Tauri 2 + Vue 3 | 完整图形界面：项目地图、任务派发与审查、Git 工作台、协作组、知识、设置 | `docs/`（见下） |
| CLI | Rust 命令行 `coloop` | 安全自检、状态查询、单任务派发，适合脚本与无界面环境 | `crates/coloop-cli`，`coloop <子命令> --help` |

### 桌面端

- **地图**：把仓库扫描为「板块」，展示经手 AI、语言构成与板块状态。
- **任务**：分类与标题分开填写，填写任务书与验收标准，选择 Agent、模型和板块；派发后自动建任务分支与 worktree，状态流转为 `draft → awaiting_approval → running → review → merged / completed / terminated / failed`，执行中的任务可取消，失败或待审查的任务可继续会话。详见 [docs/task-control-and-gates.md](docs/task-control-and-gates.md)。
- **回合检查点与运行记录**：每轮结束自动快照 worktree 到隐藏 git ref，可展开单回合 diff、把文件回退到某回合结束时的状态；同一页签展示「回合结束 → 收尾完成」里程碑与 outbox 状态。详见 [docs/turn-checkpoints-and-journal.md](docs/turn-checkpoints-and-journal.md)。
- **审查页**：按「本回合 / 全部改动 / 工作区」查看 diff，可在变更文件列表与只读文件树间切换；内嵌终端开交互式 shell，可推送分支打开 PR / MR 创建页或用本机 `gh` 创建。详见 [docs/review-experience.md](docs/review-experience.md)。
- **Git 工作台**：提交图与提交详情、分支 / 标签引用、工作区差异；暂存 / 提交 / Stash / 分支与标签管理 / 拉取推送 / cherry-pick / revert / reset；合并前先生成合并计划，冲突可在隔离 worktree 手动解决或交给原任务 Agent。详见 [docs/git-dirty-and-conflict-handling.md](docs/git-dirty-and-conflict-handling.md)。
- **合并门禁**：分支可配置检查与测试命令，合并前必须运行通过，否则拒绝合并。
- **Agent 管理**：按「受管 Agent / 自定义 ACP / 通用 ACP 目录」分组展示 CLI 来源、版本、登录状态与最近自检，支持刷新状态、指定 CLI、重置 CLI 与三步配置向导。
- **协作组（契约先行）**：按「先定契约 → 拆分任务 → 分头执行 → 联合验收」推进，主 Agent 产出结构化契约，人工审批锁定后按条款拆分，联合验收未通过禁止合并。
- **知识**：沉淀项目约定，并扫描本机各 Agent 的 MCP 与 Skill 汇总成「本机 MCP 与 Skill」段。详见 [docs/knowledge-tools.md](docs/knowledge-tools.md)。
- **远程接入**：可开启局域网 / 指定网卡监听，其他设备用配对码接入（仅限本机的命令会被拒绝）。详见 [docs/local-service-and-remote.md](docs/local-service-and-remote.md)。
- **设置**：权限确认超时、接入与策略模板、本地存储路径。

桌面端文档索引见 [docs/README.md](docs/README.md)。

### CLI

`coloop` 提供三个子命令，共享桌面端同一套安全链路与审计：

- `coloop check`：安全自检（权限回调 / 防篡改 / 绕过三项探测），结果落盘供派发判定。
- `coloop status`：查看 Agent 路径、版本、登录 / 环境、最近自检与诊断建议。
- `coloop run`：派发单个任务（需先通过 `check`），支持超时、权限等待超时与模型覆盖，输出裁决摘要与助手回复。

CLI 源码在 `crates/coloop-cli`，完整参数以内建帮助为准：`coloop --help`、`coloop check --help`、`coloop run --help`。

## 支持的 Agent

### 受管 Agent

内置 4 个受管平台，有平台级策略注入与专属安全自检：

| ID | 名称 | 会话续聊 | 说明 |
| :--- | :--- | :---: | :--- |
| `opencode` | OpenCode | 是 | `opencode auth login` |
| `workbuddy` | WorkBuddy Code | 是 | 默认模型 `deepseek-v4.1-flash`（默认模型会静默空转，必须显式切换） |
| `dsh` | DSH (DeepSeek Harness) | 否 | 未声明 `session/load`，不支持原会话续聊 |
| `doubao` | 豆包 (Doubao) | 是 | `doubao auth login` |

### 通用 ACP 目录

内置 17 个通用 ACP 目录条目，仅在本机已安装时自动发现；其中受支持的内置 CLI（共 18/21 个 Agent）可在配置向导中按白名单一键安装（统一使用 `pnpm` / 官方脚本 / WinGet，项目构建与开发也统一使用 `pnpm`）。通用 ACP 只提供协议级权限回调、板块沙箱与审计，不声明平台级防篡改：

Claude Agent、Codex、Antigravity、GitHub Copilot CLI、Cursor、Qwen Code、Kimi Code、GLM Agent、MiniMax Code、Cline、Kilo、Kiro CLI、Auggie CLI、Amp、Goose、Junie、Qoder CLI。

### 自定义 ACP

可在 Agent 页通过「添加 ACP」登记任意自定义 ACP CLI，支持从目录一键填入启动参数、编辑与删除。

## 使用方法

依赖 Node.js、pnpm、Rust 与 Tauri 2 环境。

### 桌面端

```sh
pnpm install
pnpm tauri dev      # 启动桌面端
pnpm tauri build    # 构建
pnpm build          # 仅构建前端
```

### CLI

```sh
# 安全自检（可指定 opencode / workbuddy / dsh / all）
cargo run --manifest-path crates/coloop-cli/Cargo.toml -- check --agent all

# 查看 Agent 状态
cargo run --manifest-path crates/coloop-cli/Cargo.toml -- status --agent all

# 派发任务（需先通过 check）
cargo run --manifest-path crates/coloop-cli/Cargo.toml -- run --agent doubao --prompt "任务说明" --workspace <项目目录>
```

Agent 的可执行文件与参数可用 `COLOOP_<ID>_BIN`、`COLOOP_<ID>_ARGS` 覆盖（如 `COLOOP_DOUBAO_BIN`）。

### 测试

```sh
cargo test --manifest-path crates/coloop-core/Cargo.toml
cargo test --manifest-path crates/coloop-service/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml
```

## 发布与自动更新

- 版本号由 `scripts/bump-version.mjs` 同步到 `package.json`、`src-tauri/Cargo.toml`、`tauri.conf.json`、`Cargo.lock` 四处；推送 `v*` tag 触发 release.yml：版本 / CHANGELOG 门禁 → 测试 → 构建 → draft 上传 exe 与 `.sha256` → API 回读校验 → 正式发布，失败自动清理 draft。
- 应用内更新查 GitHub `/releases/latest`，按 `published_at` 与本地构建时间判断新旧，下载后校验 SHA256；替换前备份旧 exe，失败自动回滚并提示。
- 发布流程、手动补发、SmartScreen 提示与自动更新口径详见 [docs/RELEASING.md](docs/RELEASING.md)。

## 安全

- 派发前必须通过 Agent 安全自检，未通过、从未自检或自检已过期一律拒绝；自检与模型探测在独立目录运行，不写入项目。
- 安全分级：受管 4 平台有平台级策略注入与专属自检；通用 ACP 只提供协议级权限回调、板块沙箱与审计。
- 策略 `.project-os/policy.json` 按「先命中先生效」裁决 `read` / `edit` / `execute`，默认 `ask`；`.project-os/**` 与 `.codebuddy/**` 禁止写入。
- 非只读任务启动仅监听 `127.0.0.1` 的内置 scope MCP 服务，Agent 可申请额外修改范围（`request_extra_scope`）或委派子任务（`delegate_task`），均需用户批准。
- 任务可选择权限预设（受监督 / 自动接受修改 / 自动 / 完全访问），高危与跨板块仍需确认。
- 全量事件与裁决存入本地审计库 `%LOCALAPPDATA%\CoLoop\audit.db`；CLI 派发时另写 `.project-os/audit/<session>.json`。

## 目录

- `crates/coloop-core`：本地核心（ACP 客户端、安全链路、策略、审计、项目扫描、Git 操作、任务与知识存储、集成检测）
- `crates/coloop-service`：本地服务内核（会话编排、权限门、任务元数据、命令路由注册表、HTTP / WebSocket JSON-RPC 传输层）
- `crates/coloop-cli`：命令行 `coloop check` / `coloop status` / `coloop run`
- `src-tauri`：Tauri 2 纯壳（窗口控制、关闭拦截、任务栏 / 系统通知、文件选择与本地服务生命周期）
- `src`：Vue 3 前端
- `docs`：文档

## 本地数据

- 应用数据：`%LOCALAPPDATA%\CoLoop\`（`audit.db`、`checks/`、`worktrees/`、`managed/`、`models/`、`_probe/`、`_check/`）
- 项目内（随 Git 版本化）：`.project-os/policy.json`、`.project-os/sectors.json`、`.project-os/integrations.json`、`.project-os/contracts.json`
- 项目内（运行态，已加入 `.gitignore`）：`.project-os/tasks.json`、`.project-os/memory.json`、`.project-os/knowledge.json`、`.project-os/task-meta.json`、`.project-os/gates.json`、`.project-os/checkpoints.json`、`.project-os/journal.db` 等

数据格式与规则见 [docs/task-control-and-gates.md](docs/task-control-and-gates.md)、[docs/turn-checkpoints-and-journal.md](docs/turn-checkpoints-and-journal.md)、[docs/knowledge-tools.md](docs/knowledge-tools.md)、[docs/git-dirty-and-conflict-handling.md](docs/git-dirty-and-conflict-handling.md)，版本变更见 [CHANGELOG.md](CHANGELOG.md)。

## 许可证

[MIT](LICENSE)
