import { computed, inject, ref, watch } from "vue";
import { invoke } from "../lib/tauri.js";
import { showError } from "./useSnackbar.js";
import { contractOf as findContract, isContractStale } from "../lib/taskRules.js";
import { scanProject, syncTasks, writeTasks } from "./useProjectScan.js";
import {
  CACHE_TTL,
  cacheKey,
  peekCached,
  writeCached,
  fetchListAgents,
  fetchTaskUnattended,
} from "./useInvokeCache.js";
import { TASK_SYNC_TIMEOUT_MS, withTimeout, invokeSafe } from "./useTaskActions.js";

/* 项目工作数据的唯一来源：任务、项目信息、契约、联合验收结果、Agent 列表与无人值守任务。
   由 App 创建并持有，任务页与协作组通过 provide/inject 消费同一份 ref，不再各自 invoke / 维护副本。
   数据来源仍是现有命令：scanProject（project_open + tasks_list）、contract_list、contract_verify_get、list_agents、task_unattended_list。 */

export const PROJECT_WORK = Symbol("coloop.project-work");

/* 任务页 / 协作组取共享数据；未提供时直接报错，避免悄悄退回到第二份数据源 */
export function injectProjectWork() {
  const work = inject(PROJECT_WORK, null);
  if (!work) throw new Error("项目工作数据尚未提供：请在应用根组件提供 PROJECT_WORK");
  return work;
}

export function useProjectWork(options = {}) {
  const {
    root: rootOf = () => "",
    /* 整仓扫描结果落到页面的钩子（任务页的 applySnap：同步时间、乐观状态保护、清残留「取消中」） */
    onSnap: initialOnSnap = null,
    onError = (e) => showError(e),
  } = options;
  let onSnap = typeof initialOnSnap === "function" ? initialOnSnap : null;

  const root = computed(() => String(rootOf() || ""));
  const tasks = ref([]);
  const info = ref(null);
  const contracts = ref([]);
  const verifyMap = ref({});
  const agents = ref([]);
  const unattendedIds = ref([]);
  /* 协作组当前选中的契约：任务详情「联合验收」跳转与协作组内部选择共用同一个 id */
  const selectedContractId = ref(null);

  /* 契约列表请求序号与同项目在途请求：并发刷新共享同一个 Promise，
     切换项目时只接受最新一次请求的结果 */
  let contractsSeq = 0;
  let contractsInflight = null;

  /* 切换项目：上一个项目的任务、项目信息、契约与联合验收结果先清空，等页面刷新回来再铺 */
  watch(root, () => {
    contractsSeq += 1;
    contractsInflight = null;
    tasks.value = [];
    info.value = null;
    contracts.value = [];
    verifyMap.value = {};
    unattendedIds.value = [];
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
  /* 页面注册自己的落地钩子（任务页的 applySnap）；失活 / 卸载后传 null 恢复默认行为 */
  function setOnSnap(fn) {
    onSnap = typeof fn === "function" ? fn : null;
  }
  function applySnap(snap) {
    if (!snap) return;
    if (onSnap) {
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

  /* 任务写入类操作（协作组拆分 / 编辑等）后端返回完整列表后，统一落到共享状态与扫描缓存 */
  function applyTaskList(list, r = rootOf()) {
    const arr = Array.isArray(list) ? list : [];
    if (r && rootOf() === r) {
      tasks.value = arr;
      writeTasks(r, arr);
    }
    return arr;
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

  /* 契约列表 + 联合验收结果一起刷新：任务页与协作组共用这一条加载路径。
     失败时保留已有列表，返回 null 供调用方区分「加载失败」与「确实没有契约」；
     并发请求只让最后一次生效，避免较慢的旧请求覆盖新结果。 */
  async function refreshContracts(r = rootOf()) {
    if (!r) {
      contractsSeq += 1;
      contractsInflight = null;
      contracts.value = [];
      verifyMap.value = {};
      return [];
    }
    if (contractsInflight && contractsInflight.root === r) return contractsInflight.promise;
    const seq = ++contractsSeq;
    let promise;
    promise = (async () => {
      try {
        const list = await invoke("contract_list", { root: r });
        if (seq !== contractsSeq || rootOf() !== r) return null;
        setContracts(list);
        await refreshVerify(r);
        return contracts.value;
      } catch (e) {
        if (seq === contractsSeq && rootOf() === r) onError(e);
        return null;
      } finally {
        if (contractsInflight?.promise === promise) contractsInflight = null;
      }
    })();
    contractsInflight = { root: r, promise };
    return promise;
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

  /* ---- 无人值守任务 id（task_unattended_list / task_unattended_set，带缓存） ---- */
  async function loadUnattended(r = rootOf(), { force = false } = {}) {
    if (!r) {
      unattendedIds.value = [];
      return;
    }
    const hit = peekCached(cacheKey.unattended(r), CACHE_TTL.unattended);
    if (!force && hit !== undefined) {
      if (rootOf() === r) unattendedIds.value = Array.isArray(hit) ? hit : [];
      return;
    }
    try {
      const ids = await fetchTaskUnattended(r, { force });
      if (rootOf() === r) unattendedIds.value = Array.isArray(ids) ? ids : [];
    } catch (_) { }
  }

  async function setTaskUnattended(id, on, r = rootOf()) {
    if (!id || !r) return;
    try {
      const ids = await invokeSafe(
        "task_unattended_set",
        { root: r, id, on: !!on },
        15000,
        "同步无人值守模式超时"
      );
      writeCached(cacheKey.unattended(r), Array.isArray(ids) ? ids : []);
      if (rootOf() === r) unattendedIds.value = Array.isArray(ids) ? ids : [];
    } catch (e) {
      showError(e);
    }
  }

  async function syncUnattended(r, id, on) {
    if (!id || !r) return;
    if (unattendedIds.value.includes(id) === !!on) return;
    await setTaskUnattended(id, on, r);
  }

  /* 权限预设：新命令，取代旧的无人值守开关（旧命令保留兼容） */
  async function setTaskPermissionPreset(id, preset, r = rootOf()) {
    if (!id || !r) return null;
    try {
      const updated = await invokeSafe(
        "task_set_permission_preset",
        { root: r, id, preset },
        15000,
        "保存权限预设超时"
      );
      if (rootOf() === r && updated) {
        const idx = tasks.value.findIndex((t) => t.id === id);
        if (idx >= 0) tasks.value[idx] = { ...tasks.value[idx], ...updated };
      }
      return updated;
    } catch (e) {
      showError(e);
      return null;
    }
  }

  function clearTaskUnattended(id) {
    if (!id) return;
    unattendedIds.value = unattendedIds.value.filter((x) => x !== id);
  }

  /* 全部清空（当前没有打开项目） */
  function reset() {
    info.value = null;
    tasks.value = [];
    contracts.value = [];
    verifyMap.value = {};
    unattendedIds.value = [];
    selectedContractId.value = null;
  }

  /* 全量刷新当前项目：任务与项目信息、契约与联合验收结果、Agent 列表、无人值守任务 */
  async function refresh({ force = true } = {}) {
    const r = rootOf();
    if (!r) {
      reset();
      return;
    }
    const results = await Promise.allSettled([
      scan({ force }),
      refreshContracts(r),
      loadAgents(),
      loadUnattended(r, { force }),
    ]);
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
    unattendedIds,
    selectedContractId,
    taskById,
    contractOf,
    contractStale,
    contractVerify,
    selectContract,
    setContracts,
    setVerify,
    setOnSnap,
    scan,
    rescan,
    refreshTasks,
    applyTaskList,
    refreshVerify,
    refreshContracts,
    loadAgents,
    loadUnattended,
    setTaskUnattended,
    syncUnattended,
    clearTaskUnattended,
    setTaskPermissionPreset,
    reset,
    refresh,
  };
}