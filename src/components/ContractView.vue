<script setup>
import {
  ref,
  computed,
  nextTick,
  provide,
  inject,
  onMounted,
  onActivated,
  onDeactivated,
  onUnmounted,
  watch,
} from "vue";
import "@m3e/web/stepper";
import { invoke } from "../lib/tauri.js";
import AppDialog from "./AppDialog.vue";
import EmptyState from "./EmptyState.vue";
import PageFab from "./PageFab.vue";
import PageHeader from "./PageHeader.vue";
import PageSkeleton from "./PageSkeleton.vue";
import TaskDispatchDialog from "./TaskDispatchDialog.vue";
import TaskMergeDialogs from "./TaskMergeDialogs.vue";
import BatchConfirmDialog from "./BatchConfirmDialog.vue";
import ContractList from "./contracts/ContractList.vue";
import ContractDetail from "./contracts/ContractDetail.vue";
import ContractEditDialog from "./contracts/ContractEditDialog.vue";
import ContractSplitDialog from "./contracts/ContractSplitDialog.vue";
import ContractTaskEditDialog from "./contracts/ContractTaskEditDialog.vue";
import ContractVerifyDialog from "./contracts/ContractVerifyDialog.vue";
import { CONTRACT_CTX } from "./contracts/contractContext.js";
import { showError, showSnackbar } from "../composables/useSnackbar.js";
import { useProjectMemory } from "../composables/useProjectMemory.js";
import { useTaskActions } from "../composables/useTaskActions.js";
import { injectProjectWork } from "../composables/useProjectWork.js";
import { useMergeFlow } from "../composables/useMergeFlow.js";
import { useTaskSelection } from "../composables/useTaskSelection.js";
import { useTaskCommandHub } from "../composables/useTaskCommandHub.js";
import { useContractSteps } from "../composables/useContractSteps.js";
import { useAgentModels } from "../composables/useAgentModels.js";
import { useContractTaskForms } from "../composables/useContractTaskForms.js";
import { getAiHelperAgent } from "../lib/aiHelper.js";
import { revealFormField } from "../lib/formReveal.js";
import { canDispatchTask, dispatchBlockReason, isUnexecutedTask } from "../lib/taskRules.js";

/* 项目工作数据（任务 / 契约 / 联合验收结果 / Agent / 项目信息 / 无人值守）来自 App provide 的 useProjectWork，
   协作组不再自己维护副本；选中的契约同样是共享状态 */
const work = injectProjectWork();
const {
  root,
  tasks,
  agents,
  info,
  contracts,
  unattendedIds,
  selectedContractId: selectedId,
  selectContract,
  contractVerify,
} = work;

/* 跨页打开任务：通过 App 提供的 openTask 切回任务页并选中任务 */
const go = inject("go", () => { });
const openTask = inject("openTask", (id) => {
  if (id) go("tasks");
});

/* 独立页面进入 / 切回时刷新：骨架屏覆盖首次加载；契约列表与项目任务并行加载，互不阻塞。
   加载失败时保留已有列表；首次加载失败则展示可重试的错误占位，不再伪装成「暂无契约」。 */
let pageActive = false;
let refreshPromise = null;
let refreshRoot = "";
const loading = ref(!!root.value && work.contractsLoadedRoot !== root.value);
const loadedRoot = ref(
  root.value && work.contractsLoadedRoot === root.value ? root.value : ""
);
const loadError = ref("");
function refreshPage({ manual = false } = {}) {
  const r = root.value;
  if (!r) {
    loading.value = false;
    loadedRoot.value = "";
    loadError.value = "";
    return Promise.resolve();
  }
  if (refreshPromise && refreshRoot === r) return refreshPromise;
  refreshRoot = r;
  /* 先用扫描缓存里的任务 / 项目信息同步铺一层，缩短首屏空白 */
  work.applyCached(r);
  const firstLoad = work.contractsLoadedRoot !== r && loadedRoot.value !== r;
  if (firstLoad) {
    loading.value = true;
    loadError.value = "";
  } else {
    loading.value = false;
    loadedRoot.value = r;
  }
  const p = (async () => {
    try {
      /* 首屏只等契约列表（单次轻量读取）；任务列表、项目扫描、Agent 自检与无人值守列表都在后台补齐 */
      const contractsP = work.refreshContracts(r);
      void work.refreshTasks(r).catch(() => null);
      void (async () => {
        const scanP = work.scan({ force: manual }).catch((e) => {
          if (root.value === r && !info.value) showError(e);
          return null;
        });
        await Promise.allSettled([
          scanP,
          work.loadUnattended(r, { force: manual }),
          work.loadAgents(),
        ]);
      })();
      const [contractsRes] = await Promise.allSettled([contractsP]);
      if (root.value !== r) return;
      const list = contractsRes.status === "fulfilled" ? contractsRes.value : null;
      if (list === null) {
        if (firstLoad && !contracts.value.length) {
          loadError.value = "协作组加载失败，请检查本地服务后重试";
        }
      } else {
        loadedRoot.value = r;
        loadError.value = "";
      }
    } finally {
      if (root.value === r) loading.value = false;
      if (refreshPromise === p) {
        refreshPromise = null;
        refreshRoot = "";
      }
    }
  })();
  refreshPromise = p;
  return p;
}
onMounted(() => {
  pageActive = true;
  void refreshPage();
});
onActivated(() => {
  pageActive = true;
  void refreshPage();
});
onDeactivated(() => {
  pageActive = false;
});
/* 脱离 KeepAlive 卸载时同样置失活，在途刷新回调不再回写页面状态 */
onUnmounted(() => {
  pageActive = false;
  hub.invalidate();
});

const editing = ref(null);
const detailTab = ref("overview");
watch(selectedId, () => {
  detailTab.value = "overview";
});
const {
  editStep,
  editSteps,
  contractStepEnterable,
  setEditStep,
  onEditStepChange,
} = useContractSteps(editing, formToClauses);
const generating = ref(false);
const saving = ref(false);
const verifyResult = ref(null);
const verifying = ref(false);
const confirmDelete = ref(null);
const dispatchFor = ref("");

/* 契约详情顶部操作状态条：保存 / 升版 / 拆分分配 / 批量派发都在这里显示进度与结果，
   弹窗只负责配置并立即关闭 */
const opStatus = ref(null);
let opSeq = 0;
function setOpStatus(patch) {
  if (!patch) {
    opStatus.value = null;
    return;
  }
  opSeq += 1;
  opStatus.value = { id: opSeq, ...patch };
}
function patchOpStatus(patch) {
  if (!opStatus.value || !patch) return;
  if (patch.contractId && opStatus.value.contractId !== patch.contractId) return;
  opStatus.value = { ...opStatus.value, ...patch };
}
function clearOpStatus() {
  opStatus.value = null;
}
const batchConfirm = ref(false);
const batchDispatching = ref(false);
const batchProgress = ref({ done: 0, total: 0, failed: 0 });
let batchToken = 0;

/* 组内任务可直接派发 / 重新派发 / 合并：后端调用、busy 与错误提示走共享 useTaskActions，
   确认弹窗走共享 TaskDispatchDialog；任务同步通过共享数据层广播，任务页与协作组同时更新 */
const memory = useProjectMemory(() => root.value);
const { memory: projectMemory, load: loadMemory, agentPref } = memory;
const taskModels = useAgentModels({
  proj: { get root() { return root.value; } },
  agents,
});
const taskActions = useTaskActions({
  root: () => root.value,
  tasks: () => tasks.value,
  agents: () => agents.value,
  contracts: () => contracts.value,
  askTimeout: () => projectMemory.value?.ask_timeout_secs || 120,
  sync: (r) => work.refreshTasks(r),
  rescan: () => work.rescan(),
  titleOf: (t) => taskTitle(t),
});
const {
  dispatching,
  taskBusy,
  confirmDispatch: runConfirmDispatch,
  repropose: runRepropose,
  merge: runMerge,
  startRedispatch: runStartRedispatch,
} = taskActions;

/* 协作组拆分 / 组内任务编辑：与普通任务共用 TaskFormFields 与同一套字段规则 */
const contractForms = useContractTaskForms({
  root,
  tasks,
  agents,
  info,
  contracts,
  unattendedIds,
  taskById: (id) => tasks.value.find((t) => t.id === id) || null,
  contractOf: (id) => contracts.value.find((c) => c.id === id) || null,
  statusOf,
  taskTitle,
  agentName,
  memory: projectMemory,
  loadMemory,
  agentPref,
  models: taskModels,
  isTaskBusy: taskBusy,
  applyTaskList: work.applyTaskList,
  syncUnattended: work.syncUnattended,
  setOpStatus,
  patchOpStatus,
});
const {
  splitFor,
  splitOpen,
  splitRows,
  splitGroups,
  splitActiveIdx,
  splitActiveRow,
  splitCtx,
  splitError,
  splitStage,
  splitting,
  splitDirty,
  confirmDiscardSplit,
  unifiedAgent,
  unifiedCtx,
  setUnifiedAgent,
  openSplit,
  requestCloseSplit,
  resumeSplitEdit,
  closeSplitNow,
  selectSplitRow,
  addSplitRow,
  removeSplitRow,
  toggleSplitEnabled,
  submitSplit,
  rowErrorText,
  editRow,
  editCtx,
  editError,
  editSaving,
  canEditTask,
  startEditTask: startContractTask,
  cancelEditTask,
  saveEditTask,
  resetForms,
} = contractForms;

/* 合并确认流程（未配置测试门禁警告 + 主工作区脏改动重叠三选一）与冲突提示：与任务页共用 */
const {
  gateWarn,
  mergeDlg,
  mergeConflict,
  gateWarnTitle,
  merge: mergeWithFlow,
  clearConflict,
  confirmGateWarn,
  cancelGateWarn,
  confirmMergeDirty,
  cancelMergeDirty,
} = useMergeFlow({
  tasks: () => tasks.value,
  titleOf: (t) => taskTitle(t),
  merge: runMerge,
});

/* 切换项目：清掉旧项目的弹窗 / 验收结果 / 合并冲突 / 操作状态；当前就在协作组页时按新 root 重新加载，互不串数据 */
watch(root, (r) => {
  batchToken += 1;
  batchDispatching.value = false;
  batchConfirm.value = false;
  clearOpStatus();
  loadedRoot.value = "";
  loadError.value = "";
  loading.value = !!r;
  editing.value = null;
  editStep.value = 0;
  resetForms();
  verifyResult.value = null;
  confirmDelete.value = null;
  dispatchFor.value = "";
  clearConflict();
  if (!pageActive || !r) return;
  void refreshPage();
});

const selectableAgents = computed(() =>
  (agents.value || []).filter((a) => a.exists && a.ok === true)
);
const sectorOptions = computed(() => (info.value?.sectors || []).slice(0, 60));
const sel = computed(
  () => contracts.value.find((c) => c.id === selectedId.value) || null
);
const selTasks = computed(() =>
  sel.value
    ? tasks.value.filter((t) => t.contract_id === sel.value.id)
    : []
);

/* 子任务多选集合 + 命令中枢：作用域为当前项目 / 选中契约 / 详情页签；
   切换项目、契约、页签时选择模式自动退出，批量执行器一并失效。 */
const selection = useTaskSelection({
  visible: () => selTasks.value,
  scope: () => [root.value, selectedId.value, detailTab.value],
});

function applyTaskPatch(id, patch) {
  if (!id || !patch) return;
  const idx = tasks.value.findIndex((t) => t.id === id);
  if (idx >= 0) tasks.value[idx] = { ...tasks.value[idx], ...patch };
}

function onTaskDeleted(t) {
  if (!t) return;
  if (selection.isSelected(t.id)) selection.exit();
  if (editRow.value?.id === t.id) cancelEditTask();
}

function openEditTask(t) {
  selection.exit();
  startContractTask(t);
}

const hub = useTaskCommandHub({
  variant: "contract",
  root: () => root.value,
  tasks: () => tasks.value,
  agents: () => agents.value,
  contracts: () => contracts.value,
  actions: taskActions,
  mergeFlow: { merge: (t, opt) => mergeWithFlow(t, opt) },
  isBusy: (id) => rowBusy(tasks.value.find((x) => x.id === id)),
  canEdit: (t) => canEditTask(t),
  setPreset: (id, preset) => work.setTaskPermissionPreset(id, preset),
  applyTaskList: (list) => work.applyTaskList(list),
  applyTaskPatch,
  openTask: (t) => { selection.exit(); openTask(t.id); },
  editTask: openEditTask,
  askDispatch: (t) => { selection.exit(); dispatchFor.value = t.id; },
  redispatchDirect: redispatchRow,
  enterSelection: (t) => selection.enterAndSelect(t.id),
  onDeleted: onTaskDeleted,
  titleOf: (t) => taskTitle(t),
  statusOf: (t) => statusOf(t.status),
});

/* 切项目 / 切契约 / 切页签：旧批量执行的回调不再回写页面 */
watch([root, selectedId, detailTab], () => hub.invalidate());
const selVerify = computed(() => currentVerify(sel.value));
function currentVerify(c) {
  if (!c) return null;
  const v = contractVerify(c.id);
  return v && v.version === (c.version || 0) ? v : null;
}
const selDone = computed(
  () => selTasks.value.filter((t) => ["merged", "completed"].includes(t.status)).length
);
const selReview = computed(
  () => selTasks.value.filter((t) => t.status === "review").length
);
const selPending = computed(
  () => selTasks.value.filter((t) => ["draft", "running"].includes(t.status)).length
);
const dispatchTask = computed(
  () => tasks.value.find((t) => t.id === dispatchFor.value) || null
);
/* 合并被冲突阻断：只在当前选中契约的组内任务里提示，并给出返回任务页处理的入口 */
const selConflictTask = computed(() =>
  mergeConflict.value ? selTasks.value.find((t) => t.id === mergeConflict.value.taskId) || null : null
);

/* 批量派发：目标为当前契约下所有满足派发条件的草稿任务。
   确认弹窗只做汇总确认，确认后立即关闭，进度与结果统一显示在详情页状态条。 */
const batchEligible = computed(() => {
  if (!sel.value) return [];
  return selTasks.value.filter((t) => {
    if (t.status !== "draft") return false;
    if (dispatching.value[t.id] || taskBusy(t.id)) return false;
    if (!canDispatchTask(t, { agents: agents.value, busy: false })) return false;
    return !dispatchBlockReason(t, { agents: agents.value, contracts: contracts.value, busy: false });
  });
});
const batchExcludedCount = computed(() => {
  if (!sel.value) return 0;
  const ok = new Set(batchEligible.value.map((t) => t.id));
  return selTasks.value.filter((t) => t.status === "draft" && !ok.has(t.id)).length;
});

function versionLabel(c) {
  return c?.status === "locked" ? `v${c.version || 1}` : "草稿";
}
function statusTone(c) {
  if (c?.status !== "locked") return "warn";
  const v = currentVerify(c);
  if (v && !v.passed) return "bad";
  return "ok";
}
function statusText(c) {
  if (c?.status !== "locked") return "待审批";
  const v = currentVerify(c);
  if (v && !v.passed) return "验收未通过";
  if (v?.passed) return "验收通过";
  return "已锁定";
}
function agentName(id) {
  return (agents.value || []).find((a) => a.id === id)?.display || id || "—";
}
function taskTitle(t) {
  return t?.title || `#${t?.id || ""}`;
}
function statusOf(s) {
  const map = {
    draft: { label: "草稿", cls: "neutral", icon: "edit_note" },
    awaiting_approval: { label: "待审批", cls: "warn", icon: "pending_actions" },
    running: { label: "执行中", cls: "info", icon: "progress_activity" },
    review: { label: "待审查", cls: "accent", icon: "rate_review" },
    merged: { label: "已合并", cls: "ok", icon: "check_circle" },
    completed: { label: "已完成", cls: "ok", icon: "task_alt" },
    terminated: { label: "已终止", cls: "neutral", icon: "block" },
    failed: { label: "失败", cls: "bad", icon: "error" },
  };
  return map[s] || { label: s || "未知", cls: "neutral", icon: "label" };
}

/* ---- 组内任务行内操作：草稿 → 派发；待审查 → 合并；失败 / 已终止 → 重新派发；执行中不提供 ---- */
function rowActionOf(t) {
  if (!t) return null;
  if (t.status === "draft") {
    return { kind: "dispatch", label: "派发", icon: "send", busy: "派发中…" };
  }
  if (t.status === "review") {
    return { kind: "merge", label: "合并", icon: "merge", busy: "合并中…" };
  }
  if (t.status === "failed" || t.status === "terminated") {
    return { kind: "redispatch", label: "重新派发", icon: "restart_alt", busy: "重新派发中…" };
  }
  return null;
}
/* 协作组没有本地乐观状态：派发期间任务 status 仍是旧值，必须同时看 dispatching 标记 */
function rowBusy(t) {
  return !!t && (!!dispatching.value[t.id] || taskBusy(t.id));
}
function openBatchConfirm() {
  if (!sel.value || splitting.value || batchDispatching.value || !batchEligible.value.length) return;
  batchConfirm.value = true;
}
async function runBatchDispatch() {
  const c = sel.value;
  const targets = batchEligible.value.slice();
  if (!c || !targets.length || batchDispatching.value) return;
  batchConfirm.value = false;
  const targetRoot = root.value;
  const contractId = c.id;
  const contractTitle = c.title || "未命名契约";
  const token = ++batchToken;
  batchDispatching.value = true;
  batchProgress.value = { done: 0, total: targets.length, failed: 0 };
  setOpStatus({
    contractId,
    busy: true,
    tone: "info",
    icon: "progress_activity",
    title: `正在批量派发 ${targets.length} 个任务`,
    detail: `《${contractTitle}》· 已处理 0/${targets.length}`,
  });
  const failures = [];
  await Promise.all(
    targets.map(async (t) => {
      try {
        const ok = await runConfirmDispatch(t);
        if (ok === false) {
          failures.push({ title: taskTitle(t), reason: "不满足派发条件" });
        }
      } catch (e) {
        failures.push({ title: taskTitle(t), reason: String(e?.message || e || "派发失败") });
      } finally {
        if (token !== batchToken || root.value !== targetRoot) return;
        batchProgress.value = {
          ...batchProgress.value,
          done: batchProgress.value.done + 1,
          failed: failures.length,
        };
        patchOpStatus({
          contractId,
          title: `正在批量派发 ${targets.length} 个任务`,
          detail: `《${contractTitle}》· 已处理 ${batchProgress.value.done}/${targets.length}`,
        });
      }
    })
  );
  if (token !== batchToken || root.value !== targetRoot) return;
  batchDispatching.value = false;
  const okCount = targets.length - failures.length;
  if (!failures.length) {
    setOpStatus({
      contractId,
      busy: false,
      tone: "ok",
      icon: "check_circle",
      title: `已派发 ${okCount} 个任务`,
      detail: `《${contractTitle}》`,
      dismissible: true,
    });
    return;
  }
  setOpStatus({
    contractId,
    busy: false,
    tone: "bad",
    icon: "error",
    title: okCount ? `已派发 ${okCount} 个，${failures.length} 个失败` : "批量派发失败",
    detail: `《${contractTitle}》\n${failures
      .slice(0, 3)
      .map((f) => `${f.title}：${f.reason}`)
      .join("\n")}`,
    dismissible: true,
  });
}
function onRowAction(t) {
  const a = rowActionOf(t);
  if (!a || rowBusy(t)) return;
  if (a.kind === "merge") {
    void mergeRow(t);
    return;
  }
  if (a.kind === "redispatch") {
    void redispatchRow(t);
    return;
  }
  selection.exit();
  dispatchFor.value = t.id;
}
/* 失败 / 已终止任务走 task_redispatch（开新会话并引用上一次回复），与任务页语义一致；
   不带补充说明与切换平台，完整弹窗仍在任务页 */
async function redispatchRow(t) {
  if (!t || rowBusy(t)) return false;
  const overrides = { agent: t.agent || "" };
  const ok = await runStartRedispatch(t, "", overrides);
  return ok !== false;
}
/* 合并：后端依次校验前置任务、契约版本、联合验收与门禁，拒绝原因原样提示；
   未配置测试门禁警告与主工作区脏改动三选一由 useMergeFlow 统一处理 */
async function mergeRow(t) {
  if (!t || t.status !== "review" || rowBusy(t)) return;
  await mergeWithFlow(t);
}
async function confirmDispatchFromDialog() {
  const t = dispatchTask.value;
  dispatchFor.value = "";
  if (!t) return;
  await runConfirmDispatch(t);
}
async function reproposeFromDialog() {
  const t = dispatchTask.value;
  dispatchFor.value = "";
  if (!t) return;
  await runRepropose(t);
}
/* 合并冲突的解决入口在任务页（任务详情查看状态、分支页让 Agent 解决）：这里只负责指路 */
function goResolveConflict() {
  const id = mergeConflict.value?.taskId;
  if (!id) return;
  clearConflict();
  openTask(id);
}

/* 草稿数据：条款以「标题 | 归属 | 断言」每行一条维护，保存时结构化 */
function formToClauses(text) {
  return String(text || "")
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean)
    .map((line, i) => {
      const [title, owner, assertion] = line.split("|").map((x) => (x || "").trim());
      return {
        id: `C${i + 1}`,
        title: title || "",
        owner: owner || "",
        assertion: assertion || "",
      };
    })
    .filter((c) => c.title || c.assertion);
}
function clausesToForm(clauses) {
  return (clauses || [])
    .map((c) => [c.title, c.owner, c.assertion].filter(Boolean).join(" | "))
    .join("\n");
}
function clausesKey(text) {
  return JSON.stringify(formToClauses(text));
}
function contractSnapshot(c) {
  return {
    title: String(c.title || "").trim(),
    goal: String(c.goal || "").trim(),
    body: String(c.body || "").trim(),
    clauses: clausesKey(clausesToForm(c.clauses || [])),
  };
}
const editDirty = computed(() => {
  const e = editing.value;
  if (!e) return false;
  if (!e.locked) return true;
  if (!e._base) return true;
  return (
    String(e.title || "").trim() !== e._base.title ||
    String(e.goal || "").trim() !== e._base.goal ||
    String(e.body || "").trim() !== e._base.body ||
    clausesKey(e.clausesText) !== e._base.clauses
  );
});

function startNew() {
  if (!opStatus.value?.busy) clearOpStatus();
  editing.value = {
    _mode: "new",
    _base: null,
    locked: false,
    id: "",
    title: "",
    goal: "",
    body: "",
    clausesText: "",
    version: 0,
    status: "draft",
    generating: false,
    error: "",
    errorField: "", aiError: "",
  };
  editStep.value = 0;
}
function startEdit(c) {
  if (!opStatus.value?.busy) clearOpStatus();
  editing.value = {
    _mode: "edit",
    _base: contractSnapshot(c),
    locked: c.status === "locked",
    id: c.id,
    title: c.title,
    goal: c.goal || "",
    body: c.body || "",
    clausesText: clausesToForm(c.clauses),
    version: c.version || 0,
    status: c.status || "draft",
    generating: false,
    error: "",
    errorField: "", aiError: "",
  };
  editStep.value = 0;
}

async function generateContract() {
  const e = editing.value;
  if (!e) return;
  if (!e.goal.trim()) {
    e.aiError = "请先填写需求说明，再让 Agent 生成方案与契约";
    return;
  }
  e.aiError = "";
  generating.value = true;
  try {
    const c = await invoke("contract_generate", {
      root: root.value,
      title: e.title || "协作契约",
      goal: e.goal,
      agent: getAiHelperAgent() || null,
    });
    editing.value = {
      ...e,
      title: c.title || e.title,
      goal: c.goal || e.goal,
      body: c.body || "",
      clausesText: clausesToForm(c.clauses),
      aiError: "",
    };
    showSnackbar("已生成契约草稿，请核对后人工审批锁定");
  } catch (err) {
    e.aiError = String(err);
  } finally {
    generating.value = false;
  }
}

function reopenEditDraft(draft) {
  if (!draft) return;
  clearOpStatus();
  editing.value = draft;
  editStep.value = 0;
  draft.error = "";
  draft.errorField = "";
}

async function saveContract(rootEl = null) {
  const e = editing.value;
  if (!e || saving.value) return false;
  if (e.locked && !editDirty.value) return false;
  e.error = "";
  e.errorField = "";
  if (!String(e.title || "").trim()) {
    e.error = "请填写契约名称";
    e.errorField = "title";
    nextTick(() => revealFormField(rootEl, "title"));
    return false;
  }
  const clauses = formToClauses(e.clausesText);
  if (!String(e.body || "").trim() && !clauses.length) {
    e.error = "请填写方案正文或至少一条可检条款";
    e.errorField = "body";
    nextTick(() => revealFormField(rootEl, "body"));
    return false;
  }
  const locked = !!e.locked;
  const nextVersion = locked ? (e.version || 1) + 1 : 0;
  const targetRoot = root.value;
  const beforeId = e.id || "";
  /* 升版会顺带清理绑定旧版本的未执行任务（草稿 / 待审批），用于状态条反馈清理数量 */
  const stalePendingCount = locked && beforeId
    ? tasks.value.filter((t) => t.contract_id === beforeId && isUnexecutedTask(t)).length
    : 0;
  const item = {
    id: beforeId,
    title: e.title.trim(),
    goal: e.goal.trim(),
    body: e.body.trim(),
    clauses,
    version: nextVersion,
    status: locked ? "locked" : "draft",
  };
  /* 弹窗只负责配置：校验通过立即关闭，保存 / 升版进度与结果统一显示在详情页状态条 */
  editing.value = null;
  editStep.value = 0;
  saving.value = true;
  setOpStatus({
    contractId: beforeId || "__new__",
    busy: true,
    tone: "info",
    icon: "progress_activity",
    title: locked ? `正在保存并升版 v${nextVersion}` : "正在保存契约草稿",
    detail: `《${item.title}》`,
  });
  try {
    const list = await invoke("contract_save", { root: targetRoot, item });
    if (root.value !== targetRoot) return true;
    work.setContracts(list);
    const saved = beforeId
      ? (list || []).find((c) => c.id === beforeId)
      : (list || []).find((c) => c.title === item.title);
    const savedId = saved?.id || beforeId || "__new__";
    const savedTitle = saved?.title || item.title;
    if (saved) selectContract(saved.id);
    if (locked) {
      work.setVerify(savedId, null);
      patchOpStatus({
        contractId: savedId,
        title: `契约已升版为 v${saved?.version || nextVersion}`,
        detail: `《${savedTitle}》· 正在同步任务状态…`,
      });
      await Promise.all([
        work.refreshTasks(targetRoot),
        work.loadUnattended(targetRoot, { force: true }),
      ]);
    } else {
      await work.refreshVerify();
    }
    if (root.value !== targetRoot) return true;
    setOpStatus({
      contractId: savedId,
      busy: false,
      tone: "ok",
      icon: "check_circle",
      title: locked
        ? `契约《${savedTitle}》已升版为 v${saved?.version || nextVersion}`
        : "契约草稿已保存",
      detail: locked
        ? (stalePendingCount > 0
          ? `已清理 ${stalePendingCount} 个旧版未执行任务，可重新拆分并派发`
          : "已按新版本保存，可重新拆分并派发任务")
        : `《${savedTitle}》`,
      dismissible: true,
    });
    return true;
  } catch (err) {
    if (root.value === targetRoot) {
      const msg = String(err?.message || err || "保存失败，请重试");
      setOpStatus({
        contractId: beforeId || "__new__",
        busy: false,
        tone: "bad",
        icon: "error",
        title: locked ? "契约升版失败" : "契约保存失败",
        detail: `《${item.title}》：${msg}`,
        action: { label: "重新编辑", run: () => reopenEditDraft(e) },
        dismissible: true,
      });
    }
    return false;
  } finally {
    saving.value = false;
  }
}

async function approveContract(c) {
  if (c.status === "locked") {
    startEdit(c);
    return;
  }
  const r = root.value;
  try {
    await invoke("contract_approve", { root: r, id: c.id, version: 1 });
    showSnackbar(`契约《${c.title}》已审批并锁定 v1`);
    /* 契约状态与任务绑定关系都变了：刷新两份共享数据，任务页与协作组同时看到新版本 / 版本过期 */
    await Promise.all([
      work.refreshContracts(r),
      work.refreshTasks(r),
      work.loadUnattended(r, { force: true }),
    ]);
  } catch (err) {
    showError(err);
  }
}

async function removeContract() {
  const c = confirmDelete.value;
  if (!c) return;
  const r = root.value;
  const pendingCount = tasks.value.filter(
    (t) => t.contract_id === c.id && isUnexecutedTask(t)
  ).length;
  try {
    const list = await invoke("contract_delete", { root: r, id: c.id });
    confirmDelete.value = null;
    showSnackbar(
      pendingCount > 0 ? `已删除契约，并清理 ${pendingCount} 个未执行任务` : "已删除契约"
    );
    work.setContracts(list);
    selectContract(null);
    await Promise.all([work.refreshTasks(r), work.refreshVerify()]);
  } catch (err) {
    showError(err);
  }
}

/* 拆包与组内任务编辑由 useContractTaskForms 统一处理（见上方 contractForms） */

async function runVerify() {
  const c = sel.value;
  if (!c) return;
  verifying.value = true;
  try {
    const res = await invoke("contract_verify", { root: root.value, id: c.id, agent: getAiHelperAgent() || null });
    verifyResult.value = res;
    work.setVerify(c.id, res);
    showSnackbar(res.passed ? "契约联合验收全部通过" : "发现违约条款，合并已被阻断");
  } catch (err) {
    showError(err);
  } finally {
    verifying.value = false;
  }
}

/* 子组件通过 CONTRACT_CTX inject 取同一份状态与操作，事件仍由本组件统一 emit / 刷新 */
const ctx = {
  root,
  tasks,
  agents,
  info,
  contracts,
  selectedId,
  selectContract,
  selection,
  hub,
  editing,
  editStep,
  editStepEnterable: contractStepEnterable,
  editSteps,
  onEditStepChange,
  setEditStep,
  generating,
  saving,
  selectableAgents,
  sectorOptions,
  sel,
  selTasks,
  selVerify,
  detailTab,
  selDone,
  selReview,
  selPending,
  dispatchFor,
  dispatchTask,
  mergeConflict,
  selConflictTask,
  gateWarn,
  gateWarnTitle,
  mergeDlg,
  cancelGateWarn,
  confirmGateWarn,
  cancelMergeDirty,
  confirmMergeDirty,
  versionLabel,
  statusTone,
  statusText,
  agentName,
  taskTitle,
  statusOf,
  rowActionOf,
  rowBusy,
  onRowAction,
  confirmDispatchFromDialog,
  reproposeFromDialog,
  goResolveConflict,
  opStatus,
  clearOpStatus,
  batchEligible,
  batchExcludedCount,
  batchConfirm,
  batchDispatching,
  batchProgress,
  openBatchConfirm,
  runBatchDispatch,
  splitFor,
  splitOpen,
  splitRows,
  splitGroups,
  splitActiveIdx,
  splitActiveRow,
  splitCtx,
  splitError,
  splitStage,
  splitting,
  splitDirty,
  confirmDiscardSplit,
  unifiedAgent,
  unifiedCtx,
  setUnifiedAgent,
  openSplit,
  requestCloseSplit,
  resumeSplitEdit,
  closeSplitNow,
  selectSplitRow,
  addSplitRow,
  removeSplitRow,
  toggleSplitEnabled,
  submitSplit,
  rowErrorText,
  editRow,
  editCtx,
  editError,
  editSaving,
  canEditTask,
  startEditTask: openEditTask,
  cancelEditTask,
  saveEditTask,
  verifyResult,
  verifying,
  runVerify,
  confirmDelete,
  startNew,
  startEdit,
  generateContract,
  saveContract,
  editDirty,
  approveContract,
  removeContract,
  openTask: (id) => openTask(id),
};
provide(CONTRACT_CTX, ctx);
</script>

<template>
  <m3e-content-pane class="page tasks-page contracts-page fixed-layout task-ui">
    <div class="contracts-body">
      <PageHeader title="协作组" />

      <div class="contracts-wrap task-ui">
        <PageFab v-if="root">
          <m3e-fab variant="primary" aria-label="新建契约" title="新建契约" @click="startNew">
            <span class="material-symbols-rounded" aria-hidden="true">add</span>
          </m3e-fab>
        </PageFab>

        <EmptyState v-if="!root" icon="folder_open" title="暂无项目" brand fill />
        <template v-else>
          <PageSkeleton v-if="loading" class="contracts-skeleton" variant="contracts" />
          <EmptyState
            v-else-if="loadError && !contracts.length"
            icon="cloud_off"
            title="协作组加载失败"
            :sub="loadError"
            fill
          >
            <m3e-button variant="tonal" @click="refreshPage({ manual: true })">
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">refresh</span>
              重试
            </m3e-button>
          </EmptyState>
          <div v-else class="split">
            <ContractList />
            <ContractDetail />
          </div>
        </template>

        <!-- 删除确认 -->
        <AppDialog :open="!!confirmDelete" alert dismissible max-width="440px" @close="confirmDelete = null">
          <template #header><h2 class="dlg-title">删除契约</h2></template>
          <p class="quiet">确定删除《{{ confirmDelete?.title }}》吗？未执行的任务（草稿、待审批）会一并删除；已开始执行的任务会保留，但不再受契约版本约束。</p>
          <template #actions>
            <span class="grow"></span>
            <m3e-button variant="outlined" @click="confirmDelete = null">取消</m3e-button>
            <m3e-button variant="filled" @click="removeContract">删除</m3e-button>
          </template>
        </AppDialog>

        <!-- 批量派发确认：弹窗只负责确认配置，确认后立刻关闭，进度与结果展示在详情页状态条 -->
        <AppDialog :open="batchConfirm" dismissible max-width="500px" @close="batchConfirm = false">
          <template #header><h2 class="dlg-title">批量派发任务</h2></template>
          <div class="batch-dispatch">
            <p class="quiet">
              将派发《{{ sel?.title || "未命名契约" }}》下 {{ batchEligible.length }} 个草稿任务：
            </p>
            <m3e-list variant="segmented" class="batch-dispatch-list" aria-label="待派发任务">
              <m3e-list-item v-for="t in batchEligible" :key="t.id">
                <span slot="leading" class="material-symbols-rounded" aria-hidden="true">send</span>
                <span class="batch-task-title" :title="taskTitle(t)">{{ taskTitle(t) }}</span>
                <span slot="trailing" class="tiny batch-task-agent">{{ agentName(t.agent) }}</span>
              </m3e-list-item>
            </m3e-list>
            <p v-if="batchExcludedCount" class="tiny batch-dispatch-note">
              另有 {{ batchExcludedCount }} 个草稿任务暂不满足派发条件（缺少可用 Agent 或契约版本已过期），本次会跳过。
            </p>
          </div>
          <template #actions>
            <span class="grow"></span>
            <m3e-button variant="outlined" @click="batchConfirm = false">取消</m3e-button>
            <m3e-button variant="filled" :disabled="!batchEligible.length" @click="runBatchDispatch">
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">send</span>
              派发 {{ batchEligible.length }} 个任务
            </m3e-button>
          </template>
        </AppDialog>

        <ContractEditDialog />
        <ContractSplitDialog />
        <ContractTaskEditDialog />
        <ContractVerifyDialog />

        <!-- 合并确认弹窗（未配置测试门禁警告 + 主工作区脏改动重叠三选一）：与任务页共用 -->
        <TaskMergeDialogs
          :gate-warn="gateWarn"
          :gate-title="gateWarnTitle"
          :merge-dlg="mergeDlg"
          @cancel-gate="cancelGateWarn"
          @confirm-gate="confirmGateWarn"
          @cancel-dirty="cancelMergeDirty"
          @confirm-dirty="confirmMergeDirty"
        />

        <!-- 批量操作确认弹窗：派发 / 重新派发 / 合并 / 提交 / 标记完成 / 权限预设 / 归档 / 删除统一走这里 -->
        <BatchConfirmDialog
          :open="!!hub.runner.confirm"
          :plan="hub.runner.confirm"
          @confirm="hub.runner.confirmRun()"
          @cancel="hub.runner.cancelAsk()"
        />

        <!-- 派发确认弹窗：与任务页共用同一组件，草稿派发 / 失败任务重新派发都先经过这里 -->
        <TaskDispatchDialog
          :task="dispatchTask"
          :title="dispatchTask ? taskTitle(dispatchTask) : ''"
          :agents="agents"
          :info="info"
          :contracts="contracts"
          :unattended-ids="unattendedIds"
          :busy="dispatchTask ? rowBusy(dispatchTask) : false"
          @close="dispatchFor = ''"
          @confirm="confirmDispatchFromDialog"
          @repropose="reproposeFromDialog"
        />
      </div>
    </div>
  </m3e-content-pane>
</template>
