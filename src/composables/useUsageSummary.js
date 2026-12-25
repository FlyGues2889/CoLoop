import { reactive } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { extractSessionUsage } from "../lib/usageSummary.js";

/* 审计库用量汇总的数据源：
   - 先取审计库里全部会话（audit_sessions），再逐个会话读取事件流（audit_events）；
   - 只保留 usage_update（kind = "usage"）事件，按会话维度去重后交给 usageSummary 聚合；
   - 会话逐个完成、结果渐进写入 usageStore，页面可以边扫边展示，不必等全部读完。 */

const SESSIONS_LIMIT = 5000;
const EVENTS_CAP = 200000; // 单会话事件读取上限，避免异常数据撑爆内存
const CONCURRENCY = 4;

export const usageStore = reactive({
  loading: false,
  loaded: false,
  error: "",
  scanned: 0, // 已扫描会话数
  total: 0, // 待扫描会话总数
  failed: 0, // 读取失败的会话数
  sessionUsages: [], // extractSessionUsage 结果（只包含有用量事件的会话）
  scannedAt: 0,
});

let inflight = null;

function errorText(e) {
  if (e == null) return "未知错误";
  if (typeof e === "string") return e;
  if (typeof e === "object" && typeof e.message === "string") return e.message;
  try {
    return JSON.stringify(e);
  } catch (_) {
    return String(e);
  }
}

function eventsLimitOf(session) {
  const ec = Number(session?.event_count);
  if (!Number.isFinite(ec)) return EVENTS_CAP;
  if (ec <= 0) return 0;
  return Math.min(EVENTS_CAP, ec + 16);
}

async function runPool(items, limit, worker) {
  let next = 0;
  const runners = Array.from({ length: Math.min(limit, items.length) }, async () => {
    for (;;) {
      const i = next;
      next += 1;
      if (i >= items.length) return;
      await worker(items[i], i);
    }
  });
  await Promise.all(runners);
}

async function scanUsage() {
  usageStore.loading = true;
  usageStore.error = "";
  usageStore.scanned = 0;
  usageStore.total = 0;
  usageStore.failed = 0;

  let sessions = [];
  try {
    const res = await invoke("audit_sessions", { limit: SESSIONS_LIMIT });
    sessions = Array.isArray(res) ? res : [];
  } catch (e) {
    usageStore.error = errorText(e);
    usageStore.loading = false;
    usageStore.loaded = true;
    return;
  }

  const usages = [];
  let scanned = 0;
  let failed = 0;
  let pendingSync = false;
  usageStore.total = sessions.length;

  await runPool(sessions, CONCURRENCY, async (session) => {
    const sid = String(session?.session_id || "");
    if (!sid) {
      scanned += 1;
      usageStore.scanned = scanned;
      return;
    }
    const limit = eventsLimitOf(session);
    let events = [];
    if (limit > 0) {
      try {
        const res = await invoke("audit_events", { sessionId: sid, limit });
        events = Array.isArray(res) ? res : [];
      } catch (_) {
        failed += 1;
        usageStore.failed = failed;
      }
    }
    if (events.length) {
      const su = extractSessionUsage(session, events);
      if (su.items.length || su.replaySkipped) usages.push(su);
    }
    scanned += 1;
    usageStore.scanned = scanned;
    /* 每完成一个会话就把当前结果同步给界面（渐进展示） */
    if (!pendingSync) {
      pendingSync = true;
      queueMicrotask(() => {
        pendingSync = false;
        if (usageStore.loading) usageStore.sessionUsages = usages.slice();
      });
    }
  });

  usageStore.sessionUsages = usages;
  usageStore.scannedAt = Date.now();
  usageStore.loaded = true;
  usageStore.loading = false;
}

/* 进入 Agent 页时调用：已加载过就直接复用内存结果，force=true 才重新扫描审计库 */
export function ensureUsageSummary({ force = false } = {}) {
  if (!force && (usageStore.loaded || usageStore.loading)) {
    return inflight || Promise.resolve(usageStore.sessionUsages);
  }
  if (inflight && !force) return inflight;
  const p = scanUsage().finally(() => {
    if (inflight === p) inflight = null;
  });
  inflight = p;
  return p;
}

export function refreshUsageSummary() {
  return ensureUsageSummary({ force: true });
}