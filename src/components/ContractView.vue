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
  watch,
} from "vue";
import "@m3e/web/stepper";
import { invoke } from "@tauri-apps/api/core";
import AppDialog from "./AppDialog.vue";
import EmptyState from "./EmptyState.vue";
import PageFab from "./PageFab.vue";
import PageHeader from "./PageHeader.vue";
import TaskDispatchDialog from "./TaskDispatchDialog.vue";
import TaskMergeDialogs from "./TaskMergeDialogs.vue";
import ContractList from "./contracts/ContractList.vue";
import ContractDetail from "./contracts/ContractDetail.vue";
import ContractEditDialog from "./contracts/ContractEditDialog.vue";
import ContractSplitDialog from "./contracts/ContractSplitDialog.vue";
import ContractVerifyDialog from "./contracts/ContractVerifyDialog.vue";
import { CONTRACT_CTX } from "./contracts/contractContext.js";
import { showError, showSnackbar } from "../composables/useSnackbar.js";
import { useProjectMemory } from "../composables/useProjectMemory.js";
import { useTaskActions } from "../composables/useTaskActions.js";
import { injectProjectWork } from "../composables/useProjectWork.js";
import { useMergeFlow } from "../composables/useMergeFlow.js";
import { useContractSteps } from "../composables/useContractSteps.js";
import { getAiHelperAgent } from "../lib/aiHelper.js";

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

/* 独立页面进入 / 切回时刷新：契约与验收结果必刷；项目工作数据尚未加载时整套加载任务、项目信息与 Agent */
let pageActive = false;
let refreshPromise = null;
let refreshRoot = "";
function refreshPage() {
  const r = root.value;
  if (!r) return Promise.resolve();
  if (refreshPromise && refreshRoot === r) return refreshPromise;
  refreshRoot = r;
  const p = (async () => {
    try {
      if (!info.value) {
        try {
          await work.refresh({ force: false });
        } catch (e) {
          showError(e);
        }
        return;
      }
      try {
        await work.scan({ force: false });
      } catch (e) {
        showError(e);
      }
      await work.refreshContracts(r);
      await work.loadUnattended(r);
      void work.loadAgents();
    } finally {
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
const splitFor = ref(null);
const splitRows = ref([]);
const splitDdReady = ref(false);
const splitting = ref(false);
const verifyResult = ref(null);
const verifying = ref(false);
const confirmDelete = ref(null);
const dispatchFor = ref("");

/* 组内任务可直接派发 / 重新派发 / 合并：后端调用、busy 与错误提示走共享 useTaskActions，
   确认弹窗走共享 TaskDispatchDialog；任务同步通过共享数据层广播，任务页与协作组同时更新 */
const memory = useProjectMemory(() => root.value);
const {
  dispatching,
  taskBusy,
  confirmDispatch: runConfirmDispatch,
  repropose: runRepropose,
  merge: runMerge,
  startRedispatch: runStartRedispatch,
} = useTaskActions({
  root: () => root.value,
  tasks: () => tasks.value,
  agents: () => agents.value,
  contracts: () => contracts.value,
  askTimeout: () => memory.value?.ask_timeout_secs || null,
  sync: (r) => work.refreshTasks(r),
  rescan: () => work.rescan(),
  titleOf: (t) => taskTitle(t),
});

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

/* 切换项目：清掉旧项目的弹窗 / 验收结果 / 合并冲突；当前就在协作组页时按新 root 重新加载，互不串数据 */
watch(root, (r) => {
  editing.value = null;
  editStep.value = 0;
  splitFor.value = null;
  splitRows.value = [];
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
  dispatchFor.value = t.id;
}
/* 失败 / 已终止任务走 task_redispatch（开新会话并引用上一次回复），与任务页语义一致；
   不带补充说明与切换平台，完整弹窗仍在任务页 */
async function redispatchRow(t) {
  if (!t || rowBusy(t)) return;
  const overrides = { agent: t.agent || "" };
  await runStartRedispatch(t, "", overrides);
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

async function saveContract() {
  const e = editing.value;
  if (!e) return false;
  if (e.locked && !editDirty.value) return false;
  e.error = "";
  e.errorField = "";
  if (!String(e.title || "").trim()) {
    e.error = "请填写契约名称";
    e.errorField = "title";
    return false;
  }
  const clauses = formToClauses(e.clausesText);
  if (!String(e.body || "").trim() && !clauses.length) {
    e.error = "请填写方案正文或至少一条可检条款";
    e.errorField = "body";
    return false;
  }
  const locked = !!e.locked;
  const nextVersion = locked ? (e.version || 1) + 1 : 0;
  saving.value = true;
  try {
    const item = {
      id: e.id || "",
      title: e.title.trim(),
      goal: e.goal.trim(),
      body: e.body.trim(),
      clauses,
      version: nextVersion,
      status: locked ? "locked" : "draft",
    };
    const list = await invoke("contract_save", { root: root.value, item });
    work.setContracts(list);
    const saved = item.id
      ? (list || []).find((c) => c.id === item.id)
      : (list || []).find((c) => c.title === item.title);
    if (saved) selectContract(saved.id);
    editing.value = null;
    if (locked) {
      showSnackbar(`契约《${saved?.title || item.title}》已升版为 v${saved?.version || nextVersion}，绑定旧版本的任务需重新对齐`);
      await work.refresh();
    } else {
      await work.refreshVerify();
    }
    return true;
  } catch (err) {
    showError(err);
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
  try {
    await invoke("contract_approve", { root: root.value, id: c.id, version: 1 });
    showSnackbar(`契约《${c.title}》已审批并锁定 v1`);
    /* 契约状态与任务绑定关系都变了：整套刷新，任务页与协作组同时看到新版本 / 版本过期 */
    await work.refresh();
  } catch (err) {
    showError(err);
  }
}

async function removeContract() {
  const c = confirmDelete.value;
  if (!c) return;
  try {
    const list = await invoke("contract_delete", { root: root.value, id: c.id });
    confirmDelete.value = null;
    showSnackbar("已删除契约（已拆出的任务保留，可单独编辑）");
    work.setContracts(list);
    selectContract(null);
    await work.refreshVerify();
  } catch (err) {
    showError(err);
  }
}

/* 拆包：按条款生成子任务草稿并绑定契约版本 */
function openSplit(c) {
  if (c.status !== "locked") {
    showError("请先审批锁定契约，再拆分任务");
    return;
  }
  splitFor.value = c;
  splitDdReady.value = false;
  nextTick(() => {
    splitDdReady.value = true;
  });
  splitRows.value = (c.clauses || []).map((cl, i) => ({
    clause: cl.id || `C${i + 1}`,
    title: cl.title || "",
    owner: cl.owner || "",
    taskTitle: `${cl.title || cl.id}：${cl.assertion || cl.owner}`.slice(0, 60),
    agent: selectableAgents.value[i % Math.max(1, selectableAgents.value.length)]?.id || "",
    sector: "",
  }));
  if (!splitRows.value.length) {
    splitRows.value = [
      {
        clause: "C1",
        title: "待补充条款",
        owner: "",
        taskTitle: `${c.title} · 子任务 1`,
        agent: selectableAgents.value[0]?.id || "",
        sector: "",
      },
    ];
  }
}

async function submitSplit() {
  const c = splitFor.value;
  if (!c) return;
  const rows = splitRows.value.filter((r) => r.taskTitle.trim() && r.agent);
  if (!rows.length) {
    showError("请至少填写一条子任务标题并选择执行 Agent");
    return;
  }
  splitting.value = true;
  try {
    for (const r of rows) {
      const clause = (c.clauses || []).find((x) => x.id === r.clause);
      const content = [
        `所属协作契约：《${c.title}》v${c.version}`,
        `负责条款：${r.clause} ${r.title}${r.owner ? `（归属：${r.owner}）` : ""}`,
        clause?.assertion ? `契约断言：${clause.assertion}` : "",
        "",
        c.goal || c.body || "",
      ]
        .filter(Boolean)
        .join("\n");
      await invoke("task_upsert", {
        root: root.value,
        task: {
          id: "",
          category: "新增",
          title: r.taskTitle.trim(),
          goal: content,
          agent: r.agent,
          sectors: r.sector ? [r.sector] : [],
          sector_mode: "fixed",
          status: "draft",
          contract_id: c.id,
          contract_version: c.version,
          contract_clause: r.clause,
        },
      });
    }
    splitFor.value = null;
    showSnackbar(`已按契约创建 ${rows.length} 个草稿任务`);
    /* 新草稿立即进共享任务列表：协作组与任务页同时可见 */
    await work.rescan();
  } catch (err) {
    showError(err);
  } finally {
    splitting.value = false;
  }
}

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
  splitFor,
  splitRows,
  splitDdReady,
  splitting,
  openSplit,
  submitSplit,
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
          <div class="split">
            <ContractList />
            <ContractDetail />
          </div>
        </template>

        <!-- 删除确认 -->
        <AppDialog :open="!!confirmDelete" alert dismissible max-width="440px" @close="confirmDelete = null">
          <template #header><h2 class="dlg-title">删除契约</h2></template>
          <p class="quiet">确定删除《{{ confirmDelete?.title }}》吗？已拆出的任务会保留，但不再受契约版本约束。</p>
          <template #actions>
            <span class="grow"></span>
            <m3e-button variant="outlined" @click="confirmDelete = null">取消</m3e-button>
            <m3e-button variant="filled" @click="removeContract">删除</m3e-button>
          </template>
        </AppDialog>

        <ContractEditDialog />
        <ContractSplitDialog />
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
