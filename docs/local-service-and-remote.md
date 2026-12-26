# 本地服务与远程接入（前端桥部分）

> 对应方案 `docs/plan-t3-code-4-7.md` 项 5（5A 服务化内核 / 5B 本地 WebSocket JSON-RPC / 5C 远程配对）。
> 5A 服务内核、5B 传输层、前端桥与 5C 远程接入设置（命令 + 界面）已落地；本文记录前端桥、后端壳接入、浏览器配对页与远程接入设置。

## 1. 架构

前端不再直连 Tauri 原生命令：业务 RPC 与事件统一走本地服务的 WebSocket（`/v1/rpc`），壳命令（文件对话框、窗口显隐、服务信息）仍由 Tauri 壳直接提供。

```
Tauri 壳内：  WebView ── service_info（壳命令）── 取 { port, token, serviceId }
             WebView ── WS /v1/rpc ── 本地服务（业务 RPC + 事件）
浏览器：      SPA ── 同源 WS /v1/rpc ── 本地服务（设备令牌鉴权）
             未配对：/v1/pair 配对页换令牌
```

### 1.1 后端 5A 架构（服务化内核）

业务模块与命令全部在 `crates/coloop-service`，`src-tauri` 退化为纯壳。

**模块搬迁清单**（`src-tauri/src/` → `crates/coloop-service/src/`，命令逻辑逐字保留，只替换状态访问与事件发送方式）：

| 服务侧模块 | 原壳侧内容 |
|---|---|
| `session.rs` | 会话编排、取消令牌、应答收集、轮次快照 |
| `gate.rs` | 权限 / 范围 / 提问挂起表与批量放行标记 |
| `gitmaint.rs` | 项目重型维护（恢复孤立任务、清理 worktree、写快照） |
| `taskmeta.rs` | 任务分类、标题摘要、归档、起止时间、门禁结果等元数据 |
| `contract_verify.rs` | 契约放行校验 |
| `commands/*` | 全部业务命令（agents / audit / projects / tasks / gates / orchestrator / branches / knowledge / settings / turns / review） |
| `host.rs` | Host 抽象、守卫、派发、scope / delegate 控制通道、通知辅助 |
| `routes.rs` / `routes_table.rs` | 路由注册表与生成产物 |
| `rpc_contract.rs` | 契约生成（改读 ROUTES） |

**Host 抽象**：`Host`（内部 `Arc` 包裹、可 `Clone`）持有 `AppState`（权限门 `gate`、运行表 `running`、连接表 `connections`、已维护项目 `maintained`、集成探测 `integrations`）、事件广播 sender、`service_id`、`data_dir`。`host.emit(name, payload)` 广播业务事件；`host.notify(op, kind, tag, title, body)` 广播名为 `notice` 的事件。命令签名从 `(app: AppHandle, state: State<AppState>, …)` 改为 `(host: &Host, …)`；`app.emit(...)` → `host.emit(...)`，**事件名与 payload 结构完全不变**。Host 实现传输层 `RpcHost`：`dispatch` 走路由表、`subscribe` 返回事件接收器、`local_only` 查路由表。

**事件桥**：业务事件（`task-changed` / `task-event` / `permission-request` / `elicitation-request` / `scope-request` / `task-terminal-output` 等）由服务经 WS 推给前端；只有 `notice` 事件由壳自己消费——壳订阅 `ServerHandle.subscribe()`，按 `op` 映射回原 `taskbar.rs` 方法：

- `confirm_add` / `confirm_remove` → `confirm_add` / `confirm_remove`（待确认角标）
- `running_add` / `running_remove` → `running_add` / `running_remove`（进度条）
- `toast` → `TaskbarCenter::notify`（弹 Toast、后台未读 / 闪烁），`kind`（`confirm` / `failed` / `done` / `info`）映射回原 `taskbar::NoticeKind`

前景 / 去重 / 闪烁逻辑不动，仍在 `taskbar.rs` / `sysnotify.rs`（保留在壳内）。

**路由注册表与契约**：`ROUTES: &[Route]` 由生成器 `scripts/gen_routes.py` 产出 `routes_table.rs`，每条含命令名、参数（名 + TS 类型）、返回类型、文档与 `local_only` 标记。`routes::dispatch(host, method, params)` 按名取参，**同时兼容 snake_case 与 camelCase 键**（前端传 camelCase）；缺参返回 `bad_request`（文案「缺少参数 `x`」），类型不匹配给可读错误，未知方法 `not_found`。契约生成读 `ROUTES` 渲染 `src/lib/rpcContract.generated.js`（`RPC_COMMANDS / RPC_COMMAND_LIST / RPC_SPECS` 结构不变）；`COLOOP_UPDATE_RPC_CONTRACT=1 cargo test rpc_contract` 用法不变，壳内保留一个薄测试复用 `coloop_service::rpc_contract::check_up_to_date()`。

**壳启动时序**：`setup()` 中构建 `Host`（`data_dir` 取 `coloop_core::check::data_dir()`）→ 启动内置 MCP scope 控制通道、后台探测集成（结果经 `integrations-updated` 事件广播）→ `start_server(host, ServerConfig::new(data_dir, version, BindConfig::Loopback))` 阻塞到监听就绪，`ServerHandle` 存入 Tauri State → 订阅事件流 → 10 秒兜底显窗。默认优先端口 `45871`，被占用则用 `0` 由系统分配。前端 `service_info` 取 `{ port, token, protocol: 1, serviceId }` 后连 `ws://127.0.0.1:{port}/v1/rpc`。

**壳保留命令**：`app_ready`（显隐居中）、`service_info`、`pick_cli_file`、`pick_project_folder`；关闭拦截复用 Host 的运行表与权限门：先 `deny_key("task:{id}", "应用正在关闭")` + `cancel`，结束内嵌终端，轮询等待运行表清空或超时（`CANCEL_GRACE_SECS + 5` 秒）后关窗。`main.rs` 的 `--scope-mcp` 分支与 `coloop_core::scope_mcp` 保持不变。

## 2. 前端桥模块（`src/lib/`）

| 文件 | 职责 |
|---|---|
| `platform.js` | `isTauri()` 环境判断；`openUrl(url)` 跨环境打开外部链接（壳内走 opener 插件，浏览器 `window.open`） |
| `service.js` | WS JSON-RPC 客户端：鉴权握手、请求/响应、事件分发、自动重连、配对换令牌；唯一一处直连原生 invoke（`service_info`） |
| `tauri.js` | `invoke(method, args)` 兼容门面：壳命令白名单走原生 invoke，其余走 `service.call` |
| `events.js` | `listen(name, handler)` 兼容门面：包装 `service.onEvent`，返回 Promise（resolve 成取消订阅函数），兼容旧 `const unlisten = await listen(...)` 写法 |
| `rpc.js` | `invokeRpc` 契约白名单校验不变，透传改为走 `tauri.js` 门面 |

### `service.js` API 摘要

- `initService()`：取地址与令牌 → 建连 → auth/welcome 握手。返回 `{ state, lastError, role, serviceId }`。
  - 壳内：原生 `invoke("service_info")` 取 `{ port, token, protocol, serviceId }`。
  - 浏览器：同源映射 `ws/wss`，令牌取 `localStorage.coloopDeviceToken`；无令牌时状态为 `need_pairing`，不抛错。
- `call(method, params)`：业务 RPC；未连接立即 reject `Error("本地服务未连接")` 并触发重连。默认 30 秒超时；长任务 `task_pr_create_gh` 放宽到 90 秒。
- `onEvent(name, handler)`：多订阅分发，返回取消订阅函数。
- `getServiceState()`：`connecting / connected / disconnected / need_pairing / failed` + 最后错误 + role。
- `retryConnect()`：重置退避并重新初始化。
- `pairDevice(code, deviceName)`：`POST /v1/pair` 换令牌，落 `localStorage.coloopDeviceToken` 后重新初始化。
- `clearDeviceToken()`：清除已存设备令牌。

### 壳命令白名单（`tauri.js`）

`service_info`、`pick_cli_file`、`pick_project_folder`、`app_ready`。其余命令一律走服务桥；浏览器环境下文件对话框命令返回明确错误，`app_ready` 为空操作。

### 连接状态与重连

- 握手超时 5 秒；错令牌服务端 `close 4001`，前端进入 failed。
- 断线后按 0.5s → 8s 指数退避自动重连，重连成功后重新 auth；重连成功派发 `window` 事件 `coloop:reconnected`，`useProjectScan` / `useTaskLive` 监听后重新拉取/重置实时面板。

## 3. 启动时序（`App.vue`）

1. `onMounted` 先 `initService()`，不先订阅事件或拉首屏数据。
2. 服务连上（`connected`）→ 进入原有启动流程：订阅后台事件、加载项目列表、准备界面，`proj.ready` 后撤下启动遮罩并调 `app_ready` 显示主窗口。
3. 浏览器且无设备令牌 → 标题栏以下展示配对页（`RemotePairGate.vue`）。
4. 连接失败 → 标题栏以下展示「正在连接 CoLoop 本地服务」/「本地服务连接失败」+ 重试按钮；`service_info` 未注册（旧壳 / 正在重编译）时给出可操作的中文提示，原始错误作为小字详情保留；不会黑屏、不会空跑业务请求。

## 4. 远程配对页（`RemotePairGate.vue`）

- 仅浏览器环境、无 `coloopDeviceToken` 时出现；壳内不展示。
- 输入 6 位数字配对码 + 设备名（设备名记忆到 `localStorage.coloop.deviceName`），提交 `POST /v1/pair { code, deviceName }`。
- 成功后令牌落 `localStorage`，重新初始化服务桥并进入主界面；错码/过期/超次由服务端拒绝，页面内联显示错误。
- 配对接口仅在远程监听开启时可用；默认仅监听本机，远程接入开关与设备管理在设置页（见第 6 节）。

## 4.1 全局遮罩与标题栏规范

窗口为 `decorations:false` 自绘标题栏（高 `--titlebar-h, 40px`，整条可拖动，右上三个窗口按钮）。所有全屏遮罩层必须遵守：

- 标题栏始终渲染、始终可交互（拖动 / 最小化 / 最大化 / 关闭），不得被遮罩覆盖或随遮罩一起卸载。
- 遮罩只覆盖标题栏以下区域：使用全局工具类 `.below-titlebar`（`position:absolute; top: var(--titlebar-h,40px); right:0; bottom:0; left:0`），不要用 `inset:0` 铺满整个窗口。
- 启动加载页沿用 `GlobalLoader.vue` 范式（`top: var(--titlebar-h,40px)`，与标题栏平级挂在 `.shell` 下）；连接中 / 失败 / 配对页 / 页面级 loading 遮罩同样限高。
- 弹窗（`AppDialog`）的面板与 UA scrim 从标题栏下沿开始：在弹窗 `shadowRoot` 内注入样式，`.base` 与 `::backdrop` 的 `top` 设为 `var(--titlebar-h,40px)`、`bottom:0`；弹窗最大高度扣除标题栏与边距，避免小窗口下底部被裁。
- 浏览器（非 Tauri）环境不渲染窗口控制按钮，也不调用窗口 API。

## 5. 批量 import 改写脚本

`scripts/apply-service-bridge.mjs`（Node ESM，幂等）把存量文件的原生导入替换为门面：

- `from "@tauri-apps/api/core"` 的 `invoke` → `src/lib/tauri.js`（按文件深度计算相对路径）
- `from "@tauri-apps/api/event"` 的 `listen` / `emit` → `src/lib/events.js`
- 排除 `src/lib/service.js`（保留唯一一处原生 invoke）
- 输出改动文件清单与残留检查（除排除文件外 `@tauri-apps/api/core` / `@tauri-apps/api/event` 残留应为 0）

运行：

```bash
node scripts/apply-service-bridge.mjs
```

> 本桥落地时，其余并行改动仍按旧导入编写；脚本由主控在合并并行改动后统一执行一次，避免冲突。`@tauri-apps/api/window`（窗口控制）与 `@tauri-apps/plugin-opener` 不在改写范围。

## 6. 远程接入设置界面（桌面端设置页）

设置页新增「远程」分组（设置 → 远程），对应方案 5.4 / 5C；前端界面集中在 `src/components/RemoteAccessCard.vue`，状态与调用封装在 `src/composables/useRemoteAccess.js`。后端命令在 `crates/coloop-service/src/commands/remote.rs`，偏好持久化到数据目录 `remote.json`，服务启动时按偏好应用初始监听。

### 操作步骤

1. 打开「允许其他设备访问」总开关（默认关）。
2. 选择监听方式：仅本机 `127.0.0.1`（默认）/ 局域网 `0.0.0.0` / 指定网卡 IP（下拉列本机非回环 IPv4 与网卡名，Tailscale 等虚拟组网网卡会出现在列表里）；必要时改端口（1–65535，默认 45871）。
3. 点「保存并应用」，当前状态区显示实际监听地址与可访问地址，每条地址带复制按钮。
4. 远程已开启时点「生成配对码」，得到 6 位等宽配对码、剩余有效期倒计时与访问地址（可复制）。
5. 另一台设备浏览器打开访问地址，输入配对码与设备名完成配对，进入界面。
6. 已配对设备列表显示设备名、首次连接 / 最近连接时间、来源 IP；「移除」经二次确认后该设备立即断开连接并失效，需重新配对。

### 说明

- 配对码一次性使用，5 分钟有效，连续输错 5 次作废；过期后提示可重新生成。
- 只支持局域网 / 指定网卡 IP，不做公网中继；走 Tailscale 等虚拟组网时，监听方式选「指定网卡 IP」并选中对应虚拟网卡地址。
- 撤销设备即断开其活动连接并删除令牌；远程设备看不到终端等本机敏感操作，仅限本机的命令（`local_only`）会被拒绝。

### RPC 契约

| 命令 | 参数 | 返回 |
|---|---|---|
| `service_remote_get` | — | `{ enabled, mode, ip, port, activeBind, activeMode, lanIps: [{ name, ip }], urls: [] }` |
| `service_remote_set` | `{ enabled, mode, ip, port }` | 同上结构 |
| `service_pair_start` | — | `{ code, expiresAt(ms), urls: [] }` |
| `service_devices` | — | `[{ id, name, createdAt(ms), lastSeenAt(ms), lastIp }]` |
| `service_device_revoke` | `{ id }` | `boolean` |

以上命令均标记 `local_only = true`，仅本机壳可调用；远程设备令牌接入后调用会被拒绝。

## 7. 已知限制

- 5C 远程接入后端命令已落地：偏好落盘 `remote.json`，启动时按偏好应用监听；`service_remote_get / service_remote_set / service_pair_start / service_devices / service_device_revoke` 均已接入路由表并标记 `local_only`。尚未做真实双设备端到端冒烟：局域网 / Tailscale 网卡配对、错码 / 过期 / 超次拒绝、撤销后踢下线等行为待联调验证。
- 静态资源目前为运行时探测 dist 目录（环境变量 / 可执行文件同级 `dist`），尚未嵌入二进制；远程浏览器访问的静态资源分发待后续完善。
- WS 鉴权、事件结构、RPC 路由与错误码按方案 5.3/5.4 约定实现，端到端行为以真实后端联调为准。
