# 本地服务与远程接入（前端桥部分）

> 对应方案 `docs/plan-t3-code-4-7.md` 项 5（5A 服务化内核 / 5B 本地 WebSocket JSON-RPC / 5C 远程配对）。
> 后端拆分、路由注册表、监听配置、设备令牌存储等由 Rust 侧并行落地，本文只记录前端桥、浏览器配对页与对应契约；后端细节以后续补充为准。

## 1. 架构

前端不再直连 Tauri 原生命令：业务 RPC 与事件统一走本地服务的 WebSocket（`/v1/rpc`），壳命令（文件对话框、窗口显隐、服务信息）仍由 Tauri 壳直接提供。

```
Tauri 壳内：  WebView ── service_info（壳命令）── 取 { port, token }
             WebView ── WS /v1/rpc ── 本地服务（业务 RPC + 事件）
浏览器：      SPA ── 同源 WS /v1/rpc ── 本地服务（设备令牌鉴权）
             未配对：/v1/pair 配对页换令牌
```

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
3. 浏览器且无设备令牌 → 整页展示配对页（`RemotePairGate.vue`）。
4. 连接失败 → 整页「正在连接 CoLoop 本地服务」/「本地服务连接失败」+ 重试按钮；不会黑屏、不会空跑业务请求。

## 4. 远程配对页（`RemotePairGate.vue`）

- 仅浏览器环境、无 `coloopDeviceToken` 时出现；壳内不展示。
- 输入 6 位数字配对码 + 设备名（设备名记忆到 `localStorage.coloop.deviceName`），提交 `POST /v1/pair { code, deviceName }`。
- 成功后令牌落 `localStorage`，重新初始化服务桥并进入主界面；错码/过期/超次由服务端拒绝，页面内联显示错误。
- 配对接口仅在远程监听开启时可用；默认仅监听本机，远程接入开关与设备管理在设置页（后端落地后补）。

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

## 6. 已知限制

- 未与真实后端联调前，WS 鉴权、事件结构、RPC 路由与错误码按方案 5.3/5.4 约定实现，端到端行为待后端落地后冒烟验证。
- 远程接入的监听配置、配对码生成、设备列表与撤销、`local_only` 方法远程拒绝等由后端落地后补齐前端界面。
