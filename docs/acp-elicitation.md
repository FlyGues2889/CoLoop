# ACP 结构化提问（elicitation）与纯文字追问降级

本文说明 CoLoop 对 ACP「结构化提问（elicitation）」的支持，以及 Agent 只能纯文字提问、无法续聊时的降级路径。

## 1. 请求分流

Agent → 客户端请求统一按 `rq.method` 分流（`crates/coloop-core/src/runner.rs` 的 `route_request_method`，`runner.rs` 与 `src-tauri/src/session.rs` 共用）：

| method | 处理 |
| --- | --- |
| `session/request_permission` | 保留原权限策略与人工确认流程；继续兼容 WorkBuddy 非标准 `subject.toolCall` 形状 |
| `elicitation/create` | 进入结构化提问处理：解析、校验、挂起等待人工回答；不进入权限策略，不产生 `permission_request` 裁决 |
| 其他方法 | 返回 JSON-RPC `-32601`（Method not found），不再按权限请求解析 |

`elicitation/create` 参数不合法时返回 `-32602`（Invalid params）。

## 2. 解析、校验与响应

新增 `crates/coloop-core/src/elicitation.rs`，负责：

- 解析 `message`、`mode`、`scope`；
- `form` 模式支持 `string`、`number`、`integer`、`boolean`、单选（`enum` / `oneOf`）、多选（`items.enum` / `anyOf`）、`required`、`default`、`title`、`description`、长度与数值范围；
- 上限：`message` 4000 字符、字段 50 个、字段名 64、标题 200、描述 1000、选项 100、字符串 4000、数组 100 项、URL 2048、原始 schema 64 KB；超限返回错误，不 panic；
- 未知字段类型、未知数组 `items` 不崩溃：记为 `unknown` 并保留原始字段 schema；未知 `mode` 保留原始 JSON；
- `url` 模式只接受 `http` / `https`，且要求非空 `elicitationId`；其他协议拒绝；
- 校验用户提交的 `content`：必填、类型、数值范围、长度、枚举合法值、未知字段与重复选项；
- 用协议类型（`CreateElicitationResponse` / `ElicitationAction` / `ElicitationContentValue`）序列化 `accept + content`、`decline`、`cancel` 三种响应。

## 3. 会话接入：等待、超时、取消、通知、审计

- `runner.rs` 增加独立的 `ElicitationPrompt`、`ElicitationAnswer`、`ElicitationHandler`，`RunRequest` 新增 `elicitation_handler`；与权限确认的 `AskPrompt` 互不复用。
- `src-tauri/src/lib.rs` 注册 `answer_elicitation(id, action, content)`：投递成功返回 `true`；已回答、已超时或已取消时安全返回 `false`，不重复作答。
- `make_elicitation_handler` 在只读询问任务与无人值守模式下同样等待人工回答，不自动代答；通过 Tauri 事件 `elicitation-request` / `elicitation-resolved` 通知前端，并弹出系统通知「CoLoop · 提问待回答」。
- 等待时间复用交互超时设置（无则用默认值），超时自动 `cancel`，不会自动 `accept`。
- 等待期间计入 `pending_asks` 并刷新 `last_activity`，避免被空闲超时误杀。
- 任务取消、会话结束或进程退出时，挂起的提问立即 `cancel` 并结束等待（`PermGate` 的取消令牌与 `ElicitGuard`）。
- 自检 `RejectAll` 模式自动 `decline`，不弹窗、不等待。
- `url` 模式在收到 Agent 的 `elicitation/complete` 通知后结束等待，前端事件流写入 `elicitation_complete`。
- 审计写入 `events` 表，`kind = elicitation_request`，payload 仅含会话、`mode`、`message` 摘要与最终 `action` / 原因，**不记录用户填写的原文值**。

## 4. 前端交互

- `src/components/ElicitationDialog.vue` + `src/lib/elicitation.js`：用 `MarkdownView` 渲染 `message`；按字段类型渲染文本、数字、单选、多选、布尔开关，支持默认值、必填标识与提交前校验；按钮为「提交回答 / 无法回答（Decline）/ 取消请求（Cancel）」。
- `url` 模式展示完整 URL，用系统浏览器打开；等待 `elicitation/complete` 后关闭。
- `src/App.vue` 新增 `elicitQueue`，与 `permQueue`、范围申请弹窗按到达顺序串行，同一时刻只显示一个；ESC 视为 `cancel`。
- `src/components/TasksView.vue` 实时面板显示「等待你的回答」及提问摘要；`src/eventFormat.js` 为 `elicitation_request` 增加标签、图标、配色与摘要，活动回放可正常显示。

## 5. 能力声明统一

`crates/coloop-core/src/runner.rs` 提供 `client_capabilities()` 与 `apply_client_capabilities()`，`runner.rs`、`models.rs`、`src-tauri/src/session.rs` 共用同一份声明。由于表单与 URL 两种模式均已实现，客户端声明 `elicitation.form` 与 `elicitation.url`。

> 说明：此前记录过「客户端不声明 elicitation 或只声明 form 时，WorkBuddy initialize 可能返回 `-32602`」。本次未在真实 WorkBuddy / OpenCode / DSH / 豆包 上复测该现象；当前声明与已实现处理严格一致（form + url），如真实环境出现 `-32602`，应优先检查该 Agent 对能力字段的校验并要求并集调整。

## 6. 纯文字追问降级

部分 Agent（或缺少 `session_id` 的会话）不支持 `session/load` 续聊，只能以纯文字提问。为此：

- `src-tauri/src/lib.rs` 新增并注册 `task_redispatch(root, id, note)`，保留原任务书与上一次回复作为引用，带上用户补充说明重新开新会话；`task_dispatch` 支持可选 `note`。
- 重新派发失败或终止时保留上一次 `last_reply`，不清空既有上下文。
- `src/components/TasksView.vue`：支持 `session/load` 的 Agent 保持现有「继续会话」；不支持时在待审查且有最终回复的状态下显示「带补充说明重新派发」，弹窗展示原任务说明与上次回复引用，可填写补充说明；询问类只读任务同样可用并保持只读。

## 7. 验证记录

已执行并通过：

- `cargo test --manifest-path crates/coloop-core/Cargo.toml`：67 个单元测试通过；另含本地 Python mock ACP Agent 的端到端往返测试 `crates/coloop-core/tests/elicitation_roundtrip.rs`（1 个）：验证客户端能力声明 form + url、`initialize` / `session/new` / `session/prompt`、未知方法返回 `-32601`、`form` 提问 `accept + content`、`url` 提问 `accept`（无 content）、`elicitation/complete` 通知、审计不含用户填写值。
- `cargo test --lib --manifest-path src-tauri/Cargo.toml`：18 个测试通过。
- `pnpm build`：通过。

真实 Agent 实测状态：

| Agent | 结构化提问（elicitation/create） | 纯文字提问 |
| --- | --- | --- |
| OpenCode | 未观察到（未做真实环境触发） | 未观察到 |
| WorkBuddy Code | 未观察到（未做真实环境触发） | 未观察到 |
| DSH | 未观察到（未做真实环境触发） | 未观察到 |
| 豆包 | 未观察到（未做真实环境触发） | 未观察到 |

桌面窗口内的弹窗、系统通知、ESC 取消、浏览器打开等界面交互未做人工回归。