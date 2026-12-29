import { ref, computed, inject, onMounted, onActivated, onDeactivated, onUnmounted, watch } from "vue";
import { showError, showSnackbar } from "../useSnackbar.js";
import { useProjectMemory } from "../useProjectMemory.js";
import { useTaskActions } from "../useTaskActions.js";
import { injectProjectWork } from "../useProjectWork.js";
import { useMergeFlow } from "../useMergeFlow.js";
import { useTaskSelection } from "../useTaskSelection.js";
import { useTaskCommandHub } from "../useTaskCommandHub.js";
import { useContractSteps } from "../useContractSteps.js";
import { useAgentModels } from "../useAgentModels.js";
import { useContractTaskForms } from "../useContractTaskForms.js";
import { canDispatchTask, dispatchBlockReason } from "../../lib/taskRules.js";

/* 协作组视图：共享数据、加载生命周期、选择 / 命令中枢、任务行操作与批量派发 */
export function useContractCore() {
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
  const flags = { pageActive: false, refreshPromise: null, refreshRoot: "", opSeq: 0, batchToken: 0 };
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
    if (flags.refreshPromise && flags.refreshRoot === r) return flags.refreshPromise;
    flags.refreshRoot = r;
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
        if (flags.refreshPromise === p) {
          flags.refreshPromise = null;
          flags.refreshRoot = "";
        }
      }
    })();
    flags.refreshPromise = p;
    return p;
  }
  onMounted(() => {
    flags.pageActive = true;
    void refreshPage();
  });
  onActivated(() => {
    flags.pageActive = true;
    void refreshPage();
  });
  onDeactivated(() => {
    flags.pageActive = false;
  });
  /* 脱离 KeepAlive 卸载时同样置失活，在途刷新回调不再回写页面状态 */
  onUnmounted(() => {
    flags.pageActive = false;
    hub.invalidate();
  });

  const editing = ref(null);
  const detailTab = ref("overview");
  watch(selectedId, () => {
    detailTab.value = "overview";
  });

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
  function setOpStatus(patch) {
    if (!patch) {
      opStatus.value = null;
      return;
    }
    flags.opSeq += 1;
    opStatus.value = { id: flags.opSeq, ...patch };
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
    flags.batchToken += 1;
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
    if (!flags.pageActive || !r) return;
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
    const token = ++flags.batchToken;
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
          if (token !== flags.batchToken || root.value !== targetRoot) return;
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
    if (token !== flags.batchToken || root.value !== targetRoot) return;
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

  /* 步骤切换（useContractSteps）在编辑器模块组装，这里透传其绑定 */
  return {
    work, openTask,
    flags, loading, loadedRoot, loadError, refreshPage,
    editing, detailTab,
    editStep, editSteps, contractStepEnterable, setEditStep, onEditStepChange,
    formToClauses, clausesToForm, clausesKey, contractSnapshot,
    generating, saving, verifyResult, verifying, confirmDelete, dispatchFor,
    opStatus, setOpStatus, patchOpStatus, clearOpStatus,
    batchConfirm, batchDispatching, batchProgress,
    projectMemory, agentPref, taskModels, taskActions, dispatching, taskBusy,
    agents, root, tasks, info, contracts, unattendedIds, selectedId, selectContract, contractVerify,
    agentName, taskTitle, statusOf,
    contractForms,
    splitFor, splitOpen, splitRows, splitGroups, splitActiveIdx, splitActiveRow, splitCtx,
    splitError, splitStage, splitting, splitDirty, confirmDiscardSplit, unifiedAgent, unifiedCtx,
    setUnifiedAgent, openSplit, requestCloseSplit, resumeSplitEdit, closeSplitNow, selectSplitRow,
    addSplitRow, removeSplitRow, toggleSplitEnabled, submitSplit, rowErrorText, editRow, editCtx,
    editError, editSaving, canEditTask, cancelEditTask, saveEditTask, resetForms,
    gateWarn, mergeDlg, mergeConflict, gateWarnTitle, clearConflict, confirmGateWarn, cancelGateWarn,
    confirmMergeDirty, cancelMergeDirty,
    selectableAgents, sectorOptions, sel, selTasks, selection, applyTaskPatch, onTaskDeleted,
    openEditTask, hub,
    selVerify, currentVerify, selDone, selReview, selPending, dispatchTask, selConflictTask,
    batchEligible, batchExcludedCount,
    versionLabel, statusTone, statusText,
    rowActionOf, rowBusy, openBatchConfirm, runBatchDispatch, onRowAction, redispatchRow, mergeRow,
    confirmDispatchFromDialog, reproposeFromDialog, goResolveConflict,
  };
}
