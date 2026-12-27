import { invoke } from "../lib/tauri.js";

/* 页面数据缓存：TTL + 并发合并（同一 key 同一时刻只发一次请求）。
   分页首屏和切页都先读缓存直接渲染，避免每次挂载重复 invoke；手动刷新用 force 绕过缓存。
   缓存条目有硬容量上限（LRU）与硬年龄上限：即使调用方不传 TTL（ttl=0 不做 TTL 校验），
   陈旧条目也不会无限驻留内存。 */

/* 缓存条目硬容量上限；硬年龄上限（毫秒），超出后一律视为过期 */
const STORE_MAX = 64;
const MAX_AGE = 10 * 60 * 1000;

const store = new Map(); // key -> { value, at }（Map 顺序即访问顺序，队首最旧）
const inflight = new Map(); // key -> Promise

export function rootKey(root) {
  return String(root || "")
    .trim()
    .replace(/\\/g, "/")
    .replace(/\/+$/, "")
    .toLowerCase();
}

export const cacheKey = {
  cliStatus: "cli_status",
  listAgents: "list_agents",
  auditStats: "audit_stats",
  auditSessions: (limit) => `audit_sessions:${limit}`,
  auditEvents: (sessionId, limit) => `audit_events:${sessionId}:${limit}`,
  knowledgeList: (root) => `knowledge_list:${rootKey(root)}`,
  sectorConfig: (root) => `sector_config:${rootKey(root)}`,
  policyInfo: (root) => `policy_info:${rootKey(root)}`,
  appPaths: (root) => `app_paths:${rootKey(root)}`,
  unattended: (root) => `task_unattended:${rootKey(root)}`,
  tasksList: (root) => `tasks_list:${rootKey(root)}`,
};

export const CACHE_TTL = {
  cli: 30000,
  agents: 15000,
  knowledge: 8000,
  sectorConfig: 15000,
  policy: 15000,
  paths: 30000,
  auditStats: 10000,
  auditSessions: 10000,
  auditEvents: 5000,
  unattended: 15000,
  tasks: 8000,
};

/* LRU 命中后把条目移到队尾（最新）；先清过期条目，再按容量淘汰队首最旧条目 */
function evict() {
  const now = Date.now();
  for (const [k, v] of store) {
    if (now - v.at > MAX_AGE) store.delete(k);
  }
  while (store.size > STORE_MAX) {
    const oldest = store.keys().next().value;
    store.delete(oldest);
  }
}

export function peekCached(key, ttl = 0) {
  const hit = store.get(key);
  if (!hit) return undefined;
  if (Date.now() - hit.at > MAX_AGE) {
    store.delete(key);
    return undefined;
  }
  if (ttl > 0 && Date.now() - hit.at > ttl) return undefined;
  /* 命中即更新 LRU 位置：删除后重新写入，落到队尾 */
  store.delete(key);
  store.set(key, hit);
  return hit.value;
}

export function writeCached(key, value) {
  store.set(key, { value, at: Date.now() });
  evict();
  return value;
}

export function invalidateCached(key) {
  store.delete(key);
  inflight.delete(key);
}

export function cachedInvoke(key, command, args, { ttl = 0, force = false } = {}) {
  if (!force) {
    const hit = peekCached(key, ttl);
    if (hit !== undefined) return Promise.resolve(hit);
    if (inflight.has(key)) return inflight.get(key);
  }
  const p = Promise.resolve()
    .then(() => invoke(command, args))
    .then((value) => {
      writeCached(key, value);
      return value;
    })
    .finally(() => {
      if (inflight.get(key) === p) inflight.delete(key);
    });
  if (!force) inflight.set(key, p);
  return p;
}

/* ---------- 各分页共用的数据请求（全部走缓存，避免重复请求） ---------- */

export function fetchCliStatus({ force = false } = {}) {
  return cachedInvoke(cacheKey.cliStatus, "cli_status", undefined, { ttl: CACHE_TTL.cli, force });
}

export function fetchListAgents({ force = false } = {}) {
  return cachedInvoke(cacheKey.listAgents, "list_agents", undefined, { ttl: CACHE_TTL.agents, force });
}

export function fetchKnowledgeList(root, { force = false } = {}) {
  if (!root) return Promise.resolve([]);
  return cachedInvoke(cacheKey.knowledgeList(root), "knowledge_list", { root }, {
    ttl: CACHE_TTL.knowledge,
    force,
  });
}

export function fetchSectorConfig(root, { force = false } = {}) {
  if (!root) return Promise.resolve(null);
  return cachedInvoke(cacheKey.sectorConfig(root), "sector_config_get", { root }, {
    ttl: CACHE_TTL.sectorConfig,
    force,
  });
}

export function fetchPolicyInfo(root, { force = false } = {}) {
  if (!root) return Promise.resolve(null);
  return cachedInvoke(cacheKey.policyInfo(root), "policy_info", { root }, {
    ttl: CACHE_TTL.policy,
    force,
  });
}

export function fetchAppPaths(root, { force = false } = {}) {
  return cachedInvoke(cacheKey.appPaths(root), "app_paths", { root: root || null }, {
    ttl: CACHE_TTL.paths,
    force,
  });
}

export function fetchTaskUnattended(root, { force = false } = {}) {
  if (!root) return Promise.resolve([]);
  return cachedInvoke(cacheKey.unattended(root), "task_unattended_list", { root }, {
    ttl: CACHE_TTL.unattended,
    force,
  });
}

export function fetchAuditStats({ force = false } = {}) {
  return cachedInvoke(cacheKey.auditStats, "audit_stats", undefined, {
    ttl: CACHE_TTL.auditStats,
    force,
  });
}

export function fetchAuditSessions(limit, { force = false } = {}) {
  const n = Number(limit) || 0;
  if (n <= 0) return Promise.resolve([]);
  /* audit_sessions 每次都要对整张 events 表做会话聚合，LIMIT 大小几乎不影响耗时；
     统一按 40 条缓存，设置页（1 条）与活动页（40 条）共用同一次查询结果。 */
  return cachedInvoke(cacheKey.auditSessions(40), "audit_sessions", { limit: 40 }, {
    ttl: CACHE_TTL.auditSessions,
    force,
  }).then((list) => (Array.isArray(list) ? list.slice(0, n) : []));
}

export function fetchAuditEvents(sessionId, limit = 600, { force = false } = {}) {
  if (!sessionId) return Promise.resolve([]);
  return cachedInvoke(cacheKey.auditEvents(sessionId, limit), "audit_events", { sessionId, limit }, {
    ttl: CACHE_TTL.auditEvents,
    force,
  });
}

/* 孤立任务回收每次会话每个项目只跑一次（结果对页面展示无影响，重复跑只会拖慢首屏） */
const orphansRecovered = new Set();

export function recoverOrphansOnce(root) {
  const k = rootKey(root);
  if (!k || orphansRecovered.has(k)) return Promise.resolve();
  orphansRecovered.add(k);
  return invoke("task_recover_orphans", { root }).catch((err) => {
    orphansRecovered.delete(k);
    throw err;
  });
}

/* 应用就绪后的空闲预热：把其余分页首屏要用的数据提前拉进缓存，首次切页也能立刻渲染。
   只做 best-effort，任何失败都吞掉，不影响当前页面。 */
export function warmPageCaches(root) {
  /* 不预热 audit_sessions / audit_events：大型审计库上的会话聚合是同步重查询，
     启动空闲阶段触发会长时间阻塞主线程，让刚加载完的切页明显卡顿；交给活动 / 设置页按需加载。 */
  const jobs = [
    fetchCliStatus(),
    fetchListAgents(),
    fetchAuditStats(),
  ];
  if (root) {
    jobs.push(
      fetchKnowledgeList(root),
      fetchSectorConfig(root),
      fetchPolicyInfo(root),
      fetchAppPaths(root)
    );
  }
  return Promise.allSettled(jobs);
}