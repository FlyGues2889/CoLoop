import { ref, computed, inject } from "vue";
import { useNow } from "../useClock.js";
import { invokeSafe, TASK_PREP_TIMEOUT_MS, useTaskActions } from "../useTaskActions.js";
import { injectProjectWork } from "../useProjectWork.js";
import { useMergeFlow } from "../useMergeFlow.js";
import { useTaskSelection } from "../useTaskSelection.js";
import { useTaskCommandHub } from "../useTaskCommandHub.js";
import { agentSupportsLoadSession } from "../useAgentCapabilities.js";
import { showError } from "../useSnackbar.js";
import { writeTasks } from "../useProjectScan.js";
import { FOCUS_FILTERS, taskSectorIds, fileInSector, sectorFlags } from "../../sectorInsights.js";
import { sectorLabel } from "../../sectorLayout.js";

/* 项目视图：注入、基础状态、任务 → 板块映射、命令中枢、任务规则与数据回写 */
export function useProjectsCore() {
  const proj = inject("project");
  const go = inject("go", () => {});
  const openTask = inject("openTask", () => go("tasks"));
  const openNewTask = inject("openNewTask", (sid) => go("tasks"));
  const openTasksForSector = inject("openTasksForSector", () => go("tasks"));
  const openActivity = inject("openActivity", () => go("tasks"));

  /* 项目共享工作数据（任务 / 契约 / Agent / 无人值守 / 权限预设）：与任务页、协作组同一份 */
  const work = injectProjectWork();
  const {
    tasks: workTasks,
    info: workInfo,
    agents: workAgents,
    contracts: workContracts,
    unattendedIds: workUnattendedIds,
  } = work;

  useNow();
  const tick = ref(Date.now());
  const nowMs = computed(() => Math.max(tick.value, Date.now()));

  const info = ref(null);
  const tasks = ref([]);
  const knowledge = ref([]);
  const sectorCfg = ref(null);
  const busy = ref(false);
  const refreshing = ref(false);
  const loadError = ref("");
  const adding = ref(false);
  const detailId = ref(null);
  const snapOpen = ref(false);

  /* ---- 交互层状态 ---- */
  const focusSel = ref([]);
  const showCoupling = ref(false);
  const showHeat = ref(false);
  const zoom = ref([]);
  const hoverId = ref("");
  const lineData = ref([]);
  const atlasRef = ref(null);

  const AGENTS = {
    opencode: { name: "OpenCode" },
    workbuddy: { name: "WorkBuddy" },
    dsh: { name: "DSH" },
    doubao: { name: "豆包" },
  };
  const STATUS_LABELS = {
    draft: "草稿",
    awaiting_approval: "待审批",
    running: "执行中",
    review: "待审查",
    merged: "已合并",
    completed: "已完成",
    terminated: "已终止",
    failed: "失败",
  };
  const statusLabel = (s) => STATUS_LABELS[s] || s || "未知";
  const agentNameOf = (id) => AGENTS[id]?.name || AGENTS[id] || id || "未知";

  const sectors = computed(() => info.value?.sectors || []);
  const rootSector = computed(() => sectors.value.find((s) => s.dir === ".") || null);
  const mainSectors = computed(() => sectors.value.filter((s) => s.dir !== "."));
  const detail = computed(() => sectors.value.find((s) => s.id === detailId.value) || null);
  const detailLabel = computed(() => sectorLabel(detail.value, sectors.value));

  /* 语言构成 */
  const langRank = computed(() => {
    const agg = {};
    for (const s of sectors.value) {
      for (const l of s.langs || []) agg[l.name] = (agg[l.name] || 0) + (l.bytes || 0);
    }
    return Object.entries(agg)
      .sort((a, b) => b[1] - a[1])
      .slice(0, 6)
      .map(([name]) => name);
  });

  /* ---- 任务 → 板块 ---- */
  const ACTIVE_SECTOR_STATUS = new Set(["running", "awaiting_approval", "review", "failed"]);
  const sectorIdsByTask = computed(() => {
    const map = {};
    for (const t of tasks.value) {
      if (!t.agent) continue;
      if (t.status === "draft" && !t.branch && !t.session_id) continue;
      const set = new Set();
      const explicit = taskSectorIds(t);
      for (const sid of explicit) set.add(sid);
      if (t.status === "awaiting_approval" && t.proposal?.sectors?.length) {
        for (const sid of t.proposal.sectors) set.add(sid);
      }
      for (const s of sectors.value) {
        if (t.branch && (s.tasks || []).some((x) => x.branch === t.branch)) set.add(s.id);
        if ((t.changed_files || []).some((f) => fileInSector(f, s))) set.add(s.id);
      }
      if (!explicit.length && !set.size && ACTIVE_SECTOR_STATUS.has(t.status)) {
        for (const s of sectors.value) set.add(s.id);
      }
      if (set.size) map[t.id] = set;
    }
    return map;
  });

  const sectorTasks = computed(() => {
    const m = {};
    for (const t of tasks.value) {
      if (t.status === "draft" && !t.branch && !t.session_id) continue;
      const ids = sectorIdsByTask.value[t.id];
      if (!ids) continue;
      for (const sid of ids) {
        if (!m[sid]) m[sid] = [];
        m[sid].push(t);
      }
    }
    return m;
  });

  function taskTitle(t) {
    const title = String(t?.title || "").trim();
    if (title && title !== "未命名任务") return title;
    return `${t?.category || "任务"}#${t?.id ?? ""}`;
  }

  /* ---- 命令中枢：操作层 / 选择状态 / 右键菜单 ---- */
  let actions;
  actions = useTaskActions({
    root: () => proj.root,
    tasks: () => tasks.value,
    agents: () => workAgents.value,
    contracts: () => workContracts.value,
    sync: syncTasks,
    rescan: rescanLocal,
    titleOf: (t) => taskTitle(t),
    onStart: () => {},
  });

  const mergeFlow = useMergeFlow({
    tasks: () => tasks.value,
    titleOf: (t) => taskTitle(t),
    merge: actions.merge,
  });
  /* useMergeFlow 返回的是普通对象（内部是 ref），模板里必须用解构后的顶层 ref 才能自动解包 */
  const {
    gateWarn: mfGateWarn,
    gateWarnTitle: mfGateWarnTitle,
    mergeDlg: mfMergeDlg,
  } = mergeFlow;

  const detailTasks = computed(() => (detail.value ? sectorTasks.value[detail.value.id] || [] : []));

  const selection = useTaskSelection({
    visible: () => detailTasks.value,
    scope: () => `${proj.root || ""}|${detail.value?.id || ""}`,
  });

  const hub = useTaskCommandHub({
    variant: "task",
    root: () => proj.root,
    tasks: () => tasks.value,
    agents: () => workAgents.value,
    contracts: () => workContracts.value,
    actions,
    mergeFlow,
    applyTaskList,
    applyTaskPatch,
    setPreset: (id, preset) => work.setTaskPermissionPreset(id, preset),
    openTask: (t) => { detailId.value = null; openTask(t.id); },
    openActivity: (t) => { detailId.value = null; openActivity({ sessionId: t?.session_id || "" }); },
    editTask: (t) => { detailId.value = null; openTask(t.id, "edit"); },
    askDispatch: (t) => { dispatchTask.value = t; },
    askResume: (t) => { detailId.value = null; openTask(t.id, "resume"); },
    askRedispatch: (t) => { detailId.value = null; openTask(t.id, "redispatch"); },
    enterSelection: (t) => selection.enterAndSelect(t.id),
    onDeleted: (t) => { if (selection.isSelected(t.id)) selection.prune(); },
    resumeApplicable: canResume,
    canEdit: canEditTask,
    canResume,
    canResumeAgent,
    resumeBlockReason,
    canRedispatch,
    useRedispatchFallback,
    statusOf: (t) => ({ label: statusLabel(t.status) }),
    titleOf: (t) => taskTitle(t),
    archiveTasks,
    deleteTasksRaw,
  });

  /* 派发确认弹窗（与任务页同一组件；确认 / 重新评估后交回操作层） */
  const dispatchTask = ref(null);
  function confirmDispatchFromDialog() {
    const t = dispatchTask.value;
    dispatchTask.value = null;
    if (t) void actions.confirmDispatch(t);
  }
  function reproposeFromDialog() {
    const t = dispatchTask.value;
    dispatchTask.value = null;
    if (t) void actions.repropose(t);
  }

  /* ---- 任务规则（页面不持有任务页弹窗，会话能力按现有规则如实判定） ---- */
  function hasSessionId(t) {
    return !!String(t?.session_id || "").trim();
  }
  function canEditTask(t) {
    return !!t && !actions.taskBusy(t.id) && t.status !== "running" && !["merged", "completed"].includes(t.status);
  }
  function canResume(t) {
    return (
      !!t &&
      hasSessionId(t) &&
      ["failed", "terminated", "review", "completed", "merged"].includes(t.status) &&
      !actions.taskBusy(t.id)
    );
  }
  function canResumeAgent(t) {
    return !!t && agentSupportsLoadSession(t.agent, workAgents.value);
  }
  function resumeBlockReason(t) {
    if (!t) return "";
    if (!hasSessionId(t)) return "该任务没有可续聊的会话（缺少 session_id）";
    if (!canResumeAgent(t)) return `${agentNameOf(t.agent)} 不支持恢复历史会话${canRedispatch(t) ? "，请改用重新派发" : ""}`;
    return "";
  }
  function canRedispatch(t) {
    return !!t && ["failed", "terminated", "review"].includes(t.status) && !actions.taskBusy(t.id);
  }
  function useRedispatchFallback(t) {
    return canRedispatch(t) && (!hasSessionId(t) || !canResumeAgent(t));
  }

  /* ---- 数据回写：本地任务 + 扫描缓存 + 共享层保持一致 ---- */
  function applyTaskList(list) {
    const arr = Array.isArray(list) ? list : [];
    work.applyTaskList(arr);
    tasks.value = workTasks.value;
    if (proj.root) writeTasks(proj.root, tasks.value);
  }
  function applyTaskPatch(id, patch) {
    if (!id || !patch) return;
    const idx = tasks.value.findIndex((x) => x.id === id);
    if (idx >= 0) tasks.value[idx] = { ...tasks.value[idx], ...patch };
  }
  async function syncTasks(root) {
    const list = await work.refreshTasks(root);
    if (root === proj.root) tasks.value = workTasks.value;
    return list;
  }
  async function rescanLocal() {
    await work.rescan();
    if (proj.root) {
      info.value = workInfo.value;
      tasks.value = workTasks.value;
    }
  }
  async function archiveTasks(ids, archived) {
    const list = (Array.isArray(ids) ? ids : [ids]).filter(Boolean);
    if (!list.length) return false;
    try {
      const res = await invokeSafe(
        "task_archive",
        { root: proj.root, ids: list, archived },
        TASK_PREP_TIMEOUT_MS,
        "归档请求超时，请重试"
      );
      applyTaskList(res);
      return true;
    } catch (e) {
      showError(e);
      return false;
    }
  }
  async function deleteTasksRaw(targets) {
    const list = (Array.isArray(targets) ? targets : [targets]).filter(Boolean);
    if (!list.length) return [];
    const failures = [];
    const archivedList = list.filter((t) => t.archived);
    const activeList = list.filter((t) => !t.archived);
    if (archivedList.length) {
      try {
        const res = await invokeSafe(
          "task_delete_many",
          { root: proj.root, ids: archivedList.map((t) => t.id) },
          TASK_PREP_TIMEOUT_MS,
          "删除请求超时，请重试"
        );
        applyTaskList(res);
      } catch (e) {
        archivedList.forEach((t) => failures.push({ task: t, reason: String(e?.message || e || "删除失败") }));
      }
    }
    for (const t of activeList) {
      try {
        const res = await invokeSafe(
          "task_delete",
          { root: proj.root, id: t.id },
          TASK_PREP_TIMEOUT_MS,
          "删除请求超时，请重试"
        );
        applyTaskList(res);
      } catch (e) {
        failures.push({ task: t, reason: String(e?.message || e || "删除失败") });
      }
    }
    return failures;
  }

  const AGENT_RECENT_MS = 7 * 24 * 60 * 60 * 1000;

  const sectorAgents = computed(() => {
    const m = {};
    const cutoff = nowMs.value - AGENT_RECENT_MS;
    for (const t of tasks.value) {
      if (!t.agent) continue;
      if (t.status === "draft" && !t.branch && !t.session_id) continue;
      const ids = sectorIdsByTask.value[t.id];
      if (!ids) continue;
      const active = t.status === "running";
      const ts = (t.updated_at || t.created_at || 0) * 1000;
      if (!active && (!ts || ts < cutoff)) continue;
      const seenAt = ts || (active ? nowMs.value : 0);
      for (const sid of ids) {
        if (!m[sid]) m[sid] = [];
        let entry = m[sid].find((x) => x.agent === t.agent);
        if (!entry) {
          entry = { agent: t.agent, active: false, tasks: 0, running: 0, lastAt: 0 };
          m[sid].push(entry);
        }
        entry.tasks += 1;
        entry.lastAt = Math.max(entry.lastAt, seenAt);
        if (active) {
          entry.active = true;
          entry.running += 1;
        }
      }
    }
    for (const sid of Object.keys(m)) {
      m[sid].sort(
        (a, b) =>
          b.lastAt - a.lastAt ||
          Number(b.active) - Number(a.active) ||
          b.running - a.running ||
          b.tasks - a.tasks
      );
    }
    return m;
  });

  /* ---- 关注 / 健康标记 ---- */
  const flagsBySector = computed(() => {
    const m = {};
    const now = nowMs.value;
    for (const s of sectors.value) m[s.id] = sectorFlags(s, sectorTasks.value[s.id], now);
    return m;
  });

  const focusCounts = computed(() => {
    const c = {};
    for (const f of FOCUS_FILTERS) c[f.id] = 0;
    for (const s of sectors.value) {
      const fl = flagsBySector.value[s.id];
      for (const f of FOCUS_FILTERS) if (fl[f.id]) c[f.id] += 1;
    }
    return c;
  });

  function toggleFocus(id) {
    if (focusSel.value.includes(id)) focusSel.value = focusSel.value.filter((x) => x !== id);
    else focusSel.value = [...focusSel.value, id];
  }
  function onFocusChange(e) {
    const id = e.target?.dataset?.focus;
    if (id) toggleFocus(id);
  }
  function onLayerChange(e) {
    const layer = e.target?.dataset?.layer;
    if (layer === "coupling") showCoupling.value = !showCoupling.value;
    else if (layer === "heat") showHeat.value = !showHeat.value;
  }

  return {
    proj, go, openTask, openNewTask, openTasksForSector, openActivity,
    work, workTasks, workInfo, workAgents, workContracts, workUnattendedIds,
    tick, nowMs,
    info, tasks, knowledge, sectorCfg, busy, refreshing, loadError, adding, detailId, snapOpen,
    focusSel, showCoupling, showHeat, zoom, hoverId, lineData, atlasRef,
    AGENTS, FOCUS_FILTERS, statusLabel, agentNameOf,
    sectors, rootSector, mainSectors, detail, detailLabel, langRank,
    sectorIdsByTask, sectorTasks, taskTitle,
    actions, mergeFlow, mfGateWarn, mfGateWarnTitle, mfMergeDlg,
    detailTasks, selection, hub, dispatchTask,
    confirmDispatchFromDialog, reproposeFromDialog,
    hasSessionId, canEditTask, canResume, canResumeAgent, resumeBlockReason, canRedispatch, useRedispatchFallback,
    applyTaskList, applyTaskPatch, syncTasks, rescanLocal, archiveTasks, deleteTasksRaw,
    sectorAgents, flagsBySector, focusCounts, toggleFocus, onFocusChange, onLayerChange,
  };
}
