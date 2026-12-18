# CoLoop

本地优先的个人多 Agent 协作桌面端。

通过 ACP（Agent Client Protocol）统一接入 OpenCode、WorkBuddy Code、DSH (DeepSeek Harness)、豆包 (Doubao)，以「项目 → 板块 → 任务」组织协作：任务在独立分支与 worktree 中执行，审查后合并。

## 功能

- **地图**：把仓库扫描为「板块」，展示经手 AI、语言构成与板块状态。
- **任务**：填写任务书与验收标准，选择 Agent、模型和板块（可多选，不选 = 不限；也可由 Agent 提议板块，经人工审批后开工）。派发后自动建任务分支与 worktree，状态流转为 `draft → awaiting_approval → running → review → merged / completed / terminated / failed`（系统未识别完成时可在任务或分支详情手动「标记完成」），并在「活动」中记录事件流。
- **Agent**：查看各 Agent 的可执行文件、参数、生效模型与安全自检结果。
- **分支**：按任务分支、其他分支、历史记录分类查看，冲突预检后合并。
- **知识**：沉淀项目约定，分「待确认」与「已确认」。
- **设置**：权限确认超时、接入与策略模板、本地存储路径。

## 安全

- 派发前必须通过 Agent 安全自检（权限回调、防篡改、绕过三项探测），未通过或从未自检一律拒绝。
- 策略 `.project-os/policy.json` 按「先命中先生效」裁决 `read` / `edit` / `execute` 等操作，默认 `ask`；`.project-os/**` 与 `.codebuddy/**` 禁止写入；任务还会按所选板块收窄可写路径。
- 命中 `ask` 的权限请求在界面弹窗确认，超时自动拒绝。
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

- 应用数据：`%LOCALAPPDATA%\CoLoop\`（`audit.db`、`checks/`、`worktrees/`、`managed/`、`models/`）
- 项目内：`.project-os/tasks.json`、`.project-os/knowledge.json`、`.project-os/policy.json`，随 Git 版本化。
