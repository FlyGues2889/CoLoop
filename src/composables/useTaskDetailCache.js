import { invoke } from "../lib/tauri.js";

/* 任务详情按需缓存：列表接口已剥离重型字段（回复历史 / 最近回复 / 知识候选），
   详情页与弹窗需要时再调 `task_detail` 拉取，按项目 + 任务 id 做有界 LRU 缓存并合并回列表项。

   缓存只存「详情专用字段」，合并时列表新字段优先，绝不用缓存里的旧 goal / note 等覆盖新列表项。 */

/* 详情专用字段：与后端 slim 列表剥离的字段对应 */
export const DETAIL_FIELDS = ["last_reply", "replies", "knowledge_candidate"];

/* 缓存上限：同时在看的任务详情数，超出按 LRU 淘汰最久未访问的 */
const MAX_CACHE = 12;

/* key: `${rootKey}::${id}` -> 详情字段对象；Map 遍历顺序即插入顺序，尾部为最近访问 */
const cache = new Map();
/* 同 key 在途请求合并：key -> Promise，避免快速切换时重复拉取 */
const inflight = new Map();

function rootKeyOf(root) {
  return String(root || "")
    .trim()
    .replace(/[\\/]+$/, "")
    .toLowerCase();
}

function detailKey(root, id) {
  return `${rootKeyOf(root)}::${String(id || "")}`;
}

/* 从任务对象里挑出详情专用字段；没有任何字段时返回 null */
function pickDetail(task) {
  if (!task || typeof task !== "object") return null;
  const out = {};
  let has = false;
  for (const f of DETAIL_FIELDS) {
    if (Object.prototype.hasOwnProperty.call(task, f)) {
      out[f] = task[f];
      has = true;
    }
  }
  return has ? out : null;
}

function put(key, detail) {
  if (cache.has(key)) cache.delete(key);
  cache.set(key, detail);
  while (cache.size > MAX_CACHE) {
    const oldest = cache.keys().next().value;
    cache.delete(oldest);
  }
}

function touch(key) {
  const hit = cache.get(key);
  if (!hit) return null;
  cache.delete(key);
  cache.set(key, hit);
  return hit;
}

/** 某接口已经返回了完整任务（含详情字段）时顺手写入缓存，避免下次再拉。 */
export function seedTaskDetail(root, task) {
  if (!task || !task.id) return;
  const detail = pickDetail(task);
  if (!detail) return;
  put(detailKey(root, task.id), detail);
}

/** 读缓存详情（未命中返回 null）；命中即刷新 LRU 顺序。 */
export function getCachedDetail(root, id) {
  if (!id) return null;
  return touch(detailKey(root, id));
}

/** 把已缓存的详情字段贴到单条任务上：列表项字段优先，只补缓存里的详情字段。 */
export function mergeDetailIntoTask(root, task) {
  if (!task || typeof task !== "object") return task;
  const detail = getCachedDetail(root, task.id);
  if (!detail) return task;
  return { ...task, ...detail };
}

/** 把缓存详情合并进整条列表（列表刷新落地时统一过一遍）。 */
export function mergeDetailIntoList(root, list) {
  if (!Array.isArray(list)) return [];
  return list.map((t) => mergeDetailIntoTask(root, t));
}

/** 失效单个任务的缓存详情（任务更新 / 回退后详情可能已变时调用）。 */
export function invalidateTaskDetail(root, id) {
  cache.delete(detailKey(root, id));
}

/** 切换项目时清掉该项目的全部缓存详情（按 root 前缀隔离，双保险）。 */
export function clearRootDetails(root) {
  const prefix = `${rootKeyOf(root)}::`;
  for (const key of cache.keys()) {
    if (key.startsWith(prefix)) cache.delete(key);
  }
}

/** 供外部读取已缓存详情（不触发请求）。 */
export function detailOf(root, id) {
  return getCachedDetail(root, id);
}

/**
 * 按需拉取任务完整详情。
 * - 缓存命中（未强制）直接返回缓存；同 key 在途请求合并复用同一个 Promise；
 * - `force` 跳过缓存重拉；
 * - 响应回来后仅当任务 id 仍匹配才回写缓存，root / id 已变的过期响应不写回、不合并错任务。
 * 返回后端完整详情对象（调用方合并时只应取详情专用字段）。
 */
export async function fetchTaskDetail(root, id, { force = false } = {}) {
  if (!root || !id) return null;
  const key = detailKey(root, id);
  if (!force) {
    const cached = touch(key);
    if (cached) return cached;
    const pending = inflight.get(key);
    if (pending) return pending;
  } else {
    inflight.delete(key);
  }

  const promise = (async () => {
    try {
      const detail = await invoke("task_detail", { root, id });
      // 竞态保护：任务 id 对不上（切项目 / 切任务后的过期响应）不回写缓存
      if (detail && detail.id === id) {
        const picked = pickDetail(detail);
        if (picked) put(key, picked);
      }
      return detail;
    } finally {
      if (inflight.get(key) === promise) inflight.delete(key);
    }
  })();

  inflight.set(key, promise);
  return promise;
}
