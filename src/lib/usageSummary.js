/* 用量与成本汇总：全部从审计库已有的 usage_update 事件推导，不改变事件采集格式。
 *
 * 一条 usage_update 事件的有效载荷是 ACP SessionUpdate::UsageUpdate：
 *   { sessionUpdate: "usage_update", used, size, cost?: { amount, currency }, _meta? }
 * - token 用量：取 used（兼容 tokensUsed / tokens / total_tokens 等字段）；
 * - 成本：取 cost.amount（兼容 cost 为纯数字）；
 * - 耗时：事件自带 duration_ms / elapsedMs 等字段时按字段累加，否则取同一会话内
 *   该分组用量事件的时间跨度（最早 → 最晚）；
 * - session/load 续聊会回放历史通知：同一会话内载荷完全相同的 usage_update 只计一次；
 * - 缺失 token / cost / 耗时 时返回 null，由展示层显示占位符“—”，不会出现 NaN / undefined。
 */

export const USAGE_PLACEHOLDER = "—";

/* 与活动页保持一致的 Agent 展示名（Agent 页可再传入 CLI 列表里的 display 覆盖） */
export const USAGE_AGENT_NAMES = {
  opencode: "OpenCode",
  workbuddy: "WorkBuddy Code",
  dsh: "DSH",
  doubao: "豆包",
};

export const USAGE_UNKNOWN_AGENT = "未知 Agent";
export const USAGE_UNKNOWN_MODEL = "未知模型";
export const USAGE_UNLINKED_TASK = "未关联任务";

function parsePayload(raw) {
  if (raw && typeof raw === "object") return raw;
  if (typeof raw !== "string" || !raw.trim()) return null;
  try {
    const d = JSON.parse(raw);
    return d && typeof d === "object" ? d : null;
  } catch (_) {
    return null;
  }
}

function toNumber(v) {
  if (typeof v === "number") return Number.isFinite(v) ? v : null;
  if (typeof v === "string" && v.trim() !== "") {
    const n = Number(v);
    return Number.isFinite(n) ? n : null;
  }
  return null;
}

function firstNumber(values) {
  for (const v of values) {
    const n = toNumber(v);
    if (n != null) return n;
  }
  return null;
}

function firstText(values) {
  for (const v of values) {
    if (typeof v === "string" && v.trim()) return v.trim();
  }
  return "";
}

/* 时间戳 → 毫秒：兼容 ISO（含纳秒小数）、秒 / 毫秒时间戳 */
export function tsToMs(ts) {
  if (typeof ts === "number" && Number.isFinite(ts)) return ts > 1e12 ? ts : ts * 1000;
  const s = String(ts ?? "").trim();
  if (!s) return null;
  if (/^\d+(\.\d+)?$/.test(s)) {
    const n = Number(s);
    return Number.isFinite(n) ? (n > 1e12 ? n : n * 1000) : null;
  }
  /* 部分引擎不认 9 位小数秒：截到毫秒，并把日期与时间之间的空格换成 T */
  const iso = s
    .replace(/^(\d{4}-\d{2}-\d{2})[ ](\d{2}:\d{2}:\d{2})/, "$1T$2")
    .replace(/(\.\d{3})\d+/, "$1");
  const t = Date.parse(iso);
  return Number.isFinite(t) ? t : null;
}

/* 解析单条 usage_update 载荷；非用量事件 / 无法解析时返回 null */
export function parseUsagePayload(raw) {
  const d = parsePayload(raw);
  if (!d) return null;
  if (d.sessionUpdate && d.sessionUpdate !== "usage_update" && d.sessionUpdate !== "usage") return null;
  const meta = d._meta && typeof d._meta === "object" ? d._meta : {};
  const metaUsage = meta.usage && typeof meta.usage === "object" ? meta.usage : {};

  let tokens = firstNumber([
    d.used,
    d.tokensUsed,
    d.tokens,
    d.totalTokens,
    d.total_tokens,
    metaUsage.total_tokens,
    metaUsage.totalTokens,
  ]);
  if (tokens != null && tokens < 0) tokens = null;

  let cost = null;
  const rawCost = d.cost;
  if (rawCost && typeof rawCost === "object") {
    const amount = toNumber(rawCost.amount);
    if (amount != null) {
      cost = { amount, currency: String(rawCost.currency || d.currency || "").trim() };
    }
  } else {
    const amount = toNumber(rawCost);
    if (amount != null) cost = { amount, currency: String(d.currency || "").trim() };
  }

  const model = firstText([
    d.model,
    d.modelId,
    d.model_id,
    meta["codebuddy.ai/requestModelName"],
    meta["codebuddy.ai/requestModelId"],
    meta.model,
    meta.modelId,
    meta.model_id,
  ]);

  /* 事件自带的耗时字段（毫秒优先；无单位的 duration / elapsed 按秒理解） */
  let durationMs = null;
  const ms = firstNumber([
    d.duration_ms,
    d.durationMs,
    d.durationMillis,
    d.duration_millis,
    d.elapsed_ms,
    d.elapsedMs,
    meta.duration_ms,
    meta.durationMs,
    meta.elapsed_ms,
    meta.elapsedMs,
  ]);
  if (ms != null && ms >= 0) {
    durationMs = ms;
  } else {
    const secs = firstNumber([d.duration_s, d.duration, d.elapsed_s, d.elapsed, meta.duration, meta.elapsed]);
    if (secs != null && secs >= 0) durationMs = secs * 1000;
  }

  return { tokens, cost, model, durationMs };
}

/* 汇总一个会话里的 usage_update 事件。
 * 返回 { sessionId, agent, usageEvents, replaySkipped, items }，
 * items 里每条是去重后的有效用量记录。 */
export function extractSessionUsage(session, events) {
  const sessionId = String(session?.session_id || session?.sessionId || "");
  const agent = String(session?.agent || "");
  const seen = new Set();
  const items = [];
  let usageEvents = 0;
  let replaySkipped = 0;
  const list = Array.isArray(events) ? events : [];
  for (const ev of list) {
    if (!ev) continue;
    const kind = String(ev.kind || "");
    if (kind !== "usage" && kind !== "usage_update") continue;
    const parsed = parseUsagePayload(ev.payload);
    if (!parsed) continue;
    /* 回放去重：session/load 续聊会把历史 usage_update 原样再推一遍，
       同一会话内载荷一模一样的事件只保留第一条（最早出现的那条）。 */
    const rawKey = typeof ev.payload === "string" ? ev.payload : JSON.stringify(ev.payload ?? null);
    if (seen.has(rawKey)) {
      replaySkipped += 1;
      continue;
    }
    seen.add(rawKey);
    usageEvents += 1;
    items.push({
      tsMs: tsToMs(ev.ts),
      tokens: parsed.tokens,
      cost: parsed.cost,
      model: parsed.model,
      durationMs: parsed.durationMs,
    });
  }
  return { sessionId, agent, usageEvents, replaySkipped, items };
}

function taskLabel(t) {
  const title = String(t?.title || "").trim();
  if (title && title !== "未命名任务") return title;
  const id = String(t?.id || "").trim();
  if (id) return `${String(t?.category || "").trim() || "任务"}#${id}`;
  const goal = String(t?.goal || "").replace(/\s+/g, " ").trim();
  if (goal) return goal.length > 30 ? `${goal.slice(0, 30)}…` : goal;
  return "未命名任务";
}

function makeBucket(key, label, extra) {
  return {
    key,
    label,
    ...extra,
    events: 0,
    sessions: new Set(),
    tokens: null,
    tokenEvents: 0,
    explicitDurationMs: 0,
    explicitEvents: 0,
    costMap: new Map(),
    costEvents: 0,
    sessionSpanMs: 0,
    spanSessions: new Set(),
  };
}

function addToBucket(bucket, item, sessionId) {
  bucket.events += 1;
  bucket.sessions.add(sessionId);
  if (item.tokens != null) {
    bucket.tokens = (bucket.tokens ?? 0) + item.tokens;
    bucket.tokenEvents += 1;
  }
  if (item.cost) {
    const cur = item.cost.currency || "";
    bucket.costMap.set(cur, (bucket.costMap.get(cur) || 0) + item.cost.amount);
    bucket.costEvents += 1;
  }
  if (item.durationMs != null) {
    bucket.explicitDurationMs += item.durationMs;
    bucket.explicitEvents += 1;
  }
}

function finishBucket(bucket) {
  /* 事件自带耗时字段时以字段累加为准；否则才回退到用量事件的时间跨度 */
  const durationMs = bucket.explicitEvents
    ? bucket.explicitDurationMs
    : bucket.spanSessions.size
      ? bucket.sessionSpanMs
      : null;
  const costs = [...bucket.costMap.entries()]
    .filter(([, amount]) => Number.isFinite(amount))
    .map(([currency, amount]) => ({ currency, amount }))
    .sort((a, b) => {
      if (a.currency === b.currency) return 0;
      if (!a.currency) return 1;
      if (!b.currency) return -1;
      return a.currency.localeCompare(b.currency);
    });
  return {
    key: bucket.key,
    label: bucket.label,
    agentId: bucket.agentId || "",
    icon: bucket.icon || "",
    events: bucket.events,
    sessions: bucket.sessions.size,
    tokens: bucket.tokenEvents ? bucket.tokens : null,
    tokensMissing: bucket.events - bucket.tokenEvents,
    durationMs,
    costParts: bucket.costEvents ? costs : [],
    costMissing: bucket.events - bucket.costEvents,
  };
}

function sortRows(rows) {
  return rows.sort((a, b) => {
    const ta = a.tokens ?? -1;
    const tb = b.tokens ?? -1;
    if (tb !== ta) return tb - ta;
    const ca = a.costParts.reduce((s, x) => s + x.amount, 0);
    const cb = b.costParts.reduce((s, x) => s + x.amount, 0);
    if (cb !== ca) return cb - ca;
    return String(a.label).localeCompare(String(b.label), "zh-CN");
  });
}

/* 按 Agent / 模型 / 任务三个维度汇总。
 * sessionUsages: extractSessionUsage 的返回值数组
 * options.tasks: 当前项目的任务列表（用 session_id 关联任务；没有对应任务的归入「未关联任务」）
 * options.agentNames: { [agentId]: displayName }，覆盖默认展示名 */
export function buildUsageSummary(sessionUsages, { tasks = [], agentNames = {} } = {}) {
  const taskBySession = new Map();
  for (const t of Array.isArray(tasks) ? tasks : []) {
    const sid = String(t?.session_id || "");
    if (sid && !taskBySession.has(sid)) taskBySession.set(sid, t);
  }
  const agentBuckets = new Map();
  const modelBuckets = new Map();
  const taskBuckets = new Map();

  let totalEvents = 0;
  let totalSessions = 0;
  let replaySkipped = 0;

  for (const su of Array.isArray(sessionUsages) ? sessionUsages : []) {
    const items = Array.isArray(su?.items) ? su.items : [];
    replaySkipped += su?.replaySkipped || 0;
    if (!items.length) continue;
    totalSessions += 1;
    totalEvents += items.length;

    const sid = String(su.sessionId || "");
    const agentKey = String(su.agent || "");
    const task = taskBySession.get(sid) || null;

    /* 事件里没写模型的（例如同一轮首个 usage_update）跟随本会话实际使用的唯一模型；
       同一模型的不同大小写写法（展示名 / 模型 id）合并成规范展示名 */
    const modelVariants = new Map(); // lower -> Map(display -> count)
    for (const it of items) {
      if (!it.model) continue;
      const lk = it.model.toLowerCase();
      if (!modelVariants.has(lk)) modelVariants.set(lk, new Map());
      const variants = modelVariants.get(lk);
      variants.set(it.model, (variants.get(it.model) || 0) + 1);
    }
    const canonicalModel = new Map(); // lower -> display
    for (const [lk, variants] of modelVariants) {
      let best = "";
      let bestCount = -1;
      for (const [display, count] of variants) {
        const preferDisplayCase = count === bestCount && /[A-Z]/.test(display) && !/[A-Z]/.test(best);
        if (count > bestCount || preferDisplayCase) {
          best = display;
          bestCount = count;
        }
      }
      canonicalModel.set(lk, best);
    }
    const sessionModel = modelVariants.size === 1 ? [...canonicalModel.values()][0] : "";
    const taskModel = String(task?.model || "").trim();

    const agentName = agentNames[agentKey] || USAGE_AGENT_NAMES[agentKey] || agentKey || USAGE_UNKNOWN_AGENT;
    let ab = agentBuckets.get(agentKey || "__unknown__");
    if (!ab) {
      ab = makeBucket(agentKey || "__unknown__", agentName, { agentId: agentKey, icon: "smart_toy" });
      agentBuckets.set(ab.key, ab);
    }

    const taskKey = task ? String(task.id || sid) : "__unlinked__";
    const taskText = task ? taskLabel(task) : USAGE_UNLINKED_TASK;
    let tb = taskBuckets.get(taskKey);
    if (!tb) {
      tb = makeBucket(taskKey, taskText, { icon: task ? "task_alt" : "link_off" });
      taskBuckets.set(taskKey, tb);
    }

    /* 同一会话中每个维度分组的时间跨度（最早 → 最晚），用于「耗时」 */
    const spans = new Map(); // bucket -> { min, max, count }
    const touchSpan = (bucket, tsMs) => {
      if (tsMs == null) return;
      const cur = spans.get(bucket);
      if (!cur) spans.set(bucket, { min: tsMs, max: tsMs, count: 1 });
      else {
        if (tsMs < cur.min) cur.min = tsMs;
        if (tsMs > cur.max) cur.max = tsMs;
        cur.count += 1;
      }
    };

    for (const item of items) {
      const rawModel = String(item.model || sessionModel || taskModel || "").trim();
      const modelKey = rawModel ? canonicalModel.get(rawModel.toLowerCase()) || rawModel : "";
      const mKey = modelKey || "__unknown_model__";
      let mb = modelBuckets.get(mKey);
      if (!mb) {
        mb = makeBucket(mKey, modelKey || USAGE_UNKNOWN_MODEL, { icon: "memory" });
        modelBuckets.set(mKey, mb);
      }
      addToBucket(ab, item, sid);
      addToBucket(mb, item, sid);
      addToBucket(tb, item, sid);
      touchSpan(ab, item.tsMs);
      touchSpan(mb, item.tsMs);
      touchSpan(tb, item.tsMs);
    }
    for (const [bucket, span] of spans) {
      if (span.count >= 2) {
        bucket.sessionSpanMs += span.max - span.min;
        bucket.spanSessions.add(sid);
      }
    }
  }

  return {
    agent: sortRows([...agentBuckets.values()].map(finishBucket)),
    model: sortRows([...modelBuckets.values()].map(finishBucket)),
    task: sortRows([...taskBuckets.values()].map(finishBucket)),
    totals: { events: totalEvents, sessions: totalSessions, replaySkipped },
  };
}

/* ---------- 展示格式化：缺失值一律显示占位符“—”，不输出 NaN / undefined ---------- */

function trimFloat(n) {
  if (!Number.isFinite(n)) return "";
  /* 只抹掉浮点累加的尾差（如 0.1 + 0.2） */
  const rounded = Number(n.toPrecision(12));
  return String(Object.is(rounded, -0) ? 0 : rounded);
}

/* 简写计数：千位 k、万位 w、亿位 亿；保留两位小数并去掉无意义的尾随 0 */
function compactNumber(n, decimals = 2) {
  const abs = Math.abs(n);
  if (abs >= 1e8) return `${trimFloat(Number((n / 1e8).toFixed(decimals)))}亿`;
  if (abs >= 1e4) return `${trimFloat(Number((n / 1e4).toFixed(decimals)))}w`;
  if (abs >= 1e3) return `${trimFloat(Number((n / 1e3).toFixed(decimals)))}k`;
  return null;
}

export function formatTokens(tokens) {
  if (tokens == null || !Number.isFinite(tokens)) return USAGE_PLACEHOLDER;
  return compactNumber(tokens) ?? trimFloat(tokens);
}

/* 成本同样使用 k / w 简写；常规金额保留两位小数，小于 1 的金额保留三位有效数字 */
export function formatCostAmount(amount) {
  if (amount == null || !Number.isFinite(amount)) return USAGE_PLACEHOLDER;
  const compact = compactNumber(amount);
  if (compact) return compact;
  const abs = Math.abs(amount);
  if (abs === 0) return "0";
  if (abs < 1) return trimFloat(Number(amount.toPrecision(abs < 0.001 ? 2 : 3)));
  return trimFloat(Number(amount.toFixed(2)));
}

export function formatCost(costParts) {
  if (!Array.isArray(costParts) || !costParts.length) return USAGE_PLACEHOLDER;
  const parts = costParts
    .filter((p) => p && Number.isFinite(p.amount))
    .map((p) => `${formatCostAmount(p.amount)}${p.currency ? ` ${p.currency}` : ""}`);
  return parts.length ? parts.join(" + ") : USAGE_PLACEHOLDER;
}

export function formatUsageDuration(ms) {
  if (ms == null || !Number.isFinite(ms) || ms < 0) return USAGE_PLACEHOLDER;
  const total = Math.round(ms / 1000);
  if (total < 60) return `${total} 秒`;
  if (total < 3600) {
    const m = Math.floor(total / 60);
    const s = total % 60;
    return `${m} 分${s ? ` ${s} 秒` : ""}`;
  }
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  return `${h} 时${m ? ` ${m} 分` : ""}`;
}