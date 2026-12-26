<script setup>
import { ref, computed, nextTick } from "vue";
import "@m3e/web/stepper";
import { invoke } from "@tauri-apps/api/core";
import AppDialog from "./AppDialog.vue";
import EmptyState from "./EmptyState.vue";
import MarkdownView from "./MarkdownView.vue";
import PageFab from "./PageFab.vue";
import StatusChip from "./StatusChip.vue";
import ItemArrow from "./ItemArrow.vue";
import TaskDispatchDialog from "./TaskDispatchDialog.vue";
import TaskMergeDialogs from "./TaskMergeDialogs.vue";
import { showError, showSnackbar } from "../composables/useSnackbar.js";
import { useProjectMemory } from "../composables/useProjectMemory.js";
import { useTaskActions } from "../composables/useTaskActions.js";
import { injectProjectWork } from "../composables/useProjectWork.js";
import { useMergeFlow } from "../composables/useMergeFlow.js";

defineProps({
  /* 无人值守任务 id（派发确认弹窗里展示权限模式） */
  unattendedIds: { type: Array, default: () => [] },
});
const emit = defineEmits(["open-task"]);

/* 项目工作数据（任务 / 契约 / 联合验收结果 / Agent / 项目信息）来自任务页 provide 的 useProjectWork，
   协作组不再自己 invoke contract_list / contract_verify_get，也不维护副本；选中的契约同样是共享状态 */
const work = injectProjectWork();
const {
  root,
  tasks,
  agents,
  info,
  contracts,
  selectedContractId: selectedId,
  selectContract,
  contractVerify,
} = work;

const editing = ref(null);
const editStep = ref(0);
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

const editSteps = [
  { id: "contract", label: "方案与契约", icon: "description" },
  { id: "split", label: "拆分任务", icon: "view_kanban" },
];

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
const selVerify = computed(() =>
  sel.value ? contractVerify(sel.value.id) : null
);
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
  const v = contractVerify(c.id);
  if (v && !v.passed) return "bad";
  return "ok";
}
function statusText(c) {
  if (c?.status !== "locked") return "待审批";
  const v = contractVerify(c.id);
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
  emit("open-task", id);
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

function startNew() {
  editing.value = {
    _mode: "new",
    id: "",
    title: "",
    goal: "",
    body: "",
    clausesText: "",
    version: 0,
    status: "draft",
    generating: false,
    error: "",
  };
  editStep.value = 0;
}
function startEdit(c) {
  editing.value = {
    _mode: "edit",
    id: c.id,
    title: c.title,
    goal: c.goal || "",
    body: c.body || "",
    clausesText: clausesToForm(c.clauses),
    version: c.version || 0,
    status: c.status || "draft",
    generating: false,
    error: "",
  };
  editStep.value = 0;
}

async function generateContract() {
  const e = editing.value;
  if (!e) return;
  if (!e.goal.trim()) {
    e.error = "请先填写需求说明，再让 Agent 生成方案与契约";
    return;
  }
  e.error = "";
  generating.value = true;
  try {
    const c = await invoke("contract_generate", {
      root: root.value,
      title: e.title || "协作契约",
      goal: e.goal,
      agent: null,
    });
    editing.value = {
      ...e,
      title: c.title || e.title,
      goal: c.goal || e.goal,
      body: c.body || "",
      clausesText: clausesToForm(c.clauses),
    };
    showSnackbar("已生成契约草稿，请核对后人工审批锁定");
  } catch (err) {
    e.error = String(err);
  } finally {
    generating.value = false;
  }
}

async function saveDraft() {
  const e = editing.value;
  if (!e) return false;
  if (!e.title.trim()) {
    e.error = "请填写契约名称";
    return false;
  }
  const clauses = formToClauses(e.clausesText);
  if (!e.body.trim() && !clauses.length) {
    e.error = "请填写方案正文或至少一条可检条款";
    return false;
  }
  e.error = "";
  saving.value = true;
  try {
    const item = {
      id: e.id || "",
      title: e.title.trim(),
      goal: e.goal.trim(),
      body: e.body.trim(),
      clauses,
      version: e.version || 0,
      status: e.status || "draft",
    };
    const list = await invoke("contract_save", { root: root.value, item });
    work.setContracts(list);
    const saved = (list || []).find((c) => c.title === item.title);
    if (saved) selectContract(saved.id);
    editing.value = null;
    await work.refreshVerify();
    return true;
  } catch (err) {
    e.error = String(err);
    return false;
  } finally {
    saving.value = false;
  }
}

async function approveContract(c) {
  try {
    if (c.status !== "locked") {
      await invoke("contract_approve", { root: root.value, id: c.id, version: 1 });
      showSnackbar(`契约《${c.title}》已审批并锁定 v1`);
    } else {
      const next = (c.version || 1) + 1;
      await invoke("contract_approve", { root: root.value, id: c.id, version: next });
      showSnackbar(`契约《${c.title}》已升版为 v${next}，绑定旧版本的任务需重新对齐`);
    }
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
    const res = await invoke("contract_verify", { root: root.value, id: c.id });
    verifyResult.value = res;
    work.setVerify(c.id, res);
    showSnackbar(res.passed ? "契约联合验收全部通过" : "发现违约条款，合并已被阻断");
  } catch (err) {
    showError(err);
  } finally {
    verifying.value = false;
  }
}
</script>

<template>
  <div class="contracts-wrap task-ui">
      <PageFab v-if="root">
        <m3e-fab variant="primary" aria-label="新建契约" title="新建契约" @click="startNew">
          <span class="material-symbols-rounded" aria-hidden="true">add</span>
        </m3e-fab>
      </PageFab>

      <EmptyState v-if="!root" icon="folder_open" title="暂无项目" brand fill />
      <template v-else>
        <div class="split">
          <div class="list">
            <EmptyState
              v-if="!contracts.length"
              icon="handshake"
              title="暂无协作契约"
              sub="先让主 Agent 产出方案与契约，审批锁定后再拆分任务"
            />
            <m3e-selection-list
              v-else
              variant="segmented"
              hide-selection-indicator
              class="task-list"
              aria-label="契约列表"
              @change="selectContract($event.target.value)"
            >
              <m3e-list-option
                v-for="c in contracts"
                :key="c.id"
                :value="c.id"
                :selected="selectedId === c.id"
                class="tk-item nav-item"
              >
                <span class="tk-item-top">
                  <span class="ttl">{{ c.title }}</span>
                  <StatusChip
                    plain
                    class="status-pill"
                    :tone="statusTone(c)"
                    :icon="c.status === 'locked' ? 'lock' : 'edit_note'"
                  >{{ statusText(c) }}</StatusChip>
                </span>
                <span slot="supporting-text" class="tmeta">
                  <span class="tk-meta-line">
                    <span class="mono tiny">{{ versionLabel(c) }}</span>
                    <span>· {{ (c.clauses || []).length }} 条条款</span>
                  </span>
                  <span class="tk-sub">
                    <span class="tk-metrics">
                      <span class="tk-metric">
                        <span class="material-symbols-rounded tk-m-icon" aria-hidden="true">checklist</span>
                        {{ tasks.filter((t) => t.contract_id === c.id).length }} 个子任务
                      </span>
                    </span>
                  </span>
                </span>
              </m3e-list-option>
            </m3e-selection-list>
          </div>

          <div class="detail-col">
            <m3e-card v-if="sel" :key="sel.id" class="detail">
              <div class="detail-fixed">
                <div class="detail-head">
                  <div class="grow">
                    <h3>{{ sel.title }}</h3>
                    <div class="detail-sub">
                      <span class="mono tiny">{{ sel.id }} · {{ versionLabel(sel) }}</span>
                      <StatusChip plain :tone="statusTone(sel)">{{ statusText(sel) }}</StatusChip>
                    </div>
                  </div>
                  <m3e-button
                    v-if="sel.status !== 'locked'"
                    variant="filled"
                    size="small"
                    @click="approveContract(sel)"
                  >
                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">lock</span>
                    审批并锁定 v1
                  </m3e-button>
                  <m3e-button v-else variant="tonal" size="small" @click="approveContract(sel)">
                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">upgrade</span>
                    升版 v{{ (sel.version || 1) + 1 }}
                  </m3e-button>
                </div>

                <div class="row action-row">
                  <m3e-button
                    variant="tonal"
                    :disabled="splitting || selPending > 0"
                    :title="selPending > 0 ? '组内还有草稿或执行中的任务，先完成再验收' : '按契约条款核对各任务分支改动'"
                    @click="runVerify"
                  >
                    <span
                      class="material-symbols-rounded"
                      slot="icon"
                      :class="{ spin: verifying }"
                      aria-hidden="true"
                    >{{ verifying ? "progress_activity" : "fact_check" }}</span>
                    {{ verifying ? "验收中…" : "联合验收" }}
                  </m3e-button>
                  <m3e-button variant="tonal" :disabled="splitting" @click="openSplit(sel)">
                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">add_task</span>
                    按契约拆分任务
                  </m3e-button>
                  <span class="grow"></span>
                  <m3e-icon-button
                    variant="standard"
                    aria-label="编辑契约"
                    title="编辑契约"
                    @click="startEdit(sel)"
                  >
                    <span class="material-symbols-rounded" aria-hidden="true">edit</span>
                  </m3e-icon-button>
                  <m3e-icon-button
                    variant="standard"
                    aria-label="删除契约"
                    title="删除契约"
                    @click="confirmDelete = sel"
                  >
                    <span class="material-symbols-rounded" aria-hidden="true">delete</span>
                  </m3e-icon-button>
                </div>

                <div
                  v-if="selVerify && !selVerify.passed"
                  class="detail-alert bad"
                  role="status"
                >
                  <span class="material-symbols-rounded" aria-hidden="true">error</span>
                  <div class="grow detail-alert-text">
                    <b>联合验收未通过</b>
                    <span class="tiny">
                      {{ selVerify.clauses.filter((x) => !x.passed).map((x) => `${x.id} ${x.title}`).join("、") }}
                      · 修复后重新验收，未通过前组内任务无法合并
                    </span>
                  </div>
                </div>

                <!-- 合并被冲突阻断：给出后端原因并指路到任务页处理 -->
                <div v-if="selConflictTask && mergeConflict" class="detail-alert bad" role="status">
                  <span class="material-symbols-rounded" aria-hidden="true">error</span>
                  <div class="grow detail-alert-text">
                    <b>合并被冲突阻断：{{ taskTitle(selConflictTask) }}</b>
                    <span class="tiny">{{ mergeConflict.message }}</span>
                    <span class="tiny">请到任务页打开该任务，在分支页让 Agent 解决冲突后再重新合并</span>
                  </div>
                  <m3e-button variant="tonal" size="small" @click="goResolveConflict">
                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">open_in_new</span>
                    去任务页处理
                  </m3e-button>
                </div>
              </div>

              <div class="detail-panel scroll-y">
                <m3e-list v-if="sel.goal" variant="segmented">
                  <m3e-list-item>
                    <span slot="leading" class="material-symbols-rounded" aria-hidden="true">flag</span>
                    目标
                    <div slot="supporting-text" class="tab-block">
                      <MarkdownView class="goal" :source="sel.goal" />
                    </div>
                  </m3e-list-item>
                </m3e-list>

                <m3e-list v-if="(sel.clauses || []).length" variant="segmented">
                  <m3e-list-item>
                    <span slot="leading" class="material-symbols-rounded" aria-hidden="true">gavel</span>
                    条款与职责归属
                    <span slot="trailing" class="tiny">{{ sel.clauses.length }}</span>
                    <div slot="supporting-text" class="tab-block clause-list">
                      <div v-for="cl in sel.clauses" :key="cl.id" class="clause-item">
                        <div class="clause-head">
                          <span class="mono clause-id">{{ cl.id }}</span>
                          <b>{{ cl.title }}</b>
                          <span v-if="cl.owner" class="clause-owner">{{ cl.owner }}</span>
                          <StatusChip
                            v-if="selVerify"
                            plain
                            :tone="selVerify.clauses.find((v) => v.id === cl.id)?.passed ? 'ok' : 'bad'"
                          >{{ selVerify.clauses.find((v) => v.id === cl.id)?.passed ? "通过" : "未通过" }}</StatusChip>
                        </div>
                        <p v-if="cl.assertion" class="quiet">断言：{{ cl.assertion }}</p>
                        <p
                          v-if="selVerify?.clauses.find((v) => v.id === cl.id)?.reason"
                          class="tiny clause-reason"
                        >依据：{{ selVerify.clauses.find((v) => v.id === cl.id)?.reason }}</p>
                      </div>
                    </div>
                  </m3e-list-item>
                </m3e-list>

                <m3e-list v-if="sel.body" variant="segmented">
                  <m3e-list-item>
                    <span slot="leading" class="material-symbols-rounded" aria-hidden="true">description</span>
                    方案正文
                    <div slot="supporting-text" class="tab-block">
                      <MarkdownView class="goal" :source="sel.body" />
                    </div>
                  </m3e-list-item>
                </m3e-list>

                <m3e-list variant="segmented">
                  <m3e-list-item>
                    <span slot="leading" class="material-symbols-rounded" aria-hidden="true">view_kanban</span>
                    组内任务
                    <span slot="trailing" class="tiny">
                      {{ selDone }}/{{ selTasks.length }} 已合并 · {{ selReview }} 待审查
                    </span>
                  </m3e-list-item>
                  <m3e-list-action
                    v-for="t in selTasks"
                    :key="t.id"
                    class="ref-item nav-item"
                    @click="emit('open-task', t.id)"
                  >
                    <span class="ref-title">{{ taskTitle(t) }}</span>
                    <span slot="supporting-text" class="ref-meta">
                      <StatusChip
                        plain
                        :tone="statusOf(t.status).cls"
                        :icon="statusOf(t.status).icon"
                      >{{ statusOf(t.status).label }}</StatusChip>
                      <span class="mono tiny">{{ t.contract_clause || "—" }}</span>
                      <span class="ref-agent" :title="agentName(t.agent)">{{ agentName(t.agent) }}</span>
                    </span>
                    <span slot="trailing" class="ref-actions" @click.stop @keydown.stop>
                      <m3e-button
                        v-if="rowActionOf(t)"
                        variant="tonal"
                        size="extra-small"
                        :disabled="rowBusy(t)"
                        @click="onRowAction(t)"
                      >
                        <span
                          class="material-symbols-rounded"
                          slot="icon"
                          aria-hidden="true"
                          :class="{ spin: rowBusy(t) }"
                        >{{ rowBusy(t) ? "progress_activity" : rowActionOf(t).icon }}</span>
                        {{ rowBusy(t) ? rowActionOf(t).busy : rowActionOf(t).label }}
                      </m3e-button>
                      <ItemArrow />
                    </span>
                  </m3e-list-action>
                  <m3e-list-item v-if="!selTasks.length">
                    组内任务
                    <span slot="supporting-text" class="quiet">暂无子任务，点击「按契约拆分任务」开始分派</span>
                  </m3e-list-item>
                </m3e-list>
              </div>
            </m3e-card>
            <m3e-card v-else class="detail">
              <EmptyState icon="handshake" title="选择一个契约查看详情" />
            </m3e-card>
          </div>
        </div>
      </template>

      <!-- 新建 / 编辑契约弹窗 -->
      <AppDialog
        :open="!!editing"
        dismissible
        width="760px"
        height="760px"
        aria-label="协作契约"
        @close="editing = null"
      >
        <template #header>
          <h2 class="dlg-title">{{ editing?._mode === "edit" ? "编辑契约" : "新建契约" }}</h2>
          <m3e-stepper class="task-stepper">
            <m3e-step
              v-for="(s, i) in editSteps"
              :key="s.id"
              :selected="editStep === i"
              :completed="i < editStep"
            >
              <span slot="icon" class="material-symbols-rounded" aria-hidden="true">{{ s.icon }}</span>
              {{ s.label }}
            </m3e-step>
          </m3e-stepper>
        </template>

        <div v-if="editing" class="task-form">
          <m3e-list v-if="editStep === 0" variant="segmented" class="form-list" aria-label="方案与契约">
            <m3e-list-item class="form-item">
              <span slot="leading" class="material-symbols-rounded" aria-hidden="true">title</span>
              <h3 class="fl-title">契约名称</h3>
              <div slot="supporting-text" class="fl-body">
                <input
                  class="form-input"
                  type="text"
                  aria-label="契约名称"
                  placeholder="例如：图片水印协作流程"
                  :value="editing.title"
                  @input="editing.title = $event.target.value"
                />
              </div>
            </m3e-list-item>
            <m3e-list-item class="form-item">
              <span slot="leading" class="material-symbols-rounded" aria-hidden="true">edit_note</span>
              <h3 class="fl-title">需求说明</h3>
              <div slot="supporting-text" class="fl-body">
                <textarea
                  class="form-ta"
                  aria-label="需求说明"
                  placeholder="要协作完成的目标、背景与约束"
                  :value="editing.goal"
                  @input="editing.goal = $event.target.value"
                ></textarea>
                <div class="accept-ai-tools">
                  <span class="fl-hint">先让主 Agent 定接口与职责，再由人工审批</span>
                  <m3e-button
                    variant="outlined"
                    size="small"
                    :disabled="generating"
                    @click="generateContract"
                  >
                    <span
                      class="material-symbols-rounded"
                      slot="icon"
                      :class="{ spin: generating }"
                      aria-hidden="true"
                    >{{ generating ? "progress_activity" : "auto_awesome" }}</span>
                    {{ generating ? "生成中…" : "AI 生成方案" }}
                  </m3e-button>
                </div>
              </div>
            </m3e-list-item>
            <m3e-list-item class="form-item">
              <span slot="leading" class="material-symbols-rounded" aria-hidden="true">description</span>
              <h3 class="fl-title">方案正文（Markdown）</h3>
              <div slot="supporting-text" class="fl-body">
                <textarea
                  class="form-ta contract-body-ta"
                  aria-label="方案正文"
                  placeholder="接口定义、职责归属、幂等约束"
                  :value="editing.body"
                  @input="editing.body = $event.target.value"
                ></textarea>
              </div>
            </m3e-list-item>
            <m3e-list-item class="form-item">
              <span slot="leading" class="material-symbols-rounded" aria-hidden="true">gavel</span>
              <h3 class="fl-title">可检条款</h3>
              <div slot="supporting-text" class="fl-body">
                <p class="fl-hint">每行一条：条款标题 | 职责归属 | 可检断言</p>
                <textarea
                  class="form-ta contract-body-ta"
                  aria-label="可检条款"
                  placeholder="后端只加一次水印 | 后端 | 后端仅一处加水印，前端不做水印处理"
                  :value="editing.clausesText"
                  @input="editing.clausesText = $event.target.value"
                ></textarea>
              </div>
            </m3e-list-item>
            <p v-if="editing.error" class="disp-block accept-err" role="alert">
              <span class="material-symbols-rounded" aria-hidden="true">error</span>
              {{ editing.error }}
            </p>
          </m3e-list>

          <m3e-list v-else variant="segmented" class="form-list" aria-label="拆分任务">
            <m3e-list-item>
              <span slot="leading" class="material-symbols-rounded" aria-hidden="true">info</span>
              <h3 class="fl-title">下一步</h3>
              <div slot="supporting-text" class="fl-body">
                <p class="quiet">先保存并审批锁定契约，再在契约详情页按条款拆分任务。</p>
              </div>
            </m3e-list-item>
          </m3e-list>
        </div>

        <template #actions>
          <span class="grow"></span>
          <m3e-icon-button v-if="editStep > 0" variant="tonal" @click="editStep = 0">
            <span class="material-symbols-rounded" aria-hidden="true">arrow_back</span>
          </m3e-icon-button>
          <m3e-button variant="outlined" @click="editing = null">取消</m3e-button>
          <m3e-button
            v-if="editStep === 0"
            variant="filled"
            :disabled="saving"
            @click="saveDraft"
          >
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">save</span>
            {{ saving ? "保存中…" : "保存草稿" }}
          </m3e-button>
          <m3e-button v-else variant="filled" @click="editStep = 0">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">arrow_forward</span>
            返回契约
          </m3e-button>
        </template>
      </AppDialog>

      <!-- 按契约拆分任务弹窗 -->
      <AppDialog
        :open="!!splitFor"
        dismissible
        width="760px"
        height="680px"
        aria-label="按契约拆分任务"
        @close="splitFor = null"
      >
        <template #header>
          <h2 class="dlg-title">按契约拆分任务</h2>
          <div class="dlg-sub">
            {{ splitFor ? `《${splitFor.title}》v${splitFor.version} · 每条条款对应一个独立任务` : "" }}
          </div>
        </template>
        <div v-if="splitFor" class="task-form">
          <m3e-list variant="segmented" class="form-list">
            <m3e-list-item v-for="(r, i) in splitRows" :key="i" class="form-item split-row">
              <span slot="leading" class="material-symbols-rounded" aria-hidden="true">task</span>
              <h3 class="fl-title">{{ r.clause }} {{ r.title }}<span v-if="r.owner"> · {{ r.owner }}</span></h3>
              <div slot="supporting-text" class="fl-body">
                <input
                  class="form-input"
                  type="text"
                  aria-label="子任务标题"
                  placeholder="子任务标题"
                  :value="r.taskTitle"
                  @input="splitRows[i].taskTitle = $event.target.value"
                />
                <div class="split-selects">
                  <m3e-dropdown
                    label="执行 Agent"
                    hide-label
                    hide-subscript="always"
                    :value="r.agent"
                    @change="splitRows[i].agent = $event.target.value"
                  >
                    <template v-if="splitDdReady">
                      <m3e-option v-for="a in selectableAgents" :key="a.id" :value="a.id">
                        {{ a.display }}
                      </m3e-option>
                    </template>
                  </m3e-dropdown>
                  <m3e-dropdown
                    label="板块"
                    hide-label
                    hide-subscript="always"
                    :value="r.sector"
                    @change="splitRows[i].sector = $event.target.value"
                  >
                    <template v-if="splitDdReady">
                      <m3e-option value="">不限</m3e-option>
                      <m3e-option v-for="s in sectorOptions" :key="s.id" :value="s.id">
                        {{ s.name }}
                      </m3e-option>
                    </template>
                  </m3e-dropdown>
                </div>
              </div>
            </m3e-list-item>
          </m3e-list>
        </div>
        <template #actions>
          <span class="grow"></span>
          <m3e-button variant="outlined" @click="splitFor = null">取消</m3e-button>
          <m3e-button variant="filled" :disabled="splitting" @click="submitSplit">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">add_task</span>
            {{ splitting ? "创建中…" : "创建子任务" }}
          </m3e-button>
        </template>
      </AppDialog>

      <!-- 联合验收结果弹窗 -->
      <AppDialog
        :open="!!verifyResult"
        dismissible
        max-width="600px"
        aria-label="联合验收结果"
        @close="verifyResult = null"
      >
        <template #header>
          <h2 class="dlg-title">契约联合验收</h2>
          <div class="dlg-sub">{{ verifyResult?.note }}</div>
        </template>
        <div v-if="verifyResult" class="task-form">
          <m3e-list variant="segmented" class="form-list">
            <m3e-list-item v-for="cl in verifyResult.clauses" :key="cl.id" class="form-item">
              <span
                slot="leading"
                class="material-symbols-rounded"
                aria-hidden="true"
              >{{ cl.passed ? "check_circle" : "error" }}</span>
              <h3 class="fl-title">{{ cl.id }} {{ cl.title }}</h3>
              <div slot="supporting-text" class="fl-body">
                <p class="quiet">断言：{{ cl.assertion }}</p>
                <p class="tiny clause-reason">{{ cl.reason || "（无依据）" }}</p>
              </div>
              <StatusChip slot="trailing" plain :tone="cl.passed ? 'ok' : 'bad'">
                {{ cl.passed ? "通过" : "未通过" }}
              </StatusChip>
            </m3e-list-item>
          </m3e-list>
        </div>
        <template #actions>
          <span class="grow"></span>
          <m3e-button variant="filled" @click="verifyResult = null">关闭</m3e-button>
        </template>
      </AppDialog>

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
</template>

<style scoped>
/* ---------- 内嵌视图：占满任务页页头以下的剩余高度，列表与详情各自滚动 ---------- */
.contracts-wrap {
  flex: 1 1 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

.contracts-wrap > .split {
  flex: 1 1 0;
  min-height: 0;
  grid-template-rows: minmax(0, 1fr);
  align-items: stretch;
  overflow: hidden;
}

.contracts-wrap .list {
  min-width: 0;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  padding-right: 2px;
  padding-bottom: 1rem;
  margin-bottom: 1rem;
}

.contracts-wrap .detail-col {
  min-width: 0;
  min-height: 0;
  height: 100%;
  max-height: 100%;
  overflow: hidden;
  display: flex;
  flex-direction: column;
}

.contracts-wrap .detail {
  flex: 1 1 0;
  min-height: 0;
  height: auto;
  max-height: 100%;
  margin-bottom: 1rem;
}

/* 详情区直接作为滚动面板（无 tabs）：占满卡片剩余高度并内部滚动 */
.contracts-wrap .detail-panel {
  flex: 1 1 0;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
}

@container stage (max-width: 680px) {
  .contracts-wrap {
    flex: none;
    min-height: auto;
    overflow: visible;
  }

  .contracts-wrap > .split {
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: none;
    overflow: visible;
  }

  .contracts-wrap .list,
  .contracts-wrap .detail-col {
    height: auto;
    max-height: none;
    overflow: visible;
    padding-bottom: 0;
  }

  .contracts-wrap .detail {
    flex: none;
    height: auto;
  }

  .contracts-wrap .detail-panel {
    overflow: visible;
  }
}

/* 组内任务行标题撑满行宽：共享 .task-ui .ttl 只提供省略号与对齐的基础排版 */
.contracts-wrap .ttl {
  flex: 1 1 auto;
}

.status-pill {
  justify-content: center;
  min-width: 24px;
  padding: 0;
  flex: none;
}

/* ---------- 契约条款 ---------- */
.clause-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.clause-item {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 10px 12px;
  border-radius: var(--r-lg);
  background: var(--surface-container-low);
}

.clause-head {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  font-size: 14px;
  line-height: 20px;
}

.clause-id {
  font-size: 12px;
  line-height: 16px;
  padding: 2px 6px;
  border-radius: var(--r-sm);
  background: var(--secondary-container);
  color: var(--on-secondary-container);
}

.clause-owner {
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.clause-reason {
  margin: 0;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
  user-select: text;
}

/* ---------- 组内任务行：排版走共享 .task-ui 样式，这里只补指针与行内操作 ---------- */
.ref-item {
  cursor: pointer;
}

.ref-actions {
  flex: none;
  display: inline-flex;
  align-items: center;
  gap: 2px;
}

/* ---------- 弹窗表单：共享 .task-ui 样式已覆盖字阶与控件，这里只留局部差异 ---------- */
.dlg-sub {
  margin-top: 2px;
}

.fl-hint {
  margin: 0;
}

.contract-body-ta {
  min-height: 168px;
}

.split-row .fl-title {
  white-space: normal;
  overflow: visible;
  text-overflow: clip;
}

.split-selects {
  display: flex;
  gap: 10px;
  margin-top: 2px;
}

.split-selects m3e-dropdown {
  flex: 1;
  min-width: 0;
}
</style>
