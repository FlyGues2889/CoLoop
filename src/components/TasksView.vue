<script setup>
import { ref, computed, watch, nextTick, onMounted, onUnmounted, inject } from "vue";
import "@m3e/web/search";
import "@m3e/web/radio-group";
import "@m3e/web/stepper";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import ActivityView from "./ActivityView.vue";
import AppDialog from "./AppDialog.vue";
import MergeDirtyDialog from "./MergeDirtyDialog.vue";
import PageHeader from "./PageHeader.vue";
import EmptyState from "./EmptyState.vue";
import StatusChip from "./StatusChip.vue";
import ItemArrow from "./ItemArrow.vue";
import MarkdownView from "./MarkdownView.vue";
import PageSkeleton from "./PageSkeleton.vue";
import PageFab from "./PageFab.vue";
import { markdownToPlain } from "../lib/markdown.js";
import { summarize, kindLabel, kindCls, textOf, toolCallId, fmtTime, parsePayload } from "../eventFormat.js";
import { buildSectorBlocks, sectorDisplayName } from "../sectorLayout.js";
import { relInDir } from "../sectorInsights.js";
import { showError, showSnackbar } from "../composables/useSnackbar.js";
import { useNow, ago, fullTime, syncNow } from "../composables/useClock.js";
import { entryOf, scanProject, syncTasks, writeTasks } from "../composables/useProjectScan.js";
import {
  CACHE_TTL,
  cacheKey,
  peekCached,
  writeCached,
  fetchListAgents,
  fetchTaskUnattended,
  recoverOrphansOnce,
} from "../composables/useInvokeCache.js";
import { useProjectMemory } from "../composables/useProjectMemory.js";
import { agentSupportsLoadSession } from "../composables/useAgentCapabilities.js";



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

useNow();

const mode = ref("tasks");
const agents = ref([]);
const info = ref(null);
const tasks = ref([]);
const filter = ref("all");
const selectedId = ref(null);
const detailTab = ref("overview");
const replyHistoryOpen = ref(false);
const replyHistoryTab = ref(0);
const hasReply = computed(() => selReplyEntries.value.length > 0);
const detailTabs = computed(() => {
  const tabs = [
    { value: "overview", label: "概览" },
    { value: "work", label: "工作" },
  ];
  return hasReply.value ? [{ value: "reply", label: "回复" }, ...tabs] : tabs;
});
const editing = ref(null);
/* 弹窗里的下拉：等宿主挂上再把选项塞进去，m3e-dropdown 才会回填选中项 */
const editDdReady = ref(false);
/* 列表工具栏的下拉同理：挂载后再塞选项，否则关闭态显示为空 */
const toolbarDdReady = ref(false);
function armEditDd() {
  editDdReady.value = false;
  nextTick(() => {
    editDdReady.value = true;
  });
}
function armResumeDd() {
  resumeDdReady.value = false;
  nextTick(() => {
    resumeDdReady.value = true;
  });
}
function armRedispatchDd() {
  redispatchDdReady.value = false;
  nextTick(() => {
    redispatchDdReady.value = true;
  });
}
const unattendedIds = ref([]);
const activitySession = ref("");
const activitySector = ref("");
const sectorFilter = ref("");
const sectorFilterSector = computed(() => (info.value?.sectors || []).find((s) => s.id === sectorFilter.value) || null);
function taskInSectorFilter(t) {
  const sec = sectorFilterSector.value;
  if (!sec) return true;
  if (taskSectors(t).includes(sec.id)) return true;
  const dirs = Array.isArray(sec.dirs) && sec.dirs.length ? sec.dirs : [sec.dir];
  if ((t.changed_files || []).some((f) => dirs.some((d) => relInDir(f, d)))) return true;
  if (t.branch && (sec.tasks || []).some((x) => x.branch === t.branch)) return true;
  return false;
}
/* 派发确认弹窗：记录目标任务 id，随任务列表更新保持同步 */
const dispatchFor = ref("");
const confirmDelete = ref(null);
/* 列表检索 / 排序 / 归档 */
const search = ref("");
const sortBy = ref("updated");
const archiveBusy = ref(false);
const confirmPurge = ref(false);
/* 取消执行 / 继续会话 / 带补充说明重新派发 */
const cancelling = ref({});
const resumeFor = ref("");
const resumeForm = ref({ note: "", agent: "", model: "", thoughtLevel: "", thoughtConfigId: null });
const resumeDdReady = ref(false);
const redispatchFor = ref("");
const redispatchForm = ref({ note: "", agent: "", model: "", thoughtLevel: "", thoughtConfigId: null });
const redispatchDdReady = ref(false);
/* 以下均为按任务 id 记录的映射：多个任务可同时派发 / 合并 / 提交，互不阻塞 */
const dispatching = ref({});
/* 发起评估前的板块建议快照（按任务 id）：建议有变化就说明本轮评估已产出待审批结果 */
const dispatchProposalBase = new Map();
/* 已收到后端「执行结束」推送的任务：此前本地乐观置为执行中的状态不允许被旧快照盖回去 */
const dispatchEnded = new Set();
const merging = ref({});
const mergeDlg = ref(null);
/* 未配置测试门禁时合并前的警告确认 */
const gateWarn = ref(null);
const resolveInfo = ref(null);
const abortingResolve = ref({});
let resolvePoll = null;
const committing = ref({});
const completing = ref({});
const dresults = ref({});
const busy = ref(false); // 只有第一次加载（没有缓存）才显示骨架屏
const refreshing = ref(false); // 手动刷新：按钮转圈
const agentModels = ref({});
const modelLoading = ref({});
const autosaveNote = ref("");

function setFlag(mapRef, id, on) {
  const next = { ...mapRef.value };
  if (on) next[id] = true;
  else delete next[id];
  mapRef.value = next;
}

const TASK_RUN_TIMEOUT_MS = 30 * 60 * 1000;
const TASK_PREP_TIMEOUT_MS = 60 * 1000;
const TASK_PROPOSE_TIMEOUT_MS = 200 * 1000;
const TASK_ACCEPTANCE_TIMEOUT_MS = 100 * 1000;
const TASK_SYNC_TIMEOUT_MS = 20 * 1000;

function withTimeout(promise, ms, message) {
  if (!ms || ms <= 0) return promise;
  let timer = null;
  const timeout = new Promise((_, reject) => {
    timer = setTimeout(() => reject(new Error(message || "请求超时，请重试")), ms);
  });
  return Promise.race([Promise.resolve(promise), timeout]).finally(() => {
    if (timer) clearTimeout(timer);
  });
}
function invokeSafe(cmd, args, timeout = TASK_PREP_TIMEOUT_MS, timeoutMessage = "") {
  return withTimeout(invoke(cmd, args), timeout, timeoutMessage || "请求超时，请重试");
}
function syncTasksSafe(root) {
  return withTimeout(syncTasks(root), TASK_SYNC_TIMEOUT_MS, "同步任务状态超时，请稍后刷新");
}
function rescanSafe() {
  return withTimeout(rescan(), TASK_SYNC_TIMEOUT_MS, "刷新项目状态超时，请稍后刷新");
}

function setDispatching(id, kind) {
  if (!id) return;
  if (kind === "propose") {
    const p = taskById(id)?.proposal;
    dispatchProposalBase.set(id, {
      at: p?.at || 0,
      raw: p?.raw || "",
      sectors: JSON.stringify(p?.sectors || []),
    });
  } else {
    dispatchProposalBase.delete(id);
  }
  dispatchEnded.delete(id);
  dispatching.value = { ...dispatching.value, [id]: kind || true };
}
function clearDispatching(id) {
  if (!id) return;
  dispatchProposalBase.delete(id);
  dispatchEnded.delete(id);
  if (!(id in dispatching.value)) return;
  const next = { ...dispatching.value };
  delete next[id];
  dispatching.value = next;
}
function dispatchKind(id) {
  return dispatching.value[id] || "";
}
function isDispatching(id) {
  return actionBusy(id, ["dispatch", "resume", "redispatch", "propose", "approve", "save"]);
}
/* 任务的权威状态已经切到本次操作的结果态时，按钮就不能再显示加载中：
   后端可能还在做耗时收尾（自动同步 / AI 验收等）或命令还没返回，加载态必须与状态同步结束 */
function dispatchReachedResult(id, kind) {
  if (kind === "save") return false; // 短操作，按命令返回结束（由 finally 清除）
  const t = taskById(id);
  if (!t) return true;
  if (kind === "propose") {
    const p = t.proposal;
    if (!p) return false;
    const base = dispatchProposalBase.get(id);
    if (!base) return t.status === "awaiting_approval";
    return (
      p.at !== base.at ||
      p.raw !== base.raw ||
      JSON.stringify(p.sectors || []) !== base.sectors
    );
  }
  if (kind === "approve") return !!t.sector_approved;
  if (kind === "dispatch" || kind === "resume" || kind === "redispatch") {
    return t.status !== "running";
  }
  return false;
}
function actionBusy(id, kinds) {
  const kind = dispatchKind(id);
  return kinds.includes(kind) && !dispatchReachedResult(id, kind);
}
function isPrimaryBusy(id) {
  return actionBusy(id, ["dispatch", "approve", "propose", "save"]);
}
function isResumeBusy(id) {
  return actionBusy(id, ["resume"]);
}
function isRedispatchBusy(id) {
  return actionBusy(id, ["redispatch"]);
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
    isDispatching(id) ||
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

/* ---- 无人值守模式：默认允许所有操作、不询问，直到任务完成（按任务 id 存在项目内） ---- */
function isUnattended(id) {
  return !!id && unattendedIds.value.includes(id);
}
async function loadUnattended(root, { force = false } = {}) {
  if (!root) {
    unattendedIds.value = [];
    return;
  }
  const hit = peekCached(cacheKey.unattended(root), CACHE_TTL.unattended);
  if (!force && hit !== undefined) {
    if (proj.root === root) unattendedIds.value = Array.isArray(hit) ? hit : [];
    return;
  }
  try {
    const ids = await fetchTaskUnattended(root, { force });
    if (proj.root === root) unattendedIds.value = Array.isArray(ids) ? ids : [];
  } catch (_) { }
}
async function setTaskUnattended(id, on, root = proj.root) {
  if (!id || !root) return;
  try {
    const ids = await invokeSafe("task_unattended_set", { root, id, on: !!on }, 15000, "同步无人值守模式超时");
    writeCached(cacheKey.unattended(root), Array.isArray(ids) ? ids : []);
    if (proj.root === root) unattendedIds.value = Array.isArray(ids) ? ids : [];
  } catch (e) {
    showError(e);
  }
}
async function syncUnattended(root, id, on) {
  if (!id || !root) return;
  if (unattendedIds.value.includes(id) === !!on) return;
  await setTaskUnattended(id, on, root);
}
function toggleUnattended(on) {
  if (!editing.value) return;
  editing.value.unattended = !!on;
  void saveMemory({ unattended: !!on });
  if (editing.value.id) void setTaskUnattended(editing.value.id, !!on);
}
function canEditTask(t) {
  if (!t || t.status === "running" || taskBusy(t.id)) return false;
  return !["merged", "completed"].includes(t.status);
}
function agentReady(id) {
  const a = agents.value.find((x) => x.id === id);
  return !!(a && a.exists && a.ok === true);
}
function canDispatchTask(t) {
  if (!t || t.status === "running" || taskBusy(t.id) || !agentReady(t.agent)) return false;
  return !["merged", "completed"].includes(t.status);
}
function dispatchBlockReason(t) {
  if (!t) return "";
  if (t.status === "merged") return "任务已合并，无需重新派发";
  if (t.status === "completed") return "任务已完成，无需重新派发";
  if (t.status === "running") return "任务正在执行中，结束后可重新派发";
  const ag = agents.value.find((x) => x.id === t.agent);
  if (ag && ag.expired) return "该 Agent 的自检已过期，请到 Agent 页重新自检";
  if (!agentReady(t.agent)) return "先让该 Agent 在 Agent 页通过自检";
  if (taskBusy(t.id)) return "任务正在处理中";
  return "";
}
function showPrimaryDispatch(t) {
  return !!t && t.status !== "running" && !["draft", "merged", "completed"].includes(t.status);
}

/* ---- 派发过程中的实时状态（后端每条事件都会推 task-event；按任务 id 并存） ---- */
const lives = ref({});
const now = ref(Date.now());
let unlisten = null;
let unlistenChanged = null;
let timer = null;

/* 实时预览的累积文本必须有上限：整段 diff / 超长回复无限拼接会让 Markdown 区块持续膨胀，
   既拖慢流式重渲染，也容易在详情面板里撑爆布局 */
const LIVE_THOUGHT_MAX = 1600;
const LIVE_REPLY_MAX = 12000;
function tailCapped(prev, add, max) {
  const s = (prev || "") + (add || "");
  if (s.length <= max) return s;
  const cut = s.slice(-max);
  const nl = cut.indexOf("\n");
  return nl >= 0 ? cut.slice(nl + 1) : cut;
}

function resetLive(taskId) {
  lives.value = {
    ...lives.value,
    [taskId]: { taskId, startedAt: Date.now(), events: [], reply: "", replySegs: [], thought: "", interjects: [], last: "", asking: null },
  };
}

function pushLive(ev) {
  if (!ev || !ev.taskId) return;
  let l = lives.value[ev.taskId];
  if (!l) {
    /* 页面重新挂载 / 切页回来：任务仍在执行时重新接上实时面板 */
    const running = tasks.value.some((t) => t.id === ev.taskId && t.status === "running");
    if (!running) return;
    l = { taskId: ev.taskId, startedAt: Date.now(), events: [], reply: "", replySegs: [], thought: "", interjects: [], last: "", asking: null };
  }
  if (ev.kind === "elicitation_request") {
    const d = parsePayload(ev.payload) || {};
    if (d.phase === "pending") {
      const item = { kind: "elicitation_request", text: summarize(ev.kind, ev.payload), ts: ev.ts, elicitId: d.id || "" };
      lives.value = {
        ...lives.value,
        [ev.taskId]: {
          ...l,
          events: [...(l.events || []), item].slice(-40),
          asking: d.message || "（无说明）",
          last: "elicitation_request",
        },
      };
    } else {
      const list = (l.events || []).map((x) =>
        x.kind === "elicitation_request" && x.elicitId && x.elicitId === d.id
          ? { ...x, text: summarize(ev.kind, ev.payload), ts: ev.ts }
          : x
      );
      lives.value = {
        ...lives.value,
        [ev.taskId]: { ...l, events: list, asking: null },
      };
    }
    return;
  }
  if (ev.kind === "elicitation_complete") return;
  if (ev.kind === "user_interject") {
    const item = { text: textOf(ev.payload), ts: ev.ts };
    lives.value = {
      ...lives.value,
      [ev.taskId]: { ...l, interjects: [...(l.interjects || []), item] },
    };
    return;
  }
  if (ev.kind === "agent_message") {
    /* 同一轮回复（连续的 agent_message 分片）合并到一段；中间插入了工具调用 / 思考等事件
       则视为新一轮回答，另起一段，展示时用 divider 分割 */
    const segs = [...(l.replySegs || [])];
    const text = textOf(ev.payload);
    if (l.last === "agent_message" && segs.length) {
      segs[segs.length - 1] = tailCapped(segs[segs.length - 1], text, LIVE_REPLY_MAX);
    } else {
      segs.push(tailCapped("", text, LIVE_REPLY_MAX));
    }
    lives.value = {
      ...lives.value,
      [ev.taskId]: {
        ...l,
        replySegs: segs,
        reply: segs.join(""),
        last: "agent_message",
      },
    };
    return;
  }
  if (ev.kind === "agent_thought") {
    lives.value = {
      ...lives.value,
      [ev.taskId]: {
        ...l,
        thought: tailCapped(l.thought, textOf(ev.payload), LIVE_THOUGHT_MAX),
        last: "agent_thought",
      },
    };
    return;
  }
  const item = {
    kind: ev.kind,
    text: summarize(ev.kind, ev.payload),
    ts: ev.ts,
    id: toolCallId(ev.payload),
  };
  /* 工具阶段短文案用工具类型（read / edit / execute…），没有类型时退回截短的工具标题 */
  if (ev.kind === "tool_call" || ev.kind === "tool_call_update") {
    const d = parsePayload(ev.payload) || {};
    const kind = String(d.kind || "").trim();
    const title = String(d.title || "").trim();
    const tool = kind || (title ? (title.length > 14 ? `${title.slice(0, 14)}…` : title) : "");
    if (tool) item.tool = tool;
  }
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

function liveToolName(l) {
  const list = l?.events || [];
  for (let i = list.length - 1; i >= 0; i--) {
    const e = list[i];
    if (e.kind !== "tool_call" && e.kind !== "tool_call_update") continue;
    if (e.tool) return e.tool;
  }
  return "";
}

function liveStatusText(taskId, l) {
  if (l?.asking) return "等待回答";
  if (elicit?.value && elicit.value.taskId && elicit.value.taskId === taskId) {
    return "等待回答";
  }
  if (perm?.value && perm.value.taskId && perm.value.taskId === taskId) {
    return "等待权限确认";
  }
  if (!l) return "等待响应";
  switch (l.last) {
    case "tool_call":
    case "tool_call_update": {
      const name = liveToolName(l);
      return name ? `工具 · ${name}` : "工具 · 调用";
    }
    case "agent_message":
      return "正在回复";
    case "agent_thought":
      return "思考中";
    case "permission_request":
      return "权限已裁决";
    case "usage":
      return "运行中";
    default:
      return "等待响应";
  }
}

function liveElapsedOf(l) {
  if (!l?.startedAt) return "00:00";
  const s = Math.max(0, Math.floor((now.value - l.startedAt) / 1000));
  return `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
}

/* 实时面板折叠状态：切任务时重置为默认收起 */
const liveReplyOpen = ref(false);
const liveEventsOpen = ref(false);
const liveThoughtOpen = ref(false);
const LIVE_EVENTS_PREVIEW = 5;
const LIVE_EVENTS_LIMIT = 40;

const selLive = computed(() => (sel.value ? lives.value[sel.value.id] || null : null));
const selLiveActive = computed(() => !!sel.value && sel.value.status === "running");
const selLiveStatus = computed(() => (sel.value ? liveStatusText(sel.value.id, selLive.value) : ""));
const selLiveElapsed = computed(() => liveElapsedOf(selLive.value));
const selLiveReplySegsDesc = computed(() => [...(selLive.value?.replySegs || [])].reverse());
const selLiveEarlierReplies = computed(() => selLiveReplySegsDesc.value.slice(1));
/* 过程事件：工具 / 权限 / 提问等事件与插话按时间倒序合成一条时间线，最多保留 40 条 */
const selLiveTimeline = computed(() => {
  const l = selLive.value;
  if (!l) return [];
  const rows = [];
  for (const e of l.events || []) {
    rows.push({ key: `ev-${e.id || ""}-${e.ts}-${rows.length}`, ts: e.ts, kind: e.kind, text: e.text || "" });
  }
  for (const x of l.interjects || []) {
    rows.push({
      key: `ij-${x.ts}-${rows.length}`,
      ts: x.ts,
      kind: "user_interject",
      text: markdownToPlain(x.text || "").replace(/\s+/g, " ").trim(),
    });
  }
  rows.sort((a, b) => (Number(b.ts) || 0) - (Number(a.ts) || 0));
  return rows.slice(0, LIVE_EVENTS_LIMIT);
});
const selLiveTimelineTotal = computed(() => selLiveTimeline.value.length);
const selLiveTimelineShown = computed(() =>
  liveEventsOpen.value ? selLiveTimeline.value : selLiveTimeline.value.slice(0, LIVE_EVENTS_PREVIEW)
);
/* 思考过程：默认只显示最近约 2 行纯文本预览，展开后显示完整 Markdown */
const selThoughtPlain = computed(() => markdownToPlain(selLive.value?.thought || ""));
const selThoughtExpandable = computed(() => {
  const raw = String(selLive.value?.thought || "");
  const lines = raw.split(/\r?\n/).filter((s) => s.trim());
  return lines.length > 2 || selThoughtPlain.value.length > 64;
});
const selThoughtPreview = computed(() => {
  const raw = String(selLive.value?.thought || "");
  const lines = raw.split(/\r?\n/).map((s) => s.trim()).filter(Boolean);
  return markdownToPlain(lines.slice(-2).join("\n")) || selThoughtPlain.value;
});
const selResult = computed(() => (sel.value ? resultOf(sel.value.id) : null));

const STATUS = {
  draft: { label: "草稿", cls: "neutral", icon: "draft" },
  awaiting_approval: { label: "待审批", cls: "warn", icon: "pending_actions" },
  running: { label: "执行中", cls: "accent", icon: "hourglass_top" },
  review: { label: "待审查", cls: "warn", icon: "rate_review" },
  merged: { label: "已合并", cls: "ok", icon: "merge" },
  completed: { label: "已完成", cls: "ok", icon: "task_alt" },
  terminated: { label: "已终止", cls: "neutral", icon: "block" },
  failed: { label: "失败", cls: "bad", icon: "error" },
};
/* 工具栏常驻 4 个主状态，其余 6 个收进「状态」下拉，避免一排 10 个小图标认不出 */
const PRIMARY_FILTERS = ["all", "awaiting_approval", "running", "review"];
const MORE_FILTERS = ["draft", "merged", "completed", "terminated", "failed", "archived"];
const DONE_STATUSES = ["merged", "completed"];
const FINISHED_STATUSES = ["merged", "completed", "terminated", "failed"];
const CATEGORIES = ["修复", "新增", "删除", "优化", "重构", "文档", "询问"];
/* 询问：只回答问题、给出建议，不修改文件，也不涉及板块 */
const INQUIRY_CATEGORY = "询问";
function isInquiryCategory(c) {
  return String(c ?? "").trim() === INQUIRY_CATEGORY;
}
const LEGACY_CATEGORY_TITLES = [...CATEGORIES, "增加功能"];
const CATEGORY_ICONS = {
  修复: "build",
  新增: "add",
  删除: "delete",
  优化: "speed",
  重构: "autorenew",
  文档: "description",
  询问: "question_answer",
};
const SORT_OPTIONS = [
  { value: "updated", label: "最近更新", icon: "update" },
  { value: "created", label: "最新创建", icon: "new_releases" },
  { value: "duration", label: "耗时最长", icon: "timer" },
  { value: "files", label: "改动最多", icon: "description" },
  { value: "category", label: "按分类", icon: "category" },
];
const STATUS_GROUPS = [
  { label: "", items: ["all", "draft", "awaiting_approval", "running", "review"] },
  { label: "", items: ["merged", "completed", "terminated", "failed", "archived"] },
];
function filterIcon(f) {
  if (f === "archived") return "archive";
  return f === "all" ? "apps" : statusOf(f).icon;
}
function filterLabel(f) {
  if (f === "all") return "全部";
  if (f === "archived") return "已归档";
  return statusOf(f).label;
}

/* ---- 任务可辨识性：分类与标题分开存（兼容旧数据 title 即分类），列表展示 goal 摘要 / 文件数 / 耗时 ---- */
function taskCategory(t) {
  const c = String(t?.category || "").trim();
  if (c) return c;
  const title = String(t?.title || "").trim();
  if (title === "增加功能") return "新增";
  return LEGACY_CATEGORY_TITLES.includes(title) ? title : "";
}
function goalSummary(goal, max = 64) {
  const s = markdownToPlain(goal).replace(/\s+/g, " ").trim();
  if (!s) return "";
  const chars = Array.from(s);
  return chars.length > max ? chars.slice(0, max).join("") + "…" : s;
}
function rawTaskTitle(t) {
  const title = String(t?.title || "").trim();
  if (!title || title === "未命名任务" || LEGACY_CATEGORY_TITLES.includes(title)) return "";
  return title;
}
function taskTitle(t) {
  const title = rawTaskTitle(t);
  if (title) return title;
  const id = String(t?.id || "").trim();
  if (id) return `${taskCategory(t) || "任务"}#${id}`;
  return goalSummary(t?.goal, 30) || taskCategory(t) || "未命名任务";
}
function showGoalLine(t) {
  const g = goalSummary(t?.goal, 64);
  if (!g) return false;
  const title = taskTitle(t).replace(/…$/, "");
  return !(title && g.startsWith(title));
}
function taskDuration(t) {
  const s = Number(t?.started_at) || 0;
  const e = Number(t?.ended_at) || 0;
  if (!s || !e || e < s) return null;
  return e - s;
}
function fmtDuration(secs) {
  if (secs == null) return "";
  if (secs < 60) return `${secs} 秒`;
  if (secs < 3600) return `${Math.floor(secs / 60)} 分${secs % 60 ? ` ${secs % 60} 秒` : ""}`;
  return `${Math.floor(secs / 3600)} 时 ${Math.floor((secs % 3600) / 60)} 分`;
}
function taskHaystack(t) {
  return [
    taskCategory(t),
    taskTitle(t),
    t.goal || "",
    agentName(t.agent),
    t.id || "",
    t.branch || "",
    taskSectors(t).map(sectorName).join(" "),
    t.note || "",
    t.last_error || "",
  ]
    .join("\n")
    .toLowerCase();
}
const SORTERS = {
  updated: (a, b) => (b.updated_at || 0) - (a.updated_at || 0),
  created: (a, b) => (b.created_at || 0) - (a.created_at || 0),
  duration: (a, b) => (taskDuration(b) ?? -1) - (taskDuration(a) ?? -1),
  files: (a, b) => (b.changed_files?.length || 0) - (a.changed_files?.length || 0),
  category: (a, b) =>
    (taskCategory(a) || "～").localeCompare(taskCategory(b) || "～", "zh") ||
    (b.updated_at || 0) - (a.updated_at || 0),
};

const sectorBlocks = computed(() => buildSectorBlocks(info.value?.sectors || []));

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
  return sectorDisplayName(info.value?.sectors, id) || id;
}

function taskSectors(t) {
  if (t.sectors && t.sectors.length) return t.sectors;
  return t.sector ? [t.sector] : [];
}

/* 引用任务 id 归一化：旧数据里单选引用曾被存成字符串或被展开成字符数组
   （如 ["t","-","8",...]），统一还原成任务 id 数组，避免详情页按字符拆成多条 */
function normRefs(raw) {
  const list = typeof raw === "string" ? [raw] : Array.isArray(raw) ? raw : raw ? [raw] : [];
  const parts = list.map((x) => String(x ?? "")).filter(Boolean);
  if (!parts.length) return [];
  if (parts.every((x) => x.length <= 1)) {
    const joined = parts.join("");
    const ids = joined.split(/(?=t-[0-9a-z])/i).filter(Boolean);
    return ids.length ? ids : [joined];
  }
  return parts;
}

function taskRefs(t) {
  return normRefs(t?.refs);
}

function normalizeTask(t) {
  if (!t || typeof t !== "object") return t;
  const refs = taskRefs(t);
  const cur = Array.isArray(t.refs) ? t.refs : [];
  if (cur.length === refs.length && cur.every((x, i) => x === refs[i])) return t;
  return { ...t, refs };
}

function toggleSector(id) {
  if (!editing.value) return;
  const cur = editing.value.sectors || [];
  editing.value.sectors = cur.includes(id) ? cur.filter((x) => x !== id) : [...cur, id];
}

const activeTasks = computed(() => tasks.value.filter((t) => !t.archived));
const archivedTasks = computed(() => tasks.value.filter((t) => t.archived));
const finishedCount = computed(
  () => activeTasks.value.filter((t) => FINISHED_STATUSES.includes(t.status)).length
);
function countOf(f) {
  if (f === "all") return activeTasks.value.length;
  if (f === "archived") return archivedTasks.value.length;
  return activeTasks.value.filter((t) => t.status === f).length;
}

const visible = computed(() => {
  const q = search.value.trim().toLowerCase();
  const base =
    filter.value === "archived"
      ? archivedTasks.value
      : activeTasks.value.filter((t) => filter.value === "all" || t.status === filter.value);
  const matched = (q ? base.filter((t) => taskHaystack(t).includes(q)) : base).filter(taskInSectorFilter);
  const sorted = matched.slice();
  sorted.sort(SORTERS[sortBy.value] || SORTERS.updated);
  return sorted;
});

function ensureSelectedVisible() {
  if (selectedId.value && visible.value.some((t) => t.id === selectedId.value)) return;
  selectedId.value = visible.value.length ? visible.value[0].id : null;
}
function setFilter(f) {
  filter.value = f;
  ensureSelectedVisible();
}
function setSearch(v) {
  search.value = v;
  ensureSelectedVisible();
}
function setSort(v) {
  sortBy.value = v;
}
const moreFilterValue = computed(() =>
  MORE_FILTERS.includes(filter.value) ? filter.value : "__more__"
);
const moreFilterLabel = computed(() =>
  MORE_FILTERS.includes(filter.value)
    ? `${filterLabel(filter.value)} · ${countOf(filter.value)}`
    : "状态"
);
function onMoreFilterChange(ev) {
  const v = String(ev?.target?.value || "");
  if (MORE_FILTERS.includes(v)) setFilter(v);
}
function taskAcceptanceDone(t) {
  return (t.acceptance || []).filter((a) => a && a.done).length;
}
/* 列表第三行只留验收进度和改动数；无人值守、耗时、引用收进 title 与详情 */
function taskListHiddenTitle(t) {
  const parts = [];
  if (isUnattended(t.id)) parts.push("无人值守");
  if (taskDuration(t) != null) parts.push(`耗时 ${fmtDuration(taskDuration(t))}`);
  const refs = taskRefs(t);
  if (refs.length) parts.push(`引用 ${refs.length} 个任务`);
  if (t.acceptance?.length) parts.push(`验收 ${taskAcceptanceDone(t)}/${t.acceptance.length}`);
  if (t.changed_files?.length) parts.push(`改动 ${t.changed_files.length} 个文件`);
  return parts.join(" · ");
}

const sel = computed(() => tasks.value.find((t) => t.id === selectedId.value) || null);

/* 回复页：按时间从旧到新保存的历史回复，展示时倒序为从新到旧 */
const selOutcomeReply = computed(() => String(selResult.value?.outcome?.assistant_text || "").trim());
const selReplyEntries = computed(() => {
  const t = sel.value;
  if (!t) return [];
  const raw = Array.isArray(t.replies) ? t.replies : [];
  const entries = raw
    .map((r) => ({
      text: String(r?.text || ""),
      ts: Number(r?.ts) || 0,
      status: String(r?.status || ""),
    }))
    .filter((r) => r.text.trim());
  const live = selOutcomeReply.value;
  const newest = entries[entries.length - 1];
  if (live && (!newest || newest.text.trim() !== live)) {
    entries.push({
      text: live,
      ts: Number(t.updated_at) || 0,
      status: String(t.status || ""),
      live: true,
    });
  }
  if (!entries.length) {
    const legacy = String(t.last_reply || "").trim();
    if (legacy) {
      entries.push({ text: legacy, ts: Number(t.updated_at) || 0, status: String(t.status || "") });
    }
  }
  return entries.reverse();
});
const selLatestReply = computed(() => selReplyEntries.value[0]?.text || "");
/* 回复卡片只展示最新一轮回答：本轮结果优先，没有本轮结果时取最后一条历史回复 */
const selFinalReply = computed(() => selOutcomeReply.value || selLatestReply.value);
const selOutcomeError = computed(() => String(selResult.value?.outcome?.error || ""));
const replyHistoryEntry = computed(
  () => selReplyEntries.value[replyHistoryTab.value] || selReplyEntries.value[0] || null
);
function openReplyHistory() {
  replyHistoryTab.value = 0;
  replyHistoryOpen.value = true;
}
function copyReplyText(text) {
  const txt = String(text || "");
  if (!txt) return;
  navigator.clipboard?.writeText(txt).catch(() => { });
}

/* 详情页 Agent 信息卡：模型 / 思考强度只读展示，不提供修改入口 */
const selModelLabel = computed(() => {
  const t = sel.value;
  if (!t) return "";
  return modelSelectOptions(t.agent).find((o) => o.value === (t.model || DEFAULT_OPT))?.label || "平台默认";
});

const selThoughtLabel = computed(() => {
  const t = sel.value;
  if (!t) return "";
  return thoughtSelectOptions(t.agent).find((o) => o.value === (t.thought_level || DEFAULT_OPT))?.label || "平台默认";
});

const selAgentRows = computed(() => {
  const t = sel.value;
  if (!t) return [];
  const rows = [];
  const tName = thoughtInfo(t.agent)?.name;
  rows.push({ k: "模型", v: selModelLabel.value });
  rows.push({ k: tName ? `思考强度 · ${tName}` : "思考强度", v: selThoughtLabel.value });
  if (taskCategory(t)) rows.push({ k: "分类", v: taskCategory(t) });
  rows.push({ k: "Agent", v: agentName(t.agent) });
  if (t.session_id) rows.push({ k: "Session", v: t.session_id, mono: true });
  if (isUnattended(t.id)) rows.push({ k: "权限", v: "无人值守" });
  if (taskDuration(t) != null) rows.push({ k: "耗时", v: fmtDuration(taskDuration(t)) });
  if (t.archived) rows.push({ k: "归档", v: t.archived_at ? ago(t.archived_at) : "已归档", title: t.archived_at ? fullTime(t.archived_at) : "" });
  if (t.note) rows.push({ k: "备注", v: t.note, md: true });
  rows.push({ k: "更新", v: ago(t.updated_at), title: fullTime(t.updated_at) });
  return rows;
});

const selWorkRows = computed(() => {
  const t = sel.value;
  if (!t) return [];
  const rows = [];
  if (t.changed_files?.length) rows.push({ k: "改动", v: `${t.changed_files.length} 个文件` });
  if (t.gate_result) {
    rows.push({
      k: "测试门禁",
      v: `${t.gate_result.passed ? "通过" : "未通过"} · ${t.gate_result.note}`,
      title: t.gate_result.head ? `HEAD ${t.gate_result.head.slice(0, 10)}` : "",
    });
  }
  if (t.created_at) rows.push({ k: "创建", v: ago(t.created_at), title: fullTime(t.created_at) });
  rows.push({ k: "更新", v: ago(t.updated_at), title: fullTime(t.updated_at) });
  return rows;
});

/* 任务表单只列受管与已安装的通用 ACP，避免 17 个未安装目录条目撑长弹窗 */
const selectableAgents = computed(() =>
  agents.value.filter((a) => a.managed !== false || a.exists)
);

const editingCanSave = computed(
  () =>
    editing.value &&
    (String(editing.value.category || "").trim().length > 0 ||
      editing.value.title.trim().length > 0) &&
    editing.value.goal.trim().length > 0 &&
    editing.value.agent
);
/* 自定义分类：只在用户主动选「自定义分类」或任务本身带自定义分类时显示输入框 */
const customMode = ref(false);
const editCustomCategory = computed(() => {
  const c = String(editing.value?.category || "").trim();
  return !!c && !CATEGORIES.includes(c);
});
const showCustomCategory = computed(() => customMode.value || editCustomCategory.value);
const categorySelectValue = computed(() => {
  const c = String(editing.value?.category || "").trim();
  if (customMode.value) return "__custom__";
  if (c && CATEGORIES.includes(c)) return c;
  if (c) return "__custom__";
  return CATEGORIES[0] || "";
});
const editIsInquiry = computed(() => isInquiryCategory(editing.value?.category));
const taskSteps = computed(() => {
  const steps = [
    { id: "content", label: "内容", icon: "edit_note" },
    { id: "exec", label: "执行配置", icon: "smart_toy" },
  ];
  if (!editIsInquiry.value) steps.push({ id: "sector", label: "板块", icon: "view_module" });
  return steps;
});
const taskStep = ref(0);
/* 必填项校验：内容页需要分类或标题 + 任务说明；执行配置页需要已选择 Agent */
function taskStepValid(idx) {
  const e = editing.value;
  if (!e) return false;
  if (idx === 0) {
    return (
      (String(e.category || "").trim().length > 0 || String(e.title || "").trim().length > 0) &&
      String(e.goal || "").trim().length > 0
    );
  }
  if (idx === 1) return !!String(e.agent || "").trim();
  return true;
}
function taskStepMissing(idx) {
  const e = editing.value;
  if (!e) return "";
  if (idx === 0) {
    const miss = [];
    if (!String(e.category || "").trim() && !String(e.title || "").trim()) miss.push("分类或标题");
    if (!String(e.goal || "").trim()) miss.push("任务说明");
    return miss.length ? `还差：${miss.join("、")}` : "";
  }
  if (idx === 1 && !String(e.agent || "").trim()) return "请先选择 Agent";
  return "";
}
const nextStepBlocked = computed(
  () => !!editing.value && taskStep.value < taskSteps.value.length - 1 && !taskStepValid(taskStep.value)
);
const nextStepHint = computed(() => taskStepMissing(taskStep.value));
function setTaskStep(idx) {
  const max = taskSteps.value.length - 1;
  let target = Math.max(0, Math.min(max, idx));
  if (target > taskStep.value) {
    for (let i = taskStep.value; i < target; i++) {
      if (!taskStepValid(i)) {
        target = i;
        break;
      }
    }
  }
  taskStep.value = Math.max(0, Math.min(max, target));
}
function onTaskStepChange(e) {
  if (e.target?.tagName !== "M3E-STEPPER") return;
  const idx = Number(e.target.selectedIndex);
  if (Number.isFinite(idx) && idx >= 0) setTaskStep(idx);
}
watch(editIsInquiry, (inquiry) => {
  if (inquiry && taskStep.value >= taskSteps.value.length) setTaskStep(taskSteps.value.length - 1);
});
watch(
  () => !!editing.value,
  (open) => {
    if (!open) taskStep.value = 0;
  }
);
const editPrimaryAction = computed(() => {
  const e = editing.value;
  if (!e) return { label: "", icon: "send" };
  if (editIsInquiry.value) return { label: "派发", icon: "send" };
  const baseApproved = e._mode === "edit" ? !!e._base?.sector_approved : false;
  if ((e.sectorMode || "fixed") === "agent" && !baseApproved) {
    return {
      label: e._mode === "edit" && e._base?.proposal ? "重新评估" : "评估",
      icon: "psychology",
    };
  }
  return { label: "派发", icon: "send" };
});

function sectorApprovalMeta(t) {
  if (t.sector_approved) return { cls: "ok", icon: "check_circle", label: "已审批" };
  if (t.proposal) return { cls: "warn", icon: "pending_actions", label: "待审批" };
  return { cls: "neutral", icon: "radio_button_unchecked", label: "未评估" };
}

/* 扫描结果落到页面：后台静默扫描回来后直接替换，不打断当前操作 */
function applySnap(snap) {
  if (!snap) return;
  if (snap.info) info.value = snap.info;
  if (snap.tasks) {
    const running = ["dispatch", "resume", "redispatch"];
    const list = snap.tasks.map(normalizeTask);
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

/* 本地改动任务后同步进缓存，避免下一次静默刷新把新状态盖回去 */
function setTasks(list) {
  tasks.value = list;
  writeTasks(proj.root, list);
}

/* 只重扫仓库（板块 / 分支 / 脏文件），失败不影响已有页面 */
async function rescan() {
  try {
    applySnap(await scanProject(proj.root, { force: true }));
    await loadUnattended(proj.root, { force: true });
  } catch (_) { }
}

async function loadProject(r, { manual = false } = {}) {
  if (!r) {
    info.value = null;
    tasks.value = [];
    unattendedIds.value = [];
    return;
  }
  void loadUnattended(r, { force: manual });
  const cached = entryOf(r);
  if (cached) applySnap(cached); // 以前扫过：先铺页面，再静默重扫
  if (manual) refreshing.value = true;
  else if (!info.value) busy.value = true;
  try {
    /* 回收孤立任务：每个项目本会话只跑一次（重复调用只会拖慢首屏） */
    try {
      await recoverOrphansOnce(r);
    } catch (_) { }
    applySnap(await scanProject(r, { force: manual }));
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
    const hit = peekCached(cacheKey.listAgents, CACHE_TTL.agents);
    if (hit !== undefined) {
      agents.value = hit;
      return;
    }
    agents.value = await fetchListAgents();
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

/* m3e-option 把 value="" 视为「空选项」，不会在收起的选择框里显示文字；
   平台默认用哨兵值占位，写回任务时再还原为空。 */
const DEFAULT_OPT = "__default__";

function modelSelectOptions(id) {
  return [
    { value: DEFAULT_OPT, label: `平台默认${defaultHint(id)}` },
    ...modelOptions(id).map((o) => ({ value: o.value, label: o.label || o.value })),
  ];
}

function thoughtSelectOptions(id) {
  return [
    { value: DEFAULT_OPT, label: "平台默认" },
    ...thoughtOptions(id).map((o) => ({ value: o.value, label: o.label || o.value })),
  ];
}

function actualValue(v) {
  return v && v !== DEFAULT_OPT ? v : "";
}

/* ---- 思考强度（ACP thought_level / reasoning 配置项） ---- */
function thoughtInfo(id) {
  return agentModels.value[id]?.thought || null;
}

function thoughtOptions(id) {
  return thoughtInfo(id)?.options || [];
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

/* 新建 / 编辑弹窗里的选择：Agent、模型、思考强度、板块决定方式（只记 chip，不记具体板块）
   询问状态不涉及板块：保持记忆里原有的板块决定方式，不覆盖 */
function rememberChoices() {
  const e = editing.value;
  if (!e || !e.agent) return;
  const agents = { ...(memory.value.agents || {}) };
  agents[e.agent] = {
    model: e.model || null,
    thought_config_id: e.thoughtLevel ? thoughtInfo(e.agent)?.id || e.thoughtConfigId || null : null,
    thought_level: e.thoughtLevel || null,
  };
  const patch = {
    default_agent: e.agent,
    agents,
    unattended: !!e.unattended,
  };
  if (!isInquiryCategory(e.category)) patch.sector_mode = e.sectorMode || "fixed";
  saveMemory(patch);
}

/* 实际派发时用的选择也记下来（询问任务同样不动板块记忆） */
function rememberTask(t) {
  if (!t) return;
  const patch = {
    default_agent: t.agent || "",
    unattended: isUnattended(t.id),
  };
  const cat = taskCategory(t);
  if (cat) patch.last_category = cat;
  if (!isInquiryCategory(cat)) patch.sector_mode = t.sector_mode || "fixed";
  saveMemory(patch);
}

function pickAgent(a) {
  if (!a || !(a.exists && a.ok === true)) return;
  editing.value.agent = a.id;
  const pref = agentPref(a.id);
  editing.value.model = pref.model || "";
  editing.value.thoughtLevel = pref.thought_level || "";
  ensureModels(a.id);
  rememberChoices();
}

function setSectorMode(mode) {
  if (!editing.value) return;
  editing.value.sectorMode = mode;
  rememberChoices();
}

function setEditModel(raw) {
  if (!editing.value) return;
  editing.value.model = actualValue(raw);
  rememberChoices();
}

function setEditThought(raw) {
  if (!editing.value) return;
  editing.value.thoughtLevel = actualValue(raw);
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
  const lastCategory = String(memory.value.last_category || "").trim();
  /* 板块记忆只到 chip（指定板块 / Agent 决定），不记具体板块，从空选开始 */
  editing.value = {
    _mode: "new",
    id: "",
    category: lastCategory || "新增",
    title: "",
    goal: "",
    acceptanceText: "",
    acceptanceMode: "ai",
    acceptanceBusy: false,
    acceptanceError: "",
    agent,
    model: pref.model || "",
    thoughtLevel: pref.thought_level || "",
    sectorMode: memory.value.sector_mode === "agent" ? "agent" : "fixed",
    sectors: [],
    refs: [],
    unattended: memory.value.unattended === true,
  };
  customMode.value = false;
  taskStep.value = 0;
  armEditDd();
  ensureModels(editing.value.agent);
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
    category: taskCategory(t),
    title: rawTaskTitle(t),
    goal: t.goal || "",
    acceptanceText: (t.acceptance || []).map((a) => a.text).join("\n"),
    acceptanceMode:
      t.acceptance_mode === "ai"
        ? "ai"
        : t.acceptance_mode === "manual"
          ? "manual"
          : (t.acceptance || []).length
            ? "manual"
            : "ai",
    acceptanceBusy: false,
    acceptanceError: "",
    agent: t.agent || "",
    model: t.model || "",
    thoughtLevel: t.thought_level || "",
    thoughtConfigId: t.thought_config_id || null,
    sectorMode: t.sector_mode || "fixed",
    sectors: taskSectors(t),
    refs: taskRefs(t),
    unattended: isUnattended(t.id),
  };
  customMode.value = false;
  taskStep.value = 0;
  armEditDd();
  ensureModels(t.agent);
}

/* ---- 任务引用 ---- */
const refCandidates = computed(() =>
  tasks.value.filter((t) => t.id !== editing.value?.id)
);
const selectedRefTasks = computed(() =>
  normRefs(editing.value?.refs).map(
    (id) => taskById(id) || { id, title: "已删除任务", status: "" }
  )
);
function isRefOn(id) {
  return (editing.value?.refs || []).includes(id);
}
function toggleRef(id) {
  if (!editing.value) return;
  const cur = normRefs(editing.value.refs);
  editing.value.refs = cur.includes(id) ? cur.filter((x) => x !== id) : [...cur, id];
}
function quickPatchTask(id, patch) {
  setTasks(tasks.value.map((t) => (t.id === id ? { ...t, ...patch } : t)));
}
function taskById(id) {
  return tasks.value.find((t) => t.id === id) || null;
}
function resolverOf(id) {
  return id ? taskById(id) : null;
}
function resolverLine(t) {
  const r = resolverOf(t?.resolved_by);
  return `已由任务 ${r ? refContent(r) : `#${t?.resolved_by}`} 一并完成`;
}
const selRefs = computed(() =>
  taskRefs(sel.value).map((id) => taskById(id) || { id, title: "已删除任务", status: "" })
);
const selReferencedBy = computed(() =>
  sel.value ? tasks.value.filter((t) => taskRefs(t).includes(sel.value.id)) : []
);

/* 引用任务展示正文内容：优先显示任务说明，没有说明时回退到任务标题 */
function refContent(t) {
  if (t?.title === "已删除任务") return "已删除任务";
  const raw = markdownToPlain(t?.goal || "").replace(/\s+/g, " ").trim();
  return raw || taskTitle(t);
}
function refLabel(t) {
  const raw = refContent(t);
  const chars = Array.from(raw);
  return chars.length > 18 ? chars.slice(0, 18).join("") + "…" : raw;
}

/* ---- 任务内的知识候选：确认后写入知识库（规范 / 共识），或忽略 ---- */
const confirmingKb = ref({});
async function confirmCandidate(t, kind) {
  if (!t || confirmingKb.value[t.id]) return;
  confirmingKb.value = { ...confirmingKb.value, [t.id]: true };
  try {
    const updated = await invokeSafe("task_knowledge_confirm", { root: proj.root, id: t.id, kind }, TASK_PREP_TIMEOUT_MS, "确认知识库改动超时，请重试");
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
    const updated = await invokeSafe("task_knowledge_dismiss", { root: proj.root, id: t.id }, TASK_PREP_TIMEOUT_MS, "忽略知识库改动超时，请重试");
    setTasks(tasks.value.map((x) => (x.id === updated.id ? updated : x)));
  } catch (e) {
    showError(e);
  }
}

function onCategoryBeforeInput(e) {
  if (e.target?.selected) e.preventDefault();
}
function onCategoryChange(e) {
  if (!editing.value) return;
  const v = String(e?.target?.value || "");
  if (!v) return;
  if (v === "__custom__") {
    customMode.value = true;
    editing.value.category = "";
  } else {
    customMode.value = false;
    editing.value.category = v;
  }
}

function hasDraftContent(e) {
  return !!(e && String(e.goal || "").trim());
}

/* 验收标准条目切分：有些 Agent 会把整段 Markdown 列表（- / * / 1. / 1、/ （1）/ 一、）
   塞进一个返回项里，不能按返回项直接当一条；统一按行拆开并剥掉列表标记 */
function splitAcceptanceLines(raw) {
  const text = String(raw ?? "").replace(/\r\n?/g, "\n");
  const items = [];
  for (const line0 of text.split("\n")) {
    let line = line0.trim();
    if (!line || /^```/.test(line)) continue;
    line = line
      .replace(/^[-*•·—]+\s*/, "")
      .replace(/^[（(]\d{1,2}[)）]\s*/, "")
      .replace(/^\d{1,2}\s*[.、)）]\s*/, "")
      .replace(/^[一二三四五六七八九十]+\s*[、.]\s*/, "")
      .replace(/^["“'「]+/, "")
      .replace(/["”'」]+$/, "")
      .replace(/[,，]+$/, "")
      .trim();
    if (line) items.push(line);
  }
  return items;
}

function parseAcceptance(text, prev = []) {
  const prevMap = new Map((prev || []).map((a) => [a.text, a]));
  return splitAcceptanceLines(text).map((t) => {
    const old = prevMap.get(t);
    const item = { text: t, done: old?.done ?? false };
    if (old?.note) item.note = old.note;
    return item;
  });
}

function draftTask(e) {
  const title = e.title.trim();
  const category = String(e.category || "").trim();
  const isEdit = e._mode === "edit" && e._base;
  const base = isEdit ? { ...e._base } : {};
  /* 询问任务不修改文件，也不涉及板块：不管 chip 记忆是什么，都按无板块保存 */
  const inquiry = isInquiryCategory(category);
  const fixed = !inquiry && (e.sectorMode || "fixed") === "fixed";
  return {
    ...base,
    id: e.id || "",
    category,
    title,
    goal: e.goal.trim(),
    acceptance: parseAcceptance(e.acceptanceText, base.acceptance || []),
    acceptance_mode: e.acceptanceMode === "manual" ? "manual" : "ai",
    agent: e.agent || "",
    model: e.model || null,
    thought_config_id: e.thoughtLevel
      ? thoughtInfo(e.agent)?.id || e.thoughtConfigId || null
      : null,
    thought_level: e.thoughtLevel || null,
    sector_mode: inquiry ? "fixed" : e.sectorMode || "fixed",
    sectors: fixed ? [...(e.sectors || [])] : [],
    sector: fixed ? e.sectors?.[0] || null : null,
    refs: normRefs(e.refs),
    status: base.status || "draft",
  };
}

let autosaveTimer = null;
let autosavePromise = null;
let autosaveQueued = false;

async function saveDraftNow(e, root) {
  const task = draftTask(e);
  const wasNew = !task.id;
  const list = await invokeSafe("task_upsert", { root, task }, TASK_PREP_TIMEOUT_MS, "保存任务超时，请重试");
  if (wasNew && list.length) e.id = list[0].id;
  if (proj.root === root) setTasks(list);
  if (e.id) await syncUnattended(root, e.id, !!e.unattended);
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
  const e = editing.value;
  if (!e) return;
  clearTimeout(autosaveTimer);
  autosaveTimer = null;
  if (!e._submitting && e._mode !== "edit" && hasDraftContent(e)) {
    await requestDraftSave();
  }
  editing.value = null;
  autosaveNote.value = "";
}

/* 验收标准来源：默认 AI 生成，也可切到手工填写 */
function setAcceptanceMode(mode) {
  const e = editing.value;
  if (!e) return;
  e.acceptanceMode = mode === "manual" ? "manual" : "ai";
  e.acceptanceError = "";
  if (e.acceptanceMode === "ai" && !String(e.acceptanceText || "").trim() && (String(e.goal || "").trim() || String(e.title || "").trim())) {
    void generateAcceptance();
  }
}
async function generateAcceptance(silent = false, target = null) {
  const e = target || editing.value;
  if (!e || e.acceptanceBusy) return false;
  if (!String(e.goal || "").trim() && !String(e.title || "").trim()) {
    e.acceptanceError = "请先填写标题或任务说明";
    if (!silent) showError(e.acceptanceError);
    return false;
  }
  e.acceptanceBusy = true;
  e.acceptanceError = "";
  try {
    const items = await invokeSafe("task_acceptance_generate", {
      root: proj.root,
      category: String(e.category || ""),
      title: String(e.title || "").trim(),
      goal: String(e.goal || "").trim(),
      sectors: (e.sectorMode || "fixed") === "agent" ? [] : e.sectors || [],
      agent: e.agent || null,
    }, TASK_ACCEPTANCE_TIMEOUT_MS, "AI 生成验收标准超时，可切换到「手工填写」后重试");
    const lines = splitAcceptanceLines((Array.isArray(items) ? items : []).join("\n"))
      .filter((t, i, arr) => arr.indexOf(t) === i);
    e.acceptanceText = lines.join("\n");
    if (!silent) showSnackbar("已由 AI 生成验收标准");
    return lines.length > 0;
  } catch (err) {
    e.acceptanceError = String(err?.message || err || "AI 生成验收标准失败");
    if (!silent) showError(err);
    return false;
  } finally {
    e.acceptanceBusy = false;
  }
}
async function ensureAiAcceptance(e) {
  if (!e || e.acceptanceMode === "manual" || String(e.acceptanceText || "").trim()) return true;
  const ok = await generateAcceptance(true, e);
  if (!ok) {
    const msg = e.acceptanceError || "AI 生成验收标准失败，可切换到「手工填写」";
    showError(msg);
    return false;
  }
  return true;
}

function closeEditing() {
  clearTimeout(autosaveTimer);
  autosaveTimer = null;
  editing.value = null;
  autosaveNote.value = "";
}

/* 弹窗只负责把任务落盘并立即关闭；AI 验收生成与派发/评估在后台继续，
   加载态记在任务 id 上，由详情区标题栏的操作按钮展示。 */
async function finishSubmitTask(e, id) {
  const root = proj.root;
  setDispatching(id, "save");
  try {
    const ok = await ensureAiAcceptance(e);
    if (!ok) {
      clearDispatching(id);
      return;
    }
    const list = await invokeSafe("task_upsert", { root, task: draftTask(e) }, TASK_PREP_TIMEOUT_MS, "保存任务超时，请重试");
    if (proj.root === root) setTasks(list);
  } catch (err) {
    clearDispatching(id);
    showError(err);
    return;
  }
  if (proj.root !== root) {
    clearDispatching(id);
    return;
  }
  const t = taskById(id);
  clearDispatching(id);
  if (!t) {
    showError("任务保存后未找到，请重试");
    return;
  }
  await dispatch(t);
}

async function saveNew() {
  const e = editing.value;
  if (!e || !editingCanSave.value || e._submitting) return;
  e._submitting = true;
  clearTimeout(autosaveTimer);
  autosaveTimer = null;
  rememberChoices();
  const isEdit = e._mode === "edit";
  const id = isEdit ? e.id : "";
  const newCat = String(e.category || "").trim();
  try {
    if (id) setDispatching(id, "save");
    if (isEdit) {
      const task = draftTask(e);
      const list = await invokeSafe("task_upsert", { root: proj.root, task }, TASK_PREP_TIMEOUT_MS, "保存修改超时，请重试");
      if (proj.root) setTasks(list);
    } else {
      if (autosavePromise) await autosavePromise.catch(() => { });
      await saveDraftNow(e, proj.root);
      if (!e.id && !tasks.value.length) throw new Error("保存任务失败，请重试");
      if (newCat) void saveMemory({ last_category: newCat });
    }
    const taskId = isEdit ? id : e.id || tasks.value[0]?.id || "";
    if (!taskId) throw new Error("保存任务失败，请重试");
    e._submitting = false;
    closeEditing();
    selectedId.value = taskId;
    void finishSubmitTask(e, taskId);
  } catch (err) {
    e._submitting = false;
    if (id) clearDispatching(id);
    showError(err);
  }
}

/* 仅保存草稿 / 修改，不派发也不评估 */
async function saveOnly() {
  const e = editing.value;
  if (!e || !editingCanSave.value || e._submitting) return;
  e._submitting = true;
  clearTimeout(autosaveTimer);
  autosaveTimer = null;
  rememberChoices();
  const isEdit = e._mode === "edit";
  const id = isEdit ? e.id : "";
  const newCat = String(e.category || "").trim();
  try {
    if (id) setDispatching(id, "save");
    if (isEdit) {
      const task = draftTask(e);
      const list = await invokeSafe("task_upsert", { root: proj.root, task }, TASK_PREP_TIMEOUT_MS, "保存修改超时，请重试");
      if (proj.root) setTasks(list);
      selectedId.value = task.id;
    } else {
      if (autosavePromise) await autosavePromise.catch(() => { });
      await saveDraftNow(e, proj.root);
      const taskId = e.id || tasks.value[0]?.id || "";
      if (!taskId) throw new Error("保存任务失败，请重试");
      selectedId.value = taskId;
      if (newCat) void saveMemory({ last_category: newCat });
    }
    e._submitting = false;
    closeEditing();
    showSnackbar(isEdit ? "已保存修改" : "已保存草稿");
  } catch (err) {
    e._submitting = false;
    showError(err);
  } finally {
    if (id) clearDispatching(id);
  }
}

async function saveTask(t) {
  try {
    setTasks(await invokeSafe("task_upsert", { root: proj.root, task: t }, TASK_PREP_TIMEOUT_MS, "保存任务超时，请重试"));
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

function removeTask(t) {
  if (!t || taskBusy(t.id)) return;
  confirmDelete.value = { id: t.id, title: taskTitle(t) };
}
async function confirmRemoveTask() {
  const target = confirmDelete.value;
  confirmDelete.value = null;
  if (!target) return;
  try {
    setTasks(await invokeSafe("task_delete", { root: proj.root, id: target.id }, TASK_PREP_TIMEOUT_MS, "删除请求超时，请重试"));
    unattendedIds.value = unattendedIds.value.filter((x) => x !== target.id);
    if (selectedId.value === target.id) {
      selectedId.value = tasks.value.length ? tasks.value[0].id : null;
    }
    setResult(target.id, null);
    showSnackbar(`已删除任务「${taskTitle(target)}」`);
  } catch (e) {
    showError(e);
  }
}

async function propose(t) {
  if (!t || isDispatching(t.id) || taskBusy(t.id)) return;
  const root = proj.root;
  setResult(t.id, null);
  setDispatching(t.id, "propose");
  selectedId.value = t.id;
  try {
    await invokeSafe("task_propose", { root, id: t.id }, TASK_PROPOSE_TIMEOUT_MS, "Agent 评估超时，请重试");
    showSnackbar("已生成板块建议");
  } catch (e) {
    showError(e);
  } finally {
    clearDispatching(t.id);
    try {
      const list = await syncTasksSafe(root);
      if (proj.root === root) setTasks(list);
    } catch (_) { }
  }
}

async function approveAndStart(t) {
  if (!t || isDispatching(t.id) || taskBusy(t.id)) return;
  const root = proj.root;
  setResult(t.id, null);
  selectedId.value = t.id;
  resetLive(t.id);
  setDispatching(t.id, "approve");
  try {
    await invokeSafe("task_approve", { root, id: t.id, sectors: null }, TASK_PREP_TIMEOUT_MS, "批准请求超时，请重试");
  } catch (e) {
    clearDispatching(t.id);
    showError(e);
    try {
      const list = await syncTasksSafe(root);
      if (proj.root === root) setTasks(list);
    } catch (_) { }
    return;
  }
  try {
    const list = await syncTasksSafe(root);
    if (proj.root === root) setTasks(list);
  } catch (_) { }
  if (proj.root !== root) {
    clearDispatching(t.id);
    return;
  }
  selectedId.value = t.id;
  const fresh = taskById(t.id);
  if (!fresh) {
    clearDispatching(t.id);
    showError("任务不存在或已被删除");
    return;
  }
  await dispatch({ ...fresh, sector_approved: true }, true);
}

/* 任务当前应执行的派发动作：评估 / 批准 / 派发。所有入口（详情按钮、提案卡片）都经过派发弹窗确认 */
function dispatchActionOf(t) {
  if (!t) return { kind: "dispatch", label: "派发", confirmLabel: "派发", icon: "send" };
  if (isInquiryCategory(taskCategory(t))) {
    return {
      kind: "dispatch",
      label: t.status === "draft" ? "派发" : "重新派发",
      confirmLabel: t.status === "draft" ? "派发" : "重新派发",
      icon: t.status === "draft" ? "send" : "keyboard_double_arrow_right",
    };
  }
  if ((t.sector_mode || "fixed") === "agent" && !t.sector_approved) {
    if (t.proposal) {
      return { kind: "approve", label: "批准开工", confirmLabel: "批准并开工", icon: "play_circle" };
    }
    return { kind: "propose", label: "Agent 评估", confirmLabel: "让 Agent 评估", icon: "psychology" };
  }
  if (t.status === "awaiting_approval" && !t.sector_approved) {
    return { kind: "approve", label: "批准开工", confirmLabel: "批准并开工", icon: "play_circle" };
  }
  return {
    kind: "dispatch",
    label: t.status === "draft" ? "派发" : "重新派发",
    confirmLabel: t.status === "draft" ? "派发" : "重新派发",
    icon: t.status === "draft" ? "send" : "keyboard_double_arrow_right",
  };
}

function dispatchBusyLabel(t) {
  const kind = dispatchKind(t?.id);
  if (kind === "propose") return "评估中";
  if (kind === "approve") return "启动中";
  if (kind === "save") return "保存中…";
  if (kind === "resume") return "继续中…";
  if (kind === "redispatch") return "重新派发中…";
  return "执行中";
}

function dispatchSectorsText(t) {
  if (!t) return "";
  if (isInquiryCategory(taskCategory(t))) return "不涉及板块";
  if ((t.sector_mode || "fixed") === "agent") {
    if (t.sector_approved) return taskSectors(t).map(sectorName).join("、") || "整个项目";
    if (t.proposal) {
      const names = (t.proposal.sectors || []).map(sectorName).join("、") || "整个项目";
      return `建议：${names}（待确认）`;
    }
    return "由 Agent 评估决定";
  }
  return taskSectors(t).map(sectorName).join("、") || "整个项目";
}

const dispatchTask = computed(
  () => tasks.value.find((t) => t.id === dispatchFor.value) || null
);

function askDispatch(t) {
  if (!t || !canDispatchTask(t)) return;
  dispatchFor.value = t.id;
}

function confirmDispatch() {
  const t = dispatchTask.value;
  if (!t) {
    dispatchFor.value = "";
    return;
  }
  const kind = dispatchActionOf(t).kind;
  const blocked = dispatchBlockReason(t);
  dispatchFor.value = "";
  if (!canDispatchTask(t)) {
    showError(blocked || "任务正在处理中");
    return;
  }
  if (kind === "propose") void propose(t);
  else if (kind === "approve") void approveAndStart(t);
  else void dispatch(t);
}

function reproposeFromDialog() {
  const t = dispatchTask.value;
  if (!t) {
    dispatchFor.value = "";
    return;
  }
  const blocked = dispatchBlockReason(t);
  dispatchFor.value = "";
  if (!canDispatchTask(t)) {
    showError(blocked || "任务正在处理中");
    return;
  }
  void propose(t);
}

function openActivity(t) {
  activitySession.value = (t && t.session_id) || "";
  mode.value = "activity";
}

async function dispatch(t, approved = false) {
  if (!t) return;
  if (!approved && (isDispatching(t.id) || taskBusy(t.id))) return;
  if (
    !approved &&
    !isInquiryCategory(taskCategory(t)) &&
    (t.sector_mode || "fixed") === "agent" &&
    !t.sector_approved
  ) {
    await propose(t);
    return;
  }
  const root = proj.root;
  setResult(t.id, null);
  setDispatching(t.id, "dispatch");
  quickPatchTask(t.id, { status: "running" });
  selectedId.value = t.id;
  resetLive(t.id);
  rememberTask(t);
  /* 权限确认超时跟着项目记忆走；没记住就交给后端用默认值 */
  const askTimeout = memory.value.ask_timeout_secs || null;
  try {
    const res = await invokeSafe("task_dispatch", { root, id: t.id, askTimeout, note: null }, TASK_RUN_TIMEOUT_MS, "派发请求等待超时，任务可能仍在执行，请刷新确认");
    setResult(t.id, res);
    try {
      const list = await syncTasksSafe(root);
      if (proj.root === root) setTasks(list);
    } catch (_) { }
    if (proj.root === root) {
      try {
        await rescanSafe();
      } catch (_) { }
    }
  } catch (e) {
    showError(e);
  } finally {
    clearDispatching(t.id);
    if (cancelling.value[t.id]) {
      const next = { ...cancelling.value };
      delete next[t.id];
      cancelling.value = next;
    }
    try {
      const list = await syncTasksSafe(root);
      if (proj.root === root) setTasks(list);
    } catch (_) { }
  }
}

/* ---- 归档 / 批量清理 ---- */
async function archiveTasks(ids, archived) {
  const list = (Array.isArray(ids) ? ids : [ids]).filter(Boolean);
  if (!list.length || archiveBusy.value) return;
  archiveBusy.value = true;
  try {
    setTasks(await invokeSafe("task_archive", { root: proj.root, ids: list, archived }, TASK_PREP_TIMEOUT_MS, "归档请求超时，请重试"));
    ensureSelectedVisible();
    showSnackbar(archived ? `已归档 ${list.length} 个任务` : "已取消归档");
  } catch (e) {
    showError(e);
  } finally {
    archiveBusy.value = false;
  }
}

async function archiveFinished() {
  if (archiveBusy.value) return;
  archiveBusy.value = true;
  try {
    setTasks(await invokeSafe("task_archive_finished", { root: proj.root }, TASK_PREP_TIMEOUT_MS, "归档请求超时，请重试"));
    ensureSelectedVisible();
    showSnackbar("已归档全部已结束任务");
  } catch (e) {
    showError(e);
  } finally {
    archiveBusy.value = false;
  }
}

async function purgeArchived() {
  confirmPurge.value = false;
  if (archiveBusy.value) return;
  const ids = archivedTasks.value.map((t) => t.id);
  if (!ids.length) return;
  archiveBusy.value = true;
  try {
    setTasks(await invokeSafe("task_delete_many", { root: proj.root, ids }, TASK_PREP_TIMEOUT_MS, "清理请求超时，请重试"));
    ensureSelectedVisible();
    showSnackbar(`已清理 ${ids.length} 个已归档任务`);
  } catch (e) {
    showError(e);
  } finally {
    archiveBusy.value = false;
  }
}

/* ---- 执行中插话：复用继续会话弹窗（只保留补充信息），发送后立即注入当前会话 ---- */
const interjectFor = ref("");
const interjectNote = ref("");
const sendingInterject = ref(false);
const interjectTarget = computed(() => tasks.value.find((t) => t.id === interjectFor.value) || null);
function askInterject(t) {
  if (!t || t.status !== "running" || sendingInterject.value) return;
  interjectFor.value = t.id;
  interjectNote.value = "";
}
function closeInterject() {
  if (sendingInterject.value) return;
  interjectFor.value = "";
  interjectNote.value = "";
}
async function confirmInterject() {
  const t = interjectTarget.value;
  const text = interjectNote.value.trim();
  if (!t) {
    interjectFor.value = "";
    return;
  }
  if (!text) {
    showError("请输入要补充的信息");
    return;
  }
  if (sendingInterject.value) return;
  sendingInterject.value = true;
  try {
    await invokeSafe("task_interject", { root: proj.root, id: t.id, text }, TASK_PREP_TIMEOUT_MS, "发送指令超时，请重试");
    interjectNote.value = "";
    interjectFor.value = "";
    showSnackbar("已发送插话");
  } catch (e) {
    showError(e);
  } finally {
    sendingInterject.value = false;
  }
}

/* ---- 取消执行 / 继续会话 ---- */
async function cancelTask(t) {
  if (!t || cancelling.value[t.id]) return;
  cancelling.value = { ...cancelling.value, [t.id]: true };
  try {
    await invokeSafe("task_cancel", { root: proj.root, id: t.id }, TASK_PREP_TIMEOUT_MS, "取消请求超时，请重试");
    showSnackbar("已请求取消，正在等待 Agent 停止…");
    if (!isDispatching(t.id)) pollUntilSettled(t.id);
  } catch (e) {
    showError(e);
    const next = { ...cancelling.value };
    delete next[t.id];
    cancelling.value = next;
  }
}

/* 不是本页面发起的派发（例如刷新过页面）没有 invoke 回调可等，轮询同步直到状态落定 */
async function pollUntilSettled(id) {
  for (let i = 0; i < 40; i++) {
    await new Promise((r) => setTimeout(r, 1500));
    try {
      const list = await syncTasksSafe(proj.root);
      setTasks(list);
      const cur = list.find((x) => x.id === id);
      if (!cur || cur.status !== "running") break;
    } catch (_) {
      break;
    }
  }
  const next = { ...cancelling.value };
  delete next[id];
  cancelling.value = next;
}

const resumeTarget = computed(() => tasks.value.find((t) => t.id === resumeFor.value) || null);
function canResume(t) {
  return (
    !!t &&
    !!t.session_id &&
    ["failed", "terminated", "review"].includes(t.status) &&
    !taskBusy(t.id)
  );
}
function canResumeAgent(t) {
  return !!t && agentSupportsLoadSession(t.agent);
}
function resumeBlockReason(t) {
  if (!t || canResumeAgent(t)) return "";
  return `${agentName(t.agent)} 不支持恢复历史会话，请改用重新派发`;
}
function runFormOf(t) {
  return {
    note: "",
    agent: t.agent || "",
    model: t.model || "",
    thoughtLevel: t.thought_level || "",
    thoughtConfigId: t.thought_config_id || null,
  };
}
function pickRunAgent(formRef, a) {
  if (!a || !(a.exists && a.ok === true)) return;
  const f = formRef.value;
  f.agent = a.id;
  const pref = agentPref(a.id);
  f.model = pref.model || "";
  f.thoughtLevel = pref.thought_level || "";
  f.thoughtConfigId = pref.thought_config_id || null;
  ensureModels(a.id);
}
function runOverridesOf(t, form) {
  const agent = String(form.agent || t.agent || "").trim();
  if (!agent) {
    showError("请选择执行 Agent");
    return null;
  }
  const picked = agents.value.find((a) => a.id === agent);
  if (picked && !(picked.exists && picked.ok === true)) {
    const why = picked.expired ? "自检已过期，请到 Agent 页重新自检" : "尚未通过自检，请到 Agent 页完成自检";
    showError(`${picked.display || agentName(agent)} ${why}`);
    return null;
  }
  const model = String(form.model || "").trim();
  const thoughtLevel = String(form.thoughtLevel || "").trim();
  const thoughtConfigId = thoughtLevel
    ? (thoughtInfo(agent)?.id || form.thoughtConfigId || (agent === t.agent ? t.thought_config_id : null) || null)
    : null;
  return { agent, model, thoughtConfigId, thoughtLevel };
}
function pickResumeAgent(a) {
  pickRunAgent(resumeForm, a);
}
function setResumeModel(raw) {
  resumeForm.value.model = actualValue(raw);
}
function setResumeThought(raw) {
  resumeForm.value.thoughtLevel = actualValue(raw);
}
function askResume(t) {
  if (!canResume(t) || !canResumeAgent(t)) return;
  resumeFor.value = t.id;
  resumeForm.value = runFormOf(t);
  armResumeDd();
  ensureModels(resumeForm.value.agent);
}

/* ---- 降级路径：带补充说明重新派发（不依赖 session/load，不支持或缺少 session_id 的 Agent 使用） ---- */
function hasSessionId(t) {
  return !!String(t?.session_id || "").trim();
}
function canRedispatch(t) {
  return !!t && ["failed", "terminated", "review"].includes(t.status) && !taskBusy(t.id);
}
function useRedispatchFallback(t) {
  if (!canRedispatch(t)) return false;
  return !hasSessionId(t) || !canResumeAgent(t);
}
function redispatchFallbackReason(t) {
  if (!t) return "";
  if (!canResumeAgent(t)) {
    return `${agentName(t.agent)} 不支持恢复历史会话，改为重新派发`;
  }
  if (!hasSessionId(t)) return "该任务缺少会话记录，改为重新派发";
  return "";
}
const redispatchTarget = computed(() => tasks.value.find((t) => t.id === redispatchFor.value) || null);
const redispatchReplyRef = computed(() => {
  const s = String(redispatchTarget.value?.last_reply || "").trim();
  if (!s) return "";
  const chars = Array.from(s);
  return chars.length > 1200 ? `${chars.slice(0, 1200).join("")}…（引用已截断，完整回复见回复区）` : s;
});
function pickRedispatchAgent(a) {
  pickRunAgent(redispatchForm, a);
}
function setRedispatchModel(raw) {
  redispatchForm.value.model = actualValue(raw);
}
function setRedispatchThought(raw) {
  redispatchForm.value.thoughtLevel = actualValue(raw);
}
function askRedispatch(t) {
  if (!canRedispatch(t)) return;
  redispatchFor.value = t.id;
  redispatchForm.value = runFormOf(t);
  armRedispatchDd();
  ensureModels(redispatchForm.value.agent);
}
function confirmRedispatch() {
  const t = redispatchTarget.value;
  if (!t) {
    redispatchFor.value = "";
    return;
  }
  const form = redispatchForm.value;
  const note = form.note.trim() || null;
  if (isDispatching(t.id) || taskBusy(t.id)) {
    showError("任务正在处理中");
    return;
  }
  const overrides = runOverridesOf(t, form);
  if (!overrides) return;
  redispatchFor.value = "";
  void startRedispatch(t, note, overrides);
}
async function startRedispatch(t, note, overrides) {
  const root = proj.root;
  setResult(t.id, null);
  setDispatching(t.id, "redispatch");
  quickPatchTask(t.id, {
    status: "running",
    agent: overrides.agent,
    model: overrides.model || null,
    thought_config_id: overrides.thoughtConfigId || null,
    thought_level: overrides.thoughtLevel || null,
  });
  selectedId.value = t.id;
  resetLive(t.id);
  rememberTask({ ...t, agent: overrides.agent });
  const askTimeout = memory.value.ask_timeout_secs || null;
  try {
    const res = await invokeSafe("task_redispatch", { root, id: t.id, askTimeout, note, overrides }, TASK_RUN_TIMEOUT_MS, "重新派发请求等待超时，任务可能仍在执行，请刷新确认");
    setResult(t.id, res);
    try {
      const list = await syncTasksSafe(root);
      if (proj.root === root) setTasks(list);
    } catch (_) { }
    if (proj.root === root) {
      try {
        await rescanSafe();
      } catch (_) { }
    }
    showSnackbar(overrides.agent !== t.agent ? "已切换平台并重新派发" : "已重新派发");
  } catch (e) {
    showError(e);
  } finally {
    clearDispatching(t.id);
    const next = { ...cancelling.value };
    delete next[t.id];
    cancelling.value = next;
    try {
      const list = await syncTasksSafe(root);
      if (proj.root === root) setTasks(list);
    } catch (_) { }
  }
}
function confirmResume() {
  const t = resumeTarget.value;
  if (!t) {
    resumeFor.value = "";
    return;
  }
  const form = resumeForm.value;
  const note = form.note.trim() || null;
  if (!canResumeAgent(t)) {
    showError(resumeBlockReason(t) || "该 Agent 不支持继续会话");
    return;
  }
  if (isDispatching(t.id) || taskBusy(t.id)) {
    showError("任务正在处理中");
    return;
  }
  const overrides = runOverridesOf(t, form);
  if (!overrides) return;
  resumeFor.value = "";
  void startResume(t, note, overrides);
}
async function startResume(t, note, overrides) {
  const root = proj.root;
  setResult(t.id, null);
  setDispatching(t.id, "resume");
  quickPatchTask(t.id, {
    status: "running",
    agent: overrides.agent,
    model: overrides.model || null,
    thought_config_id: overrides.thoughtConfigId || null,
    thought_level: overrides.thoughtLevel || null,
  });
  selectedId.value = t.id;
  resetLive(t.id);
  rememberTask({ ...t, agent: overrides.agent });
  const askTimeout = memory.value.ask_timeout_secs || null;
  try {
    const res = await invokeSafe("task_resume", { root, id: t.id, askTimeout, note, overrides }, TASK_RUN_TIMEOUT_MS, "继续会话请求等待超时，任务可能仍在执行，请刷新确认");
    setResult(t.id, res);
    try {
      const list = await syncTasksSafe(root);
      if (proj.root === root) setTasks(list);
    } catch (_) { }
    if (proj.root === root) {
      try {
        await rescanSafe();
      } catch (_) { }
    }
    showSnackbar(overrides.agent !== t.agent ? "已切换平台，新会话已开始执行" : "已继续上次会话");
  } catch (e) {
    showError(e);
  } finally {
    clearDispatching(t.id);
    const next = { ...cancelling.value };
    delete next[t.id];
    cancelling.value = next;
    try {
      const list = await syncTasksSafe(root);
      if (proj.root === root) setTasks(list);
    } catch (_) { }
  }
}

function dirtyBlockOf(e) {
  return e && typeof e === "object" && Array.isArray(e.overlap) ? e : null;
}

function otherDirtyOfPlan(plan) {
  const keys = new Set((plan.overlap || []).map((p) => String(p).toLowerCase()));
  return (plan.dirty || [])
    .map((e) => e.path)
    .filter((p) => !keys.has(String(p).toLowerCase()));
}

/* 冲突解决进度：选中任务有 merge_state 时轮询，结束后自动停 */
const selResolveConflicts = computed(() =>
  resolveInfo.value ? resolveInfo.value.conflicts || [] : sel.value?.merge_state?.conflicts || []
);
const selResolveUnresolved = computed(() =>
  resolveInfo.value ? resolveInfo.value.unresolved || [] : sel.value?.merge_state?.conflicts || []
);

function stopResolvePoll() {
  if (resolvePoll) {
    clearInterval(resolvePoll);
    resolvePoll = null;
  }
}

async function loadResolveInfo(id) {
  if (!id || !proj.root) return;
  try {
    resolveInfo.value = await invoke("task_resolve_state", { root: proj.root, id });
  } catch (_) { }
}

function startResolvePoll(id) {
  stopResolvePoll();
  resolvePoll = setInterval(async () => {
    if (selectedId.value !== id) {
      stopResolvePoll();
      return;
    }
    const cur = tasks.value.find((t) => t.id === id);
    if (!cur || !cur.merge_state) {
      stopResolvePoll();
      resolveInfo.value = null;
      return;
    }
    try {
      setTasks(await syncTasks(proj.root));
    } catch (_) { }
    await loadResolveInfo(id);
  }, 2000);
}

watch(
  () => `${sel.value?.id || ""}|${sel.value?.merge_state ? "1" : ""}`,
  async (sig) => {
    stopResolvePoll();
    resolveInfo.value = null;
    const [id, has] = sig.split("|");
    if (!id || has !== "1") return;
    await loadResolveInfo(id);
    if (sel.value?.id === id && sel.value?.merge_state) startResolvePoll(id);
  }
);

async function abortResolve(t) {
  if (!t || abortingResolve.value[t.id]) return;
  abortingResolve.value = { ...abortingResolve.value, [t.id]: true };
  try {
    const res = await invokeSafe("task_abort_resolve", { root: proj.root, id: t.id }, TASK_PREP_TIMEOUT_MS, "中止解决冲突超时，请重试");
    showSnackbar(res.message || "已放弃解决冲突");
    resolveInfo.value = null;
    stopResolvePoll();
    setTasks(await syncTasks(proj.root));
    await rescan();
  } catch (e) {
    showError(e);
  } finally {
    const next = { ...abortingResolve.value };
    delete next[t.id];
    abortingResolve.value = next;
  }
}

async function gateConfiguredNow() {
  try {
    const c = await invokeSafe("gate_config_get", { root: proj.root }, 15000, "读取测试门禁配置超时");
    return !!(String(c?.test_command || "").trim() || String(c?.lint_command || "").trim());
  } catch (_) {
    return false;
  }
}

/* 合并：先取合并计划；重叠的本地改动弹窗三选一，冲突则中止 */
async function mergeTask(t, opt = null) {
  if (!t || isMerging(t.id) || taskBusy(t.id)) return;
  // 未配置验证命令：先弹警告确认，确认后带 allow_unconfigured_gate 继续
  if (!opt?.allow_unconfigured_gate && !(await gateConfiguredNow())) {
    gateWarn.value = { taskId: t.id, opt };
    return;
  }
  setFlag(merging, t.id, true);
  try {
    const plan = await invokeSafe("branch_merge_plan", { root: proj.root, branch: t.branch }, TASK_PREP_TIMEOUT_MS, "合并预检超时，请重试");
    if ((plan.conflicts || []).length || plan.conflict_message) {
      const conflicts = (plan.conflicts || []).join("、");
      showError(`已中止合并：${plan.conflict_message || "冲突预检未通过"}${conflicts ? `（${conflicts}）` : ""}`);
      return;
    }
    if ((plan.overlap || []).length && !opt) {
      mergeDlg.value = {
        taskId: t.id,
        branch: t.branch,
        overlap: plan.overlap,
        other_dirty: otherDirtyOfPlan(plan),
        allow_unconfigured_gate: !!opt?.allow_unconfigured_gate,
      };
      return;
    }
    const res = await invokeSafe("task_merge", {
      root: proj.root,
      id: t.id,
      opt: opt || undefined,
    }, TASK_RUN_TIMEOUT_MS, "合并请求等待超时，请刷新确认结果");
    showSnackbar(res.merge.message);
    mergeDlg.value = null;
    setTasks(await syncTasksSafe(proj.root));
    await rescanSafe();
  } catch (e) {
    const block = dirtyBlockOf(e);
    if (block) {
      mergeDlg.value = {
        taskId: t.id,
        branch: t.branch,
        overlap: block.overlap,
        other_dirty: block.other_dirty || [],
        allow_unconfigured_gate: !!opt?.allow_unconfigured_gate,
      };
      if (opt) showError("主工作区改动有变化，请重新选择处理方式");
    } else {
      showError(e);
    }
  } finally {
    setFlag(merging, t.id, false);
    try {
      setTasks(await syncTasksSafe(proj.root));
    } catch (_) { }
  }
}

function confirmMergeDirty(payload) {
  const dlg = mergeDlg.value;
  if (!dlg) return;
  const t = tasks.value.find((x) => x.id === dlg.taskId);
  mergeDlg.value = null;
  const next = { ...(payload || {}) };
  if (dlg.allow_unconfigured_gate) next.allow_unconfigured_gate = true;
  if (t) mergeTask(t, next);
}

function confirmGateWarn() {
  const w = gateWarn.value;
  if (!w) return;
  gateWarn.value = null;
  const t = tasks.value.find((x) => x.id === w.taskId);
  if (t) mergeTask(t, { ...(w.opt || {}), allow_unconfigured_gate: true });
}

const gateWarnTitle = computed(() => {
  const w = gateWarn.value;
  const t = w ? tasks.value.find((x) => x.id === w.taskId) : null;
  return t ? taskTitle(t) : "";
});

/* ---- 提交：把 Agent 改动落到任务分支，并提交 .project-os 状态文件 ---- */
async function commitTask(t) {
  if (!t || isCommitting(t.id) || taskBusy(t.id)) return;
  setFlag(committing, t.id, true);
  try {
    const res = await invokeSafe("task_commit", { root: proj.root, id: t.id }, TASK_RUN_TIMEOUT_MS, "提交请求等待超时，请刷新确认结果");
    showSnackbar(res.note || "已提交");
    setTasks(await syncTasksSafe(proj.root));
  } catch (e) {
    showError(e);
  } finally {
    setFlag(committing, t.id, false);
    try {
      setTasks(await syncTasksSafe(proj.root));
    } catch (_) { }
  }
}

/* ---- 标记完成：系统未识别到完成时的手动兜底（引用的旧任务由后端一并完成） ---- */
async function markCompleteTask(t) {
  if (!t || !canMarkComplete(t.status) || isCompleting(t.id)) return;
  if (isDispatching(t.id) || isMerging(t.id) || isCommitting(t.id)) return;
  setFlag(completing, t.id, true);
  try {
    const res = await invokeSafe("task_mark_complete", { root: proj.root, id: t.id }, TASK_PREP_TIMEOUT_MS, "标记完成超时，请重试");
    showSnackbar(`「${res.title || taskTitle(t)}」已标记完成`);
    setTasks(await syncTasksSafe(proj.root));
    await rescanSafe();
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

/* 选择列表（m3e-selection-list）的 change 事件只给 value，按 id 找任务打开 */
function pickTask(id) {
  openTask({ id });
}

function baseName(p) {
  const s = String(p || "");
  const i = Math.max(s.lastIndexOf("/"), s.lastIndexOf("\\"));
  return i >= 0 ? s.slice(i + 1) : s;
}

watch(selectedId, () => {
  detailTab.value = "overview";
  interjectFor.value = "";
  interjectNote.value = "";
  replyHistoryOpen.value = false;
  replyHistoryTab.value = 0;
  liveReplyOpen.value = false;
  liveEventsOpen.value = false;
  liveThoughtOpen.value = false;
});
watch(hasReply, (ready) => {
  if (!ready) {
    if (detailTab.value === "reply") detailTab.value = "overview";
    replyHistoryOpen.value = false;
  }
});
watch(
  () => selReplyEntries.value.length,
  (n) => {
    if (replyHistoryTab.value >= n) replyHistoryTab.value = 0;
  }
);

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
  selectedId.value = t.id;
  setResult(t.id, null);
  /* 消费掉这次跳转请求，避免之后重新进入任务页时又跳回旧任务 */
  taskFocus.value = { id: "", ts: 0 };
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
        editing.value.category,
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
  nextTick(() => { toolbarDdReady.value = true; });
  loadAgents();
  timer = setInterval(() => (now.value = Date.now()), 1000);
  unlisten = await listen("task-event", (e) => pushLive(e.payload));
  /* 后端推送「执行结束」：解除对本地乐观执行中状态的保护，下一次同步会把最终状态落下来 */
  unlistenChanged = await listen("task-changed", (e) => {
    const p = e?.payload || {};
    if (p.taskId && String(p.reason || "") === "task_finished") dispatchEnded.add(p.taskId);
  });
});

onUnmounted(() => {
  clearTimeout(autosaveTimer);
  autosaveTimer = null;
  if (editing.value && editing.value._mode !== "edit" && hasDraftContent(editing.value)) {
    void requestDraftSave();
  }
  if (unlisten) unlisten();
  if (unlistenChanged) unlistenChanged();
  if (timer) clearInterval(timer);
  stopResolvePoll();
});

</script>

<template>
  <m3e-content-pane class="page tasks-page"
    :class="{ 'fixed-layout': mode === 'activity' || (mode === 'tasks' && !!proj.root) }">
    <div class="tasks-body">
      <PageHeader title="任务">
        <template #actions>
          <m3e-button-group class="mode-bar" variant="connected" aria-label="任务视图"
            @change="mode = $event.target.dataset.mode || mode">
            <m3e-button variant="tonal" toggle data-mode="tasks" :selected="mode === 'tasks'">
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">checklist</span>
              任务
            </m3e-button>
            <m3e-button variant="tonal" toggle data-mode="activity" :selected="mode === 'activity'">
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">timeline</span>
              活动
            </m3e-button>
          </m3e-button-group>
        </template>
      </PageHeader>

      <!-- 右下角 FAB：主动作（新建任务，medium）在上，辅助动作（刷新，small）其次 -->
      <PageFab v-if="mode === 'tasks' && proj.root">
        <m3e-fab variant="primary" :disabled="!proj.root || !!editing" aria-label="新建任务" title="新建任务" @click="startNew">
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
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">map</span>
            打开地图
          </m3e-button>
        </EmptyState>

        <template v-else>
          <!-- 新建 / 编辑任务弹窗 -->
          <AppDialog :open="!!editing" dismissible width="760px" height="760px"
            :aria-label="editing && editing._mode === 'edit' ? '编辑任务' : '新建任务'" @close="cancelEdit">
            <template #header>
              <h2 class="dlg-title">
                {{ editing && editing._mode === "edit" ? "编辑任务" : "新建任务" }}
              </h2>
              <m3e-stepper class="task-stepper" :aria-label="editing && editing._mode === 'edit' ? '编辑任务' : '新建任务'"
                @change.self="onTaskStepChange">
                <m3e-step v-for="(s, i) in taskSteps" :key="s.id" :selected="taskStep === i" :completed="i < taskStep">
                  <span slot="icon" class="material-symbols-rounded" aria-hidden="true">{{ s.icon }}</span>
                  {{ s.label }}
                </m3e-step>
              </m3e-stepper>
            </template>

            <div v-if="editing" class="task-form">
              <m3e-list v-if="taskStep === 0" variant="segmented" class="form-list" aria-label="任务内容">
                <m3e-list-item class="form-item">
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">category</span>
                  <h3 id="task-cat-label" class="fl-title">分类</h3>
                  <div slot="supporting-text" class="fl-body">
                    <m3e-filter-chip-set class="chips cat-chips" aria-label="分类" @beforeinput="onCategoryBeforeInput"
                      @change="onCategoryChange">
                      <m3e-filter-chip v-for="c in CATEGORIES" :key="c" :value="c"
                        :selected="categorySelectValue === c">{{ c
                        }}</m3e-filter-chip>
                      <m3e-filter-chip value="__custom__" :selected="categorySelectValue === '__custom__'">
                        自定义分类
                      </m3e-filter-chip>
                    </m3e-filter-chip-set>
                    <input v-if="showCustomCategory" class="form-input" type="text" aria-label="自定义分类"
                      autocomplete="off" spellcheck="false" :value="editCustomCategory ? editing.category : ''"
                      placeholder="自定义分类，例如：性能优化" @input="editing.category = $event.target.value">
                    <p v-if="editIsInquiry" class="cat-note">
                      <span class="material-symbols-rounded" aria-hidden="true">info</span>
                      询问分类不修改文件，也不涉及板块。
                    </p>
                  </div>
                </m3e-list-item>

                <m3e-list-item class="form-item">
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">title</span>
                  <h3 id="task-title-label" class="fl-title">标题</h3>
                  <div slot="supporting-text" class="fl-body">
                    <input class="form-input" type="text" aria-label="任务标题" autocomplete="off" spellcheck="false"
                      :value="editing.title" placeholder="例如：修复登录超时" @input="editing.title = $event.target.value">
                    <span v-if="!(editing.title || '').trim()" class="fl-hint">留空显示为 分类#ID</span>
                  </div>
                </m3e-list-item>

                <m3e-list-item class="form-item goal-item">
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">edit_note</span>
                  <h3 id="task-goal-label" class="fl-title">任务说明</h3>
                  <div slot="supporting-text" class="fl-body">
                    <textarea class="form-ta" aria-label="任务说明" autocomplete="off" spellcheck="false"
                      placeholder="目标、范围与约束" :value="editing.goal"
                      @input="editing.goal = $event.target.value"></textarea>
                  </div>
                </m3e-list-item>

                <m3e-list-item class="form-item accept-item">
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">fact_check</span>
                  <h3 id="task-accept-label" class="fl-title">验收标准</h3>
                  <div slot="supporting-text" class="fl-body">
                    <m3e-button-group class="accept-mode" variant="connected" size="extra-small" aria-label="验收标准来源"
                      @change="$event.target.dataset.mode && setAcceptanceMode($event.target.dataset.mode)">
                      <m3e-button variant="tonal" size="extra-small" toggle data-mode="ai"
                        :selected="editing.acceptanceMode !== 'manual'" :disabled="editing.acceptanceBusy">
                        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">auto_awesome</span>
                        AI 生成
                      </m3e-button>
                      <m3e-button variant="tonal" size="extra-small" toggle data-mode="manual"
                        :selected="editing.acceptanceMode === 'manual'" :disabled="editing.acceptanceBusy">
                        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">edit</span>
                        手工填写
                      </m3e-button>
                    </m3e-button-group>
                    <div v-if="editing.acceptanceMode !== 'manual'" class="accept-ai-tools">
                      <span class="fl-hint">派发或评估前由 AI 自动生成</span>
                      <m3e-button variant="outlined" size="small" :disabled="editing.acceptanceBusy"
                        @click="generateAcceptance()">
                        <span class="material-symbols-rounded" slot="icon" :class="{ spin: editing.acceptanceBusy }"
                          aria-hidden="true">{{ editing.acceptanceBusy ? "progress_activity" : "auto_awesome" }}</span>
                        {{ editing.acceptanceBusy ? "生成中…" : (editing.acceptanceText.trim() ? "重新生成" : "AI 生成") }}
                      </m3e-button>
                    </div>
                    <p v-if="editing.acceptanceError" class="disp-block accept-err">
                      <span class="material-symbols-rounded" aria-hidden="true">error</span>
                      {{ editing.acceptanceError }}
                    </p>
                    <textarea class="form-ta" aria-label="验收标准" autocomplete="off" spellcheck="false"
                      :placeholder="editing.acceptanceMode === 'manual' ? '每行一条' : '每行一条；留空由 AI 生成'"
                      :value="editing.acceptanceText" @input="editing.acceptanceText = $event.target.value"></textarea>
                    <p class="fl-hint">任务完成后逐条验证并自动勾选。</p>
                  </div>
                </m3e-list-item>

                <m3e-list-item class="form-item ref-card">
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">link</span>
                  <h3 id="task-ref-label" class="fl-title">引用之前的任务</h3>
                  <div slot="supporting-text" class="fl-body">
                    <div v-if="refCandidates.length" class="ref-picker">
                      <m3e-button variant="tonal" size="small" class="ref-trigger">
                        <m3e-menu-trigger for="task-ref-menu">
                          {{ selectedRefTasks.length ? `已选 ${selectedRefTasks.length} 个任务` : "选择引用任务" }}
                          <span class="material-symbols-rounded ref-caret" aria-hidden="true">expand_more</span>
                        </m3e-menu-trigger>
                      </m3e-button>
                    </div>
                    <p v-else class="quiet">暂无可引用的任务</p>
                    <div v-if="selectedRefTasks.length" class="ref-selected">
                      <span v-for="r in selectedRefTasks" :key="r.id" class="ref-chip"
                        :title="`${taskTitle(r)}（${statusOf(r.status).label}）`">
                        <StatusChip plain class="status-pill" :tone="statusOf(r.status).cls"
                          :icon="statusOf(r.status).icon" :title="statusOf(r.status).label"
                          :aria-label="statusOf(r.status).label" />
                        <span class="ref-chip-text">{{ taskTitle(r) }}</span>
                        <button type="button" class="ref-chip-x" aria-label="移除引用" title="移除引用"
                          @click="toggleRef(r.id)">
                          <span class="material-symbols-rounded" aria-hidden="true">close</span>
                        </button>
                      </span>
                    </div>
                  </div>
                </m3e-list-item>
              </m3e-list>

              <m3e-list v-else-if="taskStep === 1" variant="segmented" class="form-list" aria-label="执行配置">
                <m3e-list-item class="form-item">
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">smart_toy</span>
                  <h3 class="fl-title">执行 Agent</h3>
                  <div slot="supporting-text" class="fl-body">
                    <m3e-radio-group class="agent-radios" aria-label="执行 Agent"
                      @change="pickAgent(agents.find((a) => a.id === $event.target.value))">
                      <label v-for="a in selectableAgents" :key="a.id" class="agent-radio"
                        :class="{ on: editing.agent === a.id, off: !(a.exists && a.ok === true) }"
                        :title="a.ok === true ? '' : a.expired ? '自检已过期，请到 Agent 页重新自检' : '未通过自检'">
                        <m3e-radio :value="a.id" :checked="editing.agent === a.id"
                          :disabled="!(a.exists && a.ok === true)"></m3e-radio>
                        <span class="agent-radio-name">{{ a.display }}</span>
                      </label>
                    </m3e-radio-group>
                    <p v-if="!agents.some((a) => a.exists && a.ok === true)" class="agent-hint">
                      暂无通过自检的 Agent，请到 Agent 页自检
                    </p>
                  </div>
                </m3e-list-item>
                <m3e-list-item class="form-item">
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">memory</span>
                  <h3 class="fl-title">模型</h3>
                  <div slot="supporting-text" class="fl-body">
                    <m3e-dropdown label="模型" hide-label hide-subscript="always" :value="editing.model || DEFAULT_OPT"
                      @change="setEditModel($event.target.value)">
                      <template v-if="editDdReady">
                        <m3e-option v-for="o in modelSelectOptions(editing.agent)" :key="o.value" :value="o.value"
                          :disabled="o.disabled">
                          {{ o.label }}
                        </m3e-option>
                      </template>
                    </m3e-dropdown>
                  </div>
                </m3e-list-item>
                <m3e-list-item class="form-item">
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">psychology</span>
                  <h3 class="fl-title">
                    思考强度{{ thoughtInfo(editing.agent)?.name ? ` · ${thoughtInfo(editing.agent).name}` : "" }}
                  </h3>
                  <div slot="supporting-text" class="fl-body">
                    <m3e-dropdown label="思考强度" hide-label hide-subscript="always"
                      :value="editing.thoughtLevel || DEFAULT_OPT" :disabled="!thoughtOptions(editing.agent).length"
                      @change="setEditThought($event.target.value)">
                      <template v-if="editDdReady">
                        <m3e-option v-for="o in thoughtSelectOptions(editing.agent)" :key="o.value" :value="o.value"
                          :disabled="o.disabled">
                          {{ o.label }}
                        </m3e-option>
                      </template>
                    </m3e-dropdown>
                  </div>
                </m3e-list-item>
              </m3e-list>

              <m3e-list v-else-if="!editIsInquiry" variant="segmented" class="form-list" aria-label="板块">
                <m3e-list-item class="form-item">
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">view_module</span>
                  <h3 class="fl-title">板块</h3>
                  <div slot="supporting-text" class="fl-body">
                    <m3e-button-group class="chips" variant="connected" size="extra-small" aria-label="板块决定方式"
                      @change="$event.target.dataset.mode && setSectorMode($event.target.dataset.mode)">
                      <m3e-button variant="tonal" size="extra-small" toggle data-mode="fixed"
                        :selected="editing.sectorMode === 'fixed'">
                        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">view_module</span>
                        指定板块
                      </m3e-button>
                      <m3e-button variant="tonal" size="extra-small" toggle data-mode="agent"
                        :selected="editing.sectorMode === 'agent'">
                        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">smart_toy</span>
                        Agent 决定
                      </m3e-button>
                    </m3e-button-group>
                  </div>
                </m3e-list-item>
                <m3e-list-item v-if="editing.sectorMode === 'fixed'" class="form-item sector-pick-item">
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">folder_open</span>
                  <h3 class="fl-title">指定板块</h3>
                  <div slot="supporting-text" class="fl-body">
                    <span class="fl-hint">不选为整个项目</span>
                    <div class="sector-atlas">
                      <div v-for="blk in sectorBlocks" :key="blk.key || 'singles'" class="sector-folder">
                        <div class="sector-folder-head">
                          <span class="material-symbols-rounded" aria-hidden="true">{{ blk.type === 'group' ?
                            'folder' :
                            'folder_open' }}</span>
                          <span class="sector-folder-name">{{ blk.type === 'group' ? blk.name : '独立板块' }}</span>
                          <span class="sector-folder-count">{{ blk.kids.length }}</span>
                        </div>
                        <m3e-filter-chip-set multi class="chips sector-chips"
                          :aria-label="blk.type === 'group' ? `${blk.name} 文件夹板块` : '独立板块'">
                          <m3e-filter-chip v-for="k in blk.kids" :key="k.s.id" :value="k.s.id"
                            :selected="isSectorOn(k.s.id)" :title="k.s.dir === '.' ? '根目录' : k.s.dir"
                            @change="toggleSector(k.s.id)">
                            {{ k.label }}
                            <span class="sector-chip-meta">{{ k.s.files }} 文件</span>
                          </m3e-filter-chip>
                        </m3e-filter-chip-set>
                      </div>
                    </div>
                  </div>
                </m3e-list-item>
              </m3e-list>

              <m3e-menu id="task-ref-menu" class="ref-menu" position-x="after" position-y="below">
                <m3e-menu-item-checkbox v-for="r in refCandidates" :key="r.id" :checked="isRefOn(r.id)"
                  @click.prevent="toggleRef(r.id)">
                  <span slot="icon" class="material-symbols-rounded" aria-hidden="true">{{
                    CATEGORY_ICONS[taskCategory(r)]
                    ||
                    "label" }}</span>
                  <span class="ref-menu-main">
                    <span class="ref-menu-title" :title="taskTitle(r)">{{ taskTitle(r) }}</span>
                    <span class="ref-menu-content" :title="refContent(r)">{{ refContent(r) }}</span>
                    <span class="ref-menu-meta">
                      <span class="mono" :title="`#${r.id}`">#{{ r.id }}</span>
                      <span v-if="r.agent" class="ref-menu-agent" :title="agentName(r.agent)">{{ agentName(r.agent)
                      }}</span>
                    </span>
                  </span>
                  <span slot="trailing-icon" class="ref-menu-status">
                    <StatusChip plain :tone="statusOf(r.status).cls" :icon="statusOf(r.status).icon"
                      :title="statusOf(r.status).label" :aria-label="statusOf(r.status).label" />
                  </span>
                </m3e-menu-item-checkbox>
              </m3e-menu>
            </div>

            <template #actions>
              <div class="dlg-foot-left grow">
                <label class="unattended-toggle" :class="{ on: !!(editing && editing.unattended) }">
                  <span class="unattended-copy">
                    <span class="unattended-title">无人值守模式</span>
                    <span class="unattended-info material-symbols-rounded" role="img" aria-label="执行中自动允许所有操作，不再逐次询问"
                      title="执行中自动允许所有操作，不再逐次询问">info</span>
                  </span>
                  <m3e-switch :checked="!!(editing && editing.unattended)" aria-label="无人值守模式"
                    @change="toggleUnattended($event.target.checked)"></m3e-switch>
                </label>
                <span v-if="autosaveNote" class="tiny">{{ autosaveNote }}</span>
              </div>
              <span v-if="nextStepBlocked && nextStepHint" class="tiny step-block-hint">{{ nextStepHint }}</span>
              <m3e-icon-button v-if="taskStep > 0" variant="tonal" @click="setTaskStep(taskStep - 1)">
                <span class="material-symbols-rounded" aria-hidden="true">arrow_back</span>
              </m3e-icon-button>
              <m3e-button variant="outlined" :disabled="!editingCanSave"
                :title="editingCanSave ? '仅保存，不派发' : '补全任务内容并选择 Agent 后可保存'" @click="saveOnly">
                <span class="material-symbols-rounded" slot="icon" aria-hidden="true">save</span>
                保存
              </m3e-button>
              <m3e-button v-if="taskStep < taskSteps.length - 1" variant="filled" :disabled="nextStepBlocked"
                :title="nextStepBlocked ? nextStepHint : ''" @click="setTaskStep(taskStep + 1)">
                <span class="material-symbols-rounded" slot="icon" aria-hidden="true">arrow_forward</span>
                下一步
              </m3e-button>
              <m3e-button v-else variant="filled" :disabled="!editingCanSave"
                :title="editingCanSave ? '' : '补全任务内容并选择 Agent 后可继续'" @click="saveNew">
                <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{ editPrimaryAction.icon
                }}</span>
                {{ editPrimaryAction.label }}
              </m3e-button>
            </template>
          </AppDialog>
          <!-- 派发确认弹窗：详情里的派发 / 批准 / 评估入口都先经过这里 -->
          <AppDialog :open="!!dispatchTask" alert dismissible max-width="560px" max-height="680px"
            @close="dispatchFor = ''">
            <template #header>
              <div class="dlg-title">派发任务</div>
              <div class="dlg-sub">{{ dispatchTask ? taskTitle(dispatchTask) : "" }}</div>
            </template>
            <div v-if="dispatchTask" class="disp-body">
              <div class="disp-summary">
                <div class="disp-row">
                  <span class="dk">Agent</span>
                  <span class="dv">
                    {{ agentName(dispatchTask.agent) }}
                    <span v-if="dispatchTask.model" class="mono muted"> · {{ dispatchTask.model }}</span>
                  </span>
                </div>
                <div class="disp-row">
                  <span class="dk">板块</span>
                  <span class="dv">{{ dispatchSectorsText(dispatchTask) }}</span>
                </div>
                <div class="disp-row">
                  <span class="dk">权限</span>
                  <span class="dv">
                    {{
                      isUnattended(dispatchTask.id)
                        ? "无人值守 · 自动允许所有操作"
                        : "执行中逐次询问"
                    }}
                  </span>
                </div>
                <div class="disp-row">
                  <span class="dk">说明</span>
                  <MarkdownView class="dv goal-prev" :source="dispatchTask.goal" />
                </div>
                <div v-if="dispatchTask.acceptance && dispatchTask.acceptance.length" class="disp-row">
                  <span class="dk">验收</span>
                  <span class="dv">{{ dispatchTask.acceptance.length }} 条</span>
                </div>
                <div v-if="taskRefs(dispatchTask).length" class="disp-row">
                  <span class="dk">引用</span>
                  <span class="dv">{{ taskRefs(dispatchTask).length }} 个引用任务</span>
                </div>
              </div>
              <p v-if="dispatchBlockReason(dispatchTask)" class="disp-block">
                <span class="material-symbols-rounded" aria-hidden="true">info</span>
                {{ dispatchBlockReason(dispatchTask) }}
              </p>
            </div>
            <template #actions>
              <m3e-button variant="text" @click="dispatchFor = ''">
                <m3e-dialog-action return-value="cancel">取消</m3e-dialog-action>
              </m3e-button>
              <m3e-button
                v-if="dispatchTask && dispatchActionOf(dispatchTask).kind === 'approve' && dispatchTask.proposal"
                variant="outlined" :disabled="!canDispatchTask(dispatchTask)" @click="reproposeFromDialog">
                <span class="material-symbols-rounded" slot="icon" aria-hidden="true">autorenew</span>
                <m3e-dialog-action return-value="repropose">重新评估</m3e-dialog-action>
              </m3e-button>
              <m3e-button variant="filled" :disabled="!canDispatchTask(dispatchTask)" @click="confirmDispatch">
                <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{
                  dispatchActionOf(dispatchTask).icon }}</span>
                <m3e-dialog-action return-value="confirm">{{ dispatchActionOf(dispatchTask).confirmLabel
                }}</m3e-dialog-action>
              </m3e-button>
            </template>
          </AppDialog>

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

          <!-- 继续会话确认：沿用新建 / 编辑任务弹窗的分段表单与原生输入框 -->
          <AppDialog :open="!!resumeTarget" dismissible width="760px" max-height="760px" @close="resumeFor = ''">
            <template #header>
              <div class="dlg-title">继续会话</div>
              <div class="dlg-sub">{{ resumeTarget ? taskTitle(resumeTarget) : "" }}</div>
            </template>
            <div v-if="resumeTarget" class="task-form resume-form">
              <m3e-list variant="segmented" class="form-list" aria-label="继续会话设置">
                <m3e-list-item class="form-item goal-item">
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">edit_note</span>
                  <h3 class="fl-title">补充信息</h3>
                  <div slot="supporting-text" class="fl-body">
                    <textarea class="form-ta" aria-label="补充信息" autocomplete="off" spellcheck="false"
                      placeholder="例如：先修复失败的测试" :value="resumeForm.note"
                      @input="resumeForm.note = $event.target.value"></textarea>
                  </div>
                </m3e-list-item>

                <m3e-list-item class="form-item">
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">smart_toy</span>
                  <h3 class="fl-title">执行 Agent</h3>
                  <div slot="supporting-text" class="fl-body">
                    <m3e-radio-group class="agent-radios" aria-label="执行 Agent"
                      @change="pickResumeAgent(agents.find((a) => a.id === $event.target.value))">
                      <label v-for="a in selectableAgents" :key="a.id" class="agent-radio"
                        :class="{ on: resumeForm.agent === a.id, off: !(a.exists && a.ok === true) }"
                        :title="a.ok === true ? '' : a.expired ? '自检已过期，请到 Agent 页重新自检' : '未通过自检'">
                        <m3e-radio :value="a.id" :checked="resumeForm.agent === a.id"
                          :disabled="!(a.exists && a.ok === true)"></m3e-radio>
                        <span class="agent-radio-name">{{ a.display }}</span>
                      </label>
                    </m3e-radio-group>
                    <p v-if="!agents.some((a) => a.exists && a.ok === true)" class="agent-hint">
                      暂无通过自检的 Agent，请到 Agent 页自检
                    </p>
                    <p v-else-if="resumeForm.agent && resumeForm.agent !== resumeTarget.agent" class="agent-hint">
                      切换平台后会开启新会话，原任务说明与上一次回复会作为上下文带入。
                    </p>
                  </div>
                </m3e-list-item>

                <m3e-list-item class="form-item">
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">memory</span>
                  <h3 class="fl-title">模型</h3>
                  <div slot="supporting-text" class="fl-body">
                    <m3e-dropdown label="模型" hide-label hide-subscript="always" :value="resumeForm.model || DEFAULT_OPT"
                      @change="setResumeModel($event.target.value)">
                      <template v-if="resumeDdReady">
                        <m3e-option v-for="o in modelSelectOptions(resumeForm.agent)" :key="o.value" :value="o.value"
                          :disabled="o.disabled">
                          {{ o.label }}
                        </m3e-option>
                      </template>
                    </m3e-dropdown>
                  </div>
                </m3e-list-item>

                <m3e-list-item class="form-item">
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">psychology</span>
                  <h3 class="fl-title">
                    思考强度{{ thoughtInfo(resumeForm.agent)?.name ? ` · ${thoughtInfo(resumeForm.agent).name}` : "" }}
                  </h3>
                  <div slot="supporting-text" class="fl-body">
                    <m3e-dropdown label="思考强度" hide-label hide-subscript="always"
                      :value="resumeForm.thoughtLevel || DEFAULT_OPT"
                      :disabled="!thoughtOptions(resumeForm.agent).length"
                      @change="setResumeThought($event.target.value)">
                      <template v-if="resumeDdReady">
                        <m3e-option v-for="o in thoughtSelectOptions(resumeForm.agent)" :key="o.value" :value="o.value"
                          :disabled="o.disabled">
                          {{ o.label }}
                        </m3e-option>
                      </template>
                    </m3e-dropdown>
                  </div>
                </m3e-list-item>
              </m3e-list>
            </div>
            <template #actions>
              <m3e-button variant="text" @click="resumeFor = ''">
                <m3e-dialog-action return-value="cancel">取消</m3e-dialog-action>
              </m3e-button>
              <m3e-button variant="filled" @click="confirmResume">
                <span class="material-symbols-rounded" slot="icon" aria-hidden="true">history</span>
                <m3e-dialog-action return-value="resume">继续执行</m3e-dialog-action>
              </m3e-button>
            </template>
          </AppDialog>

          <!-- 执行中插话：复用继续会话窗口样式，只保留补充信息 -->
          <AppDialog :open="!!interjectTarget" :dismissible="!sendingInterject" width="760px" max-height="760px"
            @close="closeInterject">
            <template #header>
              <div class="dlg-title">继续会话</div>
              <div class="dlg-sub">{{ interjectTarget ? taskTitle(interjectTarget) : "" }}</div>
            </template>
            <div v-if="interjectTarget" class="task-form resume-form">
              <m3e-list variant="segmented" class="form-list" aria-label="继续会话设置">
                <m3e-list-item class="form-item goal-item">
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">edit_note</span>
                  <h3 class="fl-title">补充信息</h3>
                  <div slot="supporting-text" class="fl-body">
                    <textarea class="form-ta" aria-label="补充信息" autocomplete="off" spellcheck="false"
                      placeholder="输入要补充给当前会话的信息" :value="interjectNote" :disabled="sendingInterject"
                      @input="interjectNote = $event.target.value"></textarea>
                  </div>
                </m3e-list-item>
              </m3e-list>
            </div>
            <template #actions>
              <m3e-button variant="text" :disabled="sendingInterject" @click="closeInterject">
                <m3e-dialog-action return-value="cancel">取消</m3e-dialog-action>
              </m3e-button>
              <m3e-button variant="filled" :disabled="sendingInterject || !interjectNote.trim()"
                @click="confirmInterject">
                <span class="material-symbols-rounded" slot="icon" :class="{ spin: sendingInterject }"
                  aria-hidden="true">{{
                    sendingInterject ? "progress_activity" : "send" }}</span>
                {{ sendingInterject ? "发送中…" : "发送插话" }}
              </m3e-button>
            </template>
          </AppDialog>

          <!-- 带补充说明重新派发（不支持 session/load 或缺少 session_id 的降级路径） -->
          <AppDialog :open="!!redispatchTarget" dismissible width="760px" max-height="760px"
            @close="redispatchFor = ''">
            <template #header>
              <div class="dlg-title">重新派发</div>
              <div class="dlg-sub">{{ redispatchTarget ? taskTitle(redispatchTarget) : "" }}</div>
            </template>
            <div v-if="redispatchTarget" class="task-form resume-form">
              <p class="tiny dlg-hint resume-hint">
                将开启新会话重新执行，原任务说明与上一次回复会作为上下文带入。
              </p>
              <div class="redispatch-refs">
                <div class="redispatch-ref">
                  <div class="ref-label">原任务说明</div>
                  <MarkdownView class="ref-text" :source="redispatchTarget.goal || '（无任务说明）'" />
                </div>
                <div v-if="redispatchReplyRef" class="redispatch-ref">
                  <div class="ref-label">上一次回复（引用）</div>
                  <div class="ref-text ref-reply">{{ redispatchReplyRef }}</div>
                </div>
              </div>
              <m3e-list variant="segmented" class="form-list" aria-label="重新派发设置">
                <m3e-list-item class="form-item goal-item">
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">edit_note</span>
                  <h3 class="fl-title">补充信息</h3>
                  <div slot="supporting-text" class="fl-body">
                    <textarea class="form-ta" aria-label="补充信息" autocomplete="off" spellcheck="false"
                      placeholder="说明需要修正或补充的内容" :value="redispatchForm.note"
                      @input="redispatchForm.note = $event.target.value"></textarea>
                  </div>
                </m3e-list-item>

                <m3e-list-item class="form-item">
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">smart_toy</span>
                  <h3 class="fl-title">执行 Agent</h3>
                  <div slot="supporting-text" class="fl-body">
                    <m3e-radio-group class="agent-radios" aria-label="执行 Agent"
                      @change="pickRedispatchAgent(agents.find((a) => a.id === $event.target.value))">
                      <label v-for="a in selectableAgents" :key="a.id" class="agent-radio"
                        :class="{ on: redispatchForm.agent === a.id, off: !(a.exists && a.ok === true) }"
                        :title="a.ok === true ? '' : a.expired ? '自检已过期，请到 Agent 页重新自检' : '未通过自检'">
                        <m3e-radio :value="a.id" :checked="redispatchForm.agent === a.id"
                          :disabled="!(a.exists && a.ok === true)"></m3e-radio>
                        <span class="agent-radio-name">{{ a.display }}</span>
                      </label>
                    </m3e-radio-group>
                    <p v-if="!agents.some((a) => a.exists && a.ok === true)" class="agent-hint">
                      暂无通过自检的 Agent，请到 Agent 页自检
                    </p>
                  </div>
                </m3e-list-item>

                <m3e-list-item class="form-item">
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">memory</span>
                  <h3 class="fl-title">模型</h3>
                  <div slot="supporting-text" class="fl-body">
                    <m3e-dropdown label="模型" hide-label hide-subscript="always"
                      :value="redispatchForm.model || DEFAULT_OPT" @change="setRedispatchModel($event.target.value)">
                      <template v-if="redispatchDdReady">
                        <m3e-option v-for="o in modelSelectOptions(redispatchForm.agent)" :key="o.value"
                          :value="o.value" :disabled="o.disabled">
                          {{ o.label }}
                        </m3e-option>
                      </template>
                    </m3e-dropdown>
                  </div>
                </m3e-list-item>

                <m3e-list-item class="form-item">
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">psychology</span>
                  <h3 class="fl-title">
                    思考强度{{ thoughtInfo(redispatchForm.agent)?.name ? ` · ${thoughtInfo(redispatchForm.agent).name}` : ""
                    }}
                  </h3>
                  <div slot="supporting-text" class="fl-body">
                    <m3e-dropdown label="思考强度" hide-label hide-subscript="always"
                      :value="redispatchForm.thoughtLevel || DEFAULT_OPT"
                      :disabled="!thoughtOptions(redispatchForm.agent).length"
                      @change="setRedispatchThought($event.target.value)">
                      <template v-if="redispatchDdReady">
                        <m3e-option v-for="o in thoughtSelectOptions(redispatchForm.agent)" :key="o.value"
                          :value="o.value" :disabled="o.disabled">
                          {{ o.label }}
                        </m3e-option>
                      </template>
                    </m3e-dropdown>
                  </div>
                </m3e-list-item>
              </m3e-list>
            </div>
            <template #actions>
              <m3e-button variant="text" @click="redispatchFor = ''">
                <m3e-dialog-action return-value="cancel">取消</m3e-dialog-action>
              </m3e-button>
              <m3e-button variant="filled" @click="confirmRedispatch">
                <span class="material-symbols-rounded" slot="icon" aria-hidden="true">restart_alt</span>
                <m3e-dialog-action return-value="redispatch">重新派发</m3e-dialog-action>
              </m3e-button>
            </template>
          </AppDialog>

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
            <div class="task-tools">
              <div class="list-tools">
                <m3e-search-bar class="tk-search" clearable clear-label="清空搜索" @input="setSearch($event.target.value)"
                  @clear="setSearch('')">
                  <span slot="leading" class="material-symbols-rounded tk-search-ic" aria-hidden="true">search</span>
                  <input slot="input" aria-label="搜索任务" placeholder="搜索任务" autocomplete="off" autocorrect="off"
                    autocapitalize="off" spellcheck="false" :value="search" @input="setSearch($event.target.value)" />
                </m3e-search-bar>
                <m3e-button v-if="finishedCount" variant="tonal" size="small" :disabled="archiveBusy"
                  :title="`把 ${finishedCount} 个已结束的任务移到「已归档」`" @click="archiveFinished">
                  <span class="material-symbols-rounded" slot="icon" aria-hidden="true">archive</span>
                  归档已结束 · {{ finishedCount }}
                </m3e-button>
                <m3e-button v-if="filter === 'archived' && archivedTasks.length" variant="outlined" size="small"
                  :disabled="archiveBusy" @click="confirmPurge = true">
                  <span class="material-symbols-rounded" slot="icon" aria-hidden="true">delete_sweep</span>
                  清空已归档
                </m3e-button>
              </div>

              <div class="filter-row" role="toolbar" aria-label="任务筛选与排序">
                <m3e-button-group class="filter-group" variant="connected" size="extra-small" aria-label="按状态筛选任务"
                  @change="setFilter($event.target.dataset.filter || filter)">
                  <m3e-button v-for="f in PRIMARY_FILTERS" :key="f" :variant="filter === f ? 'tonal' : 'text'"
                    size="extra-small" toggle :data-filter="f" :selected="filter === f"
                    :aria-label="`${filterLabel(f)} · ${countOf(f)}`" :title="`${filterLabel(f)} · ${countOf(f)}`">
                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{ filterIcon(f) }}</span>
                    {{ filterLabel(f) }}
                    <span class="fcnt">{{ countOf(f) }}</span>
                  </m3e-button>
                </m3e-button-group>
                <m3e-dropdown class="status-more-select" label="更多状态" hide-label hide-subscript="always"
                  :value="moreFilterValue" @change="onMoreFilterChange">
                  <template v-if="toolbarDdReady">
                    <m3e-option value="__more__">{{ moreFilterLabel }}</m3e-option>
                    <m3e-option v-for="f in MORE_FILTERS" :key="f" :value="f">{{ filterLabel(f) }} · {{ countOf(f)
                    }}</m3e-option>
                  </template>
                </m3e-dropdown>
                <m3e-input-chip v-if="sectorFilter" class="sector-filter-chip" variant="tonal" removable
                  remove-label="清除板块筛选" @remove="sectorFilter = ''; ensureSelectedVisible()">
                  <span class="material-symbols-rounded" slot="icon" aria-hidden="true">filter_alt</span>
                  板块：{{ sectorName(sectorFilter) }}
                </m3e-input-chip>
                <span class="grow"></span>
                <m3e-dropdown class="sort-select" label="排序" hide-label hide-subscript="always" :value="sortBy"
                  @change="setSort($event.target.value || sortBy)">
                  <template v-if="toolbarDdReady">
                    <m3e-option v-for="o in SORT_OPTIONS" :key="o.value" :value="o.value">{{ o.label }}</m3e-option>
                  </template>
                </m3e-dropdown>
              </div>
            </div>

            <div class="split">
              <!-- 列表 -->
              <div class="list">
                <EmptyState v-if="!visible.length"
                  :icon="search.trim() ? 'search_off' : tasks.length ? 'filter_alt_off' : 'checklist'"
                  :title="search.trim() ? '没有匹配的任务' : filter === 'archived' ? '暂无归档任务' : tasks.length ? '没有该状态的任务' : '暂无任务'" />
                <m3e-selection-list v-else variant="segmented" hide-selection-indicator class="task-list"
                  aria-label="任务列表" @change="pickTask($event.target.value)">
                  <m3e-list-option v-for="t in visible" :key="t.id" :value="t.id" :selected="selectedId === t.id"
                    class="tk-item nav-item">
                    <span class="tk-item-top">
                      <span class="ttl">
                        <span v-if="taskCategory(t)" class="tk-cat" role="img" :title="`分类：${taskCategory(t)}`"
                          :aria-label="`分类：${taskCategory(t)}`">
                          <span class="material-symbols-rounded" aria-hidden="true">{{ CATEGORY_ICONS[taskCategory(t)]
                            ||
                            "label"
                          }}</span>
                        </span>
                        <span class="tk-ttl-text">{{ taskTitle(t) }}</span>
                      </span>
                      <span class="trail">
                        <span v-if="t.archived" class="material-symbols-rounded tk-archived" title="已归档"
                          aria-label="已归档">archive</span>
                        <StatusChip plain class="status-pill" :tone="statusOf(t.status).cls"
                          :icon="statusOf(t.status).icon" :title="statusOf(t.status).label"
                          :aria-label="statusOf(t.status).label">{{
                            statusOf(t.status).label }}</StatusChip>
                      </span>
                    </span>
                    <span slot="supporting-text" class="tmeta tk-meta" :title="taskListHiddenTitle(t)">
                      <span v-if="showGoalLine(t)" class="tk-goal">{{ goalSummary(t.goal, 64) }}</span>
                      <span class="tk-meta-line">
                        <span>#{{ t.id }} · {{ agentName(t.agent) }}</span>
                      </span>
                      <span class="tk-sub">
                        <span class="tk-metrics">
                          <span v-if="t.acceptance.length" class="tk-metric">
                            <span class="material-symbols-rounded tk-m-icon" aria-hidden="true">fact_check</span>
                            {{ taskAcceptanceDone(t) }}/{{ t.acceptance.length }}
                          </span>
                          <span v-if="t.changed_files?.length" class="tk-metric">
                            <span class="material-symbols-rounded tk-m-icon" aria-hidden="true">description</span>
                            {{ t.changed_files.length }}
                          </span>
                        </span>
                        <span class="tk-time" :title="fullTime(t.updated_at)">{{ ago(t.updated_at) }}</span>
                      </span>
                    </span>
                  </m3e-list-option>
                </m3e-selection-list>
              </div>

              <!-- 详情 -->
              <div class="detail-col">
                <m3e-card v-if="sel" :key="sel.id" class="detail">
                  <div class="detail-fixed">
                    <div class="detail-head">
                      <div class="grow">
                        <h3>
                          <span v-if="taskCategory(sel)" class="tk-cat" role="img" :title="`分类：${taskCategory(sel)}`"
                            :aria-label="`分类：${taskCategory(sel)}`">
                            <span class="material-symbols-rounded" aria-hidden="true">{{
                              CATEGORY_ICONS[taskCategory(sel)]
                              ||
                              "label" }}</span>
                          </span>
                          {{ taskTitle(sel) }}
                        </h3>
                        <div class="detail-sub">
                          <span v-if="sel.archived" class="tk-arch-tag">
                            <span class="material-symbols-rounded" aria-hidden="true">archive</span>已归档
                            <template v-if="sel.archived_at"> · {{ fullTime(sel.archived_at) }}</template>
                          </span>
                          <span class="mono tiny">#{{ sel.id }}</span>
                        </div>
                      </div>
                      <StatusChip plain class="status-pill" :tone="statusOf(sel.status).cls"
                        :icon="statusOf(sel.status).icon" :title="statusOf(sel.status).label"
                        :aria-label="statusOf(sel.status).label">{{ statusOf(sel.status).label
                        }}</StatusChip>
                    </div>

                    <div v-if="sel.last_error || ['failed', 'terminated'].includes(sel.status)" class="detail-alert"
                      :class="{ bad: !!sel.last_error || sel.status === 'failed' }" role="status">
                      <span class="material-symbols-rounded" aria-hidden="true">{{
                        sel.last_error || sel.status === "failed" ? "error" : "warning" }}</span>
                      <div class="grow detail-alert-text">
                        <b>{{
                          sel.last_error
                            ? sel.status === "failed"
                              ? "执行失败"
                              : "最近一次错误"
                            : "执行已中断"
                        }}</b>
                        <span class="tiny">{{
                          sel.last_error || "上一次执行被中断或取消，可使用「继续会话」或重新派发。"
                        }}</span>
                      </div>
                    </div>

                    <div class="row action-row">
                      <!-- 草稿：主动作是继续编辑；派发在弹窗里确认 -->
                      <template v-if="sel.status === 'draft'">
                        <m3e-button variant="filled" :disabled="!canEditTask(sel)" title="继续编辑草稿"
                          @click="startEdit(sel)">
                          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">edit</span>
                          继续编辑
                        </m3e-button>
                        <m3e-button variant="tonal" :disabled="!canDispatchTask(sel)" :title="dispatchBlockReason(sel)"
                          @click="askDispatch(sel)">
                          <span class="material-symbols-rounded" slot="icon" :class="{ spin: isPrimaryBusy(sel.id) }"
                            aria-hidden="true">{{ isPrimaryBusy(sel.id) ? "progress_activity" :
                              dispatchActionOf(sel).icon
                            }}</span>
                          {{ isPrimaryBusy(sel.id) ? dispatchBusyLabel(sel) : dispatchActionOf(sel).label }}
                        </m3e-button>
                      </template>
                      <m3e-button v-else-if="showPrimaryDispatch(sel) || isPrimaryBusy(sel.id)" variant="filled"
                        :disabled="!canDispatchTask(sel)" :title="dispatchBlockReason(sel)" @click="askDispatch(sel)">
                        <span class="material-symbols-rounded" slot="icon" :class="{ spin: isPrimaryBusy(sel.id) }"
                          aria-hidden="true">{{ isPrimaryBusy(sel.id) ? "progress_activity" : dispatchActionOf(sel).icon
                          }}</span>
                        {{ isPrimaryBusy(sel.id) ? dispatchBusyLabel(sel) : dispatchActionOf(sel).label }}
                      </m3e-button>
                      <m3e-button v-if="sel.status === 'running'" variant="tonal" :disabled="!!cancelling[sel.id]"
                        :title="cancelling[sel.id] ? '正在停止 Agent 进程' : '中止执行，保留会话'" @click="cancelTask(sel)">
                        <span class="material-symbols-rounded" slot="icon" :class="{ spin: !!cancelling[sel.id] }"
                          aria-hidden="true">{{ cancelling[sel.id] ? "progress_activity" : "stop_circle" }}</span>
                        {{ cancelling[sel.id] ? "取消中…" : "取消执行" }}
                      </m3e-button>
                      <m3e-button v-if="canResume(sel) || isResumeBusy(sel.id)" variant="tonal"
                        :disabled="!canResumeAgent(sel) || taskBusy(sel.id)"
                        :title="isResumeBusy(sel.id) ? '正在继续上次会话' : canResumeAgent(sel) ? '沿用原会话继续执行' : resumeBlockReason(sel)"
                        @click="askResume(sel)">
                        <span class="material-symbols-rounded" slot="icon" :class="{ spin: isResumeBusy(sel.id) }"
                          aria-hidden="true">{{ isResumeBusy(sel.id) ? "progress_activity" : "resume" }}</span>
                        {{ isResumeBusy(sel.id) ? "继续中…" : "继续会话" }}
                      </m3e-button>
                      <m3e-button v-if="useRedispatchFallback(sel) || isRedispatchBusy(sel.id)" variant="tonal"
                        :disabled="taskBusy(sel.id) || (!isRedispatchBusy(sel.id) && !canRedispatch(sel))"
                        :title="isRedispatchBusy(sel.id) ? '正在重新派发' : redispatchFallbackReason(sel)"
                        @click="askRedispatch(sel)">
                        <span class="material-symbols-rounded" slot="icon" :class="{ spin: isRedispatchBusy(sel.id) }"
                          aria-hidden="true">{{ isRedispatchBusy(sel.id) ? "progress_activity" : "restart_alt" }}</span>
                        {{ isRedispatchBusy(sel.id) ? "重新派发中…" : "重新派发" }}
                      </m3e-button>
                      <m3e-icon-button v-if="sel.status === 'review' && sel.branch" variant="outlined"
                        aria-label="合并到主分支" :title="isMerging(sel.id) ? '合并中' : '合并到主分支'"
                        :disabled="isMerging(sel.id) || isCommitting(sel.id) || isDispatching(sel.id)"
                        @click="mergeTask(sel)">
                        <span class="material-symbols-rounded" :class="{ spin: isMerging(sel.id) }"
                          aria-hidden="true">{{
                            isMerging(sel.id) ? "progress_activity" : "merge" }}</span>
                      </m3e-icon-button>
                      <m3e-icon-button v-if="sel.status === 'review' && sel.branch" variant="standard" aria-label="提交"
                        :title="isCommitting(sel.id) ? '提交中' : '提交'"
                        :disabled="isCommitting(sel.id) || isMerging(sel.id) || isDispatching(sel.id)"
                        @click="commitTask(sel)">
                        <span class="material-symbols-rounded" :class="{ spin: isCommitting(sel.id) }"
                          aria-hidden="true">{{
                            isCommitting(sel.id) ? "progress_activity" : "commit" }}</span>
                      </m3e-icon-button>
                      <m3e-icon-button v-if="canMarkComplete(sel.status) && !isDispatching(sel.id)" variant="standard"
                        aria-label="标记完成" title="标记完成" :disabled="isCompleting(sel.id) || isDispatching(sel.id)"
                        @click="markCompleteTask(sel)">
                        <span class="material-symbols-rounded" :class="{ spin: isCompleting(sel.id) }"
                          aria-hidden="true">{{
                            isCompleting(sel.id) ? "progress_activity" : "task_alt" }}</span>
                      </m3e-icon-button>
                      <m3e-icon-button variant="standard" aria-label="查看活动" title="查看活动" @click="openActivity(sel)">
                        <span class="material-symbols-rounded" aria-hidden="true">timeline</span>
                      </m3e-icon-button>
                      <span class="grow"></span>
                      <m3e-icon-button variant="standard" :aria-label="sel.archived ? '取消归档' : '归档'"
                        :title="sel.status === 'running' ? '执行中的任务不能归档' : sel.archived ? '取消归档' : '归档'"
                        :disabled="archiveBusy || sel.status === 'running' || isDispatching(sel.id)"
                        @click="archiveTasks(sel.id, !sel.archived)">
                        <span class="material-symbols-rounded" aria-hidden="true">{{ sel.archived ? "unarchive" :
                          "archive"
                        }}</span>
                      </m3e-icon-button>
                      <m3e-icon-button v-if="sel.status !== 'draft' && !['merged', 'completed'].includes(sel.status)"
                        variant="standard" aria-label="编辑" :title="canEditTask(sel) ? '编辑' : '任务处理中，暂不可编辑'"
                        :disabled="!canEditTask(sel)" @click="startEdit(sel)">
                        <span class="material-symbols-rounded" aria-hidden="true">edit</span>
                      </m3e-icon-button>
                      <m3e-icon-button variant="standard" aria-label="删除" title="删除" :disabled="taskBusy(sel.id)"
                        @click="removeTask(sel)">
                        <span class="material-symbols-rounded" aria-hidden="true">delete</span>
                      </m3e-icon-button>
                    </div>

                    <div v-if="sel.merge_state" class="resolve-banner">
                      <m3e-loading-indicator v-if="sel.status === 'running'" class="resolve-banner-loader"
                        aria-label="正在解决冲突"></m3e-loading-indicator>
                      <span v-else class="material-symbols-rounded" aria-hidden="true">{{
                        sel.status === "failed" ? "error" : "call_merge" }}</span>
                      <div class="grow resolve-banner-text">
                        <b>解决冲突中</b>
                        <span class="tiny">已解决 {{ Math.max(0, selResolveConflicts.length - selResolveUnresolved.length)
                        }} /
                          {{
                            selResolveConflicts.length }}</span>
                        <div v-if="selResolveUnresolved.length" class="tiny mono resolve-banner-files">
                          未解决：{{ selResolveUnresolved.join("、") }}
                        </div>
                      </div>
                      <m3e-button variant="outlined" size="small" :disabled="!!abortingResolve[sel.id]"
                        @click="abortResolve(sel)">
                        <m3e-loading-indicator v-if="abortingResolve[sel.id]" slot="icon"
                          class="resolve-banner-btn-loader" aria-hidden="true"></m3e-loading-indicator>
                        <span v-else class="material-symbols-rounded" slot="icon" aria-hidden="true">undo</span>
                        {{ abortingResolve[sel.id] ? "放弃中…" : "放弃解决" }}
                      </m3e-button>
                    </div>

                  </div>

                  <m3e-tabs class="detail-tabs" variant="primary" aria-label="任务详情分区">
                    <m3e-tab v-for="t in detailTabs" :key="t.value" :for="`task-tab-${t.value}`"
                      :selected="detailTab === t.value" @click="detailTab = t.value">
                      {{ t.label }}
                    </m3e-tab>

                    <!-- 回复：按轮次从新到旧 -->
                    <m3e-tab-panel v-if="hasReply" id="task-tab-reply" class="detail-panel scroll-y">
                      <!-- 回复卡片：只展示最新一轮回答，不展示权限审批 / 工具调用等过程信息 -->
                      <m3e-list variant="segmented">
                        <m3e-list-item>
                          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">forum</span>
                          回复
                          <m3e-icon-button v-if="selFinalReply" slot="trailing" variant="standard" size="extra-small"
                            aria-label="复制" @click="copyReplyText(selFinalReply)">
                            <span class="material-symbols-rounded" aria-hidden="true">content_copy</span>
                          </m3e-icon-button>
                          <div slot="supporting-text" class="tab-block">
                            <p v-if="selOutcomeError" class="err" style="margin: 0">
                              {{ selOutcomeError }}
                            </p>
                            <MarkdownView v-if="selFinalReply" class="answer big" :source="selFinalReply" />
                            <p v-else-if="selResult && !selOutcomeError" class="quiet">无文字回复</p>
                            <p v-else-if="!selResult && sel.status === 'running'" class="quiet">执行中</p>
                            <p v-else-if="!selResult" class="quiet">暂无回复</p>
                            <p v-if="sel.last_error && !selOutcomeError" class="err" style="margin: 0">{{ sel.last_error
                            }}</p>
                          </div>
                        </m3e-list-item>

                        <m3e-list-action v-if="selReplyEntries.length" class="reply-more-item nav-item"
                          @click="openReplyHistory">
                          查看全部消息
                          <span slot="supporting-text" class="tiny">
                            共 {{ selReplyEntries.length }} 轮 · 从新到旧
                          </span>
                          <ItemArrow slot="trailing" />
                        </m3e-list-action>
                      </m3e-list>

                      <m3e-list variant="segmented">
                        <m3e-list-item>
                          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">change_history</span>
                          改动文件 · {{ sel.changed_files?.length || 0 }}
                          <div slot="supporting-text" class="tab-block">
                            <div v-if="sel.changed_files?.length" class="file-strip">
                              <span v-for="f in (sel.changed_files || []).slice(0, 4)" :key="f" class="file-chip"
                                :title="f">
                                <span class="material-symbols-rounded" aria-hidden="true">description</span>{{
                                  baseName(f) }}
                              </span>
                              <span v-if="sel.changed_files.length > 4" class="file-more">
                                +{{ sel.changed_files.length - 4 }}
                              </span>
                            </div>
                            <p v-else class="quiet">无改动</p>
                          </div>
                        </m3e-list-item>
                      </m3e-list>

                      <!-- 知识候选：任务完成后的通知与判断留在任务内，确认后才写入知识库 -->
                      <m3e-list v-if="sel.knowledge_candidate" variant="segmented">
                        <m3e-list-item>
                          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">library_books</span>
                          知识候选
                          <StatusChip slot="trailing" plain class="status-pill" tone="warn" icon="pending_actions"
                            title="待确认" aria-label="待确认" />
                          <div slot="supporting-text" class="tab-block kb-cand">
                            <MarkdownView class="kb-cand-text" :source="sel.knowledge_candidate.text" />
                            <div class="row kb-cand-actions">
                              <m3e-button variant="filled" size="extra-small" :disabled="!!confirmingKb[sel.id]"
                                @click="confirmCandidate(sel, 'norm')">
                                <span class="material-symbols-rounded" slot="icon"
                                  :class="{ spin: !!confirmingKb[sel.id] }" aria-hidden="true">{{ confirmingKb[sel.id] ?
                                    "progress_activity" : "rule" }}</span>
                                存规范
                              </m3e-button>
                              <m3e-button variant="tonal" size="extra-small" :disabled="!!confirmingKb[sel.id]"
                                @click="confirmCandidate(sel, 'consensus')">
                                <span class="material-symbols-rounded" slot="icon"
                                  :class="{ spin: !!confirmingKb[sel.id] }" aria-hidden="true">{{ confirmingKb[sel.id] ?
                                    "progress_activity" : "handshake" }}</span>
                                存为共识
                              </m3e-button>
                              <m3e-button variant="text" size="extra-small" @click="dismissCandidate(sel)">
                                <span class="material-symbols-rounded" slot="icon" aria-hidden="true">close</span>
                                忽略
                              </m3e-button>
                            </div>
                          </div>
                        </m3e-list-item>
                      </m3e-list>

                    </m3e-tab-panel>


                    <!-- 概览：Agent 信息（只读）+ 提示词 + 验收标准 -->
                    <m3e-tab-panel id="task-tab-overview" class="detail-panel scroll-y">
                      <m3e-list variant="segmented">
                        <m3e-list-item>
                          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">smart_toy</span>
                          Agent 信息
                          <StatusChip v-if="taskCategory(sel)" slot="trailing" tone="neutral">
                            {{ taskCategory(sel) }}
                          </StatusChip>
                        </m3e-list-item>
                        <m3e-list-action v-if="sel.branch" class="branch-nav-item nav-item" @click="go('branches')">
                          分支
                          <span slot="supporting-text" class="branch-sub">
                            <span class="branch-line mono" :title="sel.branch">{{ sel.branch }}</span>
                          </span>
                          <ItemArrow slot="trailing" />
                        </m3e-list-action>
                        <m3e-list-item v-if="sel.worktree">
                          Worktree
                          <span slot="supporting-text" class="branch-line mono" :title="sel.worktree">{{ sel.worktree
                          }}</span>
                        </m3e-list-item>

                        <m3e-list-item v-for="m in selWorkRows" :key="m.k">
                          {{ m.k }}
                          <span slot="supporting-text" class="meta-val meta-sub" :title="m.title || undefined">{{ m.v
                          }}</span>
                        </m3e-list-item>

                      </m3e-list>

                      <m3e-list variant="segmented">
                        <m3e-list-item>
                          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">subject</span>
                          提示词
                        </m3e-list-item>
                        <m3e-list-item>
                          <MarkdownView class="goal" :source="sel.goal || '（无任务说明）'" />
                        </m3e-list-item>
                      </m3e-list>

                      <m3e-list v-if="sel.acceptance.length" variant="segmented">
                        <m3e-list-item>
                          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">fact_check</span>
                          验收标准
                          <span slot="trailing" class="tiny">
                            {{sel.acceptance.filter((a) => a.done).length}}/{{ sel.acceptance.length }}
                          </span>
                          <div slot="supporting-text" class="tab-block acc-block">
                            <div v-for="(a, i) in sel.acceptance" :key="i" class="acc-line" :class="{ done: a.done }"
                              :title="a.note ? `AI 验证：${a.note}` : ''"
                              @click="!taskBusy(sel.id) && toggleAcceptance(sel, i)">
                              <m3e-checkbox :checked="a.done" :disabled="taskBusy(sel.id)" @click.stop
                                @change="toggleAcceptance(sel, i)"></m3e-checkbox>
                              <MarkdownView class="atext" :source="a.text" inline :links="false" />
                              <span v-if="a.note" class="tiny acc-note">{{ a.note }}</span>
                            </div>
                          </div>
                        </m3e-list-item>
                      </m3e-list>

                      <m3e-list v-if="selRefs.length" variant="segmented">
                        <m3e-list-item>
                          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">link</span>
                          引用任务
                          <span slot="trailing" class="tiny">{{ selRefs.length }}</span>
                        </m3e-list-item>
                        <m3e-list-item v-for="r in selRefs" :key="r.id" class="ref-item nav-item" @click="openTask(r)">
                          <span class="ref-title" :title="refContent(r)">{{ refContent(r) }}</span>
                          <span slot="supporting-text" class="ref-meta">
                            <StatusChip plain class="status-pill" :tone="statusOf(r.status).cls"
                              :icon="statusOf(r.status).icon" :title="statusOf(r.status).label"
                              :aria-label="statusOf(r.status).label" />
                            <span class="mono" :title="`#${r.id}`">#{{ r.id }}</span>
                            <span v-if="r.agent" class="ref-agent" :title="agentName(r.agent)">{{ agentName(r.agent)
                            }}</span>
                          </span>
                          <ItemArrow slot="trailing" />
                        </m3e-list-item>
                      </m3e-list>

                      <m3e-list v-if="sel.resolved_by || selReferencedBy.length" variant="segmented">
                        <m3e-list-item>
                          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">hub</span>
                          关联任务
                          <span slot="trailing" class="tiny">{{ selReferencedBy.length }}</span>
                        </m3e-list-item>
                        <m3e-list-item v-if="sel.resolved_by" class="ref-item nav-item"
                          @click="resolverOf(sel.resolved_by) && openTask(resolverOf(sel.resolved_by))">
                          <span class="ref-title" :title="resolverLine(sel)">{{ resolverLine(sel) }}</span>
                          <span slot="supporting-text" class="ref-meta">
                            <StatusChip v-if="resolverOf(sel.resolved_by)" plain class="status-pill"
                              :tone="statusOf(resolverOf(sel.resolved_by).status).cls"
                              :icon="statusOf(resolverOf(sel.resolved_by).status).icon"
                              :title="statusOf(resolverOf(sel.resolved_by).status).label"
                              :aria-label="statusOf(resolverOf(sel.resolved_by).status).label" />
                            <span class="mono" :title="`#${sel.resolved_by}`">#{{ sel.resolved_by }}</span>
                            <span v-if="resolverOf(sel.resolved_by)?.agent" class="ref-agent"
                              :title="agentName(resolverOf(sel.resolved_by).agent)">{{
                                agentName(resolverOf(sel.resolved_by).agent) }}</span>
                          </span>
                          <ItemArrow v-if="resolverOf(sel.resolved_by)" slot="trailing" />
                        </m3e-list-item>
                        <m3e-list-item v-for="r in selReferencedBy" :key="r.id" class="ref-item nav-item"
                          @click="openTask(r)">
                          <span class="ref-title" :title="refContent(r)">{{ refContent(r) }}</span>
                          <span slot="supporting-text" class="ref-meta">
                            <StatusChip plain class="status-pill" :tone="statusOf(r.status).cls"
                              :icon="statusOf(r.status).icon" :title="statusOf(r.status).label"
                              :aria-label="statusOf(r.status).label" />
                            <span class="mono" :title="`#${r.id}`">#{{ r.id }}</span>
                            <span v-if="r.agent" class="ref-agent" :title="agentName(r.agent)">{{ agentName(r.agent)
                            }}</span>
                          </span>
                          <ItemArrow slot="trailing" />
                        </m3e-list-item>
                      </m3e-list>
                    </m3e-tab-panel>

                    <!-- 工作：涉及板块 + 工作状态 -->
                    <m3e-tab-panel id="task-tab-work" class="detail-panel scroll-y">
                      <m3e-list variant="segmented">
                        <m3e-list-item>
                          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">view_module</span>
                          涉及板块
                          <div slot="supporting-text" class="tab-block">
                            <p v-if="isInquiryCategory(taskCategory(sel))" class="quiet">
                              询问任务只回答问题，不修改文件
                            </p>
                            <div v-else class="chips">
                              <StatusChip v-for="sid in taskSectors(sel)" :key="sid" tone="accent">
                                {{ sectorName(sid) }}
                              </StatusChip>
                              <span v-if="!taskSectors(sel).length" class="quiet">
                                {{ sel.sector_mode === "agent" ? "由 Agent 评估决定" : "不限（整个项目）" }}
                              </span>
                            </div>
                          </div>
                        </m3e-list-item>

                        <m3e-list-item v-if="sel.sector_mode === 'agent' && !isInquiryCategory(taskCategory(sel))">
                          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">psychology</span>
                          Agent 板块建议
                          <StatusChip slot="trailing" plain class="status-pill" :tone="sectorApprovalMeta(sel).cls"
                            :icon="sectorApprovalMeta(sel).icon" :title="sectorApprovalMeta(sel).label"
                            :aria-label="sectorApprovalMeta(sel).label" />
                          <div v-if="sel.proposal || !sel.sector_approved" slot="supporting-text"
                            class="tab-block proposal-block">
                            <template v-if="sel.proposal">
                              <div class="chips">
                                <StatusChip v-for="sid in sel.proposal.sectors" :key="sid" tone="accent">
                                  {{ sectorName(sid) }}
                                </StatusChip>
                                <span v-if="!sel.proposal.sectors.length" class="tiny">整个项目</span>
                              </div>
                              <MarkdownView v-if="sel.proposal.raw" class="proposal-raw tiny"
                                :source="sel.proposal.raw" />
                            </template>
                            <div v-if="!sel.sector_approved" class="row proposal-actions">
                              <m3e-button v-if="!sel.proposal" variant="filled" size="extra-small"
                                :disabled="taskBusy(sel.id)" @click="propose(sel)">
                                <span class="material-symbols-rounded" slot="icon"
                                  :class="{ spin: isPrimaryBusy(sel.id) }" aria-hidden="true">{{ isPrimaryBusy(sel.id) ?
                                    "progress_activity" : "psychology" }}</span>
                                {{ isPrimaryBusy(sel.id) ? dispatchBusyLabel(sel) : "Agent 评估" }}
                              </m3e-button>
                              <template v-else>
                                <m3e-button variant="filled" size="extra-small" :disabled="!canDispatchTask(sel)"
                                  :title="dispatchBlockReason(sel)" @click="askDispatch(sel)">
                                  <span class="material-symbols-rounded" slot="icon"
                                    :class="{ spin: isPrimaryBusy(sel.id) }" aria-hidden="true">{{ isPrimaryBusy(sel.id)
                                      ?
                                      "progress_activity" : "play_arrow" }}</span>
                                  {{ isPrimaryBusy(sel.id) ? dispatchBusyLabel(sel) : "批准开工" }}
                                </m3e-button>
                                <m3e-button variant="outlined" size="extra-small" :disabled="taskBusy(sel.id)"
                                  @click="propose(sel)">
                                  <span class="material-symbols-rounded" slot="icon" aria-hidden="true">autorenew</span>
                                  重新评估
                                </m3e-button>
                              </template>
                            </div>
                          </div>
                        </m3e-list-item>
                      </m3e-list>

                      <m3e-list variant="segmented">
                        <m3e-list-item>
                          <StatusChip slot="leading" plain class="status-pill" :tone="statusOf(sel.status).cls"
                            :icon="statusOf(sel.status).icon" :title="statusOf(sel.status).label"
                            :aria-label="statusOf(sel.status).label" />
                          工作状态
                          <span slot="supporting-text" class="tiny">
                            {{
                              sel.status === "running"
                                ? "Agent 正在执行"
                                : sel.updated_at
                                  ? `最后更新 ${ago(sel.updated_at)}`
                                  : ""
                            }}
                          </span>

                          <m3e-button variant="outlined" size="small" slot="trailing" :disabled="sendingInterject"
                            @click="askInterject(sel)">
                            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">edit_note</span>
                            发送补充信息
                          </m3e-button>
                        </m3e-list-item>

                        <m3e-list-item v-if="sel.status === 'running'">
                          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">radar</span>
                          实时动态
                          <div slot="supporting-text" class="tab-block live-block">
                            <div class="live-panel">
                              <div class="live-head">
                                <m3e-loading-indicator class="live-run" aria-label="正在执行"></m3e-loading-indicator>
                                <span class="live-stage grow">{{ selLiveStatus }}</span>
                                <span class="live-agent tiny" :title="agentName(sel.agent)">{{ agentName(sel.agent)
                                }}</span>
                                <span class="mono tiny">{{ selLiveElapsed }}</span>
                              </div>
                              <div v-if="selLive && selLive.asking" class="live-asking">
                                <span class="material-symbols-rounded" aria-hidden="true">question_answer</span>
                                <span class="grow">{{ selLive.asking }}</span>
                              </div>
                            </div>
                          </div>
                        </m3e-list-item>

                        <m3e-list-item v-if="selLiveActive && selLive && selLiveReplySegsDesc.length">
                          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">forum</span>
                          实时回复
                          <div slot="supporting-text" class="tab-block">
                            <div class="live-box">
                              <MarkdownView class="live-reply" :source="selLiveReplySegsDesc[0]" streaming />
                            </div>
                            <template v-if="selLiveEarlierReplies.length">
                              <div class="live-more">
                                <m3e-button variant="text" size="small" @click="liveReplyOpen = !liveReplyOpen">
                                  <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{
                                    liveReplyOpen ? "expand_less" : "expand_more" }}</span>
                                  {{ liveReplyOpen ? "收起" : `展开前 ${selLiveEarlierReplies.length} 轮` }}
                                </m3e-button>
                              </div>
                              <template v-if="liveReplyOpen">
                                <template v-for="(seg, i) in selLiveEarlierReplies" :key="`rseg-${i}`">
                                  <m3e-divider class="reply-divider"></m3e-divider>
                                  <div class="live-box">
                                    <MarkdownView class="live-reply" :source="seg" streaming />
                                  </div>
                                </template>
                              </template>
                            </template>
                          </div>
                        </m3e-list-item>

                        <m3e-list-item v-if="selLiveActive">
                          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">timeline</span>
                          过程事件
                          <span v-if="selLiveTimelineTotal" slot="trailing" class="tiny">{{ selLiveTimelineTotal
                          }}</span>
                          <div slot="supporting-text" class="tab-block">
                            <div v-if="selLiveTimeline.length" class="live-timeline">
                              <div v-for="e in selLiveTimelineShown" :key="e.key" class="live-ev">
                                <span class="live-etime mono">{{ fmtTime(e.ts) }}</span>
                                <StatusChip :tone="kindCls(e.kind)" class="live-chip">{{ kindLabel(e.kind) }}
                                </StatusChip>
                                <span class="live-etext" :title="e.text">{{ e.text }}</span>
                              </div>
                            </div>
                            <p v-else class="quiet">暂无事件</p>
                            <div v-if="selLiveTimelineTotal > LIVE_EVENTS_PREVIEW" class="live-more">
                              <m3e-button variant="text" size="small" @click="liveEventsOpen = !liveEventsOpen">
                                <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{
                                  liveEventsOpen ? "expand_less" : "expand_more" }}</span>
                                {{ liveEventsOpen ? "收起" : `展开全部 ${selLiveTimelineTotal} 条` }}
                              </m3e-button>
                            </div>
                          </div>
                        </m3e-list-item>

                        <m3e-list-item v-if="selLiveActive && selLive && selLive.thought">
                          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">psychology</span>
                          思考过程
                          <div slot="supporting-text" class="tab-block">
                            <template v-if="selThoughtExpandable">
                              <p v-if="!liveThoughtOpen" class="live-thought-preview">{{ selThoughtPreview }}</p>
                              <div v-else class="live-box">
                                <MarkdownView class="live-thought" :source="selLive.thought" streaming />
                              </div>
                              <div class="live-more">
                                <m3e-button variant="text" size="small" @click="liveThoughtOpen = !liveThoughtOpen">
                                  <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{
                                    liveThoughtOpen ? "expand_less" : "expand_more" }}</span>
                                  {{ liveThoughtOpen ? "收起" : "展开全文" }}
                                </m3e-button>
                              </div>
                            </template>
                            <div v-else class="live-box">
                              <MarkdownView class="live-thought" :source="selLive.thought" streaming />
                            </div>
                          </div>
                        </m3e-list-item>
                      </m3e-list>
                    </m3e-tab-panel>
                  </m3e-tabs>
                </m3e-card>

                <EmptyState v-else icon="checklist" title="暂无任务" />
              </div>
            </div>
          </template>
        </template>
      </template>

      <!-- 未配置测试门禁：警告确认后仍可合并 -->
      <AppDialog :open="!!gateWarn" alert dismissible max-width="460px" @close="gateWarn = null">
        <template #header>
          <div class="dlg-title">未配置测试门禁</div>
          <div class="dlg-sub">{{ gateWarnTitle }}</div>
        </template>
        <p class="dlg-text">
          当前项目尚未配置检查 / 测试命令，合并前不会自动运行验证。仍要合并到主分支吗？
        </p>
        <template #actions>
          <m3e-button variant="text" @click="gateWarn = null">
            <m3e-dialog-action return-value="cancel">取消</m3e-dialog-action>
          </m3e-button>
          <m3e-button variant="filled" @click="confirmGateWarn">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">merge</span>
            <m3e-dialog-action return-value="merge">仍然合并</m3e-dialog-action>
          </m3e-button>
        </template>
      </AppDialog>

      <MergeDirtyDialog :open="!!mergeDlg" :branch="mergeDlg?.branch || ''" :overlap="mergeDlg?.overlap || []"
        :other-dirty="mergeDlg?.other_dirty || []" @cancel="mergeDlg = null" @confirm="confirmMergeDirty" />

      <!-- 全部消息：按轮次从新到旧分 Tab 展示 -->
      <AppDialog :open="replyHistoryOpen" dismissible width="680px" max-height="640px" aria-label="全部消息"
        @close="replyHistoryOpen = false">
        <template #header>
          <div class="dlg-title">全部消息</div>
          <div class="dlg-sub">共 {{ selReplyEntries.length }} 轮 · 从新到旧</div>
        </template>
        <div v-if="replyHistoryEntry" class="reply-history-body">
          <m3e-tabs class="reply-history-tabs density-3" variant="primary" aria-label="回复轮次">
            <m3e-tab v-for="(r, i) in selReplyEntries" :key="`rh-tab-${i}`" :selected="replyHistoryTab === i"
              @click="replyHistoryTab = i">
              第 {{ selReplyEntries.length - i }} 轮
            </m3e-tab>
          </m3e-tabs>
          <div class="reply-history-meta">
            <span class="tiny">{{ replyHistoryEntry.ts ? fullTime(replyHistoryEntry.ts) : "" }}</span>
            <span class="grow"></span>
            <m3e-icon-button variant="standard" size="extra-small" aria-label="复制这一轮"
              @click="copyReplyText(replyHistoryEntry.text)">
              <span class="material-symbols-rounded" aria-hidden="true">content_copy</span>
            </m3e-icon-button>
          </div>
          <div class="reply-history-content">
            <MarkdownView class="answer big" :source="replyHistoryEntry.text" />
          </div>
        </div>
        <template #actions>
          <m3e-button variant="text" @click="replyHistoryOpen = false">关闭</m3e-button>
        </template>
      </AppDialog>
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
  margin-bottom: 1rem;
}

.tasks-page.fixed-layout .detail-tabs {
  flex: 1 1 0;
  min-height: 0;
}

.tasks-page.fixed-layout .detail-panel {
  overscroll-behavior: contain;
}

/* 活动页（嵌入）：页头固定，左侧会话列表占满剩余高度并在内部滚动 */
.tasks-page.fixed-layout>.tasks-body>.act-embed {
  flex: 1 1 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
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

  .tasks-page.fixed-layout .detail {
    flex: none;
    height: auto;
  }

  .tasks-page.fixed-layout .detail-tabs {
    flex: none;
    min-height: auto;
  }

  .tasks-page.fixed-layout .detail-panel {
    overflow: visible;
  }

  .tasks-page.fixed-layout>.tasks-body>.act-embed {
    flex: none;
    overflow: visible;
  }
}

/* 执行中插话入口（位于「插话」list-item 内） */
.interject {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

/* 实时动态：tertiary-container 容器承载阶段文案、Agent、计时与等待回答提示 */
.live-block {
  gap: 8px;
}

.live-panel {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  padding: 10px 12px 0 0;
  border-radius: var(--r-md);
}

.live-head {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  font-size: 14px;
  line-height: 20px;
}

.live-head> :last-child {
  flex: none;
}

/* 计时 / Agent 名沿用 tertiary-container 的前景色，避免 .tiny 的弱化色对比不足 */
.live-panel .tiny {
  color: inherit;
}

.live-stage {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.live-agent {
  flex: 0 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  opacity: 0.8;
}

/* 运行中指示器：按原 8px 圆点占位缩放到与行高一致（16px），不撑破实时动态行 */
.live-run {
  --m3e-loading-indicator-container-size: 16px;
  --m3e-loading-indicator-active-indicator-size: 1rem;
  width: 16px;
  height: 16px;
  flex: none;
}

/* 首次进入（无缓存）时的骨架屏占满固定布局剩余高度 */
.tk-skeleton {
  flex: 1 1 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

/* 实时回复 / 思考过程：高度由折叠控制，不再设内部滚动，统一交给详情面板滚动 */
.live-box {
  flex: none;
  min-width: 0;
  max-width: 100%;
}

.live-box :deep(pre),
.live-box :deep(table) {
  max-width: 100%;
}

.live-box :deep(pre) {
  overflow-x: auto;
}

.live-thought,
.live-reply {
  display: block;
  min-width: 0;
  max-width: 100%;
  overflow-wrap: anywhere;
  word-break: break-word;
}

.live-thought {
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.live-thought-preview {
  margin: 0;
  display: -webkit-box;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
  line-clamp: 2;
  overflow: hidden;
  min-width: 0;
  max-width: 100%;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
  overflow-wrap: anywhere;
  word-break: break-word;
}

.live-reply {
  font-size: 14px;
  line-height: 20px;
  user-select: text;
}

.live-more {
  display: flex;
  align-items: center;
  min-width: 0;
}

/* 过程事件：时间 + 类型 chip + 单行摘要，沿用活动页事件行样式 */
.live-timeline {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.live-ev {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 6px 10px;
  border-radius: var(--r-sm);
  font-size: 12px;
  line-height: 16px;
  min-width: 0;
  color: var(--on-surface);
  transition: background var(--spring-effects);
}

.live-ev:hover {
  background: var(--surface-container-high);
}

.live-etime {
  flex: none;
  font-size: 11px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.live-chip {
  flex: none;
}

.live-etext {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  user-select: text;
}

/* 操作行在窄宽下换行，避免按钮挤压 */
.action-row {
  flex-wrap: wrap;
  gap: 8px;
  margin: 0.5rem 0;
}

.answer.big {
  max-height: none;
}

/* 详情 Tab 分区：密度只作用在 Tab 栏，面板内组件保持标准密度，避免 chip / 按钮被压扁 */
.detail-tabs>m3e-tab {
  --md-sys-density-scale: -3;
}

.tab-block {
  display: flex;
  flex-direction: column;
  gap: 8px;
  width: 100%;
  min-width: 0;
}

/* 状态徽标：无底色、图标+文字，按内容自适应宽度；仅图标时仍由 min-width 保持 24px 占位对齐 */
.status-pill {
  justify-content: center;
  min-width: 24px;
  padding: 0;
}

/* 详情页 list-item 化的信息行：行首小图标 + 标签 + 右对齐值 */
.meta-ic {
  flex: none;
  font-size: 18px;
  color: var(--on-surface-variant);
}

.meta-val {
  max-width: 100%;
  word-break: break-all;
  text-align: right;
  color: var(--on-surface);
  user-select: text;
}

.meta-sub {
  text-align: left;
  line-height: 18px;
}

.branch-nav-item {
  cursor: pointer;
}

.branch-line {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 13px;
  line-height: 20px;
}

.proposal-actions {
  flex-wrap: wrap;
  gap: 8px;
}

.proposal-raw {
  word-break: break-word;
  max-height: 120px;
  overflow-y: auto;
  color: var(--on-surface-variant);
  user-select: text;
}

/* 新建任务弹窗：板块按文件夹分组，组内 chip 正常横向换行 */
.sector-atlas {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 0;
  border-radius: 0;
  background: transparent;
}

.sector-folder {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}

.sector-folder-head {
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 0 2px;
  font-size: 12px;
  line-height: 16px;
  font-weight: 600;
  letter-spacing: 0.03em;
  color: var(--on-surface-variant);
}

.sector-folder-head .material-symbols-rounded {
  font-size: 14px;
}

.sector-folder-name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.sector-folder-count {
  margin-left: 2px;
  opacity: 0.72;
}

.sector-chips {
  gap: 8px;
  min-width: 0;
}

.sector-chip-meta {
  margin-left: 5px;
  font-size: 12px;
  opacity: 0.78;
}

/* 任务内的知识候选卡片 */
.kb-cand {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.kb-cand-ico {
  font-size: 20px;
  color: var(--primary);
}

.kb-cand-text {
  margin: 0;
  font-size: 14px;
  line-height: 20px;
  word-break: break-word;
  user-select: text;
}

.kb-cand-actions {
  flex-wrap: wrap;
  gap: 6px;
}

.ttl {
  font-size: 14px;
  line-height: 20px;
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
  line-height: 16px;
  min-width: 0;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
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

.detail-fixed {
  flex: none;
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 18px 20px 0;
}

.detail-panel {
  display: flex;
  flex-direction: column;
  align-self: stretch;
  gap: 14px;
  padding: 16px 20px 96px;
}

.detail-panel>m3e-list {
  flex: none;
  overflow: visible;
}

.detail-head {
  display: flex;
  align-items: flex-start;
  gap: 10px;
}

.detail-head h3 {
  margin: 0;
  min-width: 0;
  line-height: 28px;
  font-weight: 500;
  overflow-wrap: anywhere;
}

.goal {
  margin: 0;
  font-size: 14px;
  line-height: 20px;
  word-break: break-word;
  user-select: text;
}

/* 验收标准：所有验证项集中在一个 list-item 里，逐行勾选 */
.acc-block {
  gap: 2px;
}

.acc-line {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  min-width: 0;
  padding: 6px 8px;
  border-radius: var(--r-sm);
  cursor: pointer;
}

.acc-line:hover {
  background: var(--surface-container-high);
}

.acc-line m3e-checkbox {
  pointer-events: auto;
  flex: none;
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
  flex: 1 1 auto;
  min-width: 0;
}

.acc-line.done .atext {
  color: var(--on-surface-variant);
  text-decoration: line-through;
}

.acc-note {
  flex: 1 1 100%;
  color: var(--on-surface-variant);
  word-break: break-word;
  user-select: text;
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

/* 回复区分轮分割线 */
.reply-divider {
  margin: 4px 0;
}

.answer {
  margin: 0;
  font-family: inherit;
  font-size: 14px;
  line-height: 20px;
  word-break: break-word;
  max-height: 260px;
  overflow-y: auto;
  user-select: text;
}

.acc-check {
  font-size: 14px;
}

.model-field {
  margin: 12px 0;
}

/* 弹窗内引用任务：按钮弹出多选菜单 */
.ref-picker {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 8px;
  min-width: 0;
}

.ref-trigger {
  max-width: 100%;
}

.ref-trigger m3e-menu-trigger {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}

.ref-caret {
  font-size: 18px;
  margin-inline-end: -2px;
}

/* 询问分类提示：只读回答，不改文件也不涉及板块 */
.inq-note {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  margin: 0;
  padding: 8px 12px;
  border-radius: var(--r-md);
  background: var(--surface-container-low);
  color: var(--on-surface-variant);
  font-size: 12px;
  line-height: 16px;
}

.inq-note .material-symbols-rounded {
  flex: none;
  font-size: 16px;
}

.ref-menu {
  /* 菜单宽度必须显式给定：m3e 菜单项内部的 .wrapper 是 min-width:auto 的 flex 项，
     若只给 max-width，长标题会把 .wrapper 撑出菜单表面，导致文字溢出 */
  width: min(420px, calc(100vw - 48px));
  /* 极窄窗口下 min-width 也不能超过 视口 - 48px，否则菜单左右边缘会顶出窗口 */
  --m3e-menu-container-min-width: min(280px, calc(100vw - 48px));
  --m3e-menu-container-max-width: min(420px, calc(100vw - 48px));
  --m3e-menu-container-max-height: min(360px, calc(100vh - 160px));
}

/* 菜单项默认固定 44px 高（单行）；引用任务项是「标题 + 说明 + 编号/Agent」三行，
   必须放开高度，否则内容向上下各溢出 6px，被菜单的 paint containment 裁切并与相邻项重叠 */
.ref-menu m3e-menu-item-checkbox {
  display: block;
  height: auto;
  min-height: 0;
}

.ref-menu-main {
  display: flex;
  flex: 1 1 0;
  width: 0;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
  padding-block: 6px;
}

.ref-menu-status {
  display: inline-flex;
  align-items: center;
  justify-content: center;
}

.ref-menu :deep(.ref-menu-status .status-plain) {
  min-width: 0;
  min-height: 0;
}

.ref-menu :deep(.ref-menu-status .status-plain-icon) {
  font-size: 16px;
}

.ref-menu-title {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.ref-menu-content {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 12px;
  line-height: 16px;
  font-weight: 400;
  color: var(--on-surface-variant);
}

.ref-menu-meta {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  max-width: 100%;
  overflow: hidden;
  font-size: 12px;
  line-height: 16px;
  font-weight: 400;
  color: var(--on-surface-variant);
}

.ref-menu-meta .mono {
  flex: 0 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.ref-menu-agent {
  flex: 0 0 auto;
  min-width: 0;
  max-width: 40%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

m3e-menu-item-checkbox[checked] .ref-menu-content,
m3e-menu-item-checkbox[checked] .ref-menu-meta {
  color: inherit;
  opacity: 0.82;
}

.ref-item {
  min-width: 0;
}

.ref-title {
  display: block;
  width: 100%;
  max-width: 100%;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-weight: 500;
  font-variant-numeric: tabular-nums;
}

.ref-meta {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  max-width: 100%;
  overflow: hidden;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

/* #id / Agent 名都是不换行的长串：必须允许收缩并单行省略，否则长 #id 会把详情面板撑出横向滚动条 */
.ref-meta .mono {
  flex: 0 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.ref-agent {
  flex: 0 0 auto;
  min-width: 0;
  max-width: 35%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.branch-sub {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  min-width: 0;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.reply-more-item {
  cursor: pointer;
}

.reply-history-body {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
  min-height: 0;
}

.reply-history-tabs {
  flex: none;
  --m3e-tabs-container-color: transparent;
}

.reply-history-tabs.density-3 {
  --md-sys-density-scale: -3;
}

.reply-history-meta {
  display: flex;
  align-items: center;
  gap: 8px;
  flex: none;
}

.reply-history-content {
  min-width: 0;
  padding: 1px 2px;
}

.rel-note {
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}
</style>

<style scoped>
/* m3e 元素接入后的补充样式 */

/* 全局 .quiet / .err 为 13px，这里统一回 M3E 字阶（Body medium 14/20） */
.quiet,
.err {
  font-size: 14px;
  line-height: 20px;
}

.form-ta {
  display: block;
  flex: 1 1 auto;
  width: 100%;
  min-width: 0;
  margin: 0;
  padding: 12px 14px;
  border: none;
  border-radius: var(--r-xl);
  outline: none;
  resize: none;
  background: var(--surface);
  color: var(--on-surface);
  font-family: inherit;
  font-size: 16px;
  line-height: 24px;
  caret-color: var(--primary);
}

.form-input {
  display: block;
  width: 100%;
  min-width: 0;
  margin: 0;
  padding: 12px 14px;
  border: none;
  border-radius: var(--r-xl);
  outline: none;
  background: var(--surface);
  color: var(--on-surface);
  font-family: inherit;
  font-size: 16px;
  line-height: 24px;
  caret-color: var(--primary);
}

.form-ta::placeholder,
.form-input::placeholder {
  color: var(--on-surface-variant);
}

.form-ta:focus-visible,
.form-input:focus-visible {
  box-shadow: inset 0 0 0 2px var(--primary);
}

.acc-check {
  font-size: 14px;
}

.file-chip .material-symbols-rounded {
  font-size: 16px;
}

/* 任务列表项：分段列表，容器色 / 形状 / 文本色 / 选中态都走 m3e 的 list 令牌 */
.task-list {
  flex: none;
  overflow: visible;
  --m3e-segmented-list-item-container-color: var(--surface-container);
  --m3e-list-item-selected-container-color: var(--secondary-container);
  --m3e-list-item-selected-label-text-color: var(--on-secondary-container);
  --m3e-list-item-selected-supporting-text-color: var(--on-secondary-container);
  --m3e-list-item-selected-trailing-color: var(--on-secondary-container);
  --m3e-list-item-font-size: 14px;
  --m3e-list-item-line-height: 20px;
  --m3e-list-item-font-weight: 400;
  --m3e-list-item-tracking: normal;
}

.tk-item {
  flex: none;
}

.tk-item-top {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.trail {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  flex: none;
  margin-left: auto;
}

.tk-item .tmeta {
  margin-top: 4px;
}

/* 任务弹窗：内容拆成多个步骤，stepper 固定在弹窗头部，步骤内容在滚动区 */
.task-form {
  display: flex;
  flex-direction: column;
  min-width: 0;
  padding: 0 2px 20px;
  position: relative;
}

.task-stepper {
  min-width: 0;
  margin-top: 8px;
  --m3e-step-padding: 10px 10px;
  --m3e-step-icon-size: 20px;
  --m3e-step-icon-label-space: 6px;
  --m3e-step-icon-shape: var(--r-full);
  --m3e-step-divider-color: var(--outline-variant);
  --m3e-step-selected-icon-container-color: var(--primary);
  --m3e-step-selected-icon-color: var(--on-primary);
  --m3e-step-completed-icon-container-color: var(--secondary-container);
  --m3e-step-completed-icon-color: var(--on-secondary-container);
  --m3e-step-unselected-icon-container-color: var(--surface-container-highest);
  --m3e-step-unselected-icon-color: var(--on-surface-variant);
  --m3e-step-label-color: var(--on-surface);
}

.task-stepper m3e-step {
  --m3e-step-font-size: 13px;
  --m3e-step-line-height: 20px;
}

/* 弹窗内的分段 list：沿用页面其他详情区的 list-item 变体，只统一容器色与字号 */
.form-list {
  flex: none;
  overflow: visible;
  min-width: 0;
  --m3e-segmented-list-item-container-color: var(--surface-container-low);
  --m3e-list-item-font-size: 14px;
  --m3e-list-item-line-height: 20px;
  --m3e-list-item-font-weight: 400;
}

.form-item {
  min-width: 0;
}

.goal-item .form-ta {
  min-height: 132px;
}

.accept-item .form-ta {
  min-height: 104px;
}

.cat-note {
  display: flex;
  align-items: center;
  gap: 6px;
  margin: 0;
  padding: 0 4px;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.cat-note .material-symbols-rounded {
  font-size: 16px;
}

/* 任务弹窗左下角：无人值守模式开关 */
.dlg-foot-left {
  display: flex;
  align-items: center;
  gap: 12px;
  flex-wrap: wrap;
  min-width: 0;
}

.unattended-toggle {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  cursor: pointer;
  user-select: none;
}

.unattended-copy {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  min-width: 0;
}

.unattended-title {
  color: var(--on-surface);
}

.unattended-info {
  font-size: 18px;
  color: var(--on-surface-variant);
  cursor: help;
}

.accept-mode {
  align-self: flex-start;
  flex: none;
}

.accept-ai-tools {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  flex-wrap: wrap;
}

.accept-ai-tools .fl-hint {
  flex: 1 1 180px;
}

.accept-err {
  margin: 0;
}

.ref-selected {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
  max-width: 100%;
}

.ref-chip {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  max-width: 100%;
  box-sizing: border-box;
  padding: 6px 8px;
  border-radius: 8px;
  background: var(--surface-container-high, rgba(0, 0, 0, 0.04));
}

.ref-chip-text {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 13px;
  line-height: 18px;
}

.ref-chip-x {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 26px;
  height: 26px;
  padding: 0;
  border: 0;
  border-radius: 50%;
  background: transparent;
  color: var(--on-surface-variant);
  cursor: pointer;
}

.ref-chip-x:hover {
  background: var(--surface-container-highest, rgba(0, 0, 0, 0.08));
}

.step-block-hint {
  align-self: center;
  color: var(--on-surface-variant);
}

.fl-title {
  display: block;
  margin: 0;
  font: inherit;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.fl-hint {
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.fl-body {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  color: var(--on-surface);
  --m3e-form-field-width: 100%;
}

.agent-radios {
  display: flex;
  flex-wrap: nowrap;
  flex-direction: column;
  gap: 6px;
  --m3e-radio-container-size: 28px;
  --m3e-radio-icon-size: 18px;
}

.agent-radio {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  min-height: 32px;
  padding: 0 10px 0 1px;
  border-radius: var(--r-full);
  color: var(--on-surface);
  font-size: 13px;
  line-height: 18px;
  cursor: pointer;
  user-select: none;
  transition: background var(--dur-effects) var(--ease-effects), color var(--dur-effects) var(--ease-effects);
}

.agent-radio-name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.agent-hint {
  margin: 0;
  padding: 10px 12px;
  border-radius: var(--r-md);
  background: var(--well);
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.fl-body .sector-atlas {
  margin-top: 0;
}

/* 派发确认弹窗 */
.disp-body {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
  padding: 2px 2px 4px;
}

.disp-summary {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 14px 16px;
  border-radius: var(--r-md);
  background: var(--well);
}

.disp-row {
  display: flex;
  gap: 12px;
  align-items: baseline;
  min-width: 0;
}

.disp-row .dk {
  flex: none;
  width: 38px;
  font-size: 12px;
  line-height: 16px;
  font-weight: 600;
  color: var(--on-surface-variant);
}

.disp-row .dv {
  flex: 1;
  min-width: 0;
  font-size: 14px;
  line-height: 20px;
  word-break: break-word;
  user-select: text;
}

.goal-prev {
  max-height: 132px;
  overflow-y: auto;
}

.disp-block {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  margin: 0;
  padding: 9px 12px;
  border-radius: var(--r-md);
  background: var(--warn-container);
  color: var(--on-warn-container);
  font-size: 12px;
  line-height: 16px;
}

.disp-block .material-symbols-rounded {
  font-size: 16px;
  margin-top: 1px;
}

.dlg-text {
  margin: 0;
  font-size: 14px;
  line-height: 20px;
  color: var(--on-surface-variant);
}

/* 列表工具区：搜索行 + 状态两行 + 排序一行 */
.task-tools {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin-bottom: 12px;
  min-width: 0;
}

.list-tools {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.tk-search {
  flex: 1;
  min-width: 0;
  --m3e-search-bar-container-color: var(--surface-container-high);
  --m3e-search-bar-container-height: 42px;
}

.tk-search-ic {
  font-size: 22px;
  color: var(--on-surface-variant);
}

.list-tools>m3e-button {
  flex: none;
}

.filter-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  min-width: 0;
}

.filter-row m3e-button-group {
  --m3e-button-extra-small-container-height: 32px;
  --m3e-button-extra-small-leading-space: 8px;
  --m3e-button-extra-small-trailing-space: 8px;
  --m3e-button-extra-small-icon-label-space: 3px;
  --m3e-button-extra-small-icon-size: 16px;
  --m3e-button-extra-small-label-text-font-size: 12px;
  --m3e-button-extra-small-label-text-line-height: 16px;
}

.filter-row m3e-button {
  --m3e-button-height: 32px;
  --m3e-button-padding-inline-start: 6px;
  --m3e-button-padding-inline-end: 6px;
  --m3e-button-hero-icon-size: 18px;
}

.filter-row .fcnt {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 16px;
  height: 16px;
  margin-left: 4px;
  padding: 0 4px;
  border-radius: var(--r-full);
  background: color-mix(in srgb, currentColor 14%, transparent);
  font-size: 11px;
  font-weight: 600;
  line-height: 1;
}

.filter-row m3e-button .material-symbols-rounded {
  font-size: 18px;
}

/* 状态 / 排序：5 个排序图标改成文字下拉，状态多余项收进「状态」下拉 */
.status-more-select,
.sort-select {
  flex: none;
  width: 132px;
  --m3e-form-field-width: 132px;
  --m3e-form-field-icon-size: 18px;
  --m3e-form-field-font-size: 12px;
  --m3e-form-field-line-height: 16px;
  --m3e-form-field-label-font-size: 12px;
  --m3e-form-field-label-line-height: 16px;
  --m3e-form-field-subscript-font-size: 12px;
  --m3e-form-field-subscript-line-height: 16px;
  --md-sys-density-scale: -4;
}

.status-more-select {
  width: 112px;
  --m3e-form-field-width: 112px;
}

.filter-row .status-more-select m3e-option,
.filter-row .sort-select m3e-option {
  font-size: 13px;
}

.sector-filter-chip {
  --md-sys-density-scale: -2;
  max-width: 240px;
}

/* 任务列表项：分类标签 + 标题 + goal 摘要 + 元信息 */
.ttl {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.tk-ttl-text {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tk-id {
  flex: none;
  max-width: 96px;
  padding: 0 5px;
  border-radius: var(--r-xs);
  background: var(--surface-container-highest);
  color: var(--on-surface-variant);
  font-size: 11px;
  line-height: 16px;
  font-weight: 500;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tk-cat {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
  width: 22px;
  height: 22px;
  line-height: 1;
  border-radius: 999px;
  background: color-mix(in srgb, currentColor 10%, transparent);
}

.tk-cat .material-symbols-rounded {
  font-size: 14px;
}

h3 .tk-cat {
  margin-right: 6px;
  vertical-align: -3px;
  width: 26px;
  height: 26px;
}

h3 .tk-cat .material-symbols-rounded {
  font-size: 16px;
}

.tk-archived {
  font-size: 16px;
  color: var(--on-surface-variant);
}

.tk-item .tmeta {
  flex-direction: column;
  align-items: flex-start;
  gap: 2px;
  margin-top: 4px;
  width: 100%;
  max-width: 100%;
  min-width: 0;
  box-sizing: border-box;
  white-space: normal;
  overflow: visible;
}

.tk-goal {
  display: block;
  max-width: 100%;
  font-size: 12px;
  line-height: 16px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tk-sub {
  display: flex;
  align-items: center;
  gap: 6px;
  width: 100%;
  min-width: 0;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.tk-meta-line {
  align-self: stretch;
  min-width: 0;
  display: block;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
  margin-top: 0.25rem
}

.tk-meta-line>span {
  white-space: nowrap;
}

.tk-metrics {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 8px;
  overflow: hidden;
}

.tk-metric {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  white-space: nowrap;
}

.tk-m-icon {
  font-size: 14px;
  line-height: 1;
  color: var(--on-surface-variant);
}

.tk-time {
  flex: none;
  margin-left: auto;
  white-space: nowrap;
  font-size: 12px;
  line-height: 16px;
}

/* 详情头：归档标签 / goal 摘要 */
.detail-sub {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 2px;
  flex-wrap: wrap;
}

.tk-arch-tag {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  padding: 0 8px 0 5px;
  border-radius: 999px;
  background: var(--surface-container-high);
  color: var(--on-surface-variant);
  font-size: 12px;
  line-height: 18px;
  font-weight: 600;
}

.tk-arch-tag .material-symbols-rounded {
  font-size: 13px;
}

.detail-goal {
  margin: 6px 0 0;
  font-size: 13px;
  line-height: 18px;
  color: var(--on-surface-variant);
  overflow-wrap: anywhere;
}

/* 继续会话 / 带补充说明重新派发弹窗 */
.resume-hint.dlg-hint {
  margin-bottom: 10px;
}

.redispatch-refs {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-bottom: 12px;
  min-width: 0;
}

.dlg-hint {
  margin: 0;
  color: var(--on-surface-variant);
}

.redispatch-ref {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 10px 12px;
  border-radius: var(--r-md);
  background: var(--surface-container-lowest);
  min-width: 0;
}

.ref-label {
  font-size: 11px;
  line-height: 16px;
  font-weight: 600;
  color: var(--on-surface-variant);
}

.ref-text {
  max-height: 140px;
  overflow-y: auto;
  font-size: 13px;
  line-height: 19px;
  color: var(--on-surface);
  overflow-wrap: anywhere;
  user-select: text;
}

.ref-reply {
  white-space: pre-wrap;
}

/* 回复区顶部：待审查且有回复时的后续入口提示 */
.followup-hint {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  margin-bottom: 10px;
  padding: 10px 12px;
  border-radius: var(--r-md);
  background: var(--surface-container-lowest);
  min-width: 0;
}

.followup-hint>.material-symbols-rounded {
  flex: none;
  font-size: 20px;
  color: var(--primary);
}

.followup-text {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
  font-size: 13px;
  line-height: 18px;
}

/* 实时动态：等待你的回答提示（位于 tertiary-container 容器内） */
.live-asking {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  padding: 6px 8px;
  border-radius: var(--r-sm);
  background: color-mix(in srgb, var(--on-tertiary-container) 12%, transparent);
  color: var(--on-tertiary-container);
  font-size: 12px;
  line-height: 16px;
  overflow-wrap: anywhere;
}

.live-asking>.material-symbols-rounded {
  flex: none;
  font-size: 16px;
  color: inherit;
}


/* 详情标题栏下方：中断警告 / 最近错误（原继续会话弹窗中的提示） */
.detail-alert {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  margin-top: 10px;
  padding: 10px 12px;
  border-radius: var(--r-md);
  background: var(--well);
  min-width: 0;
}

.detail-alert>.material-symbols-rounded {
  flex: none;
  font-size: 20px;
  line-height: 24px;
  color: var(--tertiary, #7a5900);
}

.detail-alert.bad>.material-symbols-rounded {
  color: var(--error);
}

.detail-alert-text {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.detail-alert-text b {
  font-size: 14px;
  line-height: 20px;
  font-weight: 500;
}

.detail-alert-text .tiny {
  color: var(--on-surface-variant);
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  user-select: text;
}

/* 任务详情：解决合并冲突进度与放弃入口 */
.resolve-banner {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-top: 10px;
  padding: 10px 12px;
  border-radius: var(--r-md);
  background: var(--well);
  min-width: 0;
}

.resolve-banner>.material-symbols-rounded,
.resolve-banner>.resolve-banner-loader {
  flex: none;
  font-size: 20px;
  line-height: 24px;
  color: var(--secondary);
}

.resolve-banner>.resolve-banner-loader {
  --m3e-loading-indicator-container-size: 20px;
  --m3e-loading-indicator-active-indicator-size: 1.4rem;
  --m3e-loading-indicator-active-indicator-color: var(--secondary);
  width: 20px;
  height: 20px;
}

.resolve-banner-btn-loader {
  --m3e-loading-indicator-container-size: 18px;
  --m3e-loading-indicator-active-indicator-size: 14.2px;
  width: 18px;
  height: 18px;
  flex: none;
}

.resolve-banner-text {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.resolve-banner-text b {
  font-size: 14px;
  line-height: 20px;
  font-weight: 500;
}

.resolve-banner-text .tiny {
  color: var(--on-surface-variant);
}

.resolve-banner-files {
  word-break: break-all;
  user-select: text;
}

.spin {
  animation: tk-spin 0.9s linear infinite;
}

@keyframes tk-spin {
  to {
    transform: rotate(360deg);
  }
}

@media (prefers-reduced-motion: reduce) {
  .spin {
    animation: none;
  }
}
</style>
