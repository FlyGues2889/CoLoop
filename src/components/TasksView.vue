<script setup>
import { ref, computed, watch, nextTick, onMounted, onActivated, onDeactivated, onUnmounted, inject, provide } from "vue";
import "@m3e/web/search";
import "@m3e/web/radio-group";
import "@m3e/web/stepper";
import ActivityView from "./ActivityView.vue";
import AppDialog from "./AppDialog.vue";
import TaskMergeDialogs from "./TaskMergeDialogs.vue";
import PageHeader from "./PageHeader.vue";
import EmptyState from "./EmptyState.vue";
import PageSkeleton from "./PageSkeleton.vue";
import PageFab from "./PageFab.vue";
import TaskDispatchDialog from "./TaskDispatchDialog.vue";
import TaskToolbar from "./tasks/TaskToolbar.vue";
import TaskList from "./tasks/TaskList.vue";
import TaskDetail from "./tasks/TaskDetail.vue";
import TaskEditDialog from "./tasks/TaskEditDialog.vue";
import TaskResumeDialog from "./tasks/TaskResumeDialog.vue";
import TaskInterjectDialog from "./tasks/TaskInterjectDialog.vue";
import TaskRedispatchDialog from "./tasks/TaskRedispatchDialog.vue";
import TaskReplyHistoryDialog from "./tasks/TaskReplyHistoryDialog.vue";
import { TASK_PAGE } from "./tasks/taskContext.js";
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
import { useTaskSelection } from "../composables/useTaskSelection.js";
import { useTaskCommandHub } from "../composables/useTaskCommandHub.js";
import { mergeDetailIntoList } from "../composables/useTaskDetailCache.js";
import BatchConfirmDialog from "./BatchConfirmDialog.vue";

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

/* 项目工作数据（任务 / 项目信息 / 契约 / 联合验收 / Agent / 无人值守）由 App 统一持有并提供：
   任务页与协作组消费同一份，避免两处各拉一份数据、操作后互不同步 */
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

/* 合并确认流程（未配置测试门禁警告 + 主工作区脏改动重叠三选一）+ 冲突阻断提示：
   与协作组共用 useMergeFlow / TaskMergeDialogs，合并命令仍走 useTaskActions().merge 的 gateUnconfigured / dirtyOverlap 钩子 */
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

/* 多选 / 批量操作：选择集合（visible 为筛选后全集，不受 40 条增量渲染截断）+ 命令中枢。
   scope 覆盖项目与所有筛选/搜索/排序维度，任一变化自动退出选择模式；数据轮询刷新只裁剪不退出。 */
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
    /* 列表接口是摘要（不含回复历史 / 最近回复 / 知识候选）：落地前把详情缓存贴回，
       否则每 15 秒轮询 / 整仓扫描都会把已加载的回复页签冲掉 */
    const list = mergeDetailIntoList(proj.root, snap.tasks.map(normalizeTask));
    /* 派发启动阶段本地已先切到执行中：后端还没把 running 落盘前，别让旧快照把状态盖回去；
       若新快照的权威状态已离开 running（如 review），不再乐观盖回，避免按钮被残留 loading 锁死 */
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
  /* 任务已离开运行态：清掉残留的「取消中」标记（任务结束 / 被终止） */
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

/* 本地改动任务后同步进缓存，避免下一次静默刷新把新状态盖回去；
   列表接口已剥离详情字段，落地时把缓存里的详情字段贴回，避免刷新丢掉已加载的回复历史 */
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
    /* 回收孤立任务：每个项目本会话只跑一次（重复调用只会拖慢首屏） */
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
  /* 跨页「去任务」统一落到任务视图：即使当前停在活动页签也切回来 */
  if (t.contract_id && !showContractTasks.value) showContractTasks.value = true;
  mode.value = "tasks";
  selectedId.value = t.id;
  setResult(t.id, null);
  /* 带动作跳转：选中后按 action 打开对应弹窗（edit / resume / redispatch），资格不满足时弹窗自身拦截 */
  if (f.action === "edit") startEdit(t);
  else if (f.action === "resume") dialogs.askResume(t);
  else if (f.action === "redispatch") dialogs.askRedispatch(t);
  /* 消费掉这次跳转请求，避免之后重新进入任务页时又跳回旧任务 */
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

/* 失活时仍保留快照钩子：协作组页触发的扫描 / 同步继续走任务页的规范化与乐观保护，
   避免共享 tasks 被默认分支写入未经 normalizeTask 的原始列表；卸载时才交还默认钩子 */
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
  ...{
    gateWarn,
    mergeDlg,
    mergeConflict,
    gateWarnTitle,
    confirmGateWarn,
    cancelGateWarn,
    confirmMergeDirty,
    cancelMergeDirty,
    mergeTask,
  },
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
};
provide(TASK_PAGE, page);
</script>

<template>
  <m3e-content-pane class="page tasks-page task-ui"
    :class="{ 'fixed-layout': mode === 'activity' || (mode === 'tasks' && !!proj.root) }">
    <div class="tasks-body">
      <PageHeader title="任务">
        <template #actions>
          <m3e-button-group class="mode-bar" variant="connected" aria-label="任务视图"
            @change="mode = $event.target.dataset.mode || mode">
            <m3e-button variant="tonal" toggle data-mode="tasks" :selected="mode === 'tasks'">
              任务
            </m3e-button>
            <m3e-button variant="tonal" toggle data-mode="activity" :selected="mode === 'activity'">
              活动
            </m3e-button>
          </m3e-button-group>
        </template>
      </PageHeader>

      <!-- 右下角 FAB：主动作（新建任务，medium）在上，辅助动作（刷新，small）其次 -->
      <PageFab v-if="mode === 'tasks' && proj.root">
        <m3e-fab variant="primary" :disabled="!proj.root || !!editing" aria-label="新建任务" title="新建任务" @click="startNewFromFab">
          <span class="material-symbols-rounded" aria-hidden="true">add</span>
        </m3e-fab>
        <m3e-fab variant="secondary-container" size="small" :disabled="refreshing || !proj.root"
          :aria-label="refreshing ? '刷新中' : '刷新任务'" :title="refreshing ? '刷新中' : '刷新任务'"
          @click="loadProject(proj.root, { manual: true })">
          <span class="material-symbols-rounded" :class="{ spin: refreshing }" aria-hidden="true">{{ refreshing ?
            "progress_activity" : "refresh" }}</span>
        </m3e-fab>
      </PageFab>

      <ActivityView v-if="mode === 'activity'" embedded :focus-session="activitySession" :sector-id="activitySector" />

      <template v-else>
        <EmptyState v-if="!proj.root" icon="folder_open" title="暂无项目" brand fill>
          <m3e-button variant="filled" @click="go('map')">
            打开地图
          </m3e-button>
        </EmptyState>

        <template v-else>
          <TaskEditDialog />
          <!-- 派发确认弹窗（共享组件）：详情里的派发 / 批准 / 评估入口都先经过这里 -->
          <TaskDispatchDialog
            :task="dispatchTask"
            :title="dispatchTask ? taskTitle(dispatchTask) : ''"
            :agents="agents"
            :info="info"
            :contracts="contracts"
            :unattended-ids="unattendedIds"
            :busy="dispatchTask ? taskBusy(dispatchTask.id) : false"
            @close="dispatchFor = ''"
            @confirm="confirmDispatch"
            @repropose="reproposeFromDialog"
          />

          <!-- 删除任务确认 -->
          <AppDialog :open="!!confirmDelete" alert dismissible max-width="440px" @close="confirmDelete = null">
            <template #header>
              <div class="dlg-title">删除任务</div>
              <div class="dlg-sub">{{ confirmDelete ? confirmDelete.title : "" }}</div>
            </template>
            <p class="dlg-text">删除后无法恢复。</p>
            <template #actions>
              <m3e-button variant="text" @click="confirmDelete = null">
                <m3e-dialog-action return-value="cancel">取消</m3e-dialog-action>
              </m3e-button>
              <m3e-button variant="filled" @click="confirmRemoveTask">
                <span class="material-symbols-rounded" slot="icon" aria-hidden="true">delete</span>
                <m3e-dialog-action return-value="delete">删除</m3e-dialog-action>
              </m3e-button>
            </template>
          </AppDialog>
          <TaskResumeDialog />
          <TaskInterjectDialog />
          <TaskRedispatchDialog />
          <!-- 批量操作确认弹窗：资格重算后的将执行/跳过清单，删除为危险态 -->
          <BatchConfirmDialog
            :open="!!hub.runner.confirm"
            :plan="hub.runner.confirm"
            @confirm="hub.runner.confirmRun()"
            @cancel="hub.runner.cancelAsk()"
          />
          <!-- 清空已归档确认 -->
          <AppDialog :open="confirmPurge" alert dismissible max-width="440px" @close="confirmPurge = false">
            <template #header>
              <div class="dlg-title">清空已归档</div>
            </template>
            <p class="dlg-text">将删除 {{ archivedTasks.length }} 个已归档任务记录，无法恢复。</p>
            <template #actions>
              <m3e-button variant="text" @click="confirmPurge = false">
                <m3e-dialog-action return-value="cancel">取消</m3e-dialog-action>
              </m3e-button>
              <m3e-button variant="filled" @click="purgeArchived">
                <span class="material-symbols-rounded" slot="icon" aria-hidden="true">delete_sweep</span>
                <m3e-dialog-action return-value="purge">清空</m3e-dialog-action>
              </m3e-button>
            </template>
          </AppDialog>

          <PageSkeleton v-if="busy" class="tk-skeleton" variant="tasks" />
          <!-- 搜索 / 筛选 / 排序 -->
          <template v-else>
            <TaskToolbar />

            <div class="split">
              <TaskList />

              <TaskDetail />
            </div>
          </template>
        </template>
      </template>

      <!-- 合并确认弹窗（未配置测试门禁警告 + 主工作区脏改动重叠三选一）：与协作组共用 -->
      <TaskMergeDialogs :gate-warn="gateWarn" :gate-title="gateWarnTitle" :merge-dlg="mergeDlg"
        @cancel-gate="cancelGateWarn" @confirm-gate="confirmGateWarn" @cancel-dirty="cancelMergeDirty"
        @confirm-dirty="confirmMergeDirty" />

      <TaskReplyHistoryDialog />
    </div>
  </m3e-content-pane>
</template>

<style scoped>
/* 固定布局：页头、筛选与左侧列表不动，右侧详情像弹窗一样固定头部与操作，只滚动正文 */
.tasks-page.fixed-layout {
  height: 100%;
  min-height: 0;
  padding-bottom: 0;
}

/* 固定布局的 flex 列放在内容面板内部：m3e-content-pane 的滚动容器是普通块级流 */
.tasks-page.fixed-layout>.tasks-body {
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

/* 固定区块（页头 / 弹窗 / 空状态 / 内嵌视图）默认不参与伸缩；.split 与 .act-embed 在下面显式占满剩余高度。
   协作组已是独立页面，不再需要从这里排除 .contracts-wrap */
.tasks-page.fixed-layout>.tasks-body>* {
  flex: none;
}

.tasks-page.fixed-layout>.tasks-body>.split {
  flex: 1 1 0;
  min-height: 0;
  grid-template-rows: minmax(0, 1fr);
  align-items: stretch;
  overflow: hidden;
}

.tasks-page.fixed-layout .list {
  min-width: 0;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  padding-right: 2px;
  padding-bottom: 1rem;
  margin-bottom: 1rem;
}

.tasks-page.fixed-layout .detail-col {
  min-width: 0;
  min-height: 0;
  height: auto;
  max-height: none;
  margin-bottom: 1rem;
  overflow: hidden;
  display: flex;
  flex-direction: column;
}

/* 活动页（嵌入）：页头固定，左侧会话列表占满剩余高度并在内部滚动 */
.tasks-page.fixed-layout>.tasks-body>.act-embed {
  flex: 1 1 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

/* 首次进入（无缓存）时的骨架屏占满固定布局剩余高度 */
.tk-skeleton {
  flex: 1 1 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

.dlg-text {
  margin: 0;
  font-size: 14px;
  line-height: 20px;
  color: var(--on-surface-variant);
}

@container stage (max-width: 680px) {
  .tasks-page.fixed-layout {
    height: auto;
    padding-bottom: 64px;
  }

  .tasks-page.fixed-layout>.tasks-body {
    height: auto;
    display: block;
    overflow: visible;
  }

  .tasks-page.fixed-layout>.tasks-body>.split {
    /* 单栏时用 minmax(0, 1fr) 锁住轨道宽度：长标题/长说明无空格时不会把整列撑到几千 px */
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: none;
    overflow: visible;
  }

  .tasks-page.fixed-layout .list,
  .tasks-page.fixed-layout .detail-col {
    height: auto;
    max-height: none;
    overflow: visible;
    padding-bottom: 0;
  }

  .tasks-page.fixed-layout>.tasks-body>.act-embed {
    flex: none;
    overflow: visible;
  }
}
</style>
