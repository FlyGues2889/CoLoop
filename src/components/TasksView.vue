<script setup>
import { ref, computed, watch, onMounted, onUnmounted, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import ActivityView from "./ActivityView.vue";
import ModalDialog from "./ModalDialog.vue";
import SelectBox from "./SelectBox.vue";
import { summarize, kindLabel, kindCls, textOf, toolCallId, fmtTime } from "../eventFormat.js";
import { buildSectorBlocks } from "../sectorLayout.js";

const proj = inject("project");
const go = inject("go", () => {});
const perm = inject("perm", null);

const mode = ref("tasks");
const agents = ref([]);
const info = ref(null);
const tasks = ref([]);
const filter = ref("all");
const selectedId = ref(null);
const editing = ref(null);
const approval = ref(null);
const dispatching = ref(null);
const merging = ref(null);
const committing = ref(null);
const completing = ref(null);
const cardId = ref(null);
const dresult = ref(null);
const flash = ref("");
const error = ref("");
const busy = ref(false);
const agentModels = ref({});
const modelLoading = ref({});
const paths = ref(null);
const autosaveNote = ref("");

/* ---- 派发过程中的实时状态（后端每条事件都会推 task-event） ---- */
const live = ref({ taskId: null, startedAt: 0, events: [], reply: "", thought: "", last: "" });
const now = ref(Date.now());
let unlisten = null;
let timer = null;

function resetLive(taskId) {
  live.value = { taskId, startedAt: Date.now(), events: [], reply: "", thought: "", last: "" };
}

function pushLive(ev) {
  if (!ev || !ev.taskId || ev.taskId !== live.value.taskId) return;
  const l = live.value;
  if (ev.kind === "agent_message") {
    live.value = { ...l, reply: l.reply + textOf(ev.payload), last: "agent_message" };
    return;
  }
  if (ev.kind === "agent_thought") {
    live.value = { ...l, thought: l.thought + textOf(ev.payload), last: "agent_thought" };
    return;
  }
  const item = {
    kind: ev.kind,
    text: summarize(ev.kind, ev.payload),
    ts: ev.ts,
    id: toolCallId(ev.payload),
  };
  const list = [...l.events];
  const merge =
    (ev.kind === "tool_call" || ev.kind === "tool_call_update") && item.id
      ? list.findIndex((x) => x.id === item.id)
      : ev.kind === "usage"
        ? list.findIndex((x) => x.kind === "usage")
        : -1;
  if (merge >= 0) list[merge] = { ...list[merge], ...item };
  else list.push(item);
  live.value = { ...l, events: list.slice(-40), last: ev.kind };
}

const liveStatus = computed(() => {
  if (perm?.value && live.value.taskId && perm.value.taskId === live.value.taskId) {
    return "等待权限确认";
  }
  switch (live.value.last) {
    case "tool_call":
    case "tool_call_update":
      return "执行中 · 正在调用工具";
    case "agent_message":
      return "执行中 · 正在回复";
    case "agent_thought":
      return "执行中 · 思考中";
    case "permission_request":
      return "执行中 · 权限已裁决";
    case "usage":
      return "执行中";
    default:
      return "执行中 · 等待 Agent 响应";
  }
});

const liveElapsed = computed(() => {
  if (!live.value.startedAt) return "00:00";
  const s = Math.max(0, Math.floor((now.value - live.value.startedAt) / 1000));
  return `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
});

const STATUS = {
  draft: { label: "草稿", cls: "neutral" },
  awaiting_approval: { label: "待审批", cls: "warn" },
  running: { label: "执行中", cls: "accent" },
  review: { label: "待审查", cls: "warn" },
  merged: { label: "已合并", cls: "ok" },
  completed: { label: "已完成", cls: "ok" },
  terminated: { label: "已终止", cls: "neutral" },
  failed: { label: "失败", cls: "bad" },
};
const FILTERS = ["all", "draft", "awaiting_approval", "running", "review", "merged", "completed", "terminated", "failed"];
const DONE_STATUSES = ["merged", "completed"];
const CATEGORIES = ["修复", "新增", "删除", "优化", "重构", "文档"];

const sectorBlocks = computed(() => buildSectorBlocks(info.value?.sectors || []));

function sectorWidth(s) {
  return Math.round(128 + Math.min(56, Math.sqrt(s.files || 0) * 7)) + "px";
}

function isSectorOn(id) {
  return (editing.value?.sectors || []).includes(id);
}

function statusOf(s) {
  return STATUS[s] || { label: s || "未知", cls: "neutral" };
}

function agentName(id) {
  return agents.value.find((a) => a.id === id)?.display || id || "—";
}

function sectorName(id) {
  return info.value?.sectors?.find((s) => s.id === id)?.name || id;
}

function taskSectors(t) {
  if (t.sectors && t.sectors.length) return t.sectors;
  return t.sector ? [t.sector] : [];
}

function toggleSector(id) {
  if (!editing.value) return;
  const cur = editing.value.sectors || [];
  editing.value.sectors = cur.includes(id) ? cur.filter((x) => x !== id) : [...cur, id];
}

function countOf(f) {
  return f === "all" ? tasks.value.length : tasks.value.filter((t) => t.status === f).length;
}

const visible = computed(() =>
  filter.value === "all" ? tasks.value : tasks.value.filter((t) => t.status === filter.value)
);

const sel = computed(() => tasks.value.find((t) => t.id === selectedId.value) || null);

const editingCanSave = computed(
  () =>
    editing.value &&
    editing.value.title.trim().length > 0 &&
    editing.value.goal.trim().length > 0 &&
    editing.value.agent
);

function ago(ts) {
  if (!ts) return "";
  const d = new Date(ts * 1000);
  if (isNaN(d)) return "";
  const diff = Math.max(0, Math.floor((Date.now() - d.getTime()) / 1000));
  if (diff < 60) return "刚刚";
  if (diff < 3600) return `${Math.floor(diff / 60)} 分钟前`;
  if (diff < 86400) return `${Math.floor(diff / 3600)} 小时前`;
  return d.toLocaleDateString("zh-CN");
}

function stopLabel(s) {
  if (!s) return "结束";
  if (s.startsWith("EndTurn")) return "已完成";
  if (s.startsWith("Cancelled")) return "已取消";
  if (s.startsWith("MaxTokens")) return "超出 Token";
  return s;
}

async function loadProject(r) {
  if (!r) {
    info.value = null;
    tasks.value = [];
    return;
  }
  error.value = "";
  busy.value = true;
  try {
    info.value = await invoke("project_open", { root: r });
    tasks.value = await invoke("tasks_list", { root: r });
    if (!tasks.value.some((t) => t.id === selectedId.value)) {
      selectedId.value = tasks.value.length ? tasks.value[0].id : null;
    }
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
  }
}

async function loadAgents() {
  try {
    agents.value = await invoke("list_agents");
  } catch (e) {
    error.value = String(e);
  }
}

async function ensureModels(id) {
  if (!id || agentModels.value[id] || modelLoading.value[id]) return;
  modelLoading.value = { ...modelLoading.value, [id]: true };
  try {
    const m = await invoke("agent_models", {
      agent: id,
      refresh: false,
      root: proj.root || null,
    });
    agentModels.value = { ...agentModels.value, [id]: m };
  } catch (e) {
    agentModels.value = {
      ...agentModels.value,
      [id]: { ok: false, options: [], note: String(e) },
    };
  } finally {
    modelLoading.value = { ...modelLoading.value, [id]: false };
  }
}

function modelOptions(id) {
  return agentModels.value[id]?.options || [];
}

function modelSelectOptions(id) {
  return [
    { value: "", label: `平台默认${defaultHint(id)}` },
    ...modelOptions(id).map((o) => ({ value: o.value, label: o.label || o.value })),
  ];
}

function thoughtSelectOptions(id) {
  return [
    { value: "", label: "平台默认" },
    ...thoughtOptions(id).map((o) => ({ value: o.value, label: o.label || o.value })),
  ];
}

/* ---- 思考强度（ACP thought_level / reasoning 配置项） ---- */
function thoughtInfo(id) {
  return agentModels.value[id]?.thought || null;
}

function thoughtOptions(id) {
  return thoughtInfo(id)?.options || [];
}

function setTaskThought(t, value) {
  const cfg = t.thought_config_id || thoughtInfo(t.agent)?.id || null;
  saveTask({
    ...t,
    thought_level: value || null,
    thought_config_id: value ? cfg : null,
  });
}

function defaultHint(id) {
  const a = agents.value.find((x) => x.id === id);
  return a?.model ? `（${a.model}）` : "";
}

function pickAgent(a) {
  if (!(a.exists && a.ok === true)) return;
  editing.value.agent = a.id;
  editing.value.model = "";
  editing.value.thoughtLevel = "";
  ensureModels(a.id);
}

function setTaskModel(t, value) {
  saveTask({ ...t, model: value || null });
}

function startNew() {
  error.value = "";
  flash.value = "";
  dresult.value = null;
  autosaveNote.value = "";
  editing.value = {
    id: "",
    title: "",
    customCategory: false,
    goal: "",
    acceptanceText: "",
    agent: agents.value.find((a) => a.exists && a.ok === true)?.id || "",
    model: "",
    thoughtLevel: "",
    sectorMode: "fixed",
    sectors: [],
  };
  ensureModels(editing.value.agent);
  loadPaths();
}

function pickCategory(c) {
  if (!editing.value) return;
  editing.value.customCategory = false;
  editing.value.title = c;
}

function pickCustomCategory() {
  if (!editing.value) return;
  editing.value.customCategory = true;
  if (CATEGORIES.includes(editing.value.title)) editing.value.title = "";
}

/* 派发后的工作区位置预览（worktree 在派发时才创建） */
async function loadPaths() {
  if (!proj.root) {
    paths.value = null;
    return;
  }
  try {
    paths.value = await invoke("app_paths", { root: proj.root });
  } catch (_) {
    paths.value = null;
  }
}

const workspacePreview = computed(() => {
  if (!proj.root) return "";
  if (info.value && !info.value.is_git) return "";
  const dir = paths.value?.worktrees_dir;
  return dir ? `${dir}\\<任务 ID>` : "";
});

function hasDraftContent(e) {
  return !!(e && (e.title.trim() || e.goal.trim() || e.acceptanceText.trim()));
}

function draftTask(e) {
  const title = e.title.trim();
  return {
    id: e.id || "",
    title: title || "未命名任务",
    goal: e.goal.trim(),
    acceptance: e.acceptanceText
      .split("\n")
      .map((x) => x.trim())
      .filter(Boolean)
      .map((text) => ({ text, done: false })),
    agent: e.agent || "",
    model: e.model || null,
    thought_config_id: e.thoughtLevel ? thoughtInfo(e.agent)?.id || null : null,
    thought_level: e.thoughtLevel || null,
    sector_mode: e.sectorMode || "fixed",
    sectors: e.sectorMode === "fixed" ? [...(e.sectors || [])] : [],
    sector: e.sectorMode === "fixed" ? e.sectors?.[0] || null : null,
    status: "draft",
  };
}

let autosaveTimer = null;
let autosavePromise = null;
let autosaveQueued = false;

async function saveDraftNow(e, root) {
  const task = draftTask(e);
  const wasNew = !task.id;
  const list = await invoke("task_upsert", { root, task });
  if (wasNew && list.length) e.id = list[0].id;
  if (proj.root === root) tasks.value = list;
  return list;
}

/* 串行执行暂存，避免连续输入时并发创建出多个草稿 */
function requestDraftSave() {
  autosaveQueued = true;
  if (!autosavePromise) {
    autosavePromise = (async () => {
      let ok = true;
      try {
        while (autosaveQueued) {
          autosaveQueued = false;
          const e = editing.value;
          if (!e || !hasDraftContent(e) || !proj.root) break;
          autosaveNote.value = "自动暂存中…";
          await saveDraftNow(e, proj.root);
          autosaveNote.value = "已自动暂存";
        }
      } catch (err) {
        ok = false;
        autosaveNote.value = "";
        error.value = String(err);
      } finally {
        autosavePromise = null;
      }
      return ok;
    })();
  }
  return autosavePromise;
}

function scheduleAutosave() {
  clearTimeout(autosaveTimer);
  autosaveTimer = null;
  if (!editing.value) return;
  autosaveNote.value = "";
  autosaveTimer = setTimeout(() => {
    autosaveTimer = null;
    if (editing.value && hasDraftContent(editing.value)) requestDraftSave();
  }, 600);
}

async function cancelEdit() {
  clearTimeout(autosaveTimer);
  autosaveTimer = null;
  if (editing.value && hasDraftContent(editing.value)) {
    await requestDraftSave();
  }
  editing.value = null;
  autosaveNote.value = "";
}

async function saveNew() {
  if (!editingCanSave.value) return;
  clearTimeout(autosaveTimer);
  autosaveTimer = null;
  const e = editing.value;
  const ok = await requestDraftSave();
  if (!ok || editing.value !== e) return;
  editing.value = null;
  autosaveNote.value = "";
  if (e.id) selectedId.value = e.id;
  else if (tasks.value.length) selectedId.value = tasks.value[0].id;
}

async function saveTask(t) {
  try {
    tasks.value = await invoke("task_upsert", { root: proj.root, task: t });
  } catch (e) {
    error.value = String(e);
  }
}

function toggleAcceptance(t, idx) {
  const acceptance = t.acceptance.map((a, i) =>
    i === idx ? { ...a, done: !a.done } : a
  );
  saveTask({ ...t, acceptance });
}

async function removeTask(t) {
  if (!confirm(`删除任务「${t.title}」？`)) return;
  try {
    tasks.value = await invoke("task_delete", { root: proj.root, id: t.id });
    if (selectedId.value === t.id) {
      selectedId.value = tasks.value.length ? tasks.value[0].id : null;
    }
    dresult.value = null;
  } catch (e) {
    error.value = String(e);
  }
}

async function propose(t) {
  if (dispatching.value) return;
  error.value = "";
  flash.value = "";
  dresult.value = null;
  dispatching.value = t.id;
  selectedId.value = t.id;
  try {
    const updated = await invoke("task_propose", { root: proj.root, id: t.id });
    approval.value = updated;
    tasks.value = await invoke("tasks_list", { root: proj.root });
  } catch (e) {
    error.value = String(e);
    tasks.value = await invoke("tasks_list", { root: proj.root });
  } finally {
    dispatching.value = null;
  }
}

async function approveAndStart(t) {
  error.value = "";
  try {
    const updated = await invoke("task_approve", { root: proj.root, id: t.id, sectors: null });
    approval.value = null;
    tasks.value = await invoke("tasks_list", { root: proj.root });
    selectedId.value = t.id;
    await dispatch(updated);
  } catch (e) {
    error.value = String(e);
  }
}

function closeApproval() {
  approval.value = null;
}

function onPrimary(t) {
  if ((t.sector_mode || "fixed") === "agent" && !t.sector_approved) {
    if (t.proposal) approval.value = t;
    else propose(t);
    return;
  }
  dispatch(t);
}

function primaryLabel(t) {
  if (dispatching.value === t.id) {
    if ((t.sector_mode || "fixed") === "agent" && !t.sector_approved) return "评估中";
    return "执行中";
  }
  if ((t.sector_mode || "fixed") === "agent" && !t.sector_approved) {
    return t.proposal ? "审批板块" : "让 Agent 评估";
  }
  if (t.status === "awaiting_approval") return "审批板块";
  return t.status === "draft" ? "派发" : "重新派发";
}

function primaryIcon(t) {
  if ((t.sector_mode || "fixed") === "agent" && !t.sector_approved) return "fact_check";
  if (t.status === "awaiting_approval") return "fact_check";
  return "play_arrow";
}

async function dispatch(t) {
  if (dispatching.value) return;
  if ((t.sector_mode || "fixed") === "agent" && !t.sector_approved) {
    await propose(t);
    return;
  }
  error.value = "";
  flash.value = "";
  dresult.value = null;
  dispatching.value = t.id;
  selectedId.value = t.id;
  resetLive(t.id);
  let askTimeout = 60;
  try {
    askTimeout = Number(localStorage.getItem("coloop.askTimeout") || 60) || 60;
  } catch (_) {}
  try {
    const res = await invoke("task_dispatch", { root: proj.root, id: t.id, askTimeout });
    dresult.value = res;
    tasks.value = await invoke("tasks_list", { root: proj.root });
    try {
      info.value = await invoke("project_open", { root: proj.root });
    } catch (_) {}
  } catch (e) {
    error.value = String(e);
  } finally {
    dispatching.value = null;
    try {
      tasks.value = await invoke("tasks_list", { root: proj.root });
    } catch (_) {}
  }
}

async function mergeTask(t) {
  if (merging.value) return;
  error.value = "";
  flash.value = "";
  merging.value = t.id;
  try {
    const res = await invoke("task_merge", { root: proj.root, id: t.id });
    flash.value = res.merge.message;
    tasks.value = await invoke("tasks_list", { root: proj.root });
    info.value = await invoke("project_open", { root: proj.root });
  } catch (e) {
    error.value = String(e);
  } finally {
    merging.value = null;
  }
}

/* ---- 提交：把 Agent 改动落到任务分支，并提交 .project-os 状态文件 ---- */
async function commitTask(t) {
  if (committing.value) return;
  error.value = "";
  flash.value = "";
  committing.value = t.id;
  try {
    const res = await invoke("task_commit", { root: proj.root, id: t.id });
    flash.value = res.note || "已提交";
    tasks.value = await invoke("tasks_list", { root: proj.root });
  } catch (e) {
    error.value = String(e);
  } finally {
    committing.value = null;
  }
}

/* ---- 标记完成：系统未识别到完成时的手动兜底 ---- */
async function markCompleteTask(t) {
  if (!t || completing.value) return;
  error.value = "";
  flash.value = "";
  completing.value = t.id;
  try {
    const res = await invoke("task_mark_complete", { root: proj.root, id: t.id });
    flash.value = `「${res.title || t.title}」已标记完成`;
    tasks.value = await invoke("tasks_list", { root: proj.root });
  } catch (e) {
    error.value = String(e);
  } finally {
    completing.value = null;
  }
}

/* ---- 任务卡片弹窗：最终回复 + 改动文件 ---- */
const cardTask = computed(() => tasks.value.find((t) => t.id === cardId.value) || null);

function openTask(t) {
  selectedId.value = t.id;
  dresult.value = null;
  flash.value = "";
  cardId.value = t.id;
}

const cardFiles = computed(() => {
  const f = cardTask.value?.changed_files || [];
  return f.slice(0, 6);
});
const cardFilesRest = computed(() =>
  Math.max(0, (cardTask.value?.changed_files?.length || 0) - 6)
);

function baseName(p) {
  const s = String(p || "");
  const i = Math.max(s.lastIndexOf("/"), s.lastIndexOf("\\"));
  return i >= 0 ? s.slice(i + 1) : s;
}

function copyReply() {
  const txt = cardTask.value?.last_reply || "";
  if (txt) {
    navigator.clipboard?.writeText(txt).catch(() => {});
  }
}

watch(
  () => proj.root,
  (r) => {
    dresult.value = null;
    flash.value = "";
    loadProject(r);
  },
  { immediate: true }
);
watch(
  () => sel.value?.agent,
  (id) => {
    if (id) ensureModels(id);
  }
);
watch(
  () =>
    editing.value
      ? JSON.stringify([
          editing.value.title,
          editing.value.goal,
          editing.value.acceptanceText,
          editing.value.agent,
          editing.value.model,
          editing.value.thoughtLevel,
          editing.value.sectorMode,
          editing.value.sectors || [],
        ])
      : "",
  () => {
    if (editing.value) scheduleAutosave();
  }
);
onMounted(async () => {
  loadAgents();
  timer = setInterval(() => (now.value = Date.now()), 1000);
  unlisten = await listen("task-event", (e) => pushLive(e.payload));
});

onUnmounted(() => {
  clearTimeout(autosaveTimer);
  autosaveTimer = null;
  if (editing.value && hasDraftContent(editing.value)) void requestDraftSave();
  if (unlisten) unlisten();
  if (timer) clearInterval(timer);
});
</script>

<template>
  <div class="page tasks-page" :class="{ 'fixed-layout': mode === 'tasks' && !!proj.root }">
    <header class="page-head">
      <h1>任务</h1>
      <div class="page-actions">
        <template v-if="mode === 'tasks'">
          <button class="btn btn-tonal" :disabled="busy || !proj.root" @click="loadProject(proj.root)">
            <span class="msr" aria-hidden="true">refresh</span>
            {{ busy ? "刷新中" : "刷新" }}
          </button>
          <button class="btn btn-primary" :disabled="!proj.root || !!editing" @click="startNew">
            <span class="msr" aria-hidden="true">add</span>
            新建任务
          </button>
        </template>
        <div class="seg" role="tablist" aria-label="任务视图">
          <button class="seg-btn" :class="{ on: mode === 'tasks' }" role="tab" :aria-selected="mode === 'tasks'" @click="mode = 'tasks'">任务</button>
          <button class="seg-btn" :class="{ on: mode === 'activity' }" role="tab" :aria-selected="mode === 'activity'" @click="mode = 'activity'">活动</button>
        </div>
      </div>
    </header>

    <p v-if="error" class="err">{{ error }}</p>

    <ActivityView v-if="mode === 'activity'" embedded />

    <template v-else>
      <div v-if="!proj.root" class="empty-card">
        <p class="empty-title">还没有项目</p>
        <div class="empty-actions">
          <button class="btn btn-primary" @click="go('map')">
            <span class="msr" aria-hidden="true">map</span>去地图
          </button>
        </div>
      </div>

      <template v-else>
        <!-- 新建任务弹窗 -->
        <Teleport to="body">
          <ModalDialog
            v-if="editing"
            title="新建任务"
            :width="660"
            aria-label="新建任务"
            @close="cancelEdit"
          >
            <div class="field">
              <span class="flabel">分类</span>
              <div class="chips">
                <button
                  v-for="c in CATEGORIES"
                  :key="c"
                  class="chip-btn"
                  :class="{ on: !editing.customCategory && editing.title === c }"
                  @click="pickCategory(c)"
                >
                  {{ c }}
                </button>
                <button
                  class="chip-btn"
                  :class="{ on: editing.customCategory }"
                  @click="pickCustomCategory"
                >
                  自定义
                </button>
              </div>
              <input
                v-if="editing.customCategory"
                v-model="editing.title"
                class="input"
                placeholder="例如：性能优化"
                aria-label="自定义分类"
              />
            </div>
            <div class="field">
              <label class="flabel" for="t-goal">任务说明</label>
              <textarea id="t-goal" v-model="editing.goal" class="input" rows="4" placeholder="目标与约束"></textarea>
            </div>
            <div class="field">
              <label class="flabel" for="t-acc">验收标准</label>
              <textarea id="t-acc" v-model="editing.acceptanceText" class="input" rows="3" placeholder="每行一条"></textarea>
            </div>
            <div class="two">
              <div class="field">
                <span class="flabel">Agent</span>
                <div class="chips">
                  <button
                    v-for="a in agents"
                    :key="a.id"
                    class="chip-btn"
                    :class="{ on: editing.agent === a.id }"
                    :disabled="!(a.exists && a.ok === true)"
                    :title="a.ok === true ? '' : '未通过自检'"
                    @click="pickAgent(a)"
                  >
                    {{ a.display }}
                  </button>
                </div>
              </div>
              <div class="field">
                <span class="flabel">板块决定方式</span>
                <div class="chips">
                  <button
                    class="chip-btn"
                    :class="{ on: editing.sectorMode === 'fixed' }"
                    @click="editing.sectorMode = 'fixed'"
                  >
                    指定板块
                  </button>
                  <button
                    class="chip-btn"
                    :class="{ on: editing.sectorMode === 'agent' }"
                    @click="editing.sectorMode = 'agent'"
                  >
                    让 Agent 决定
                  </button>
                </div>
              </div>
            </div>
            <div v-if="editing.sectorMode === 'fixed'" class="field">
              <div class="row sector-label">
                <span class="flabel">板块</span>
                <span class="tiny">不选 = 整个项目</span>
              </div>
              <div class="sector-atlas">
                <div class="sector-blocks">
                  <template v-for="(blk, bi) in sectorBlocks" :key="bi">
                    <div
                      v-if="blk.type === 'group'"
                      class="sector-grp"
                      :style="{ background: `color-mix(in srgb, ${blk.tint} 10%, transparent)` }"
                    >
                      <span class="sector-grp-name">{{ blk.name }}</span>
                      <div class="sector-grp-kids">
                        <button
                          v-for="k in blk.kids"
                          :key="k.s.id"
                          type="button"
                          class="sector-sec"
                          :class="{ on: isSectorOn(k.s.id) }"
                          :style="{ width: sectorWidth(k.s) }"
                          :aria-pressed="isSectorOn(k.s.id)"
                          @click="toggleSector(k.s.id)"
                        >
                          <span class="sector-sec-top">
                            <span v-if="isSectorOn(k.s.id)" class="msr-fill sector-sec-check" aria-hidden="true">done</span>
                            <span class="sector-sec-name">{{ k.label }}</span>
                          </span>
                          <span class="sector-sec-meta">{{ k.s.files }} 文件</span>
                        </button>
                      </div>
                    </div>
                    <div v-else class="sector-solo-row">
                      <button
                        v-for="k in blk.kids"
                        :key="k.s.id"
                        type="button"
                        class="sector-sec"
                        :class="{ on: isSectorOn(k.s.id) }"
                        :style="{ width: sectorWidth(k.s) }"
                        :aria-pressed="isSectorOn(k.s.id)"
                        @click="toggleSector(k.s.id)"
                      >
                        <span class="sector-sec-top">
                          <span v-if="isSectorOn(k.s.id)" class="msr-fill sector-sec-check" aria-hidden="true">done</span>
                          <span class="sector-sec-name">{{ k.label }}</span>
                        </span>
                        <span class="sector-sec-meta">{{ k.s.files }} 文件</span>
                      </button>
                    </div>
                  </template>
                </div>
              </div>
            </div>
            <div class="two">
              <div class="field">
                <label class="flabel" for="t-model">模型</label>
                <SelectBox
                  id="t-model"
                  v-model="editing.model"
                  :options="modelSelectOptions(editing.agent)"
                  aria-label="模型"
                />
              </div>
              <div class="field">
                <label class="flabel" for="t-thought">
                  思考强度{{ thoughtInfo(editing.agent)?.name ? ` · ${thoughtInfo(editing.agent).name}` : "" }}
                </label>
                <SelectBox
                  id="t-thought"
                  v-model="editing.thoughtLevel"
                  :options="thoughtSelectOptions(editing.agent)"
                  :disabled="!thoughtOptions(editing.agent).length"
                  aria-label="思考强度"
                />
              </div>
            </div>

            <div class="field">
              <span class="flabel">工作区</span>
              <div class="path-preview mono">
                <template v-if="info && !info.is_git">
                  非 Git 仓库：直接在项目目录执行
                </template>
                <template v-else-if="workspacePreview">{{ workspacePreview }}</template>
                <template v-else>读取中…</template>
              </div>
            </div>

            <template #foot>
              <span v-if="autosaveNote" class="tiny grow">{{ autosaveNote }}</span>
              <button class="btn btn-ghost" @click="cancelEdit">
                <span class="msr" aria-hidden="true">close</span>取消
              </button>
              <button class="btn btn-primary" :disabled="!editingCanSave" @click="saveNew">
                <span class="msr" aria-hidden="true">save</span>暂存
              </button>
            </template>
          </ModalDialog>
        </Teleport>

        <!-- 状态筛选 -->
        <div class="chips filter-row">
          <button
            v-for="f in FILTERS"
            :key="f"
            class="chip-btn"
            :class="{ on: filter === f }"
            @click="filter = f"
          >
            {{ f === "all" ? "全部" : statusOf(f).label }}
            <span class="cnt">{{ countOf(f) }}</span>
          </button>
        </div>

        <div class="split">
          <!-- 列表 -->
          <div class="list">
            <p v-if="!visible.length" class="quiet list-empty">
              {{ tasks.length ? "没有该状态的任务" : "还没有任务" }}
            </p>
            <button
              v-for="t in visible"
              :key="t.id"
              class="item-btn"
              :class="{ on: selectedId === t.id }"
              @click="openTask(t)"
            >
              <div class="row">
                <span class="ttl">{{ t.title }}</span>
                <span class="grow"></span>
                <span class="pill" :class="statusOf(t.status).cls">{{ statusOf(t.status).label }}</span>
              </div>
              <div class="tmeta">
                <span>{{ agentName(t.agent) }}</span>
                <span v-if="taskSectors(t).length" class="mono">· {{ taskSectors(t).map(sectorName).join("、") }}</span>
                <span v-else-if="t.sector_mode === 'agent'" class="mono">· Agent 决定</span>
                <span v-if="t.acceptance.length">· 验收 {{ t.acceptance.filter((a) => a.done).length }}/{{ t.acceptance.length }}</span>
                <span class="grow"></span>
                <span>{{ ago(t.updated_at) }}</span>
              </div>
            </button>
          </div>

          <!-- 详情 -->
          <div class="detail-col">
            <section v-if="sel" class="panel detail">
              <div class="detail-fixed">
                <div class="detail-head">
                  <div class="grow">
                    <h3>{{ sel.title }}</h3>
                    <span class="mono tiny">{{ sel.id }}</span>
                  </div>
                  <span class="pill" :class="statusOf(sel.status).cls">{{ statusOf(sel.status).label }}</span>
                </div>

                <div class="row action-row">
                  <button
                    v-if="sel.status === 'review' && sel.branch"
                    class="btn btn-tonal"
                    :disabled="!!committing || !!merging || !!dispatching"
                    @click="commitTask(sel)"
                  >
                    <span class="msr" aria-hidden="true">{{ committing === sel.id ? "progress_activity" : "upload" }}</span>
                    {{ committing === sel.id ? "提交中" : "提交" }}
                  </button>
                  <button
                    v-if="sel.status === 'review' && sel.branch"
                    class="btn btn-primary"
                    :disabled="!!merging || !!committing || !!dispatching"
                    @click="mergeTask(sel)"
                  >
                    <span class="msr" aria-hidden="true">{{ merging === sel.id ? "progress_activity" : "merge" }}</span>
                    {{ merging === sel.id ? "合并中" : "合并到主分支" }}
                  </button>
                  <button
                    v-if="!DONE_STATUSES.includes(sel.status)"
                    class="btn btn-tonal"
                    :disabled="completing === sel.id"
                    title="系统未识别完成时，手动把任务标记为已完成"
                    @click="markCompleteTask(sel)"
                  >
                    <span class="msr" aria-hidden="true">{{ completing === sel.id ? "progress_activity" : "task_alt" }}</span>
                    {{ completing === sel.id ? "标记中" : "标记完成" }}
                  </button>
                  <button
                    class="btn btn-primary"
                    :disabled="!!dispatching || sel.status === 'running' || !(agents.find((a) => a.id === sel.agent)?.ok === true)"
                    :title="agents.find((a) => a.id === sel.agent)?.ok === true ? '' : '先让该 Agent 通过自检'"
                    @click="onPrimary(sel)"
                  >
                    <span
                      class="msr"
                      :class="{ 'spin-icon': dispatching === sel.id }"
                      aria-hidden="true"
                    >{{ dispatching === sel.id ? "progress_activity" : primaryIcon(sel) }}</span>
                    {{ primaryLabel(sel) }}
                  </button>
                  <span class="grow"></span>
                  <button class="btn btn-ghost btn-sm" :disabled="!!dispatching" @click="removeTask(sel)">
                    <span class="msr" aria-hidden="true">delete</span>删除
                  </button>
                </div>
              </div>

              <div class="detail-scroll scroll-y">
                <p class="goal">{{ sel.goal }}</p>

                <div v-if="sel.acceptance.length" class="acc">
                  <div class="flabel">验收标准</div>
                  <button
                    v-for="(a, i) in sel.acceptance"
                    :key="i"
                    class="acc-row"
                    :class="{ done: a.done }"
                    :disabled="!!dispatching"
                    @click="toggleAcceptance(sel, i)"
                  >
                    <span class="box" :class="{ on: a.done }" aria-hidden="true">
                      <span v-if="a.done" class="msr-fill acc-check" aria-hidden="true">check</span>
                    </span>
                    <span class="atext">{{ a.text }}</span>
                  </button>
                </div>

                <div v-if="sel.sector_mode === 'agent'" class="proposal-box">
                  <div class="row">
                    <span class="flabel grow">Agent 板块建议</span>
                    <span class="pill" :class="sel.sector_approved ? 'ok' : 'warn'">
                      {{ sel.sector_approved ? "已审批" : sel.proposal ? "待审批" : "未评估" }}
                    </span>
                  </div>
                  <template v-if="sel.proposal">
                    <div class="chips">
                      <span v-for="sid in sel.proposal.sectors" :key="sid" class="pill accent">{{ sectorName(sid) }}</span>
                      <span v-if="!sel.proposal.sectors.length" class="tiny">整个项目</span>
                    </div>
                    <div v-if="sel.proposal.raw" class="proposal-raw tiny">{{ sel.proposal.raw }}</div>
                  </template>
                </div>

                <div class="two model-row">
                  <div class="field model-field">
                    <label class="flabel" for="d-model">模型</label>
                    <SelectBox
                      id="d-model"
                      :model-value="sel.model || ''"
                      :options="modelSelectOptions(sel.agent)"
                      :disabled="!!dispatching || sel.status === 'running' || sel.status === 'merged'"
                      aria-label="模型"
                      @update:model-value="setTaskModel(sel, $event)"
                    />
                  </div>
                  <div class="field model-field">
                    <label class="flabel" for="d-thought">
                      思考强度{{ thoughtInfo(sel.agent)?.name ? ` · ${thoughtInfo(sel.agent).name}` : "" }}
                    </label>
                    <SelectBox
                      id="d-thought"
                      :model-value="sel.thought_level || ''"
                      :options="thoughtSelectOptions(sel.agent)"
                      :disabled="
                        !!dispatching ||
                        sel.status === 'running' ||
                        sel.status === 'merged' ||
                        !thoughtOptions(sel.agent).length
                      "
                      aria-label="思考强度"
                      @update:model-value="setTaskThought(sel, $event)"
                    />
                  </div>
                </div>

                <div class="meta-grid">
                  <div><span class="mk">Agent</span><span class="mv">{{ agentName(sel.agent) }}</span></div>
                  <div>
                    <span class="mk">板块</span>
                    <span class="mv mono">{{ taskSectors(sel).length ? taskSectors(sel).map(sectorName).join("、") : (sel.sector_mode === "agent" ? "Agent 决定" : "不限") }}</span>
                  </div>
                  <div v-if="sel.branch"><span class="mk">分支</span><span class="mv mono">{{ sel.branch }}</span></div>
                  <div v-if="sel.worktree"><span class="mk">Worktree</span><span class="mv mono">{{ sel.worktree }}</span></div>
                  <div v-if="sel.session_id"><span class="mk">Session</span><span class="mv mono">{{ sel.session_id }}</span></div>
                  <div v-if="sel.note"><span class="mk">备注</span><span class="mv">{{ sel.note }}</span></div>
                </div>

                <div v-if="dispatching === sel.id" class="live">
                  <div class="row live-head">
                    <span class="dot pulse" aria-hidden="true"></span>
                    <span class="grow">{{ liveStatus }}</span>
                    <span class="tiny">{{ agentName(sel.agent) }}</span>
                    <span class="mono tiny">{{ liveElapsed }}</span>
                  </div>
                  <div v-if="live.thought" class="live-thought">{{ live.thought }}</div>
                  <div v-if="live.reply" class="live-reply">{{ live.reply }}</div>
                  <div v-if="live.events.length" class="live-list">
                    <div v-for="(e, i) in live.events" :key="i" class="live-row">
                      <span class="pill" :class="kindCls(e.kind)">{{ kindLabel(e.kind) }}</span>
                      <span class="live-text">{{ e.text }}</span>
                      <span class="tiny mono">{{ fmtTime(e.ts) }}</span>
                    </div>
                  </div>
                  <p v-else-if="!live.reply && !live.thought" class="quiet">暂无事件</p>
                </div>

                <p v-if="flash" class="flash" style="margin: 0">{{ flash }}</p>

                <!-- 最近一次派发结果 -->
                <section v-if="dresult" class="panel result">
                  <div class="row">
                    <span class="pill" :class="dresult.outcome.stop_reason?.startsWith('EndTurn') ? 'ok' : dresult.outcome.error ? 'bad' : 'warn'">
                      {{ stopLabel(dresult.outcome.stop_reason) }}
                    </span>
                    <span class="mono tiny sid">{{ dresult.outcome.session_id }}</span>
                    <span class="grow"></span>
                    <span class="tiny">{{ dresult.outcome.perms?.length || 0 }} 次权限请求</span>
                  </div>
                  <p v-if="dresult.outcome.error" class="err" style="margin: 0">{{ dresult.outcome.error }}</p>
                  <pre v-if="dresult.outcome.assistant_text" class="answer">{{ dresult.outcome.assistant_text }}</pre>
                  <p v-else-if="!dresult.outcome.error" class="quiet">无文字回复</p>
                  <div v-if="dresult.outcome.perms?.length" class="verdicts">
                    <div v-for="(p, i) in dresult.outcome.perms" :key="i" class="verdict">
                      <span class="pill" :class="p.decision === 'allow' ? 'ok' : 'bad'">
                        {{ p.decision === "allow" ? "已允许" : "已拒绝" }}
                      </span>
                      <span class="vtext">
                        {{ p.tool || p.kind }}
                        <span class="muted">{{ p.title || p.command || "" }}</span>
                      </span>
                      <span class="tiny vreason">{{ p.reason }}</span>
                    </div>
                  </div>
                  <button class="link-inline" @click="mode = 'activity'">事件流</button>
                </section>
              </div>
            </section>

            <div v-else class="empty-card">
              <p class="empty-title">还没有任务</p>
            </div>
          </div>
        </div>
      </template>
    </template>

    <!-- 板块提案审批弹窗 -->
    <Teleport to="body">
      <ModalDialog
        v-if="approval"
        title="审批板块建议"
        :subtitle="approval.title"
        :width="580"
        aria-label="审批板块建议"
        @close="closeApproval"
      >
        <p class="goal">{{ approval.goal }}</p>
        <div class="field">
          <span class="flabel">Agent 建议的板块</span>
          <div class="chips">
            <span v-for="sid in approval.proposal?.sectors || []" :key="sid" class="pill accent">
              {{ sectorName(sid) }} · {{ sid }}
            </span>
            <span v-if="!(approval.proposal?.sectors || []).length" class="tiny">整个项目</span>
          </div>
        </div>
        <div v-if="approval.proposal?.raw" class="proposal-raw tiny">{{ approval.proposal.raw }}</div>

        <template #foot>
          <button class="btn btn-ghost" @click="closeApproval">
            <span class="msr" aria-hidden="true">undo</span>退回
          </button>
          <button class="btn btn-primary" :disabled="!!dispatching" @click="approveAndStart(approval)">
            <span class="msr" aria-hidden="true">play_arrow</span>批准并开工
          </button>
        </template>
      </ModalDialog>
    </Teleport>

    <!-- 任务结果弹窗：AI 最终回复 + 改动文件 -->
    <Teleport to="body">
      <ModalDialog
        v-if="cardTask"
        :title="cardTask.title"
        :width="700"
        :aria-label="`任务结果：${cardTask.title}`"
        @close="cardId = null"
      >
        <template #head>
          <div class="card-meta">
            <span class="pill" :class="statusOf(cardTask.status).cls">{{ statusOf(cardTask.status).label }}</span>
            <span class="tiny">{{ agentName(cardTask.agent) }}</span>
            <span v-if="taskSectors(cardTask).length" class="tiny mono">
              · {{ taskSectors(cardTask).map(sectorName).join("、") }}
            </span>
            <span class="tiny">· {{ ago(cardTask.updated_at) }}</span>
          </div>
        </template>

        <div class="field">
          <div class="row">
            <span class="flabel grow">最终回复</span>
            <button v-if="cardTask.last_reply" class="btn btn-ghost btn-sm" @click="copyReply">
              <span class="msr" aria-hidden="true">content_copy</span>复制
            </button>
          </div>
          <pre v-if="cardTask.last_reply" class="answer big">{{ cardTask.last_reply }}</pre>
          <p v-else class="quiet">
            {{ cardTask.status === "running" ? "执行中" : "暂无回复" }}
          </p>
        </div>

        <p v-if="cardTask.last_error" class="err" style="margin: 0">{{ cardTask.last_error }}</p>

        <div class="field">
          <span class="flabel">改动文件 · {{ cardTask.changed_files?.length || 0 }}</span>
          <div v-if="cardTask.changed_files?.length" class="file-strip">
            <span v-for="f in cardFiles" :key="f" class="file-chip" :title="f">
              <span class="msr" aria-hidden="true">description</span>{{ baseName(f) }}
            </span>
            <span v-if="cardFilesRest" class="file-more">+{{ cardFilesRest }}</span>
          </div>
          <p v-else class="quiet">无改动</p>
        </div>

        <template #foot>
          <button class="btn btn-ghost" @click="cardId = null">
            <span class="msr" aria-hidden="true">close</span>关闭
          </button>
          <button class="btn btn-tonal" @click="mode = 'activity'; cardId = null">
            <span class="msr" aria-hidden="true">timeline</span>事件流
          </button>
          <button
            v-if="cardTask.status === 'review' && cardTask.branch"
            class="btn btn-primary"
            :disabled="!!committing || !!merging"
            @click="commitTask(cardTask)"
          >
            <span class="msr" aria-hidden="true">upload</span>提交
          </button>
          <button
            v-if="!DONE_STATUSES.includes(cardTask.status)"
            class="btn btn-tonal"
            :disabled="completing === cardTask.id"
            title="系统未识别完成时，手动把任务标记为已完成"
            @click="markCompleteTask(cardTask)"
          >
            <span class="msr" aria-hidden="true">{{ completing === cardTask.id ? "progress_activity" : "task_alt" }}</span>
            {{ completing === cardTask.id ? "标记中" : "标记完成" }}
          </button>
        </template>
      </ModalDialog>
    </Teleport>
  </div>
</template>

<style scoped>
.tasks-page {
  max-width: 1020px;
}

/* 固定布局：页头、筛选与左侧列表不动，右侧详情像弹窗一样固定头部与操作，只滚动正文 */
.tasks-page.fixed-layout {
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  padding-bottom: 24px;
}

.tasks-page.fixed-layout > * {
  flex: none;
}

.tasks-page.fixed-layout > .split {
  flex: 1 1 0;
  min-height: 0;
  grid-template-rows: minmax(0, 1fr);
  align-items: stretch;
  overflow: hidden;
}

.tasks-page.fixed-layout .list {
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  padding-right: 2px;
}

.tasks-page.fixed-layout .detail-col {
  min-height: 0;
  height: 100%;
  max-height: 100%;
  overflow: hidden;
  display: flex;
  flex-direction: column;
}

.tasks-page.fixed-layout .detail {
  flex: 1 1 0;
  min-height: 0;
  height: auto;
  max-height: 100%;
}

.tasks-page.fixed-layout .detail-fixed {
  border-bottom: 1px solid var(--outline-variant);
}

.tasks-page.fixed-layout .detail-scroll {
  flex: 1 1 0;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
}

@media (max-width: 820px) {
  .tasks-page.fixed-layout {
    height: auto;
    display: block;
    overflow: visible;
  }

  .tasks-page.fixed-layout > .split {
    grid-template-rows: none;
    overflow: visible;
  }

  .tasks-page.fixed-layout .list,
  .tasks-page.fixed-layout .detail-col {
    height: auto;
    max-height: none;
    overflow: visible;
  }

  .tasks-page.fixed-layout .detail {
    flex: none;
    height: auto;
  }

  .tasks-page.fixed-layout .detail-scroll {
    overflow: visible;
  }
}

/* 派发中的实时面板 */
.live {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-top: 12px;
  padding: 12px 14px;
  border-radius: var(--r-lg);
  background: var(--surface-container-lowest);
}

.live-head {
  gap: 8px;
  font-size: 13px;
}

.live-thought {
  max-height: 120px;
  overflow-y: auto;
  font-size: 12.5px;
  color: var(--on-surface-variant);
  white-space: pre-wrap;
  word-break: break-word;
}

.live-reply {
  max-height: 220px;
  overflow-y: auto;
  font-size: 13px;
  white-space: pre-wrap;
  word-break: break-word;
  user-select: text;
}

.live-list {
  display: flex;
  flex-direction: column;
  gap: 4px;
  max-height: 220px;
  overflow-y: auto;
}

.live-row {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  font-size: 12.5px;
}

.live-text {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* 只读路径预览 */
.path-preview {  padding: 10px 12px;
  border-radius: var(--r-md);
  background: var(--surface-container-lowest);
  color: var(--on-surface-variant);
  font-size: 12px;
  line-height: 18px;
  word-break: break-all;
  user-select: text;
}

/* M3 segmented button：任务 | 活动 */
.seg {
  display: inline-flex;
  height: 36px;
  padding: 2px;
  border-radius: var(--r-full);
  background: var(--surface-container);
}

.seg-btn {
  height: 32px;
  padding: 0 16px;
  border: none;
  border-radius: var(--r-full);
  background: transparent;
  color: var(--on-surface-variant);
  font-size: 13px;
  font-weight: 500;
  transition: background var(--dur-effects) var(--ease-effects),
    color var(--dur-effects) var(--ease-effects);
}

.seg-btn:hover:not(.on) {
  color: var(--on-surface);
}

.seg-btn.on {
  background: var(--secondary-container);
  color: var(--on-secondary-container);
  font-weight: 600;
}

.spin-icon {
  animation: spin 1s linear infinite;
}

@keyframes spin {
  to {
    transform: rotate(360deg);
  }
}

/* 卡片弹窗顶部补充信息 */
.card-meta {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-top: 8px;
  flex-wrap: wrap;
}

.model-row {
  margin: 12px 0;
}

.model-row .model-field {
  margin: 0;
}

/* 操作行在窄宽下换行，避免按钮挤压 */
.action-row {
  flex-wrap: wrap;
  gap: 8px;
}

.answer.big {
  max-height: none;
}

.proposal-box {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin: 12px 0;
  padding: 12px 14px;
  border-radius: var(--r-lg);
  background: var(--surface-container-lowest);
}

.proposal-raw {
  white-space: pre-wrap;
  word-break: break-word;
  max-height: 120px;
  overflow-y: auto;
  color: var(--on-surface-variant);
  user-select: text;
}

.two {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 14px;
}

/* 新建任务弹窗：与地图页一致的板块包裹与并行布局 */
.sector-label {
  gap: 8px;
}

.sector-atlas {
  padding: 12px;
  border-radius: var(--r-xl);
  background: var(--surface-container);
}

.sector-blocks {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.sector-grp {
  display: flex;
  flex-direction: column;
  gap: 6px;
  width: 100%;
  min-width: 0;
  padding: 10px;
  border-radius: 18px;
}

.sector-grp-name {
  padding: 0 4px;
  font-size: 12px;
  font-weight: 600;
  letter-spacing: 0.03em;
  color: var(--on-surface-variant);
}

.sector-grp-kids,
.sector-solo-row {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  gap: 8px;
}

.sector-sec {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 3px;
  min-width: 0;
  height: 58px;
  padding: 9px 11px;
  border: none;
  border-radius: var(--r-md);
  background: var(--surface-container-lowest);
  color: var(--on-surface);
  text-align: left;
  overflow: hidden;
  transition: background var(--dur-effects) var(--ease-effects),
    box-shadow var(--dur-effects) var(--ease-effects);
}

.sector-sec:hover {
  background: var(--surface-container-high);
}

.sector-sec.on {
  background: var(--secondary-container);
  color: var(--on-secondary-container);
  box-shadow: inset 0 0 0 1px var(--primary);
}

.sector-sec-top {
  display: flex;
  align-items: center;
  gap: 3px;
  min-width: 0;
  max-width: 100%;
}

.sector-sec-name {
  min-width: 0;
  font-size: 13px;
  line-height: 18px;
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.sector-sec-meta {
  font-size: 11.5px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.sector-sec.on .sector-sec-meta {
  color: var(--on-secondary-container);
  opacity: 0.85;
}

.sector-sec-check {
  flex: none;
  font-size: 14px;
}

@media (max-width: 780px) {
  .two {
    grid-template-columns: 1fr;
  }
}

.filter-row {
  margin-bottom: 12px;
}

.list-empty {
  padding: 6px 4px;
}

.ttl {
  font-size: 14px;
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tmeta {
  display: flex;
  align-items: center;
  gap: 5px;
  font-size: 12px;
  color: var(--on-surface-variant);
  min-width: 0;
  white-space: nowrap;
  overflow: hidden;
}

.detail {
  display: flex;
  flex-direction: column;
  gap: 0;
  padding: 0;
  overflow: hidden;
}

.detail-fixed {
  flex: none;
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 18px 20px 14px;
}

.detail-scroll {
  display: flex;
  flex-direction: column;
  gap: 14px;
  padding: 16px 20px 20px;
}

.detail-head {
  display: flex;
  align-items: flex-start;
  gap: 10px;
}

.detail-head h3 {
  margin: 0;
  font-size: 18px;
  line-height: 26px;
  font-weight: 600;
}

.goal {
  margin: 0;
  padding: 12px 14px;
  border-radius: var(--r-lg);
  background: var(--surface-container-lowest);
  font-size: 13px;
  line-height: 1.6;
  white-space: pre-wrap;
  word-break: break-word;
  user-select: text;
}

.acc {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.acc-row {
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 36px;
  padding: 6px 12px;
  border: none;
  border-radius: var(--r-md);
  background: var(--surface-container-lowest);
  color: var(--on-surface);
  text-align: left;
  font-size: 13px;
  transition: background var(--dur-effects) var(--ease-effects);
}

.acc-row:hover:not(:disabled) {
  background: var(--surface-container-high);
}

.box {
  width: 18px;
  height: 18px;
  flex: none;
  border-radius: var(--r-xs);
  background: var(--outline-variant);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: var(--on-primary);
}

.box.on {
  background: var(--primary);
}

.acc-row.done .atext {
  color: var(--on-surface-variant);
  text-decoration: line-through;
}

.meta-grid {
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 12.5px;
}

.meta-grid > div {
  display: grid;
  grid-template-columns: 68px 1fr;
  gap: 10px;
  align-items: start;
}

.mk {
  color: var(--on-surface-variant);
}

.mv {
  word-break: break-all;
  user-select: text;
}

.hint {
  display: flex;
  align-items: center;
  gap: 8px;
  margin: 0;
  font-size: 13px;
  color: var(--on-surface-variant);
}

.dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--primary);
  flex: none;
}

.result {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.sid {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  user-select: text;
}

.answer {
  margin: 0;
  padding: 12px 14px;
  border-radius: var(--r-lg);
  background: var(--surface-container-lowest);
  font-family: inherit;
  font-size: 13px;
  line-height: 1.6;
  white-space: pre-wrap;
  word-break: break-word;
  max-height: 260px;
  overflow-y: auto;
  user-select: text;
}

.verdicts {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.verdict {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 7px 12px;
  border-radius: var(--r-md);
  background: var(--surface-container-lowest);
  font-size: 12px;
}

.vtext {
  flex: 1;
  min-width: 0;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.vreason {
  flex: none;
}

.link-inline {
  align-self: flex-start;
  border: none;
  background: transparent;
  color: var(--primary);
  font-size: 13px;
  font-weight: 600;
  padding: 4px 0;
}

.acc-check {
  font-size: 14px;
}

.model-field {
  margin: 12px 0;
}
</style>
