import { reactive } from "vue";
import { invoke } from "../lib/tauri.js";
import { listen } from "../lib/events.js";

/* 项目扫描缓存：打开项目先用上次的结果把页面铺出来，再后台静默重扫，回来后更新。
   - 同一 root 的并发扫描合并成一次：切换页面、多个视图同时要数据时不重复扫
   - 结果写进 localStorage，重开应用也能立刻出页面
   - 缓存项一律整体替换成新对象，视图用浅层 watch 就能收到更新 */

const KEY = "coloop.scanCache.v1";
/* 内存里同时保留的 root 数上限（LRU，当前写入的 root 受保护）；落盘 root 数同上 */
const MEM_ROOTS_MAX = 4;
const PERSIST_ROOTS_MAX = 4;
/* 落盘每个 root 最多保留的任务数（按更新时间倒序） */
const PERSIST_TASKS_MAX = 80;
/* 落盘 JSON 字符预算：超出后先丢旧 root 的 tasks、再丢旧 root、最后只保 info */
const PERSIST_JSON_BUDGET = 500_000;
/* 落盘时从任务对象剥离的详情大字段（回复正文 / 历史回复 / 知识候选） */
const STRIP_FIELDS = ["last_reply", "replies", "knowledge_candidate"];

export const scanStore = reactive({ roots: {} });

const inflight = new Map();
let hydrated = false;

function normPath(root) {
  return String(root || "").trim().replace(/[\\/]+$/, "");
}

/* 缓存键：Windows / macOS 路径不区分大小写，统一小写避免同一项目存两份 */
function keyOf(root) {
  return normPath(root).toLowerCase();
}

function hydrate() {
  if (hydrated) return;
  hydrated = true;
  try {
    const raw = localStorage.getItem(KEY);
    if (!raw) return;
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return;
    for (const [k, v] of Object.entries(parsed)) {
      if (v && typeof v === "object") scanStore.roots[k] = v;
    }
  } catch (_) {}
}

/* 落盘前剥离任务详情大字段；对后端新旧两种任务结构都兼容（字段不存在时原样跳过） */
function slimTask(t) {
  if (!t || typeof t !== "object") return t;
  const out = { ...t };
  for (const f of STRIP_FIELDS) delete out[f];
  return out;
}

function taskTime(t) {
  return Number(t?.updated_at || t?.ended_at || t?.created_at || t?.started_at || 0);
}

/* 落盘快照：按更新时间倒序截取最近一批任务，再剥离大字段 */
function slimTasks(tasks) {
  const arr = Array.isArray(tasks) ? tasks.slice() : [];
  arr.sort((a, b) => taskTime(b) - taskTime(a));
  return arr.slice(0, PERSIST_TASKS_MAX).map(slimTask);
}

function persist() {
  try {
    const keys = Object.keys(scanStore.roots)
      .sort((a, b) => (scanStore.roots[b].at || 0) - (scanStore.roots[a].at || 0))
      .slice(0, PERSIST_ROOTS_MAX);
    const out = {};
    for (const k of keys) {
      const v = scanStore.roots[k];
      out[k] = { info: v?.info || null, at: v?.at || 0, tasks: slimTasks(v?.tasks) };
    }
    let json = JSON.stringify(out);
    /* 超预算逐级降级：先清空旧 root 的 tasks 只留 info，再丢最旧的 root */
    if (json.length > PERSIST_JSON_BUDGET) {
      for (const k of [...keys].reverse()) {
        if (json.length <= PERSIST_JSON_BUDGET) break;
        out[k] = { info: out[k].info, at: out[k].at, tasks: [] };
        json = JSON.stringify(out);
      }
    }
    if (json.length > PERSIST_JSON_BUDGET) {
      for (const k of [...keys].reverse()) {
        if (json.length <= PERSIST_JSON_BUDGET) break;
        delete out[k];
        json = JSON.stringify(out);
      }
    }
    localStorage.setItem(KEY, json);
  } catch (e) {
    /* QuotaExceededError 等写盘失败：先降级到只存 info 重试，仍失败就清掉旧缓存，不撑爆本地存储 */
    try {
      const keys = Object.keys(scanStore.roots).slice(0, PERSIST_ROOTS_MAX);
      const out = {};
      for (const k of keys) out[k] = { info: scanStore.roots[k]?.info || null, at: scanStore.roots[k]?.at || 0, tasks: [] };
      localStorage.setItem(KEY, JSON.stringify(out));
    } catch (_) {
      try { localStorage.removeItem(KEY); } catch (__) {}
    }
  }
}

function put(root, patch, persistNow = true) {
  const key = keyOf(root);
  if (!key) return null;
  hydrate();
  const cur = scanStore.roots[key];
  const next = {
    info: cur?.info || null,
    tasks: cur?.tasks || [],
    at: cur?.at || 0,
    ...patch,
  };
  scanStore.roots[key] = next;
  /* 内存 LRU：超出上限淘汰最旧的其他 root；正在写入的当前 root 保留 */
  const keys = Object.keys(scanStore.roots).sort(
    (a, b) => (scanStore.roots[b].at || 0) - (scanStore.roots[a].at || 0)
  );
  for (const k of keys.slice(MEM_ROOTS_MAX)) {
    if (k === key) continue;
    delete scanStore.roots[k];
  }
  /* 只有整仓扫描才落盘：轮询任务列表很频繁，每次都序列化整份缓存没必要 */
  if (persistNow) persist();
  return next;
}

/* 上次的扫描结果；没有则返回 null（视图据此决定是否需要等第一次扫描） */
export function entryOf(root) {
  const key = keyOf(root);
  if (!key) return null;
  hydrate();
  return scanStore.roots[key] || null;
}

/* 非强制扫描的新鲜期：切页 / 多视图同时挂载时直接复用刚扫过的结果，
   只有超过这个时间才真正回后端重扫（手动刷新与新建项目传 force 绕过） */
export const SCAN_FRESH_MS = 8000;

/* 扫描并写入缓存；同一 root 的并发调用合并成一次 */
export function scanProject(root, { force = false, freshMs = SCAN_FRESH_MS } = {}) {
  const path = normPath(root);
  if (!path) return Promise.resolve(null);
  const key = keyOf(path);
  hydrate();
  if (!force) {
    if (inflight.has(key)) return inflight.get(key);
    const cur = scanStore.roots[key];
    if (cur && cur.info && freshMs > 0 && Date.now() - (cur.at || 0) < freshMs) {
      return Promise.resolve(cur);
    }
  }
  const p = (async () => {
    try {
      /* 整仓扫描与任务列表互不依赖，并行发出去省掉一次串行往返 */
      const [info, tasks] = await Promise.all([
        invoke("project_open", { root: path }),
        invoke("tasks_list", { root: path }),
      ]);
      const at = Date.now();
      const snap = put(path, { info, tasks, at });
      const k2 = keyOf(info?.root);
      if (k2 && k2 !== key) put(info.root, { info, tasks, at });
      return snap;
    } finally {
      if (inflight.get(key) === p) inflight.delete(key);
    }
  })();
  inflight.set(key, p);
  return p;
}

/* 只读任务列表（便宜）：轮询用；整仓扫描在途时直接等它的结果 */
export async function syncTasks(root) {
  const path = normPath(root);
  if (!path) return [];
  const key = keyOf(path);
  hydrate();
  if (inflight.has(key)) {
    const snap = await inflight.get(key);
    return snap?.tasks || [];
  }
  const tasks = await invoke("tasks_list", { root: path });
  put(path, { tasks }, false);
  return tasks;
}

/* 视图本地改动任务后同步进缓存，避免下次静默刷新把新状态盖回去 */
export function writeTasks(root, tasks) {
  put(root, { tasks }, false);
}

export function forgetScan(root) {
  const key = keyOf(root);
  if (!key) return;
  hydrate();
  delete scanStore.roots[key];
  persist();
}

/* ---- 后台刷新：任务页 / 分支页 / 地图页共用一个定时器 ----
   后端任务变更会主动发 `task-changed` 事件，收到后短防抖即时 syncTasks（任务新建 / 状态更新 / 通知不再等轮询）；
   定时器只作兜底：每 everyMs 读一次任务列表，每 scanEvery 次才整仓重扫一次；
   窗口不可见时定时器跳过，回到前台立刻补一次。 */
let pollTimer = null;
let pollTick = 0;
let unbind = null;

export function startProjectPoller(getRoot, { everyMs = 15000, scanEvery = 8 } = {}) {
  stopProjectPoller();
  pollTick = 0;
  const run = () => {
    const root = getRoot();
    if (!root || (typeof document !== "undefined" && document.hidden)) return;
    pollTick += 1;
    const job = pollTick % scanEvery === 0 ? scanProject(root) : syncTasks(root);
    Promise.resolve(job).catch(() => {});
  };
  let stopped = false;
  let unlistenTaskChanged = null;
  let pushTimer = null;
  const onPush = (event) => {
    const root = getRoot();
    if (!root) return;
    const payload = event?.payload || {};
    if (payload.root && keyOf(payload.root) !== keyOf(root)) return;
    clearTimeout(pushTimer);
    pushTimer = setTimeout(() => {
      pushTimer = null;
      const curRoot = getRoot();
      if (!curRoot) return;
      Promise.resolve(syncTasks(curRoot)).catch(() => {});
    }, 60);
  };
  listen("task-changed", onPush)
    .then((fn) => {
      if (stopped) fn();
      else unlistenTaskChanged = fn;
    })
    .catch(() => {});
  pollTimer = setInterval(run, everyMs);
  const onWake = () => {
    if (typeof document !== "undefined" && document.hidden) return;
    run();
  };
  /* 服务桥重连成功：事件订阅可能有缺口，主动重扫当前项目补齐状态 */
  const onReconnected = () => {
    const root = getRoot();
    if (!root) return;
    Promise.resolve(scanProject(root)).catch(() => {});
  };
  document.addEventListener("visibilitychange", onWake);
  window.addEventListener("focus", onWake);
  window.addEventListener("coloop:reconnected", onReconnected);
  unbind = () => {
    stopped = true;
    clearTimeout(pushTimer);
    pushTimer = null;
    if (unlistenTaskChanged) {
      try {
        unlistenTaskChanged();
      } catch (_) {}
      unlistenTaskChanged = null;
    }
    document.removeEventListener("visibilitychange", onWake);
    window.removeEventListener("focus", onWake);
    window.removeEventListener("coloop:reconnected", onReconnected);
  };
}

export function stopProjectPoller() {
  if (pollTimer) {
    clearInterval(pollTimer);
    pollTimer = null;
  }
  if (unbind) {
    unbind();
    unbind = null;
  }
}
