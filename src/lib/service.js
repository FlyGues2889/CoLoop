/* 本地服务桥：WebSocket JSON-RPC 客户端。
   协议见 docs/plan-t3-code-4-7.md 5.3 / 5.4：
   - 连上后发 { op: "auth", token }，5 秒内收到 { op: "welcome", protocol, role } 视为握手成功；
   - 请求 { id, method, params } → 响应 { id, ok, result | error, code }；
   - 事件 { event, payload }，事件名与 payload 与旧 Tauri 事件保持一致；
   - 错令牌 close 4001；未认证只允许 auth / ping。

   环境区别：
   - Tauri 壳内：唯一一处直连原生 invoke，调用壳命令 service_info 取 { port, token, protocol, serviceId }；
   - 浏览器（含远程访问）：同源连 location.origin 对应的 ws(s)，令牌取 localStorage.coloopDeviceToken；
     无令牌时进入 need_pairing 状态，由 App 层展示配对页。
   本文件不引用 tauri.js / events.js，避免与门面形成循环依赖。 */

import { invoke as nativeInvoke } from "@tauri-apps/api/core";
import { isTauri } from "./platform.js";

const TOKEN_KEY = "coloopDeviceToken";
const DEVICE_NAME_KEY = "coloop.deviceName";

const WELCOME_TIMEOUT_MS = 5000;
/* 默认略高于前端 invokeSafe 的 60 秒兜底，让调用方能先给出自己的中文提示 */
const REQUEST_TIMEOUT_MS = 65_000;
/* 耗时明显更长的 RPC 必须不低于后端命令自身超时，否则应用先报「请求超时」而后端仍在运行：
   - task_acceptance_generate：后端 helper prompt 90s，前端兜底 120s
   - gate_config_generate：后端 helper prompt 60s
   - contract_generate：后端 helper prompt 120s
   - contract_verify：后端 helper prompt 180s
   - task_propose：后端模型评估 150s，前端兜底 200s
   - task_run_gates：lint / test 两条命令各最长 5 分钟
   - 执行、合并、提交类命令：前端 invokeSafe 给 30 分钟 */
const METHOD_TIMEOUT_MS = new Map([
  ["run_check", 500_000],
  ["cli_install", 320_000],
  ["cli_status", 120_000],
  ["cli_reset", 120_000],
  ["agent_models", 45_000],
  ["task_pr_create_gh", 90_000],
  ["task_acceptance_generate", 150_000],
  ["gate_config_generate", 120_000],
  ["contract_generate", 180_000],
  ["contract_verify", 240_000],
  ["task_propose", 210_000],
  ["task_run_gates", 12 * 60_000],
  ["task_dispatch", 31 * 60_000],
  ["task_resume", 31 * 60_000],
  ["task_redispatch", 31 * 60_000],
  ["task_merge", 31 * 60_000],
  ["task_commit", 31 * 60_000],
  ["task_outbox_retry", 120_000],
  ["task_result_confirm", 60_000],
  ["task_context_manifest", 30_000],
]);

const RECONNECT_BASE_MS = 500;
const RECONNECT_MAX_MS = 8_000;

/* 连接状态：connecting / connected / disconnected / need_pairing / failed */
let state = "idle";
let lastError = "";
let lastDetail = "";
let role = "";
let serviceInfo = null;

let ws = null;
let authToken = "";
let requestId = 0;
let welcomeTimer = null;
let reconnectTimer = null;
let backoffMs = RECONNECT_BASE_MS;
let manualStop = false;
let everConnected = false;

const pending = new Map(); // id -> { resolve, reject, timer }
const subscriptions = new Map(); // event name -> Set<handler>

function setState(next, error = "", detail = "") {
  state = next;
  lastError = error || "";
  lastDetail = detail || "";
}

export function getServiceState() {
  return {
    state,
    lastError,
    lastDetail,
    role,
    serviceId: serviceInfo?.serviceId || "",
  };
}

/* 壳命令未注册 / 旧壳 / 正在重编译时，service_info 调用会报 unknown command 之类错误；
   这类情况给出更可操作的中文提示，原始错误仍作为小字详情保留。 */
function describeShellInfoError(raw) {
  const missing = /not found|unknown command|not registered|未注册|找不到|no such/i.test(raw);
  if (missing) {
    return {
      message:
        "当前桌面壳尚未提供本地服务接口，可能仍在重新编译或为旧版本；请稍候点击重试，若持续出现请重启开发进程。",
      detail: raw,
    };
  }
  return { message: `无法获取本地服务信息：${raw}`, detail: raw };
}

function clearPending(error) {
  for (const [, entry] of pending) {
    clearTimeout(entry.timer);
    entry.reject(error);
  }
  pending.clear();
}

function stopSocket() {
  if (reconnectTimer) {
    clearTimeout(reconnectTimer);
    reconnectTimer = null;
  }
  if (welcomeTimer) {
    clearTimeout(welcomeTimer);
    welcomeTimer = null;
  }
  if (ws) {
    ws.onopen = null;
    ws.onmessage = null;
    ws.onclose = null;
    ws.onerror = null;
    try {
      ws.close();
    } catch (_) {}
    ws = null;
  }
}

function wsOriginForBrowser() {
  const origin = location.origin; // http://host:port
  const wsScheme = origin.startsWith("https:") ? "wss" : "ws";
  const host = origin.replace(/^https?:\/\//, "");
  return `${wsScheme}://${host}/v1/rpc`;
}

function socketUrl() {
  if (isTauri()) {
    const port = serviceInfo?.port;
    return `ws://127.0.0.1:${port}/v1/rpc`;
  }
  return wsOriginForBrowser();
}

/* 打开连接并等待 welcome；resolve 时已握手成功，失败时按 close / 超时落状态并安排重连。 */
function openSocket() {
  return new Promise((resolve) => {
    setState("connecting");
    let settled = false;
    let socket;

    const finish = (ok, error = "") => {
      if (settled) return;
      settled = true;
      if (welcomeTimer) {
        clearTimeout(welcomeTimer);
        welcomeTimer = null;
      }
      if (ok) {
        setState("connected");
        backoffMs = RECONNECT_BASE_MS;
        if (everConnected) {
          window.dispatchEvent(new CustomEvent("coloop:reconnected"));
        }
        everConnected = true;
      } else if (state !== "failed") {
        setState("disconnected", error);
      }
      resolve();
    };

    try {
      socket = new WebSocket(socketUrl());
    } catch (e) {
      setState("failed", `无法连接本地服务：${e?.message || e}`);
      scheduleReconnect();
      resolve();
      return;
    }
    ws = socket;

    socket.onopen = () => {
      socket.send(JSON.stringify({ op: "auth", token: authToken }));
    };

    socket.onmessage = (event) => {
      let msg;
      try {
        msg = JSON.parse(event.data);
      } catch (_) {
        return;
      }
      if (msg.op === "welcome") {
        role = msg.role || role;
        finish(true);
        return;
      }
      if (typeof msg.id === "number") {
        const entry = pending.get(msg.id);
        if (!entry) return;
        pending.delete(msg.id);
        clearTimeout(entry.timer);
        if (msg.ok) entry.resolve(msg.result);
        else entry.reject(new Error(msg.error || `服务返回错误（${msg.code || "unknown"}）`));
        return;
      }
      if (msg.event) {
        const handlers = subscriptions.get(msg.event);
        if (handlers) {
          for (const handler of [...handlers]) {
            try {
              handler({ payload: msg.payload });
            } catch (e) {
              console.error("[service] 事件订阅处理失败", msg.event, e);
            }
          }
        }
      }
    };

    socket.onclose = (event) => {
      const authFailed = event?.code === 4001;
      clearPending(new Error("本地服务未连接"));
      stopSocket();
      if (authFailed) {
        setState("failed", "配对令牌无效或已被撤销，请重新配对");
        return;
      }
      if (manualStop) return;
      if (state !== "connecting") setState("disconnected", "本地服务连接已断开");
      scheduleReconnect();
    };

    socket.onerror = () => {
      try {
        socket.close();
      } catch (_) {}
    };

    welcomeTimer = setTimeout(() => {
      finish(false, "等待服务握手超时");
      scheduleReconnect();
    }, WELCOME_TIMEOUT_MS);
  });
}

function scheduleReconnect() {
  if (manualStop) return;
  if (reconnectTimer) clearTimeout(reconnectTimer);
  const delay = backoffMs;
  backoffMs = Math.min(backoffMs * 2, RECONNECT_MAX_MS);
  reconnectTimer = setTimeout(() => {
    if (manualStop) return;
    openSocket().catch(() => {});
  }, delay);
}

/* 初始化：取地址与令牌 → 建连 → 握手。浏览器无令牌时进入 need_pairing，不抛错。 */
export async function initService() {
  manualStop = false;
  stopSocket();
  clearPending(new Error("本地服务未连接"));
  pending.clear();

  if (isTauri()) {
    try {
      serviceInfo = await nativeInvoke("service_info");
      authToken = serviceInfo?.token || "";
    } catch (e) {
      const raw = String(e?.message || e);
      const { message, detail } = describeShellInfoError(raw);
      setState("failed", message, detail);
      return getServiceState();
    }
  } else {
    authToken = localStorage.getItem(TOKEN_KEY) || "";
    if (!authToken) {
      setState("need_pairing");
      return getServiceState();
    }
  }

  await openSocket();
  return getServiceState();
}

/* 主动重试（失败兜底界面的重试按钮）：重置退避并重新建连。 */
export async function retryConnect() {
  manualStop = false;
  backoffMs = RECONNECT_BASE_MS;
  return initService();
}

/* 业务 RPC 调用。未连接时立即 reject，并触发一次重连。 */
export function call(method, params = {}) {
  if (state !== "connected" || !ws || ws.readyState !== WebSocket.OPEN) {
    scheduleReconnect();
    return Promise.reject(new Error("本地服务未连接"));
  }
  const id = ++requestId;
  const timeout = METHOD_TIMEOUT_MS.get(method) || REQUEST_TIMEOUT_MS;
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      pending.delete(id);
      reject(new Error(`请求超时：${method}`));
    }, timeout);
    pending.set(id, { resolve, reject, timer });
    try {
      ws.send(JSON.stringify({ id, method, params }));
    } catch (e) {
      pending.delete(id);
      clearTimeout(timer);
      reject(e);
    }
  });
}

/* 事件订阅：返回取消订阅函数。 */
export function onEvent(name, handler) {
  let handlers = subscriptions.get(name);
  if (!handlers) {
    handlers = new Set();
    subscriptions.set(name, handlers);
  }
  handlers.add(handler);
  return () => {
    handlers.delete(handler);
  };
}

/* 浏览器远程配对：POST /v1/pair 换令牌，落 localStorage 后重新初始化。 */
export async function pairDevice(code, deviceName) {
  const res = await fetch("/v1/pair", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ code, deviceName }),
  });
  const data = await res.json().catch(() => ({}));
  if (!res.ok) {
    throw new Error(data.error || `配对失败（HTTP ${res.status}）`);
  }
  if (!data.token) throw new Error("配对响应缺少令牌");
  localStorage.setItem(TOKEN_KEY, data.token);
  if (deviceName) localStorage.setItem(DEVICE_NAME_KEY, deviceName);
  return initService();
}

export function clearDeviceToken() {
  try {
    localStorage.removeItem(TOKEN_KEY);
  } catch (_) {}
}

export function savedDeviceName() {
  try {
    return localStorage.getItem(DEVICE_NAME_KEY) || "";
  } catch (_) {
    return "";
  }
}
