import { computed, inject, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { showError } from "./useSnackbar.js";
import { contractOf as findContract, isContractStale } from "../lib/taskRules.js";
import { scanProject, syncTasks, writeTasks } from "./useProjectScan.js";
import { CACHE_TTL, cacheKey, peekCached, fetchListAgents } from "./useInvokeCache.js";
import { TASK_SYNC_TIMEOUT_MS, withTimeout } from "./useTaskActions.js";

/* 项目工作数据的唯一来源：任务、契约、联合验收结果、Agent 列表与项目信息。
   任务页创建并持有，协作组通过 provide/inject 消费同一份 ref，不再各自 invoke / 维护副本。
   数据来源仍是现有命令：scanProject（project_open + tasks_list）、contract_list、contract_verify_get、list_agents。 */

export const PROJECT_WORK = Symbol("coloop.project-work");

/* 协作组等内嵌视图取共享数据；未提供时直接报错，避免悄悄退回到第二份数据源 */
export function injectProjectWork() {
  const work = inject(PROJECT_WORK, null);
  if (!work) throw new Error("项目工作数据尚未提供：请在任务页内使用协作组视图");
  return work;
}

export function useProjectWork(options = {}) {
  const {
    root: rootOf = () => "",
    /* 整仓扫描结果落到调用方页面的钩子（任务页的 applySnap：同步时间、乐观状态保护、清残留「取消中」） */
    onSnap = null,
    onError = (e) => showError(e),
  } = options;

  const root = computed(() => String(rootOf() || ""));
  const tasks = ref([]);
  const info = ref(null);
  const contracts = ref([]);
  const verifyMap = ref({});
  const agents = ref([]);
  /* 协作组当前选中的契约：任务详情「联合验收」跳转与协作组内部选择共用同一个 id */
  const selectedContractId = ref(null);

  /* 切换项目：上一个项目的契约与联合验收结果先清空，等 refreshContracts 回来再铺 */
  watch(root, () => {
    contracts.value = [];
    verifyMap.value = {};
    selectedContractId.value = null;
  });
  /* 契约列表变化后保证选中项仍然有效：当前选中被删 / 不存在时回退到第一个 */
  watch(contracts, (list) => {
    const want = selectedContractId.value;
    if (!list.some((c) => c.id === want)) {
      selectedContractId.value = list[0]?.id || null;
    }
  });

  /* ---- 查询 ---- */
  function taskById(id) {
    return id ? tasks.value.find((t) => t.id === id) || null : null;
  }
  function contractOf(id) {
    return findContract(contracts.value, id);
  }
  function contractStale(t) {
    return isContractStale(t, contracts.value);
  }
  /* 指定契约最近一次联合验收结果（contract_verify_get 的缓存） */
  function contractVerify(id) {
    if (!id) return null;
    return verifyMap.value[id] || null;
  }

  /* ---- 选中契约（共享状态） ---- */
  function selectContract(id) {
    const want = id || null;
    const list = contracts.value;
    /* id 为空或不在当前契约列表里时回退到第一个；列表还没加载完则先记住，等列表回来再校验 */
    if (!want || (list.length && !list.some((c) => c.id === want))) {
      selectedContractId.value = list[0]?.id || null;
      return;
    }
    selectedContractId.value = want;
  }

  /* ---- 扫描快照落地 ---- */
  function applySnap(snap) {
    if (!snap) return;
    if (typeof onSnap === "function") {
      onSnap(snap);
      return;
    }
    if (snap.info) info.value = snap.info;
    if (Array.isArray(snap.tasks)) tasks.value = snap.tasks;
  }

  /* ---- 任务 / 项目信息：整仓扫描与轻量同步 ---- */
  /* 扫描（project_open + tasks_list），force 时绕过新鲜期；结果经 applySnap 落到任务页状态 */
  async function scan({ force = false } = {}) {
    const r = rootOf();
    if (!r) return null;
    const snap = await scanProject(r, { force });
    if (rootOf() === r) applySnap(snap);
    return snap;
  }

  /* 强制重扫仓库（板块 / 分支 / 脏文件）并带超时，任务操作之后的刷新用 */
  async function rescan() {
    const r = rootOf();
    if (!r) return null;
    const snap = await withTimeout(
      scanProject(r, { force: true }),
      TASK_SYNC_TIMEOUT_MS,
      "刷新项目状态超时，请稍后刷新"
    );
    if (rootOf() === r) applySnap(snap);
    return snap;
  }

  /* 只读任务列表（tasks_list）：同步后端任务状态并写扫描缓存，供 useTaskActions 的 sync 调用；
     传入操作发起时的 root，项目已切走时只返回列表、不覆盖当前项目的共享 tasks */
  async function refreshTasks(r = rootOf()) {
    if (!r) return [];
    const list = await withTimeout(
      syncTasks(r),
      TASK_SYNC_TIMEOUT_MS,
      "同步任务状态超时，请稍后刷新"
    );
    if (rootOf() === r) {
      tasks.value = Array.isArray(list) ? list : [];
      writeTasks(r, tasks.value);
      return tasks.value;
    }
    return list;
  }

  /* ---- 契约与联合验收结果（contract_list / contract_verify_get） ---- */
  function setContracts(list) {
    contracts.value = Array.isArray(list) ? list : [];
  }
  function setVerify(id, res) {
    if (!id) return;
    if (!res) {
      const next = { ...verifyMap.value };
      delete next[id];
      verifyMap.value = next;
      return;
    }
    verifyMap.value = { ...verifyMap.value, [id]: res };
  }

  /* 重新拉取全部契约的联合验收结果（单个契约没有记录时跳过，不算失败） */
  async function refreshVerify(r = rootOf()) {
    if (!r) {
      verifyMap.value = {};
      return verifyMap.value;
    }
    const list = contracts.value;
    const pairs = await Promise.all(
      list.map(async (c) => {
        try {
          const v = await invoke("contract_verify_get", { root: r, id: c.id });
          return [c.id, v];
        } catch {
          return [c.id, null];
        }
      })
    );
    if (rootOf() !== r) return verifyMap.value;
    verifyMap.value = Object.fromEntries(pairs.filter(([, v]) => !!v));
    return verifyMap.value;
  }

  /* 契约列表 + 联合验收结果一起刷新：任务页与协作组共用这一条加载路径 */
  async function refreshContracts(r = rootOf()) {
    if (!r) {
      contracts.value = [];
      verifyMap.value = {};
      return [];
    }
    let list;
    try {
      list = await invoke("contract_list", { root: r });
    } catch (e) {
      if (rootOf() === r) {
        contracts.value = [];
        verifyMap.value = {};
        onError(e);
      }
      return [];
    }
    if (rootOf() !== r) return [];
    setContracts(list);
    await refreshVerify(r);
    return contracts.value;
  }

  /* ---- Agent 列表（list_agents，带缓存） ---- */
  async function loadAgents({ force = false } = {}) {
    try {
      const hit = force ? undefined : peekCached(cacheKey.listAgents, CACHE_TTL.agents);
      if (hit !== undefined) {
        agents.value = hit;
        return agents.value;
      }
      agents.value = await fetchListAgents({ force });
    } catch (e) {
      onError(e);
    }
    return agents.value;
  }

  /* 全部清空（当前没有打开项目） */
  function reset() {
    info.value = null;
    tasks.value = [];
    contracts.value = [];
    verifyMap.value = {};
    selectedContractId.value = null;
  }

  /* 全量刷新当前项目：任务与项目信息、契约与联合验收结果、Agent 列表 */
  async function refresh({ force = true } = {}) {
    const r = rootOf();
    if (!r) {
      reset();
      return;
    }
    const results = await Promise.allSettled([scan({ force }), refreshContracts(r), loadAgents()]);
    const failed = results.find((x) => x.status === "rejected");
    if (failed) throw failed.reason;
  }

  return {
    root,
    tasks,
    info,
    contracts,
    verifyMap,
    agents,
    selectedContractId,
    taskById,
    contractOf,
    contractStale,
    contractVerify,
    selectContract,
    setContracts,
    setVerify,
    scan,
    rescan,
    refreshTasks,
    refreshVerify,
    refreshContracts,
    loadAgents,
    reset,
    refresh,
  };
}