# CoLoop

本地优先的个人多 Agent 协作桌面端。

通过 ACP（Agent Client Protocol）统一接入 OpenCode、WorkBuddy Code、DSH (DeepSeek Harness)、豆包 (Doubao)，以「项目 → 板块 → 任务」组织协作：任务在独立分支与 worktree 中执行，审查后合并。

## 功能

- **地图**：把仓库扫描为「板块」，展示经手 AI、语言构成与板块状态。
- **任务**：分类与标题分开填写（标题留空时取任务说明首行），填写任务书与验收标准，选择 Agent、模型和板块（可多选，不选 = 不限；也可由 Agent 提议板块，经人工审批后开工）。派发后自动建任务分支与 worktree，状态流转为 `draft → awaiting_approval → running → review → merged / completed / terminated / failed`（系统未识别完成时可在任务或分支详情手动「标记完成」），并在「活动」中记录事件流。列表展示分类、目标摘要、改动文件数与耗时，支持关键词搜索、按更新时间 / 创建时间 / 耗时 / 改动文件数 / 分类排序、按状态筛选；执行中的任务可取消，失败、已终止或待审查的任务可在原会话上继续执行；已结束的任务可一键归档，归档后可批量清理。
- **Agent**：查看各 CLI 的路径来源、版本、登录/环境状态、最近自检与模型；支持「刷新状态」「指定 CLI」（可用文件选择器指定可执行文件与启动参数）与「重置 CLI」（先退出登录：OpenCode 逐个 `auth logout` 已保存凭据、豆包 `auth logout`、DSH 删除 `DEEPSEEK_API_KEY` 用户环境变量；WorkBuddy 登录由客户端管理不代为退出；随后清除应用侧自检记录、模型缓存、临时探测工作区与自定义路径，不动项目文件）。诊断区会把失败翻译为原因与下一步建议（如豆包桌面端冲突、未登录、超时、路径失效），并使用 tertiary 色系提示框。首次使用且没有可控 Agent 时自动打开三步配置向导（检测 CLI → 登录/环境 → 安全自检），也可随时从 Agent 页或设置页打开。自检结果有效期为 7 天，过期后显示「已过期」，需要重新自检才能派发任务。
- **分支**：按任务分支、其他分支、历史记录分类查看，冲突预检后合并。配置测试门禁后，合并前须先在任务工作区运行检查 / 测试命令并通过，且测试之后任务分支没有新提交。任务 worktree 只放源码：Cargo 构建产物统一放在仓库外的共享 target 目录（见 `.cargo/config.toml`），前端依赖通过 `node_modules` 目录联接共享主仓库，打开项目时自动清理未登记的残留 worktree。
- **知识**：沉淀项目约定，分「待确认」与「已确认」。
- **设置**：权限确认超时、接入与策略模板、本地存储路径。

## 安全

- 派发前必须通过 Agent 安全自检（权限回调、防篡改、绕过三项探测），未通过、从未自检或自检已过期一律拒绝。自检与模型探测在独立目录中运行，不写入项目，也不进入 Agent 的会话历史。
- 策略 `.project-os/policy.json` 按「先命中先生效」裁决 `read` / `edit` / `execute` 等操作，默认 `ask`；`.project-os/**` 与 `.codebuddy/**` 禁止写入；任务还会按所选板块收窄可写路径。
- 命中 `ask` 的权限请求在界面弹窗确认，超时自动拒绝。
- 取消执行时向 Agent 发送取消请求，超过宽限时间仍未退出则终止其进程；取消后该任务后续的权限请求自动拒绝。上次运行退出时仍在执行的任务，下次打开项目时标为失败并保留会话，可直接继续会话。
- 全量事件与裁决存入本地审计库 `%LOCALAPPDATA%\CoLoop\audit.db`；CLI 派发时另将裁决摘要写入仓库 `.project-os/audit/<session>.json`。

## 目录

- `crates/coloop-core`：本地核心（ACP 客户端、安全链路、策略、审计、项目扫描、Git 操作、任务与知识存储）
- `crates/coloop-cli`：命令行 `coloop check` / `coloop run`
- `src-tauri`：Tauri 2 外壳，向前端暴露命令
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

核心库测试与命令行：

```sh
cargo test --manifest-path crates/coloop-core/Cargo.toml
cargo run --manifest-path crates/coloop-cli/Cargo.toml -- check --agent all
cargo run --manifest-path crates/coloop-cli/Cargo.toml -- run --agent doubao --prompt "任务说明" --workspace <项目目录>
```

Agent 的可执行文件与参数可用 `COLOOP_<ID>_BIN`、`COLOOP_<ID>_ARGS` 覆盖（如 `COLOOP_DOUBAO_BIN`）。

## 本地数据

- 应用数据：`%LOCALAPPDATA%\CoLoop\`（`audit.db`、`checks/`、`worktrees/`、`managed/`、`models/`、`_probe/`、`_check/`）
- 项目内：`.project-os/tasks.json`、`.project-os/knowledge.json`、`.project-os/memory.json`、`.project-os/policy.json`，随 Git 版本化
- 项目内（本机运行状态，已加入 `.gitignore`）：`.project-os/task-meta.json`（任务分类、标题摘要、归档、起止时间、门禁结果）、`.project-os/gates.json`（测试门禁命令）、`.project-os/unattended.json`（无人值守放行的任务）、`.project-os/map-snapshots.json`（地图扫描快照）

数据格式与规则见 [docs/task-control-and-gates.md](docs/task-control-and-gates.md)，版本变更见 [CHANGELOG.md](CHANGELOG.md)。
