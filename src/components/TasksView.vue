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
import M3IconButton from "./m3/M3IconButton.vue";
import M3LoadingOverlay from "./m3/M3LoadingOverlay.vue";
import { summarize, kindLabel, kindCls, textOf, toolCallId, fmtTime } from "../eventFormat.js";
import { buildSectorBlocks } from "../sectorLayout.js";
import { showError, showSnackbar } from "../composables/useSnackbar.js";
import { useNow, ago, fullTime, syncNow } from "../composables/useClock.js";
import { entryOf, scanProject, syncTasks, writeTasks } from "../composables/useProjectScan.js";
import { useProjectMemory } from "../composables/useProjectMemory.js";

const proj = inject("project");
const go = inject("go", () => {});
const perm = inject("perm", null);

/* 项目记忆：上次的 Agent / 模型 / 思考强度 / 板块 / 权限超时，新建任务时直接回填 */
const { memory, loaded: memoryLoaded, load: loadMemory, save: saveMemory, agentPref } =
  useProjectMemory(() => proj.root);

useNow();

const mode = ref("tasks");
const agents = ref([]);
const info = ref(null);
const tasks = ref([]);
const filter = ref("all");
const selectedId = ref(null);
const detailTab = ref("overview");
const DETAIL_TABS = [
  { value: "overview", label: "概览", icon: "info" },
  { value: "work", label: "工作", icon: "account_tree" },
  { value: "reply", label: "回复", icon: "chat_bubble" },
];
const editing = ref(null);
/* 以下均为按任务 id 记录的映射：多个任务可同时派发 / 合并 / 提交，互不阻塞 */
const dispatching = ref({});
const merging = ref({});
const committing = ref({});
const completing = ref({});
const dresults = ref({});
const busy = ref(false); // 只有第一次加载（没有缓存）才盖全屏遮罩
const refreshing = ref(false); // 手动刷新：按钮转圈
const agentModels = ref({});
const modelLoading = ref({});
const paths = ref(null);
const autosaveNote = ref("");

function setFlag(mapRef, id, on) {
  const next = { ...mapRef.value };
  if (on) next[id] = true;
  else delete next[id];
  mapRef.value = next;
}
function isDispatching(id) {
  return !!dispatching.value[id];
}
function isMerging(id) {
  return !!merging.value[id];
}
function isCommitting(id) {
  return !!committing.value[id];
}
function isCompleting(id) {
  return !!completing.value[id];
}
function taskBusy(id) {
  return !!(
    dispatching.value[id] ||
    merging.value[id] ||
    committing.value[id] ||
    completing.value[id]
  );
}
function setResult(id, res) {
  if (res) dresults.value = { ...dresults.value, [id]: res };
  else {
    const next = { ...dresults.value };
    delete next[id];
    dresults.value = next;
  }
}
function resultOf(id) {
  return dresults.value[id] || null;
}

/* 草稿还没派发过，没有「完成」可言；执行中 / 已合并 / 已完成也不需要手动兜底 */
function canMarkComplete(status) {
  return !["draft", "merged", "completed", "running"].includes(status);
}
function canEditTask(t) {
  return !!t && t.status !== "running" && !taskBusy(t.id);
}

/* ---- 派发过程中的实时状态（后端每条事件都会推 task-event；按任务 id 并存） ---- */
const lives = ref({});
const now = ref(Date.now());
let unlisten = null;
let timer = null;

function resetLive(taskId) {
  lives.value = {
    ...lives.value,
    [taskId]: { taskId, startedAt: Date.now(), events: [], reply: "", thought: "", last: "" },
  };
}

function pushLive(ev) {
  if (!ev || !ev.taskId) return;
  const l = lives.value[ev.taskId];
  if (!l) return;
  if (ev.kind === "agent_message") {
    lives.value = { ...lives.value, [ev.taskId]: { ...l, reply: l.reply + textOf(ev.payload), last: "agent_message" } };
    return;
  }
  if (ev.kind === "agent_thought") {
    lives.value = { ...lives.value, [ev.taskId]: { ...l, thought: l.thought + textOf(ev.payload), last: "agent_thought" } };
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
  lives.value = { ...lives.value, [ev.taskId]: { ...l, events: list.slice(-40), last: ev.kind } };
}

function liveStatusText(taskId, l) {
  if (!l) return "执行中";
  if (perm?.value && perm.value.taskId && perm.value.taskId === taskId) {
    return "等待权限确认";
  }
  switch (l.last) {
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
}

function liveElapsedOf(l) {
  if (!l?.startedAt) return "00:00";
  const s = Math.max(0, Math.floor((now.value - l.startedAt) / 1000));
  return `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
}

const selLive = computed(() => (sel.value ? lives.value[sel.value.id] || null : null));
const selLiveStatus = computed(() => (sel.value && selLive.value ? liveStatusText(sel.value.id, selLive.value) : ""));
const selLiveElapsed = computed(() => liveElapsedOf(selLive.value));
const selResult = computed(() => (sel.value ? resultOf(sel.value.id) : null));

const STATUS = {
  draft: { label: "草稿", cls: "neutral", icon: "draft" },
  awaiting_approval: { label: "待审批", cls: "warn", icon: "pending_actions" },
  running: { label: "执行中", cls: "accent", icon: "progress_activity" },
  review: { label: "待审查", cls: "warn", icon: "rate_review" },
  merged: { label: "已合并", cls: "ok", icon: "merge" },
  completed: { label: "已完成", cls: "ok", icon: "task_alt" },
  terminated: { label: "已终止", cls: "neutral", icon: "block" },
  failed: { label: "失败", cls: "bad", icon: "error" },
};
const FILTERS = ["all", "draft", "awaiting_approval", "running", "review", "merged", "completed", "terminated", "failed"];
const DONE_STATUSES = ["merged", "completed"];
const CATEGORIES = ["修复", "新增", "删除", "优化", "重构", "文档"];
const CATEGORY_ICONS = {
  修复: "build",
  新增: "add",
  删除: "delete",
  优化: "speed",
  重构: "autorenew",
  文档: "description",
};
function filterIcon(f) {
  return f === "all" ? "apps" : statusOf(f).icon;
}

const sectorBlocks = computed(() => buildSectorBlocks(info.value?.sectors || []));

function sectorWidth(s) {
  return Math.round(128 + Math.min(56, Math.sqrt(s.files || 0) * 7)) + "px";
}

function isSectorOn(id) {
  return (editing.value?.sectors || []).includes(id);
}

function statusOf(s) {
  return STATUS[s] || { label: s || "未知", cls: "neutral", icon: "help" };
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
  rememberChoices();
}

function countOf(f) {
  return f === "all" ? tasks.value.length : tasks.value.filter((t) => t.status === f).length;
}

const visible = computed(() =>
  filter.value === "all" ? tasks.value : tasks.value.filter((t) => t.status === filter.value)
);

const sel = computed(() => tasks.value.find((t) => t.id === selectedId.value) || null);

const selAgentMeta = computed(() => {
  const t = sel.value;
  if (!t) return [];
  const rows = [{ k: "Agent", v: agentName(t.agent) }];
  if (t.session_id) rows.push({ k: "Session", v: t.session_id, mono: true });
  if (t.note) rows.push({ k: "备注", v: t.note });
  rows.push({ k: "更新", v: ago(t.updated_at), title: fullTime(t.updated_at) });
  return rows;
});

const selWorkMeta = computed(() => {
  const t = sel.value;
  if (!t) return [];
  const rows = [];
  if (t.branch) rows.push({ k: "分支", v: t.branch, mono: true });
  if (t.worktree) rows.push({ k: "Worktree", v: t.worktree, mono: true });
  if (t.created_at) rows.push({ k: "创建", v: ago(t.created_at), title: fullTime(t.created_at) });
  rows.push({ k: "更新", v: ago(t.updated_at), title: fullTime(t.updated_at) });
  return rows;
});

const editingCanSave = computed(
  () =>
    editing.value &&
    editing.value.title.trim().length > 0 &&
    editing.value.goal.trim().length > 0 &&
    editing.value.agent
);

function stopLabel(s) {
  if (!s) return "结束";
  if (s.startsWith("EndTurn")) return "已完成";
  if (s.startsWith("Cancelled")) return "已取消";
  if (s.startsWith("MaxTokens")) return "超出 Token";
  return s;
}

function stopMeta(outcome) {
  const label = stopLabel(outcome.stop_reason);
  if (outcome.stop_reason?.startsWith("EndTurn")) return { cls: "ok", icon: "task_alt", label };
  if (outcome.error) return { cls: "bad", icon: "error", label };
  if (outcome.stop_reason?.startsWith("Cancelled")) return { cls: "warn", icon: "cancel", label };
  if (outcome.stop_reason?.startsWith("MaxTokens")) return { cls: "warn", icon: "data_usage", label };
  return { cls: "warn", icon: "flag", label };
}

function sectorApprovalMeta(t) {
  if (t.sector_approved) return { cls: "ok", icon: "check_circle", label: "已审批" };
  if (t.proposal) return { cls: "warn", icon: "pending_actions", label: "待审批" };
  return { cls: "neutral", icon: "radio_button_unchecked", label: "未评估" };
}

function decisionMeta(decision) {
  return decision === "allow"
    ? { cls: "ok", icon: "check_circle", label: "已允许" }
    : { cls: "bad", icon: "block", label: "已拒绝" };
}

/* 扫描结果落到页面：后台静默扫描回来后直接替换，不打断当前操作 */
function applySnap(snap) {
  if (!snap) return;
  if (snap.info) info.value = snap.info;
  if (snap.tasks) tasks.value = snap.tasks;
  syncNow();
}

/* 本地改动任务后同步进缓存，避免下一次静默刷新把新状态盖回去 */
function setTasks(list) {
  tasks.value = list;
  writeTasks(proj.root, list);
}

/* 只重扫仓库（板块 / 分支 / 脏文件），失败不影响已有页面 */
async function rescan() {
  try {
    applySnap(await scanProject(proj.root));
  } catch (_) {}
}

async function loadProject(r, { manual = false } = {}) {
  if (!r) {
    info.value = null;
    tasks.value = [];
    return;
  }
  const cached = entryOf(r);
  if (cached) applySnap(cached); // 以前扫过：先铺页面，再静默重扫
  if (manual) refreshing.value = true;
  else if (!info.value) busy.value = true;
  try {
    applySnap(await scanProject(r));
    if (!tasks.value.some((t) => t.id === selectedId.value)) {
      selectedId.value = tasks.value.length ? tasks.value[0].id : null;
    }
  } catch (e) {
    showError(e);
  } finally {
    busy.value = false;
    refreshing.value = false;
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
  rememberAgentPref(t.agent, { thought_level: value || null, thought_config_id: value ? cfg : null });
}

function defaultHint(id) {
  const a = agents.value.find((x) => x.id === id);
  return a?.model ? `（${a.model}）` : "";
}

/* ---- 项目记忆：把选择记下来，下次新建任务直接回填 ---- */
function rememberAgentPref(agentId, patch) {
  if (!agentId) return;
  const agents = { ...(memory.value.agents || {}) };
  agents[agentId] = { ...(agents[agentId] || {}), ...patch };
  saveMemory({ agents, default_agent: agentId });
}

/* 新建 / 编辑弹窗里的选择：Agent、模型、思考强度、板块决定方式与板块 */
function rememberChoices() {
  const e = editing.value;
  if (!e || !e.agent) return;
  const agents = { ...(memory.value.agents || {}) };
  agents[e.agent] = {
    model: e.model || null,
    thought_config_id: e.thoughtLevel ? thoughtInfo(e.agent)?.id || e.thoughtConfigId || null : null,
    thought_level: e.thoughtLevel || null,
  };
  saveMemory({
    default_agent: e.agent,
    agents,
    sector_mode: e.sectorMode || "fixed",
    sectors: e.sectorMode === "fixed" ? [...(e.sectors || [])] : [],
  });
}

/* 实际派发时用的选择也记下来 */
function rememberTask(t) {
  if (!t) return;
  saveMemory({
    default_agent: t.agent || "",
    sector_mode: t.sector_mode || "fixed",
    sectors: taskSectors(t),
  });
}

function pickAgent(a) {
  if (!(a.exists && a.ok === true)) return;
  editing.value.agent = a.id;
  const pref = agentPref(a.id);
  editing.value.model = pref.model || "";
  editing.value.thoughtLevel = pref.thought_level || "";
  ensureModels(a.id);
  rememberChoices();
}

function setTaskModel(t, value) {
  saveTask({ ...t, model: value || null });
  rememberAgentPref(t.agent, { model: value || null });
}

function setSectorMode(mode) {
  if (!editing.value) return;
  editing.value.sectorMode = mode;
  rememberChoices();
}

function setEditModel(value) {
  if (!editing.value) return;
  editing.value.model = value;
  rememberChoices();
}

function setEditThought(value) {
  if (!editing.value) return;
  editing.value.thoughtLevel = value;
  rememberChoices();
}

async function startNew() {
  if (editing.value) return;
  /* 记忆还没读回来（刚切项目 / 刚启动）就等一下，保证回填的是这个项目的选择 */
  if (proj.root && !memoryLoaded.value) await loadMemory(proj.root);
  autosaveNote.value = "";
  const usable = agents.value.filter((a) => a.exists && a.ok === true);
  const remembered = usable.find((a) => a.id === memory.value.default_agent);
  const agent = (remembered || usable[0])?.id || "";
  const pref = agentPref(agent);
  /* 记住的板块可能已经不在项目里，只回填还存在的 */
  const known = new Set((info.value?.sectors || []).map((s) => s.id));
  const sectors = (memory.value.sectors || []).filter((id) => known.has(id));
  editing.value = {
    _mode: "new",
    id: "",
    title: "",
    customCategory: false,
    goal: "",
    acceptanceText: "",
    agent,
    model: pref.model || "",
    thoughtLevel: pref.thought_level || "",
    sectorMode: memory.value.sector_mode === "agent" ? "agent" : "fixed",
    sectors,
    refs: [],
  };
  ensureModels(editing.value.agent);
  loadPaths();
}

/* ---- 编辑已有任务（可修改说明/验收/引用任务等） ---- */
function startEdit(t) {
  if (!t || !canEditTask(t)) return;
  setResult(t.id, null);
  autosaveNote.value = "";
  editing.value = {
    _mode: "edit",
    _base: { ...t },
    id: t.id,
    title: t.title || "",
    customCategory: !CATEGORIES.includes(t.title || ""),
    goal: t.goal || "",
    acceptanceText: (t.acceptance || []).map((a) => a.text).join("\n"),
    agent: t.agent || "",
    model: t.model || "",
    thoughtLevel: t.thought_level || "",
    thoughtConfigId: t.thought_config_id || null,
    sectorMode: t.sector_mode || "fixed",
    sectors: taskSectors(t),
    refs: [...(t.refs || [])],
  };
  ensureModels(t.agent);
  loadPaths();
}

/* ---- 任务引用 ---- */
const refCandidates = computed(() =>
  tasks.value.filter((t) => t.id !== editing.value?.id)
);
function toggleRef(id) {
  if (!editing.value) return;
  const cur = editing.value.refs || [];
  editing.value.refs = cur.includes(id) ? cur.filter((x) => x !== id) : [...cur, id];
}
function quickPatchTask(id, patch) {
  setTasks(tasks.value.map((t) => (t.id === id ? { ...t, ...patch } : t)));
}
function taskById(id) {
  return tasks.value.find((t) => t.id === id) || null;
}
const selRefs = computed(() =>
  (sel.value?.refs || []).map((id) => taskById(id) || { id, title: "已删除任务", status: "" })
);
const selReferencedBy = computed(() =>
  sel.value ? tasks.value.filter((t) => (t.refs || []).includes(sel.value.id)) : []
);

/* 引用任务展示正文内容：最多 8 个字，不足补全角空白占位对齐 */
function refLabel(t) {
  const raw = String(t?.goal || t?.title || "").replace(/\s+/g, " ").trim();
  const chars = Array.from(raw).slice(0, 8);
  return chars.join("") + "\u3000".repeat(Math.max(0, 8 - chars.length));
}

/* ---- 任务内的知识候选：确认后写入知识库（规范 / 共识），或忽略 ---- */
const confirmingKb = ref({});
async function confirmCandidate(t, kind) {
  if (!t || confirmingKb.value[t.id]) return;
  confirmingKb.value = { ...confirmingKb.value, [t.id]: true };
  try {
    const updated = await invoke("task_knowledge_confirm", { root: proj.root, id: t.id, kind });
    setTasks(tasks.value.map((x) => (x.id === updated.id ? updated : x)));
    showSnackbar(`已写入知识库（${kind === "consensus" ? "共识" : "规范"}）`);
  } catch (e) {
    showError(e);
  } finally {
    const next = { ...confirmingKb.value };
    delete next[t.id];
    confirmingKb.value = next;
  }
}
async function dismissCandidate(t) {
  if (!t) return;
  try {
    const updated = await invoke("task_knowledge_dismiss", { root: proj.root, id: t.id });
    setTasks(tasks.value.map((x) => (x.id === updated.id ? updated : x)));
  } catch (e) {
    showError(e);
  }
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

function parseAcceptance(text, prev = []) {
  const prevMap = new Map((prev || []).map((a) => [a.text, !!a.done]));
  return text
    .split("\n")
    .map((x) => x.trim())
    .filter(Boolean)
    .map((t) => ({ text: t, done: prevMap.get(t) ?? false }));
}

function draftTask(e) {
  const title = e.title.trim();
  const isEdit = e._mode === "edit" && e._base;
  const base = isEdit ? { ...e._base } : {};
  return {
    ...base,
    id: e.id || "",
    title: title || "未命名任务",
    goal: e.goal.trim(),
    acceptance: parseAcceptance(e.acceptanceText, base.acceptance || []),
    agent: e.agent || "",
    model: e.model || null,
    thought_config_id: e.thoughtLevel
      ? thoughtInfo(e.agent)?.id || e.thoughtConfigId || null
      : null,
    thought_level: e.thoughtLevel || null,
    sector_mode: e.sectorMode || "fixed",
    sectors: e.sectorMode === "fixed" ? [...(e.sectors || [])] : [],
    sector: e.sectorMode === "fixed" ? e.sectors?.[0] || null : null,
    refs: [...(e.refs || [])],
    status: base.status || "draft",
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
  if (proj.root === root) setTasks(list);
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
          if (!e || e._mode === "edit" || !hasDraftContent(e) || !proj.root) break;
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
  if (!editing.value || editing.value._mode === "edit") return;
  autosaveNote.value = "";
  autosaveTimer = setTimeout(() => {
    autosaveTimer = null;
    if (editing.value && editing.value._mode !== "edit" && hasDraftContent(editing.value)) {
      requestDraftSave();
    }
  }, 600);
}

async function cancelEdit() {
  clearTimeout(autosaveTimer);
  autosaveTimer = null;
  if (editing.value && editing.value._mode !== "edit" && hasDraftContent(editing.value)) {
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
  rememberChoices();
  if (e._mode === "edit") {
    try {
      const task = draftTask(e);
      const list = await invoke("task_upsert", { root: proj.root, task });
      if (proj.root) setTasks(list);
      editing.value = null;
      autosaveNote.value = "";
      selectedId.value = task.id;
      showSnackbar("已保存修改");
    } catch (err) {
      showError(err);
    }
    return;
  }
  const ok = await requestDraftSave();
  if (!ok || editing.value !== e) return;
  editing.value = null;
  autosaveNote.value = "";
  if (e.id) selectedId.value = e.id;
  else if (tasks.value.length) selectedId.value = tasks.value[0].id;
}

async function saveTask(t) {
  try {
    setTasks(await invoke("task_upsert", { root: proj.root, task: t }));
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
  if (!t || taskBusy(t.id)) return;
  if (!confirm(`删除任务「${t.title}」？`)) return;
  try {
    setTasks(await invoke("task_delete", { root: proj.root, id: t.id }));
    if (selectedId.value === t.id) {
      selectedId.value = tasks.value.length ? tasks.value[0].id : null;
    }
    setResult(t.id, null);
  } catch (e) {
    showError(e);
  }
}

async function propose(t) {
  if (isDispatching(t.id)) return;
  setResult(t.id, null);
  setFlag(dispatching, t.id, true);
  selectedId.value = t.id;
  try {
    await invoke("task_propose", { root: proj.root, id: t.id });
    setTasks(await syncTasks(proj.root));
    showSnackbar("已生成板块建议，请在右侧确认");
  } catch (e) {
    showError(e);
    try {
      setTasks(await syncTasks(proj.root));
    } catch (_) {}
  } finally {
    setFlag(dispatching, t.id, false);
  }
}

async function approveAndStart(t) {
  if (isDispatching(t.id)) return;
  setResult(t.id, null);
  selectedId.value = t.id;
  resetLive(t.id);
  setFlag(dispatching, t.id, true);
  try {
    const updated = await invoke("task_approve", { root: proj.root, id: t.id, sectors: null });
    setTasks(await syncTasks(proj.root));
    selectedId.value = t.id;
    await dispatch(updated, true);
  } catch (e) {
    setFlag(dispatching, t.id, false);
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
  if (isDispatching(t.id)) {
    if (((t.sector_mode || "fixed") === "agent" && !t.sector_approved) || t.status === "awaiting_approval") {
      return t.proposal ? "启动中" : "评估中";
    }
    return "执行中";
  }
  if ((t.sector_mode || "fixed") === "agent" && !t.sector_approved) {
    return t.proposal ? "批准开工" : "Agent 评估";
  }
  if (t.status === "awaiting_approval" && !t.sector_approved) return "批准开工";
  return t.status === "draft" ? "派发" : "重新派发";
}

function primaryIcon(t) {
  if ((t.sector_mode || "fixed") === "agent" && !t.sector_approved && !t.proposal) {
    return "psychology";
  }
  return "play_arrow";
}

async function dispatch(t, approved = false) {
  if (!approved && isDispatching(t.id)) return;
  if (!approved && (t.sector_mode || "fixed") === "agent" && !t.sector_approved) {
    await propose(t);
    return;
  }
  setResult(t.id, null);
  setFlag(dispatching, t.id, true);
  quickPatchTask(t.id, { status: "running" });
  selectedId.value = t.id;
  resetLive(t.id);
  rememberTask(t);
  /* 权限确认超时跟着项目记忆走；没记住就交给后端用默认值 */
  const askTimeout = memory.value.ask_timeout_secs || null;
  try {
    const res = await invoke("task_dispatch", { root: proj.root, id: t.id, askTimeout });
    setResult(t.id, res);
    setTasks(await syncTasks(proj.root));
    await rescan();
  } catch (e) {
    showError(e);
  } finally {
    setFlag(dispatching, t.id, false);
    try {
      setTasks(await syncTasks(proj.root));
    } catch (_) {}
  }
}

async function mergeTask(t) {
  if (!t || isMerging(t.id) || taskBusy(t.id)) return;
  setFlag(merging, t.id, true);
  try {
    const res = await invoke("task_merge", { root: proj.root, id: t.id });
    showSnackbar(res.merge.message);
    setTasks(await syncTasks(proj.root));
    await rescan();
  } catch (e) {
    showError(e);
  } finally {
    setFlag(merging, t.id, false);
  }
}

/* ---- 提交：把 Agent 改动落到任务分支，并提交 .project-os 状态文件 ---- */
async function commitTask(t) {
  if (!t || isCommitting(t.id) || taskBusy(t.id)) return;
  setFlag(committing, t.id, true);
  try {
    const res = await invoke("task_commit", { root: proj.root, id: t.id });
    showSnackbar(res.note || "已提交");
    setTasks(await syncTasks(proj.root));
  } catch (e) {
    showError(e);
  } finally {
    setFlag(committing, t.id, false);
  }
}

/* ---- 标记完成：系统未识别到完成时的手动兜底（引用的旧任务由后端一并完成） ---- */
async function markCompleteTask(t) {
  if (!t || !canMarkComplete(t.status) || isCompleting(t.id)) return;
  if (isDispatching(t.id) || isMerging(t.id) || isCommitting(t.id)) return;
  setFlag(completing, t.id, true);
  try {
    const res = await invoke("task_mark_complete", { root: proj.root, id: t.id });
    showSnackbar(`「${res.title || t.title}」已标记完成`);
    setTasks(await syncTasks(proj.root));
    await rescan();
  } catch (e) {
    showError(e);
  } finally {
    setFlag(completing, t.id, false);
  }
}

function openTask(t) {
  const real = taskById(t?.id);
  if (!real) return;
  selectedId.value = real.id;
  setResult(real.id, null);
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

watch(selectedId, () => {
  detailTab.value = "overview";
});

watch(
  () => proj.root,
  (r) => {
    dresults.value = {};
    lives.value = {};
    dispatching.value = {};
    merging.value = {};
    committing.value = {};
    completing.value = {};
    const cached = entryOf(r);
    if (cached) applySnap(cached);
    else {
      info.value = null;
      tasks.value = [];
    }
    loadProject(r);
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
          editing.value.refs || [],
        ])
      : "",
  () => {
    if (editing.value && editing.value._mode !== "edit") scheduleAutosave();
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
  if (editing.value && editing.value._mode !== "edit" && hasDraftContent(editing.value)) {
    void requestDraftSave();
  }
  if (unlisten) unlisten();
  if (timer) clearInterval(timer);
});
</script>

<template>
  <div class="page tasks-page" :class="{ 'fixed-layout': mode === 'tasks' && !!proj.root }">
    <M3LoadingOverlay v-if="mode === 'tasks'" :show="busy" label="正在加载任务…" />
    <M3PageHeader title="任务">
      <template #actions>
        <template v-if="mode === 'tasks'">
          <M3Button
            variant="tonal"
            icon="refresh"
            :loading="refreshing"
            :disabled="refreshing || !proj.root"
            @click="loadProject(proj.root, { manual: true })"
          >
            {{ refreshing ? "刷新中" : "刷新" }}
          </M3Button>
          <M3Button variant="filled" icon="add" :disabled="!proj.root || !!editing" @click="startNew">
            新建
          </M3Button>
        </template>
        <M3Segmented
          v-model="mode"
          :options="[
            { value: 'tasks', label: '任务', icon: 'checklist' },
            { value: 'activity', label: '活动', icon: 'timeline' },
          ]"
          aria-label="任务视图"
        />
      </template>
    </M3PageHeader>

    <ActivityView v-if="mode === 'activity'" embedded />

    <template v-else>
      <M3EmptyState v-if="!proj.root" icon="folder_open" title="还没有项目" sub="先在项目选择器里选择一个本机文件夹" fill>
        <M3Button variant="filled" icon="map" @click="go('map')">去地图</M3Button>
      </M3EmptyState>

      <template v-else>
        <!-- 新建 / 编辑任务弹窗：左列配置，右列说明 -->
        <Teleport to="body">
          <Transition name="modal">
          <ModalDialog
            v-if="editing"
            :title="editing._mode === 'edit' ? '编辑任务' : '新建任务'"
            :width="980"
            :aria-label="editing._mode === 'edit' ? '编辑任务' : '新建任务'"
            @close="cancelEdit"
          >
            <div class="edit-cols">
              <div class="edit-col">
                <div class="edit-sec">
                  <div class="flabel">分类</div>
                  <div class="chips">
                    <M3Chip
                      v-for="c in CATEGORIES"
                      :key="c"
                      :selected="!editing.customCategory && editing.title === c"
                      :icon="CATEGORY_ICONS[c]"
                      @click="pickCategory(c)"
                    >
                      {{ c }}
                    </M3Chip>
                    <M3Chip :selected="editing.customCategory" icon="edit_note" @click="pickCustomCategory">自定义</M3Chip>
                  </div>
                  <input
                    v-if="editing.customCategory"
                    v-model="editing.title"
                    class="input"
                    placeholder="例如：性能优化"
                    aria-label="自定义分类"
                  />
                </div>

                <div class="edit-sec">
                  <div class="flabel">Agent 配置</div>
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
                  <div class="two">
                    <M3Field label="模型" for-id="t-model">
                      <SelectBox
                        id="t-model"
                        :model-value="editing.model"
                        :options="modelSelectOptions(editing.agent)"
                        aria-label="模型"
                        @update:model-value="setEditModel($event)"
                      />
                    </M3Field>
                    <M3Field
                      :label="`思考强度${thoughtInfo(editing.agent)?.name ? ` · ${thoughtInfo(editing.agent).name}` : ''}`"
                      for-id="t-thought"
                    >
                      <SelectBox
                        id="t-thought"
                        :model-value="editing.thoughtLevel"
                        :options="thoughtSelectOptions(editing.agent)"
                        :disabled="!thoughtOptions(editing.agent).length"
                        aria-label="思考强度"
                        @update:model-value="setEditThought($event)"
                      />
                    </M3Field>
                  </div>
                </div>

                <div class="edit-sec">
                  <div class="flabel">板块</div>
                  <M3Field label="板块决定方式">
                    <div class="chips">
                      <M3Chip
                        :selected="editing.sectorMode === 'fixed'"
                        icon="view_module"
                        @click="setSectorMode('fixed')"
                      >
                        指定板块
                      </M3Chip>
                      <M3Chip
                        :selected="editing.sectorMode === 'agent'"
                        icon="smart_toy"
                        @click="setSectorMode('agent')"
                      >
                        Agent 决定
                      </M3Chip>
                    </div>
                  </M3Field>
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
                                  <span v-if="isSectorOn(k.s.id)" class="msr-fill sector-sec-check" aria-hidden="true">check</span>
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
                                <span v-if="isSectorOn(k.s.id)" class="msr-fill sector-sec-check" aria-hidden="true">check</span>
                                <span class="sector-sec-name">{{ k.label }}</span>
                              </span>
                              <span class="sector-sec-meta">{{ k.s.files }} 文件</span>
                            </button>
                          </div>
                        </template>
                      </div>
                    </div>
                  </M3Field>
                </div>

                <div class="edit-sec">
                  <div class="flabel">工作区</div>
                  <div class="path-preview mono">
                    <template v-if="info && !info.is_git">
                      非 Git 仓库：直接在项目目录执行
                    </template>
                    <template v-else-if="workspacePreview">{{ workspacePreview }}</template>
                    <template v-else>读取中…</template>
                  </div>
                </div>
              </div>

              <div class="edit-col">
                <M3Field label="任务说明" for-id="t-goal">
                  <textarea id="t-goal" v-model="editing.goal" class="input" rows="8" placeholder="目标与约束"></textarea>
                </M3Field>
                <M3Field label="验收标准" for-id="t-acc">
                  <textarea id="t-acc" v-model="editing.acceptanceText" class="input" rows="5" placeholder="每行一条"></textarea>
                </M3Field>
                <M3Field label="引用之前的任务（本任务完成后一并完成）">
                  <div v-if="refCandidates.length" class="chips ref-chips">
                    <M3Chip
                      v-for="r in refCandidates"
                      :key="r.id"
                      :selected="(editing.refs || []).includes(r.id)"
                      icon="link"
                      :title="`${r.id} · ${statusOf(r.status).label}${r.goal ? ' · ' + r.goal : ''}`"
                      @click="toggleRef(r.id)"
                    >
                      <span class="ref-chip-text">{{ refLabel(r) }}</span>
                      <span class="ref-chip-st">{{ statusOf(r.status).label }}</span>
                    </M3Chip>
                  </div>
                  <p v-else class="quiet">暂无可引用的任务</p>
                </M3Field>
              </div>
            </div>
            <template #foot>
              <span v-if="autosaveNote" class="tiny grow">{{ autosaveNote }}</span>
              <span v-else-if="editing._mode === 'edit'" class="tiny grow"></span>
              <M3Button variant="text" icon="close" @click="cancelEdit">取消</M3Button>
              <M3Button
                variant="filled"
                :icon="editing._mode === 'edit' ? 'send' : 'save'"
                :disabled="!editingCanSave"
                @click="saveNew"
              >
                {{ editing._mode === "edit" ? "派发" : "暂存" }}
              </M3Button>
            </template>
          </ModalDialog>
          </Transition>
        </Teleport>

        <!-- 状态筛选 -->
        <div class="chips filter-row">
          <M3Chip
            v-for="f in FILTERS"
            :key="f"
            :selected="filter === f"
            :icon="filterIcon(f)"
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
              :icon="tasks.length ? 'filter_alt_off' : 'checklist'"
              :title="tasks.length ? '没有该状态的任务' : '还没有任务'"
            />
            <TransitionGroup v-else name="list" tag="div" class="list-inner">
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
                <span class="trail">
                  <M3Pill
                    class="status-pill"
                    :tone="statusOf(t.status).cls"
                    :title="statusOf(t.status).label"
                    :aria-label="statusOf(t.status).label"
                  >
                    <span class="msr" aria-hidden="true">{{ statusOf(t.status).icon }}</span>
                  </M3Pill>
                  <M3IconButton
                    v-if="canMarkComplete(t.status) && !isDispatching(t.id)"
                    icon="task_alt"
                    label="标记完成"
                    size="xs"
                    :loading="isCompleting(t.id)"
                    @click.stop="markCompleteTask(t)"
                  />
                </span>
              </template>
              <template #meta>
                <span class="tmeta">
                  <span>{{ agentName(t.agent) }}</span>
                  <span v-if="taskSectors(t).length" class="mono">· {{ taskSectors(t).map(sectorName).join("、") }}</span>
                  <span v-else-if="t.sector_mode === 'agent'" class="mono">· Agent 决定</span>
                  <span v-if="t.acceptance.length">· 验收 {{ t.acceptance.filter((a) => a.done).length }}/{{ t.acceptance.length }}</span>
                  <span v-if="t.refs?.length">· 引用 {{ t.refs.length }}</span>
                  <span class="grow"></span>
                  <span :title="fullTime(t.updated_at)">{{ ago(t.updated_at) }}</span>
                </span>
              </template>
            </M3ListItem>
            </TransitionGroup>
          </div>

          <!-- 详情 -->
          <div class="detail-col">
            <M3Card v-if="sel" :key="sel.id" class="detail" pad="0">
              <div class="detail-fixed">
                <div class="detail-head">
                  <div class="grow">
                    <h3>{{ sel.title }}</h3>
                    <span class="mono tiny">{{ sel.id }}</span>
                  </div>
                  <M3Pill
                    class="status-pill"
                    :tone="statusOf(sel.status).cls"
                    :title="statusOf(sel.status).label"
                    :aria-label="statusOf(sel.status).label"
                  >
                    <span class="msr" aria-hidden="true">{{ statusOf(sel.status).icon }}</span>
                  </M3Pill>
                </div>

                <div class="row action-row">
                  <M3Button
                    variant="filled"
                    :icon="primaryIcon(sel)"
                    :loading="isDispatching(sel.id)"
                    :disabled="isDispatching(sel.id) || sel.status === 'running' || !(agents.find((a) => a.id === sel.agent)?.ok === true)"
                    :title="agents.find((a) => a.id === sel.agent)?.ok === true ? '' : '先让该 Agent 通过自检'"
                    @click="onPrimary(sel)"
                  >
                    {{ primaryLabel(sel) }}
                  </M3Button>
                  <M3IconButton
                    v-if="sel.status === 'review' && sel.branch"
                    icon="commit"
                    variant="tonal"
                    :label="isCommitting(sel.id) ? '提交中' : '提交'"
                    :loading="isCommitting(sel.id)"
                    :disabled="isCommitting(sel.id) || isMerging(sel.id) || isDispatching(sel.id)"
                    @click="commitTask(sel)"
                  />
                  <M3IconButton
                    v-if="sel.status === 'review' && sel.branch"
                    icon="merge"
                    variant="tonal"
                    :label="isMerging(sel.id) ? '合并中' : '合并到主分支'"
                    :loading="isMerging(sel.id)"
                    :disabled="isMerging(sel.id) || isCommitting(sel.id) || isDispatching(sel.id)"
                    @click="mergeTask(sel)"
                  />
                  <M3IconButton
                    v-if="canMarkComplete(sel.status) && !isDispatching(sel.id)"
                    icon="task_alt"
                    variant="tonal"
                    label="标记完成"
                    :loading="isCompleting(sel.id)"
                    :disabled="isCompleting(sel.id) || isDispatching(sel.id)"
                    @click="markCompleteTask(sel)"
                  />
                  <M3IconButton icon="timeline" variant="tonal" label="查看事件流" @click="mode = 'activity'" />
                  <span class="grow"></span>
                  <M3IconButton
                    icon="edit"
                    label="编辑"
                    :disabled="!canEditTask(sel)"
                    @click="startEdit(sel)"
                  />
                  <M3IconButton
                    icon="delete"
                    label="删除"
                    :disabled="taskBusy(sel.id)"
                    @click="removeTask(sel)"
                  />
                </div>

                <M3Segmented
                  class="detail-tabs"
                  :model-value="detailTab"
                  :options="DETAIL_TABS"
                  aria-label="任务详情分区"
                  @update:model-value="detailTab = $event"
                />
              </div>

              <div class="detail-scroll scroll-y">
                <!-- 概览：提示词 + Agent 信息 -->
                <template v-if="detailTab === 'overview'">
                  <div class="sec">
                    <div class="flabel">提示词</div>
                    <p class="goal">{{ sel.goal }}</p>
                  </div>

                  <div v-if="sel.acceptance.length" class="sec">
                    <div class="flabel">验收标准</div>
                    <button
                      v-for="(a, i) in sel.acceptance"
                      :key="i"
                      class="acc-row"
                      :class="{ done: a.done }"
                      :disabled="taskBusy(sel.id)"
                      @click="toggleAcceptance(sel, i)"
                    >
                      <span class="box" :class="{ on: a.done }" aria-hidden="true">
                        <span v-if="a.done" class="msr-fill acc-check" aria-hidden="true">check</span>
                      </span>
                      <span class="atext">{{ a.text }}</span>
                    </button>
                  </div>

                  <div v-if="selRefs.length" class="sec">
                    <div class="flabel">引用任务（本任务完成后一并完成）</div>
                    <div class="ref-list">
                      <button
                        v-for="r in selRefs"
                        :key="r.id"
                        type="button"
                        class="ref-item"
                        @click="openTask(r)"
                      >
                        <M3Pill
                          class="status-pill"
                          :tone="statusOf(r.status).cls"
                          :title="statusOf(r.status).label"
                          :aria-label="statusOf(r.status).label"
                        >
                          <span class="msr" aria-hidden="true">{{ statusOf(r.status).icon }}</span>
                        </M3Pill>
                        <span class="ref-title" :title="r.goal || r.title">{{ refLabel(r) }}</span>
                        <span class="mono tiny">{{ r.id }}</span>
                      </button>
                    </div>
                  </div>

                  <div v-if="sel.resolved_by || selReferencedBy.length" class="sec">
                    <div class="flabel">关联任务</div>
                    <div class="ref-list">
                      <span v-if="sel.resolved_by" class="rel-note">
                        已由任务 <span class="mono">{{ sel.resolved_by }}</span> 一并完成
                      </span>
                      <button
                        v-for="r in selReferencedBy"
                        :key="r.id"
                        type="button"
                        class="ref-item"
                        @click="openTask(r)"
                      >
                        <M3Pill
                          class="status-pill"
                          :tone="statusOf(r.status).cls"
                          :title="statusOf(r.status).label"
                          :aria-label="statusOf(r.status).label"
                        >
                          <span class="msr" aria-hidden="true">{{ statusOf(r.status).icon }}</span>
                        </M3Pill>
                        <span class="ref-title" :title="r.goal || r.title">{{ refLabel(r) }}</span>
                        <span class="mono tiny">{{ r.id }}</span>
                      </button>
                    </div>
                  </div>

                  <div class="sec">
                    <div class="flabel">Agent 信息</div>
                    <div class="two model-row">
                      <M3Field class="model-field" label="模型" for-id="d-model">
                        <SelectBox
                          id="d-model"
                          :model-value="sel.model || ''"
                          :options="modelSelectOptions(sel.agent)"
                          :disabled="taskBusy(sel.id) || sel.status === 'running' || sel.status === 'merged'"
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
                            taskBusy(sel.id) ||
                            sel.status === 'running' ||
                            sel.status === 'merged' ||
                            !thoughtOptions(sel.agent).length
                          "
                          aria-label="思考强度"
                          @update:model-value="setTaskThought(sel, $event)"
                        />
                      </M3Field>
                    </div>
                    <M3MetaList :items="selAgentMeta" label-width="72px" />
                  </div>
                </template>

                <!-- 工作：涉及板块 + 工作状态 -->
                <template v-else-if="detailTab === 'work'">
                  <div class="sec">
                    <div class="flabel">涉及板块</div>
                    <div class="chips">
                      <M3Pill v-for="sid in taskSectors(sel)" :key="sid" tone="accent">
                        {{ sectorName(sid) }}
                      </M3Pill>
                      <span v-if="!taskSectors(sel).length" class="quiet">
                        {{ sel.sector_mode === "agent" ? "由 Agent 评估决定" : "不限（整个项目）" }}
                      </span>
                    </div>

                    <M3Card v-if="sel.sector_mode === 'agent'" variant="outlined" class="proposal-box" pad="12px 14px">
                      <div class="row">
                        <span class="flabel grow">Agent 板块建议</span>
                        <M3Pill
                          class="status-pill"
                          :tone="sectorApprovalMeta(sel).cls"
                          :title="sectorApprovalMeta(sel).label"
                          :aria-label="sectorApprovalMeta(sel).label"
                        >
                          <span class="msr" aria-hidden="true">{{ sectorApprovalMeta(sel).icon }}</span>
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
                          icon="psychology"
                          :loading="isDispatching(sel.id)"
                          :disabled="isDispatching(sel.id)"
                          @click="propose(sel)"
                        >
                          Agent 评估
                        </M3Button>
                        <template v-else>
                          <M3Button
                            variant="filled"
                            size="sm"
                            icon="play_arrow"
                            :loading="isDispatching(sel.id)"
                            :disabled="isDispatching(sel.id)"
                            @click="approveAndStart(sel)"
                          >
                            批准开工
                          </M3Button>
                          <M3Button
                            variant="text"
                            size="sm"
                            icon="autorenew"
                            :disabled="isDispatching(sel.id)"
                            @click="propose(sel)"
                          >
                            重新评估
                          </M3Button>
                        </template>
                      </div>
                    </M3Card>
                  </div>

                  <div class="sec">
                    <div class="flabel">工作状态</div>
                    <div class="row status-row">
                      <M3Pill
                        class="status-pill"
                        :tone="statusOf(sel.status).cls"
                        :title="statusOf(sel.status).label"
                        :aria-label="statusOf(sel.status).label"
                      >
                        <span class="msr" aria-hidden="true">{{ statusOf(sel.status).icon }}</span>
                      </M3Pill>
                      <span class="tiny">{{ sel.status === "running" ? "Agent 正在执行" : sel.updated_at ? `最后更新 ${ago(sel.updated_at)}` : "" }}</span>
                    </div>
                    <M3MetaList :items="selWorkMeta" label-width="72px" />

                    <Transition name="expand">
                    <div v-if="isDispatching(sel.id) && selLive" class="live">
                      <div class="row live-head">
                        <span class="dot pulse" aria-hidden="true"></span>
                        <span class="grow">{{ selLiveStatus }}</span>
                        <span class="tiny">{{ agentName(sel.agent) }}</span>
                        <span class="mono tiny">{{ selLiveElapsed }}</span>
                      </div>
                      <div v-if="selLive.thought" class="live-thought">{{ selLive.thought }}</div>
                      <div v-if="selLive.reply" class="live-reply">{{ selLive.reply }}</div>
                      <div v-if="selLive.events.length" class="live-list">
                        <div v-for="(e, i) in selLive.events" :key="i" class="live-row">
                          <M3Pill :tone="kindCls(e.kind)">{{ kindLabel(e.kind) }}</M3Pill>
                          <span class="live-text">{{ e.text }}</span>
                          <span class="tiny mono">{{ fmtTime(e.ts) }}</span>
                        </div>
                      </div>
                      <p v-else-if="!selLive.reply && !selLive.thought" class="quiet">暂无事件</p>
                    </div>
                    </Transition>
                  </div>
                </template>

                <!-- 回复：最终回复 -->
                <template v-else>
                  <M3Card variant="outlined" class="result-card">
                    <div class="row">
                      <span class="flabel grow">最终回复</span>
                      <M3IconButton
                        v-if="sel.last_reply"
                        icon="content_copy"
                        size="xs"
                        label="复制"
                        @click="copyReply(sel)"
                      />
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
                  </M3Card>

                  <!-- 最近一次派发结果 -->
                  <M3Card v-if="selResult" variant="outlined" class="result">
                    <div class="row">
                      <M3Pill
                        class="status-pill"
                        :tone="stopMeta(selResult.outcome).cls"
                        :title="stopMeta(selResult.outcome).label"
                        :aria-label="stopMeta(selResult.outcome).label"
                      >
                        <span class="msr" aria-hidden="true">{{ stopMeta(selResult.outcome).icon }}</span>
                      </M3Pill>
                      <span class="mono tiny sid">{{ selResult.outcome.session_id }}</span>
                      <span class="grow"></span>
                      <span class="tiny">{{ selResult.outcome.perms?.length || 0 }} 次权限请求</span>
                    </div>
                    <p v-if="selResult.outcome.error" class="err" style="margin: 0">{{ selResult.outcome.error }}</p>
                    <pre v-if="selResult.outcome.assistant_text" class="answer">{{ selResult.outcome.assistant_text }}</pre>
                    <p v-else-if="!selResult.outcome.error" class="quiet">无文字回复</p>
                    <div v-if="selResult.outcome.perms?.length" class="verdicts">
                      <div v-for="(p, i) in selResult.outcome.perms" :key="i" class="verdict">
                        <M3Pill
                          class="status-pill"
                          :tone="decisionMeta(p.decision).cls"
                          :title="decisionMeta(p.decision).label"
                          :aria-label="decisionMeta(p.decision).label"
                        >
                          <span class="msr" aria-hidden="true">{{ decisionMeta(p.decision).icon }}</span>
                        </M3Pill>
                        <span class="vtext">
                          {{ p.tool || p.kind }}
                          <span class="muted">{{ p.title || p.command || "" }}</span>
                        </span>
                        <span class="tiny vreason">{{ p.reason }}</span>
                      </div>
                    </div>
                  </M3Card>

                  <!-- 知识候选：任务完成后的通知与判断留在任务内，确认后才写入知识库 -->
                  <M3Card v-if="sel.knowledge_candidate" variant="outlined" class="kb-cand" pad="12px 14px">
                    <div class="row">
                      <span class="msr kb-cand-ico" aria-hidden="true">library_books</span>
                      <span class="flabel grow">知识候选</span>
                      <M3Pill class="status-pill" tone="warn" title="待确认" aria-label="待确认">
                        <span class="msr" aria-hidden="true">pending_actions</span>
                      </M3Pill>
                    </div>
                    <p class="kb-cand-text">{{ sel.knowledge_candidate.text }}</p>
                    <div class="row kb-cand-actions">
                      <M3Button
                        variant="tonal"
                        size="sm"
                        icon="rule"
                        :loading="!!confirmingKb[sel.id]"
                        @click="confirmCandidate(sel, 'norm')"
                      >存规范</M3Button>
                      <M3Button
                        variant="tonal"
                        size="sm"
                        icon="handshake"
                        :loading="!!confirmingKb[sel.id]"
                        @click="confirmCandidate(sel, 'consensus')"
                      >存共识</M3Button>
                      <M3Button variant="text" size="sm" icon="close" @click="dismissCandidate(sel)">忽略</M3Button>
                    </div>
                  </M3Card>
                </template>
              </div>
            </M3Card>

            <M3EmptyState v-else icon="checklist" title="还没有任务" />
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
  animation: live-row-in 200ms var(--ease-effects) both;
}

@keyframes live-row-in {
  from {
    opacity: 0;
    transform: translateY(4px);
  }
  to {
    opacity: 1;
    transform: none;
  }
}

.live-text {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* 工作区路径预览：只读文本，不加底色 */
.path-preview {
  padding: 0 2px;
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
  margin: 0;
}

/* 详情 Tab 分区 */
.detail-tabs {
  align-self: flex-start;
}

.sec {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.sec .model-row {
  margin: 0;
}

.status-row {
  gap: 8px;
}

/* 状态徽标只显示图标，宽高一致保持视觉对齐 */
.status-pill {
  justify-content: center;
  width: 24px;
  padding: 0;
}

.status-pill .msr {
  font-size: 16px;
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

/* 任务弹窗：左列配置，右列说明 */
.edit-cols {
  display: grid;
  grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
  gap: 24px;
  align-items: start;
}

.edit-col {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-width: 0;
}

.edit-sec {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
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
    box-shadow var(--dur-effects) var(--ease-effects),
    transform var(--dur-spatial-fast) var(--ease-spatial-fast);
}

.sector-sec:hover {
  background: var(--surface-container-high);
  transform: translateY(-1px);
}

.sector-sec:active {
  transform: scale(0.98);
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
  animation: acc-check-in 200ms var(--ease-spatial-fast) both;
}

/* 任务内的知识候选卡片 */
.kb-cand {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.kb-cand-ico {
  font-size: 18px;
  color: var(--primary);
}

.kb-cand-text {
  margin: 0;
  font-size: 13px;
  line-height: 1.55;
  word-break: break-word;
  user-select: text;
  padding: 10px 12px;
  border-radius: var(--r-md);
  background: var(--surface-container-lowest);
}

.kb-cand-actions {
  flex-wrap: wrap;
  gap: 6px;
}

@media (max-width: 780px) {
  .two {
    grid-template-columns: 1fr;
  }
}

@media (max-width: 820px) {
  .edit-cols {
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
  animation: detail-in 260ms var(--ease-spatial) both;
}

@keyframes detail-in {
  from {
    opacity: 0;
    transform: translateX(8px);
  }
  to {
    opacity: 1;
    transform: none;
  }
}

.list-inner {
  display: flex;
  flex-direction: column;
  gap: 6px;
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
  transition: background var(--dur-effects) var(--ease-effects),
    transform 220ms var(--ease-spatial-fast);
}

.box.on {
  background: var(--primary);
  animation: box-pop 260ms var(--ease-spatial-fast);
}

@keyframes box-pop {
  0% {
    transform: scale(1);
  }
  45% {
    transform: scale(1.18);
  }
  100% {
    transform: scale(1);
  }
}

.atext {
  transition: color 180ms var(--ease-effects);
}

.acc-row.done .atext {
  color: var(--on-surface-variant);
  text-decoration: line-through;
}

.acc-check {
  animation: acc-check-in 220ms var(--ease-spatial-fast) both;
}

@keyframes acc-check-in {
  from {
    opacity: 0;
    transform: scale(0.3);
  }
  to {
    opacity: 1;
    transform: none;
  }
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

/* 卡片尾部：状态标签 + 标记完成图标按钮 */
.trail {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  flex: none;
}

/* 弹窗内引用任务选择 */
.ref-chips {
  max-height: 128px;
  overflow-y: auto;
  padding: 2px 0;
}

.ref-chip-text {
  white-space: pre;
  font-variant-numeric: tabular-nums;
}

.ref-chip-st {
  margin-left: 4px;
  font-size: 11px;
  font-weight: 500;
  opacity: 0.62;
}

/* 详情里的引用 / 被引用任务 */
.refs {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.ref-list {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.ref-item {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  padding: 6px 10px;
  border: none;
  border-radius: var(--r-md);
  background: var(--surface-container-lowest);
  color: var(--on-surface);
  text-align: left;
  font-size: 12.5px;
  transition: background 140ms var(--ease-effects);
}

.ref-item:hover {
  background: var(--surface-container-high);
}

.ref-title {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  white-space: pre;
  font-weight: 500;
  font-variant-numeric: tabular-nums;
}

.rel-note {
  font-size: 12px;
  color: var(--on-surface-variant);
  padding: 2px 2px 4px;
}
</style>
