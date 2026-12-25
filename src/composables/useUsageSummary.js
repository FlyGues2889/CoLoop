import { reactive } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { extractSessionUsage } from "../lib/usageSummary.js";

/* 审计库用量汇总的数据源：
   - 默认不扫描，只有用户点击计算按钮时才读取审计库里全部会话（audit_sessions）与事件流（audit_events）；
   - 只保留 usage_update（kind = "usage"）事件，按会话维度去重后交给 usageSummary 聚合；
   - 计算过程分批让出主线程并节流进度刷新，避免长时间占用渲染；
   - 成功结果保存在本机，刷新或重启后可直接查看上次计算结果，不会自动重新计算。 */

const SESSIONS_LIMIT = 5000;
const EVENTS_CAP = 200000; // 单会话事件读取上限，避免异常数据撑爆内存
const CONCURRENCY = 4;
const STORAGE_KEY = "coloop.usageSummary";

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

function readSaved() {
  if (typeof localStorage === "undefined") return null;
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return null;
    const data = JSON.parse(raw);
    if (!data || !Array.isArray(data.sessionUsages)) return null;
    return {
      sessionUsages: data.sessionUsages,
      scannedAt: Number(data.scannedAt) || 0,
    };
  } catch (_) {
    return null;
  }
}

const saved = readSaved();

export const usageStore = reactive({
  loading: false,
  loaded: !!saved,
  error: "",
  scanned: 0,
  total: 0,
  failed: 0,
  sessionUsages: saved ? saved.sessionUsages : [],
  scannedAt: saved ? saved.scannedAt : 0,
});

function saveResult() {
  if (typeof localStorage === "undefined") return;
  try {
    localStorage.setItem(
      STORAGE_KEY,
      JSON.stringify({
        v: 1,
        scannedAt: usageStore.scannedAt,
        sessionUsages: usageStore.sessionUsages,
      })
    );
  } catch (_) {
    /* 结果过大或本机存储不可用时只保留本次内存结果 */
  }
}

let inflight = null;

const now = () => (typeof performance !== "undefined" ? performance.now() : Date.now());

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
  if (usageStore.loading) return;
  usageStore.loading = true;
  usageStore.error = "";
  usageStore.scanned = 0;
  usageStore.total = 0;
  usageStore.failed = 0;

  try {
    let sessions = [];
    try {
      const res = await invoke("audit_sessions", { limit: SESSIONS_LIMIT });
      sessions = Array.isArray(res) ? res : [];
    } catch (e) {
      usageStore.error = errorText(e);
      return;
    }

    const usages = [];
    let scanned = 0;
    let failed = 0;
    let lastProgressAt = 0;
    let lastYieldAt = now();
    usageStore.total = sessions.length;

    const publishProgress = (force = false) => {
      const t = now();
      if (!force && t - lastProgressAt < 80) return;
      lastProgressAt = t;
      usageStore.scanned = scanned;
      usageStore.failed = failed;
    };

    const yieldToMain = async () => {
      if (now() - lastYieldAt < 24) return;
      await new Promise((resolve) => setTimeout(resolve, 0));
      lastYieldAt = now();
    };

    await runPool(sessions, CONCURRENCY, async (session) => {
      const sid = String(session?.session_id || "");
      if (sid) {
        const limit = eventsLimitOf(session);
        let events = [];
        if (limit > 0) {
          try {
            const res = await invoke("audit_events", { sessionId: sid, limit });
            events = Array.isArray(res) ? res : [];
          } catch (_) {
            failed += 1;
          }
        }
        if (events.length) {
          try {
            const su = extractSessionUsage(session, events);
            if (su.items.length || su.replaySkipped) usages.push(su);
          } catch (_) {
            failed += 1;
          }
        }
      }
      scanned += 1;
      publishProgress();
      await yieldToMain();
    });

    usageStore.sessionUsages = usages;
    usageStore.scanned = sessions.length;
    usageStore.failed = failed;
    usageStore.scannedAt = Date.now();
    usageStore.loaded = true;
    saveResult();
  } catch (e) {
    usageStore.error = errorText(e);
  } finally {
    usageStore.loading = false;
  }
}

/* 按钮触发的入口：计算中重复调用直接复用同一个任务，不会重复扫描 */
export function computeUsageSummary() {
  if (usageStore.loading) return inflight || Promise.resolve(usageStore.sessionUsages);
  const p = scanUsage().finally(() => {
    if (inflight === p) inflight = null;
  });
  inflight = p;
  return p;
}

export function refreshUsageSummary() {
  return computeUsageSummary();
}