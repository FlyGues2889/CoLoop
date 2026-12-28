import { ref, computed, watch, nextTick, onMounted, onActivated, onDeactivated, onUnmounted, inject } from "vue";
import { canMarkComplete, dispatchActionOf, isInquiryCategory, taskCategory, taskSectors } from "../lib/taskRules.js";
import { fmtTime, kindLabel, kindCls } from "../eventFormat.js";
import { showError, showSnackbar } from "../composables/useSnackbar.js";
import { listen } from "../lib/events.js";
import { useTaskActions } from "../composables/useTaskActions.js";
import { useNow, ago, fullTime, syncNow } from "../composables/useClock.js";
import { entryOf, writeTasks } from "../composables/useProjectScan.js";
import { recoverOrphansOnce } from "../composables/useInvokeCache.js";
import { useProjectMemory } from "../composables/useProjectMemory.js";
import { injectProjectWork } from "../composables/useProjectWork.js";
import { useMergeFlow } from "../composables/useMergeFlow.js";
import { useAgentModels } from "../composables/useAgentModels.js";
import { useTasksData } from "../composables/useTasksData.js";
import { useTaskLive } from "../composables/useTaskLive.js";
import { useTaskResolve } from "../composables/useTaskResolve.js";
import { useTaskDetail } from "../composables/useTaskDetail.js";
import { useTaskTurns } from "../composables/useTaskTurns.js";
import { useTaskReview } from "../composables/useTaskReview.js";
import { useTaskEditing } from "../composables/useTaskEditing.js";
import { useTaskDialogs } from "../composables/useTaskDialogs.js";
import { useSettlementActions } from "../composables/useSettlementActions.js";
import { useTaskSelection } from "../composables/useTaskSelection.js";
import { useTaskCommandHub } from "../composables/useTaskCommandHub.js";
import { mergeDetailIntoList } from "../composables/useTaskDetailCache.js";

/* 任务页装配：聚合数据 / 实时 / 详情 / 回合 / 评审 / 编辑 / 弹窗 / 合并 / 选择 / 命令中枢，
   组装成 TASK_PAGE 上下文。子组件统一 inject 取同一份 ref / 函数，不复制逻辑。 */
export function useTasksView() {
  const proj = inject("project");
  const go = inject("go", () => { });
  const perm = inject("perm", null);
  const elicit = inject("elicit", null);
  const taskFocus = inject("taskFocus", null);
  const newTaskFocus = inject("newTaskFocus", null);
  const sectorTaskFocus = inject("sectorTaskFocus", null);
  const activityFocus = inject("activityFocus", null);

  /* 项目记忆：上次的 Agent / 模型 / 思考强度 / 板块 / 权限超时，新建任务时直接回填 */
  const { memory, loaded: memoryLoaded, load: loadMemory, save: saveMemory, agentPref } =
    useProjectMemory(() => proj.root);

  /* 项目工作数据（任务 / 项目信息 / 契约 / 联合验收 / Agent / 无人值守）由 App 统一持有并提供 */
  const work = injectProjectWork();
  const {
    tasks,
    agents,
    info,
    contracts,
    unattendedIds,
    taskById,
    contractOf,
    contractStale,
  } = work;

  useNow();

  const mode = ref("tasks");
  /* KeepAlive 失活时清掉快照钩子，交给共享层默认落地；重新激活时补注册并按需补载当前项目 */
  let viewActive = true;
  let loadedRoot = "";
  const activitySession = ref("");
  const activitySector = ref("");
  /* 列表工具栏的下拉同理：挂载后再塞选项，否则关闭态显示为空 */
  const toolbarDdReady = ref(false);
  const busy = ref(false); // 只有第一次加载（没有缓存）才显示骨架屏
  const refreshing = ref(false); // 手动刷新：按钮转圈

  /* 共享数据由 App 持有的 useProjectWork 提供：任务页与协作组消费同一份 */
  let actions;
  const data = useTasksData({
    proj,
    tasks,
    info,
    agents,
    contracts,
    unattendedIds,
    clearUnattended: work.clearTaskUnattended,
    taskBusy: (id) => actions.taskBusy(id),
    setTasks,
    setResult: (id, res) => actions.setResult(id, res),
  });
  const {
    selectedId,
    filter,
    search,
    sectorFilter,
    contractFilter,
    showContractTasks,
    ensureSelectedVisible,
    normalizeTask,
    sel,
    taskTitle,
    taskHaystack,
    quickPatchTask,
    confirmDelete,
    confirmPurge,
    confirmRemoveTask,
    archivedTasks,
    purgeArchived,
  } = data;

  actions = useTaskActions({
    root: () => proj.root,
    tasks: () => tasks.value,
    agents: () => agents.value,
    contracts: () => contracts.value,
    askTimeout: () => memory.value.ask_timeout_secs || null,
    sync: (root) => work.refreshTasks(root),
    rescan: () => rescan(),
    titleOf: (t) => taskTitle(t),
    onStart: onTaskActionStart,
  });
  const {
    cancelling,
    dispatching,
    dispatchEnded,
    setResult,
    resultOf,
    setDispatching,
    clearDispatching,
    dispatchKind,
    isDispatching,
    isPrimaryBusy,
    isResumeBusy,
    isRedispatchBusy,
    isMerging,
    isCommitting,
    isCompleting,
    taskBusy,
    markDispatchEnded,
    reset: resetTaskActions,
    propose,
    approveAndStart,
    dispatch,
    confirmDispatch: confirmDispatchAction,
    repropose,
    cancel: cancelTask,
    startResume,
    startRedispatch,
    merge: mergeTaskAction,
    commit: commitTask,
    markComplete: markCompleteTask,
  } = actions;

  const live = useTaskLive({
    tasks,
    sel,
    selectedId,
    elicit,
    perm,
    resultOf,
    markDispatchEnded,
  });
  const { lives, resetLive } = live;

  const models = useAgentModels({ proj, agents });
  const { ensureModels } = models;

  /* 收尾结算操作：重试失败步骤 / 人工确认结果，成功后回写最新 settlement 并安静同步 */
  const settlement = useSettlementActions({
    proj,
    tasks,
    setTasks,
    sync: (root) => work.refreshTasks(root),
  });

  /* 回合检查点 / 运行记录：任务跑过、有检查点或会话已失配时才在详情里多出「回合」页签 */
  const turnsCtx = useTaskTurns({ root: () => proj.root, tasks: () => tasks.value, setTasks });
  const hasTurns = computed(() => {
    const t = sel.value;
    if (!t) return false;
    return (Number(t.checkpoint_turns) || 0) > 0 || !!t.session_desynced || Number(t.started_at || 0) > 0;
  });

  /* 评审页：diff / 文件树 / 内嵌终端 / PR（项 7） */
  const reviewCtx = useTaskReview({ proj, sel });
  const hasReview = reviewCtx.hasReview;

  const detail = useTaskDetail({
    proj,
    tasks,
    setTasks,
    selectedId,
    taskById,
    contractOf,
    sel,
    selResult: live.selResult,
    isUnattended: data.isUnattended,
    taskDuration: data.taskDuration,
    fmtDuration: data.fmtDuration,
    taskCategory,
    taskTitle,
    agentName: data.agentName,
    modelSelectOptions: models.modelSelectOptions,
    thoughtSelectOptions: models.thoughtSelectOptions,
    thoughtInfo: models.thoughtInfo,
    DEFAULT_OPT: models.DEFAULT_OPT,
    ago,
    fullTime,
    hasTurns,
    hasReview,
  });

  const editingCtx = useTaskEditing({
    proj,
    info,
    tasks,
    agents,
    memory,
    memoryLoaded,
    loadMemory,
    saveMemory,
    agentPref,
    taskById,
    contractOf,
    isUnattended: data.isUnattended,
    setTaskUnattended: work.setTaskUnattended,
    syncUnattended: work.syncUnattended,
    setTaskPermissionPreset: work.setTaskPermissionPreset,
    canEditTask: data.canEditTask,
    rawTaskTitle: data.rawTaskTitle,
    selectedId,
    setTasks,
    setResult,
    setDispatching,
    clearDispatching,
    dispatch,
    ensureModels: models.ensureModels,
    actualValue: models.actualValue,
    thoughtInfo: models.thoughtInfo,
  });
  const { rememberTask, editing, startNew, startEdit } = editingCtx;

  const dialogs = useTaskDialogs({
    proj,
    tasks,
    agents,
    selectedId,
    taskBusy,
    isDispatching,
    dispatchKind,
    confirmDispatchAction,
    repropose,
    startResume,
    startRedispatch,
    ensureModels: models.ensureModels,
    actualValue: models.actualValue,
    thoughtInfo: models.thoughtInfo,
    agentPref,
    agentName: data.agentName,
    canDispatchTask: data.canDispatchTask,
  });

  const resolve = useTaskResolve({ proj, work, tasks, sel, selectedId, setTasks, rescan: () => rescan() });
  const { dispatchFor, dispatchTask, confirmDispatch, reproposeFromDialog } = dialogs;

  /* 合并确认流程（未配置测试门禁警告 + 主工作区脏改动重叠三选一）+ 冲突阻断提示 */
  const mergeFlow = useMergeFlow({
    tasks: () => tasks.value,
    titleOf: (t) => taskTitle(t),
    merge: mergeTaskAction,
  });
  const {
    gateWarn,
    mergeDlg,
    mergeConflict,
    gateWarnTitle,
    confirmGateWarn,
    cancelGateWarn,
    confirmMergeDirty,
    cancelMergeDirty,
    merge: mergeTask,
  } = mergeFlow;

  /* 多选 / 批量操作：选择集合 + 命令中枢 */
  const selection = useTaskSelection({
    visible: () => data.visible.value,
    scope: () =>
      [
        proj.root,
        filter.value,
        search.value.trim(),
        data.sortBy.value,
        sectorFilter.value,
        data.sectorFilterSector.value?.id || "",
        contractFilter.value,
        showContractTasks.value,
      ].join("|"),
  });

  const hub = useTaskCommandHub({
    variant: "task",
    root: () => proj.root,
    tasks: () => tasks.value,
    agents: () => agents.value,
    contracts: () => contracts.value,
    titleOf: (t) => taskTitle(t),
    statusOf: (t) => data.statusOf(t.status),
    actions,
    mergeFlow,
    isBusy: (id) => taskBusy(id),
    applyTaskList: (list) => setTasks(list),
    applyTaskPatch: (id, patch) => quickPatchTask(id, patch),
    setPreset: (id, preset) => work.setTaskPermissionPreset(id, preset),
    openTask: (t) => { openTask(t); selection.exit(); },
    openActivity: (t) => { openActivity(t); selection.exit(); },
    editTask: (t) => { startEdit(taskById(t?.id) || t); selection.exit(); },
    askDispatch: (t) => { dialogs.askDispatch(t); selection.exit(); },
    askResume: (t) => { dialogs.askResume(t); selection.exit(); },
    askRedispatch: (t) => { dialogs.askRedispatch(t); selection.exit(); },
    enterSelection: (t) => selection.enterAndSelect(t?.id),
    deleteSingle: (t) => data.removeTask(t),
    resumeApplicable: (t) =>
      dialogs.canResume(t) || actions.isResumeBusy(t.id) || ["completed", "merged"].includes(t.status),
    canResume: (t) => dialogs.canResume(t),
    canResumeAgent: (t) => dialogs.canResumeAgent(t),
    resumeBlockReason: (t) => dialogs.resumeBlockReason(t),
    canRedispatch: (t) => dialogs.canRedispatch(t),
    useRedispatchFallback: (t) => dialogs.useRedispatchFallback(t),
    canEdit: (t) => data.canEditTask(t),
    archiveTasks: (ids, archived) => data.archiveTasks(ids, archived),
    deleteTasksRaw: (targets) => data.deleteTasksRaw(targets),
  });

  /* 运行前的乐观 UI：切到执行中、选中任务、重置实时状态、记项目记忆（纯 UI 状态留在任务页） */
  function onTaskActionStart(t, kind, ctx = {}) {
    if (kind === "dispatch") {
      quickPatchTask(t.id, { status: "running" });
      selectedId.value = t.id;
      resetLive(t.id);
      rememberTask(t);
    } else if (kind === "resume" || kind === "redispatch") {
      const o = ctx.overrides || {};
      quickPatchTask(t.id, {
        status: "running",
        agent: o.agent,
        model: o.model || null,
        thought_config_id: o.thoughtConfigId || null,
        thought_level: o.thoughtLevel || null,
      });
      selectedId.value = t.id;
      resetLive(t.id);
      rememberTask({ ...t, agent: o.agent });
    } else if (kind === "approve") {
      selectedId.value = t.id;
      resetLive(t.id);
    } else if (kind === "propose") {
      selectedId.value = t.id;
    }
  }

  /* 扫描结果落到页面：后台静默扫描回来后直接替换，不打断当前操作 */
  function applySnap(snap) {
    if (!snap) return;
    if (snap.info) info.value = snap.info;
    if (snap.tasks) {
      const running = ["dispatch", "resume", "redispatch"];
      /* 列表接口是摘要（不含回复历史 / 最近回复 / 知识候选）：落地前把详情缓存贴回 */
      const list = mergeDetailIntoList(proj.root, snap.tasks.map(normalizeTask));
      /* 派发启动阶段本地已先切到执行中：后端还没把 running 落盘前，别让旧快照把状态盖回去 */
      const active = Object.keys(dispatching.value).filter((id) => {
        const k = dispatching.value[id];
        if (!running.includes(k) || dispatchEnded.has(id)) return false;
        const fresh = list.find((t) => t.id === id);
        return !fresh || fresh.status === "running";
      });
      tasks.value = active.length
        ? list.map((t) => (active.includes(t.id) && t.status !== "running" ? { ...t, status: "running" } : t))
        : list;
    }
    /* 任务已离开运行态：清掉残留的「取消中」标记 */
    if (Object.keys(cancelling.value).length) {
      let changed = false;
      const next = { ...cancelling.value };
      for (const id of Object.keys(next)) {
        const t = tasks.value.find((x) => x.id === id);
        if (!t || t.status !== "running") {
          delete next[id];
          changed = true;
        }
      }
      if (changed) cancelling.value = next;
    }
    syncNow();
  }

  /* 本地改动任务后同步进缓存，避免下一次静默刷新把新状态盖回去 */
  function setTasks(list) {
    tasks.value = mergeDetailIntoList(proj.root, list);
    writeTasks(proj.root, tasks.value);
  }

  /* 只重扫仓库（板块 / 分支 / 脏文件），失败不影响已有页面 */
  async function rescan() {
    try {
      await work.rescan();
      await work.loadUnattended(proj.root, { force: true });
    } catch (_) { }
  }

  async function loadProject(r, { manual = false } = {}) {
    loadedRoot = r || "";
    if (!r) {
      work.reset();
      return;
    }
    void work.loadUnattended(r, { force: manual });
    const cached = entryOf(r);
    if (cached) applySnap(cached); // 以前扫过：先铺页面，再静默重扫
    if (manual) refreshing.value = true;
    else if (!info.value) busy.value = true;
    try {
      /* 回收孤立任务：每个项目本会话只跑一次 */
      try {
        await recoverOrphansOnce(r);
      } catch (_) { }
      await work.scan({ force: manual });
      void work.refreshContracts(r);
      ensureSelectedVisible();
    } catch (e) {
      showError(e);
    } finally {
      busy.value = false;
      refreshing.value = false;
    }
  }

  function openTask(t) {
    const real = taskById(t?.id);
    if (!real) return;
    selectedId.value = real.id;
    setResult(real.id, null);
    selection.exit();
  }

  /* 选择列表（m3e-selection-list）的 change 事件只给 value，按 id 找任务打开 */
  function pickTask(id) {
    openTask({ id });
  }

  /* 从其他页面「去任务」跳过来：等任务列表可用后选中目标任务，并清掉挡住它的筛选 */
  let lastFocusTs = 0;
  function applyTaskFocus() {
    const f = taskFocus?.value;
    if (!f?.id || !f.ts || f.ts === lastFocusTs) return;
    const t = taskById(f.id);
    if (!t) return;
    lastFocusTs = f.ts;
    if (t.archived) filter.value = "archived";
    else if (filter.value !== "all" && t.status !== filter.value) filter.value = "all";
    if (search.value.trim() && !taskHaystack(t).includes(search.value.trim().toLowerCase())) {
      search.value = "";
    }
    if (t.contract_id && !showContractTasks.value) showContractTasks.value = true;
    mode.value = "tasks";
    selectedId.value = t.id;
    setResult(t.id, null);
    if (f.action === "edit") startEdit(t);
    else if (f.action === "resume") dialogs.askResume(t);
    else if (f.action === "redispatch") dialogs.askRedispatch(t);
    taskFocus.value = { id: "", ts: 0, action: "" };
  }
  watch([() => taskFocus?.value?.ts, tasks], applyTaskFocus, { immediate: true });

  /* 地图卡片「该板块任务」→ 按板块筛选任务列表 */
  watch(
    () => sectorTaskFocus?.value?.ts,
    (ts, old) => {
      const f = sectorTaskFocus?.value;
      if (!f?.sectorId || !ts || ts === old) return;
      sectorFilter.value = f.sectorId;
      filter.value = "all";
      search.value = "";
      mode.value = "tasks";
      sectorTaskFocus.value = { sectorId: "", ts: 0 };
    },
    { immediate: true }
  );

  /* 地图实时施工态 / 活动页按板块 → 打开活动面板 */
  watch(
    () => activityFocus?.value?.ts,
    (ts, old) => {
      const f = activityFocus?.value;
      if (!ts || ts === old) return;
      activitySector.value = f.sectorId || "";
      activitySession.value = f.sessionId || "";
      mode.value = "activity";
      activityFocus.value = { sessionId: "", sectorId: "", ts: 0 };
    },
    { immediate: true }
  );

  /* 地图「在此板块新建任务」→ 打开新建弹窗并预选板块 */
  watch(
    () => newTaskFocus?.value?.ts,
    async (ts, old) => {
      const f = newTaskFocus?.value;
      if (!f?.sectorId || !ts || ts === old) return;
      mode.value = "tasks";
      selection.exit();
      if (!editing.value) await startNew();
      if (editing.value) {
        const sid = f.sectorId;
        const cur = editing.value.sectors || [];
        if (!cur.includes(sid)) editing.value.sectors = [...cur, sid];
        editing.value.sectorMode = "fixed";
      }
      newTaskFocus.value = { sectorId: "", ts: 0 };
    },
    { immediate: true }
  );

  watch(
    () => proj.root,
    (r) => {
      lives.value = {};
      resetTaskActions();
      turnsCtx.resetTurns();
      hub.invalidate();
      const cached = entryOf(r);
      if (cached) applySnap(cached);
      else {
        info.value = null;
        tasks.value = [];
      }
      if (viewActive) loadProject(r);
      else loadedRoot = "";
    },
    { immediate: true }
  );
  /* 后台静默扫描 / 其他页面写回缓存时，页面跟着更新 */
  watch(
    () => entryOf(proj.root),
    (snap) => {
      if (snap) applySnap(snap);
    }
  );
  watch(
    () => sel.value?.agent,
    (id) => {
      if (id) ensureModels(id);
    }
  );

  let unlistenDelegate = null;
  let unmounted = false;

  onMounted(() => {
    work.setOnSnap(applySnap);
    nextTick(() => { toolbarDdReady.value = true; });
    void work.loadAgents();
    listen("task-changed", ({ payload }) => {
      if (payload?.reason !== "task_delegated") return;
      const t = taskById(payload.taskId);
      const title = t ? taskTitle(t) : `#${payload.taskId}`;
      showSnackbar(`Agent 委派了新任务：${title}`);
    }).then((off) => {
      if (unmounted) off();
      else unlistenDelegate = off;
    });
  });

  /* KeepAlive 页面：失活时让出快照钩子，重新激活时注册并按需补载当前项目 */
  onActivated(() => {
    viewActive = true;
    work.setOnSnap(applySnap);
    if (proj.root && loadedRoot !== proj.root) loadProject(proj.root);
  });

  onDeactivated(() => {
    viewActive = false;
  });

  onUnmounted(() => {
    unmounted = true;
    work.setOnSnap(null);
    hub.invalidate();
    if (unlistenDelegate) {
      unlistenDelegate();
      unlistenDelegate = null;
    }
  });

  function openActivity(t) {
    activitySession.value = (t && t.session_id) || "";
    mode.value = "activity";
    selection.exit();
  }

  /* 新建任务：退出选择模式后再打开弹窗 */
  function startNewFromFab() {
    selection.exit();
    void startNew();
  }

  /* 子组件统一通过 TASK_PAGE inject 取状态与操作，保证同一份 ref / 函数，不复制逻辑 */
  const page = {
    ...data,
    ...models,
    ...actions,
    ...live,
    ...detail,
    ...turnsCtx,
    ...reviewCtx,
    ...editingCtx,
    ...dialogs,
    ...resolve,
    hasTurns,
    hasReview,
    gateWarn,
    mergeDlg,
    mergeConflict,
    gateWarnTitle,
    confirmGateWarn,
    cancelGateWarn,
    confirmMergeDirty,
    cancelMergeDirty,
    mergeTask,
    proj,
    go,
    work,
    tasks,
    agents,
    info,
    contracts,
    unattendedIds,
    taskById,
    contractOf,
    contractStale,
    ago,
    fullTime,
    canMarkComplete,
    dispatchActionOf,
    isInquiryCategory,
    taskSectors,
    fmtTime,
    kindLabel,
    kindCls,
    mode,
    activitySession,
    activitySector,
    toolbarDdReady,
    busy,
    refreshing,
    editing: editingCtx.editing,
    confirmDispatch: dialogs.confirmDispatch,
    cancelTask,
    commitTask,
    markCompleteTask,
    retryOutbox: settlement.retryOutbox,
    confirmResult: settlement.confirmResult,
    isActing: settlement.isActing,
    merge: mergeTask,
    taskCategory,
    applySnap,
    setTasks,
    rescan,
    loadProject,
    onTaskActionStart,
    selection,
    hub,
    openTask,
    pickTask,
    openActivity,
    dispatchTask: dialogs.dispatchTask,
    confirmDelete: data.confirmDelete,
    dispatchFor,
    confirmRemoveTask,
    reproposeFromDialog,
    startNewFromFab,
    setDispatchFor: (v) => { dispatchFor.value = v; },
    clearConfirmDelete: () => { confirmDelete.value = null; },
    setConfirmPurge: (v) => { confirmPurge.value = v; },
  };

  return page;
}
