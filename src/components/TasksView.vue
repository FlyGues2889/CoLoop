<script setup>
import { ref, computed, watch, onMounted, onUnmounted, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import ActivityView from "./ActivityView.vue";
import ModalDialog from "./ModalDialog.vue";
import SelectBox from "./SelectBox.vue";
import M3PageHeader from "./m3/M3PageHeader.vue";
import M3Button from "./m3/M3Button.vue";
import M3Card from "./m3/M3Card.vue";
import M3Pill from "./m3/M3Pill.vue";
import M3Chip from "./m3/M3Chip.vue";
import M3EmptyState from "./m3/M3EmptyState.vue";
import M3ListItem from "./m3/M3ListItem.vue";
import M3Field from "./m3/M3Field.vue";
import M3Segmented from "./m3/M3Segmented.vue";
import M3MetaList from "./m3/M3MetaList.vue";
import { summarize, kindLabel, kindCls, textOf, toolCallId, fmtTime } from "../eventFormat.js";
import { buildSectorBlocks } from "../sectorLayout.js";
import { showError } from "../composables/useSnackbar.js";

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
const dispatching = ref(null);
const merging = ref(null);
const committing = ref(null);
const completing = ref(null);
const dresult = ref(null);
const flash = ref("");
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

const selMeta = computed(() => {
  const t = sel.value;
  if (!t) return [];
  const rows = [
    { k: "Agent", v: agentName(t.agent) },
    {
      k: "板块",
      v: taskSectors(t).length
        ? taskSectors(t).map(sectorName).join("、")
        : t.sector_mode === "agent"
          ? "Agent 决定"
          : "不限",
      mono: true,
    },
  ];
  if (t.branch) rows.push({ k: "分支", v: t.branch, mono: true });
  if (t.worktree) rows.push({ k: "Worktree", v: t.worktree, mono: true });
  if (t.session_id) rows.push({ k: "Session", v: t.session_id, mono: true });
  if (t.note) rows.push({ k: "备注", v: t.note });
  rows.push({ k: "更新", v: ago(t.updated_at) });
  return rows;
});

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
  busy.value = true;
  try {
    info.value = await invoke("project_open", { root: r });
    tasks.value = await invoke("tasks_list", { root: r });
    if (!tasks.value.some((t) => t.id === selectedId.value)) {
      selectedId.value = tasks.value.length ? tasks.value[0].id : null;
    }
  } catch (e) {
    showError(e);
  } finally {
    busy.value = false;
  }
}

async function loadAgents() {
  try {
    agents.value = await invoke("list_agents");
  } catch (e) {
    showError(e);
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
        showError(err);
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
    showError(e);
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
    showError(e);
  }
}

async function propose(t) {
  if (dispatching.value) return;
  flash.value = "";
  dresult.value = null;
  dispatching.value = t.id;
  selectedId.value = t.id;
  try {
    await invoke("task_propose", { root: proj.root, id: t.id });
    tasks.value = await invoke("tasks_list", { root: proj.root });
    flash.value = "已生成板块建议，请在右侧确认";
  } catch (e) {
    showError(e);
    try {
      tasks.value = await invoke("tasks_list", { root: proj.root });
    } catch (_) {}
  } finally {
    dispatching.value = null;
  }
}

async function approveAndStart(t) {
  if (dispatching.value) return;
  flash.value = "";
  dresult.value = null;
  selectedId.value = t.id;
  resetLive(t.id);
  dispatching.value = t.id;
  try {
    const updated = await invoke("task_approve", { root: proj.root, id: t.id, sectors: null });
    tasks.value = await invoke("tasks_list", { root: proj.root });
    selectedId.value = t.id;
    await dispatch(updated, true);
  } catch (e) {
    dispatching.value = null;
    showError(e);
  }
}

function onPrimary(t) {
  if ((t.sector_mode || "fixed") === "agent" && !t.sector_approved) {
    if (t.proposal) approveAndStart(t);
    else propose(t);
    return;
  }
  if (t.status === "awaiting_approval" && !t.sector_approved) {
    approveAndStart(t);
    return;
  }
  dispatch(t);
}

function primaryLabel(t) {
  if (dispatching.value === t.id) {
    if (((t.sector_mode || "fixed") === "agent" && !t.sector_approved) || t.status === "awaiting_approval") {
      return t.proposal ? "启动中" : "评估中";
    }
    return "执行中";
  }
  if ((t.sector_mode || "fixed") === "agent" && !t.sector_approved) {
    return t.proposal ? "批准并开工" : "让 Agent 评估";
  }
  if (t.status === "awaiting_approval" && !t.sector_approved) return "批准并开工";
  return t.status === "draft" ? "派发" : "重新派发";
}

function primaryIcon(t) {
  if (
    ((t.sector_mode || "fixed") === "agent" && !t.sector_approved) ||
    (t.status === "awaiting_approval" && !t.sector_approved)
  ) {
    return "fact_check";
  }
  return "play_arrow";
}

async function dispatch(t, approved = false) {
  if (dispatching.value && !approved) return;
  if (!approved && (t.sector_mode || "fixed") === "agent" && !t.sector_approved) {
    await propose(t);
    return;
  }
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
    showError(e);
  } finally {
    dispatching.value = null;
    try {
      tasks.value = await invoke("tasks_list", { root: proj.root });
    } catch (_) {}
  }
}

async function mergeTask(t) {
  if (merging.value) return;
  flash.value = "";
  merging.value = t.id;
  try {
    const res = await invoke("task_merge", { root: proj.root, id: t.id });
    flash.value = res.merge.message;
    tasks.value = await invoke("tasks_list", { root: proj.root });
    info.value = await invoke("project_open", { root: proj.root });
  } catch (e) {
    showError(e);
  } finally {
    merging.value = null;
  }
}

/* ---- 提交：把 Agent 改动落到任务分支，并提交 .project-os 状态文件 ---- */
async function commitTask(t) {
  if (committing.value) return;
  flash.value = "";
  committing.value = t.id;
  try {
    const res = await invoke("task_commit", { root: proj.root, id: t.id });
    flash.value = res.note || "已提交";
    tasks.value = await invoke("tasks_list", { root: proj.root });
  } catch (e) {
    showError(e);
  } finally {
    committing.value = null;
  }
}

/* ---- 标记完成：系统未识别到完成时的手动兜底 ---- */
async function markCompleteTask(t) {
  if (!t || completing.value) return;
  flash.value = "";
  completing.value = t.id;
  try {
    const res = await invoke("task_mark_complete", { root: proj.root, id: t.id });
    flash.value = `「${res.title || t.title}」已标记完成`;
    tasks.value = await invoke("tasks_list", { root: proj.root });
    try {
      info.value = await invoke("project_open", { root: proj.root });
    } catch (_) {}
  } catch (e) {
    showError(e);
  } finally {
    completing.value = null;
  }
}

function openTask(t) {
  selectedId.value = t.id;
  dresult.value = null;
  flash.value = "";
}

function baseName(p) {
  const s = String(p || "");
  const i = Math.max(s.lastIndexOf("/"), s.lastIndexOf("\\"));
  return i >= 0 ? s.slice(i + 1) : s;
}

function copyReply(t) {
  const txt = t?.last_reply || "";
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
    <M3PageHeader title="任务">
      <template #actions>
        <template v-if="mode === 'tasks'">
          <M3Button
            variant="tonal"
            icon="refresh"
            :loading="busy"
            :disabled="busy || !proj.root"
            @click="loadProject(proj.root)"
          >
            {{ busy ? "刷新中" : "刷新" }}
          </M3Button>
          <M3Button variant="filled" icon="add" :disabled="!proj.root || !!editing" @click="startNew">
            新建任务
          </M3Button>
        </template>
        <M3Segmented
          v-model="mode"
          :options="[
            { value: 'tasks', label: '任务' },
            { value: 'activity', label: '活动' },
          ]"
          aria-label="任务视图"
        />
      </template>
    </M3PageHeader>

    <ActivityView v-if="mode === 'activity'" embedded />

    <template v-else>
      <M3EmptyState v-if="!proj.root" title="还没有项目">
        <M3Button variant="filled" icon="map" @click="go('map')">去地图</M3Button>
      </M3EmptyState>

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
            <M3Field label="分类">
              <div class="chips">
                <M3Chip
                  v-for="c in CATEGORIES"
                  :key="c"
                  :selected="!editing.customCategory && editing.title === c"
                  @click="pickCategory(c)"
                >
                  {{ c }}
                </M3Chip>
                <M3Chip :selected="editing.customCategory" @click="pickCustomCategory">自定义</M3Chip>
              </div>
              <input
                v-if="editing.customCategory"
                v-model="editing.title"
                class="input"
                placeholder="例如：性能优化"
                aria-label="自定义分类"
              />
            </M3Field>
            <M3Field label="任务说明" for-id="t-goal">
              <textarea id="t-goal" v-model="editing.goal" class="input" rows="4" placeholder="目标与约束"></textarea>
            </M3Field>
            <M3Field label="验收标准" for-id="t-acc">
              <textarea id="t-acc" v-model="editing.acceptanceText" class="input" rows="3" placeholder="每行一条"></textarea>
            </M3Field>
            <div class="two">
              <M3Field label="Agent">
                <div class="chips">
                  <M3Chip
                    v-for="a in agents"
                    :key="a.id"
                    :selected="editing.agent === a.id"
                    :disabled="!(a.exists && a.ok === true)"
                    :title="a.ok === true ? '' : '未通过自检'"
                    @click="pickAgent(a)"
                  >
                    {{ a.display }}
                  </M3Chip>
                </div>
              </M3Field>
              <M3Field label="板块决定方式">
                <div class="chips">
                  <M3Chip
                    :selected="editing.sectorMode === 'fixed'"
                    @click="editing.sectorMode = 'fixed'"
                  >
                    指定板块
                  </M3Chip>
                  <M3Chip
                    :selected="editing.sectorMode === 'agent'"
                    @click="editing.sectorMode = 'agent'"
                  >
                    让 Agent 决定
                  </M3Chip>
                </div>
              </M3Field>
            </div>
            <M3Field v-if="editing.sectorMode === 'fixed'" label="板块（不选 = 整个项目）">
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
            </M3Field>
            <div class="two">
              <M3Field label="模型" for-id="t-model">
                <SelectBox
                  id="t-model"
                  v-model="editing.model"
                  :options="modelSelectOptions(editing.agent)"
                  aria-label="模型"
                />
              </M3Field>
              <M3Field
                :label="`思考强度${thoughtInfo(editing.agent)?.name ? ` · ${thoughtInfo(editing.agent).name}` : ''}`"
                for-id="t-thought"
              >
                <SelectBox
                  id="t-thought"
                  v-model="editing.thoughtLevel"
                  :options="thoughtSelectOptions(editing.agent)"
                  :disabled="!thoughtOptions(editing.agent).length"
                  aria-label="思考强度"
                />
              </M3Field>
            </div>

            <M3Field label="工作区">
              <div class="path-preview mono">
                <template v-if="info && !info.is_git">
                  非 Git 仓库：直接在项目目录执行
                </template>
                <template v-else-if="workspacePreview">{{ workspacePreview }}</template>
                <template v-else>读取中…</template>
              </div>
            </M3Field>

            <template #foot>
              <span v-if="autosaveNote" class="tiny grow">{{ autosaveNote }}</span>
              <M3Button variant="text" icon="close" @click="cancelEdit">取消</M3Button>
              <M3Button variant="filled" icon="save" :disabled="!editingCanSave" @click="saveNew">
                暂存
              </M3Button>
            </template>
          </ModalDialog>
        </Teleport>

        <!-- 状态筛选 -->
        <div class="chips filter-row">
          <M3Chip
            v-for="f in FILTERS"
            :key="f"
            :selected="filter === f"
            :count="countOf(f)"
            @click="filter = f"
          >
            {{ f === "all" ? "全部" : statusOf(f).label }}
          </M3Chip>
        </div>

        <div class="split">
          <!-- 列表 -->
          <div class="list">
            <M3EmptyState
              v-if="!visible.length"
              :title="tasks.length ? '没有该状态的任务' : '还没有任务'"
            />
            <M3ListItem
              v-for="t in visible"
              :key="t.id"
              :selected="selectedId === t.id"
              @click="openTask(t)"
            >
              <template #title>
                <span class="ttl">{{ t.title }}</span>
              </template>
              <template #trailing>
                <M3Pill :tone="statusOf(t.status).cls">{{ statusOf(t.status).label }}</M3Pill>
              </template>
              <template #meta>
                <span class="tmeta">
                  <span>{{ agentName(t.agent) }}</span>
                  <span v-if="taskSectors(t).length" class="mono">· {{ taskSectors(t).map(sectorName).join("、") }}</span>
                  <span v-else-if="t.sector_mode === 'agent'" class="mono">· Agent 决定</span>
                  <span v-if="t.acceptance.length">· 验收 {{ t.acceptance.filter((a) => a.done).length }}/{{ t.acceptance.length }}</span>
                  <span class="grow"></span>
                  <span>{{ ago(t.updated_at) }}</span>
                </span>
              </template>
            </M3ListItem>
          </div>

          <!-- 详情 -->
          <div class="detail-col">
            <M3Card v-if="sel" class="detail" pad="0">
              <div class="detail-fixed">
                <div class="detail-head">
                  <div class="grow">
                    <h3>{{ sel.title }}</h3>
                    <span class="mono tiny">{{ sel.id }}</span>
                  </div>
                  <M3Pill :tone="statusOf(sel.status).cls">{{ statusOf(sel.status).label }}</M3Pill>
                </div>

                <div class="row action-row">
                  <M3Button
                    v-if="sel.status === 'review' && sel.branch"
                    variant="tonal"
                    icon="upload"
                    :loading="committing === sel.id"
                    :disabled="!!committing || !!merging || !!dispatching"
                    @click="commitTask(sel)"
                  >
                    {{ committing === sel.id ? "提交中" : "提交" }}
                  </M3Button>
                  <M3Button
                    v-if="sel.status === 'review' && sel.branch"
                    variant="filled"
                    icon="merge"
                    :loading="merging === sel.id"
                    :disabled="!!merging || !!committing || !!dispatching"
                    @click="mergeTask(sel)"
                  >
                    {{ merging === sel.id ? "合并中" : "合并到主分支" }}
                  </M3Button>
                  <M3Button
                    v-if="!DONE_STATUSES.includes(sel.status)"
                    variant="tonal"
                    icon="task_alt"
                    :loading="completing === sel.id"
                    :disabled="completing === sel.id || !!dispatching"
                    title="系统未识别完成时，手动把任务标记为已完成"
                    @click="markCompleteTask(sel)"
                  >
                    {{ completing === sel.id ? "标记中" : "标记完成" }}
                  </M3Button>
                  <M3Button
                    variant="filled"
                    :icon="primaryIcon(sel)"
                    :loading="dispatching === sel.id"
                    :disabled="!!dispatching || sel.status === 'running' || !(agents.find((a) => a.id === sel.agent)?.ok === true)"
                    :title="agents.find((a) => a.id === sel.agent)?.ok === true ? '' : '先让该 Agent 通过自检'"
                    @click="onPrimary(sel)"
                  >
                    {{ primaryLabel(sel) }}
                  </M3Button>
                  <span class="grow"></span>
                  <M3Button variant="text" size="sm" icon="delete" :disabled="!!dispatching" @click="removeTask(sel)">
                    删除
                  </M3Button>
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

                <M3Card v-if="sel.sector_mode === 'agent'" variant="outlined" class="proposal-box" pad="12px 14px">
                  <div class="row">
                    <span class="flabel grow">Agent 板块建议</span>
                    <M3Pill :tone="sel.sector_approved ? 'ok' : sel.proposal ? 'warn' : 'neutral'">
                      {{ sel.sector_approved ? "已审批" : sel.proposal ? "待审批" : "未评估" }}
                    </M3Pill>
                  </div>
                  <template v-if="sel.proposal">
                    <div class="chips">
                      <M3Pill v-for="sid in sel.proposal.sectors" :key="sid" tone="accent">
                        {{ sectorName(sid) }}
                      </M3Pill>
                      <span v-if="!sel.proposal.sectors.length" class="tiny">整个项目</span>
                    </div>
                    <div v-if="sel.proposal.raw" class="proposal-raw tiny">{{ sel.proposal.raw }}</div>
                  </template>
                  <div v-if="!sel.sector_approved" class="row proposal-actions">
                    <M3Button
                      v-if="!sel.proposal"
                      variant="tonal"
                      size="sm"
                      icon="fact_check"
                      :loading="dispatching === sel.id"
                      :disabled="!!dispatching"
                      @click="propose(sel)"
                    >
                      让 Agent 评估
                    </M3Button>
                    <template v-else>
                      <M3Button
                        variant="filled"
                        size="sm"
                        icon="play_arrow"
                        :loading="dispatching === sel.id"
                        :disabled="!!dispatching"
                        @click="approveAndStart(sel)"
                      >
                        批准并开工
                      </M3Button>
                      <M3Button
                        variant="text"
                        size="sm"
                        icon="undo"
                        :disabled="!!dispatching"
                        @click="propose(sel)"
                      >
                        重新评估
                      </M3Button>
                    </template>
                  </div>
                </M3Card>

                <div class="two model-row">
                  <M3Field class="model-field" label="模型" for-id="d-model">
                    <SelectBox
                      id="d-model"
                      :model-value="sel.model || ''"
                      :options="modelSelectOptions(sel.agent)"
                      :disabled="!!dispatching || sel.status === 'running' || sel.status === 'merged'"
                      aria-label="模型"
                      @update:model-value="setTaskModel(sel, $event)"
                    />
                  </M3Field>
                  <M3Field
                    class="model-field"
                    :label="`思考强度${thoughtInfo(sel.agent)?.name ? ` · ${thoughtInfo(sel.agent).name}` : ''}`"
                    for-id="d-thought"
                  >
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
                  </M3Field>
                </div>

                <M3MetaList :items="selMeta" label-width="72px" />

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
                      <M3Pill :tone="kindCls(e.kind)">{{ kindLabel(e.kind) }}</M3Pill>
                      <span class="live-text">{{ e.text }}</span>
                      <span class="tiny mono">{{ fmtTime(e.ts) }}</span>
                    </div>
                  </div>
                  <p v-else-if="!live.reply && !live.thought" class="quiet">暂无事件</p>
                </div>

                <p v-if="flash" class="flash" style="margin: 0">{{ flash }}</p>

                <!-- 任务结果：最终回复 + 改动文件 -->
                <M3Card variant="outlined" class="result-card">
                  <div class="row">
                    <span class="flabel grow">最终回复</span>
                    <M3Button
                      v-if="sel.last_reply"
                      variant="text"
                      size="sm"
                      icon="content_copy"
                      @click="copyReply(sel)"
                    >
                      复制
                    </M3Button>
                  </div>
                  <pre v-if="sel.last_reply" class="answer big">{{ sel.last_reply }}</pre>
                  <p v-else class="quiet">
                    {{ sel.status === "running" ? "执行中" : "暂无回复" }}
                  </p>
                  <p v-if="sel.last_error" class="err" style="margin: 0">{{ sel.last_error }}</p>

                  <div class="row result-files-head">
                    <span class="flabel grow">改动文件 · {{ sel.changed_files?.length || 0 }}</span>
                  </div>
                  <div v-if="sel.changed_files?.length" class="file-strip">
                    <span v-for="f in (sel.changed_files || []).slice(0, 6)" :key="f" class="file-chip" :title="f">
                      <span class="msr" aria-hidden="true">description</span>{{ baseName(f) }}
                    </span>
                    <span v-if="sel.changed_files.length > 6" class="file-more">
                      +{{ sel.changed_files.length - 6 }}
                    </span>
                  </div>
                  <p v-else class="quiet">无改动</p>

                  <M3Button variant="text" size="sm" icon="timeline" class="result-link" @click="mode = 'activity'">
                    事件流
                  </M3Button>
                </M3Card>

                <!-- 最近一次派发结果 -->
                <M3Card v-if="dresult" variant="outlined" class="result">
                  <div class="row">
                    <M3Pill :tone="dresult.outcome.stop_reason?.startsWith('EndTurn') ? 'ok' : dresult.outcome.error ? 'bad' : 'warn'">
                      {{ stopLabel(dresult.outcome.stop_reason) }}
                    </M3Pill>
                    <span class="mono tiny sid">{{ dresult.outcome.session_id }}</span>
                    <span class="grow"></span>
                    <span class="tiny">{{ dresult.outcome.perms?.length || 0 }} 次权限请求</span>
                  </div>
                  <p v-if="dresult.outcome.error" class="err" style="margin: 0">{{ dresult.outcome.error }}</p>
                  <pre v-if="dresult.outcome.assistant_text" class="answer">{{ dresult.outcome.assistant_text }}</pre>
                  <p v-else-if="!dresult.outcome.error" class="quiet">无文字回复</p>
                  <div v-if="dresult.outcome.perms?.length" class="verdicts">
                    <div v-for="(p, i) in dresult.outcome.perms" :key="i" class="verdict">
                      <M3Pill :tone="p.decision === 'allow' ? 'ok' : 'bad'">
                        {{ p.decision === "allow" ? "已允许" : "已拒绝" }}
                      </M3Pill>
                      <span class="vtext">
                        {{ p.tool || p.kind }}
                        <span class="muted">{{ p.title || p.command || "" }}</span>
                      </span>
                      <span class="tiny vreason">{{ p.reason }}</span>
                    </div>
                  </div>
                  <M3Button variant="text" size="sm" icon="timeline" class="result-link" @click="mode = 'activity'">
                    事件流
                  </M3Button>
                </M3Card>
              </div>
            </M3Card>

            <M3EmptyState v-else title="还没有任务" />
          </div>
        </div>
      </template>
    </template>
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
}

.proposal-actions {
  flex-wrap: wrap;
  gap: 8px;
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
  flex: 1;
  font-size: 12px;
  min-width: 0;
  white-space: nowrap;
  overflow: hidden;
}

.detail {
  display: flex;
  flex-direction: column;
  gap: 0;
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

.dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--primary);
  flex: none;
}

.result-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.result-files-head {
  margin-top: 2px;
}

.result-link {
  align-self: flex-start;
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

.acc-check {
  font-size: 14px;
}

.model-field {
  margin: 12px 0;
}
</style>
