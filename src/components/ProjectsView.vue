<script setup>
import { ref, computed, watch, inject, onMounted, onUnmounted, nextTick } from "vue";
import { invoke } from "../lib/tauri.js";
import { listen } from "../lib/events.js";
import PageHeader from "./PageHeader.vue";
import SectionLabel from "./SectionLabel.vue";
import EmptyState from "./EmptyState.vue";
import StatusChip from "./StatusChip.vue";
import PageSkeleton from "./PageSkeleton.vue";
import PageFab from "./PageFab.vue";
import SectorCard from "./SectorCard.vue";
import SectorDetailDialog from "./SectorDetailDialog.vue";
import MapSnapshotDialog from "./MapSnapshotDialog.vue";
import TaskDispatchDialog from "./TaskDispatchDialog.vue";
import TaskMergeDialogs from "./TaskMergeDialogs.vue";
import BatchConfirmDialog from "./BatchConfirmDialog.vue";
import { showError, showSnackbar } from "../composables/useSnackbar.js";
import { useNow, ago, fullTime, syncNow } from "../composables/useClock.js";
import { entryOf, scanProject, writeTasks } from "../composables/useProjectScan.js";
import { injectProjectWork } from "../composables/useProjectWork.js";
import { useTaskActions, invokeSafe, TASK_PREP_TIMEOUT_MS } from "../composables/useTaskActions.js";
import { useMergeFlow } from "../composables/useMergeFlow.js";
import { useTaskSelection } from "../composables/useTaskSelection.js";
import { useTaskCommandHub } from "../composables/useTaskCommandHub.js";
import { agentSupportsLoadSession } from "../composables/useAgentCapabilities.js";
import {
  CACHE_TTL,
  cacheKey,
  peekCached,
  writeCached,
  fetchKnowledgeList,
  fetchSectorConfig,
} from "../composables/useInvokeCache.js";
import { sectorLabel } from "../sectorLayout.js";
import { summarize } from "../eventFormat.js";
import {
  FOCUS_FILTERS,
  STALE_SECS,
  taskSectorIds,
  relInDir,
  fileInSector,
  sectorFlags,
  matchesFocus,
  buildRelations,
  refPairsOf,
  heatOf,
  heatColor,
  cardWidth,
  exportMarkdown,
  exportSvg,
} from "../sectorInsights.js";

const proj = inject("project");
const go = inject("go", () => {});
const openTask = inject("openTask", () => go("tasks"));
const openNewTask = inject("openNewTask", (sid) => go("tasks"));
const openTasksForSector = inject("openTasksForSector", () => go("tasks"));
const openActivity = inject("openActivity", () => go("tasks"));

/* 项目共享工作数据（任务 / 契约 / Agent / 无人值守 / 权限预设）：与任务页、协作组同一份 */
const work = injectProjectWork();
const {
  tasks: workTasks,
  info: workInfo,
  agents: workAgents,
  contracts: workContracts,
  unattendedIds: workUnattendedIds,
} = work;

useNow();
const tick = ref(Date.now());
const nowMs = computed(() => Math.max(tick.value, Date.now()));

const info = ref(null);
const tasks = ref([]);
const knowledge = ref([]);
const sectorCfg = ref(null);
const busy = ref(false);
const refreshing = ref(false);
const loadError = ref("");
const adding = ref(false);
const detailId = ref(null);
const snapOpen = ref(false);

/* ---- 交互层状态 ---- */
const focusSel = ref([]);
const showCoupling = ref(false);
const showHeat = ref(false);
const zoom = ref([]);
const hoverId = ref("");
const lineData = ref([]);
const atlasRef = ref(null);

const AGENTS = {
  opencode: { name: "OpenCode" },
  workbuddy: { name: "WorkBuddy" },
  dsh: { name: "DSH" },
  doubao: { name: "豆包" },
};
const STATUS_LABELS = {
  draft: "草稿",
  awaiting_approval: "待审批",
  running: "执行中",
  review: "待审查",
  merged: "已合并",
  completed: "已完成",
  terminated: "已终止",
  failed: "失败",
};
const statusLabel = (s) => STATUS_LABELS[s] || s || "未知";
const agentNameOf = (id) => AGENTS[id]?.name || AGENTS[id] || id || "未知";

const sectors = computed(() => info.value?.sectors || []);
const rootSector = computed(() => sectors.value.find((s) => s.dir === ".") || null);
const mainSectors = computed(() => sectors.value.filter((s) => s.dir !== "."));
const detail = computed(() => sectors.value.find((s) => s.id === detailId.value) || null);
const detailLabel = computed(() => sectorLabel(detail.value, sectors.value));

/* 语言构成 */
const langRank = computed(() => {
  const agg = {};
  for (const s of sectors.value) {
    for (const l of s.langs || []) agg[l.name] = (agg[l.name] || 0) + (l.bytes || 0);
  }
  return Object.entries(agg)
    .sort((a, b) => b[1] - a[1])
    .slice(0, 6)
    .map(([name]) => name);
});

/* ---- 任务 → 板块 ---- */
const ACTIVE_SECTOR_STATUS = new Set(["running", "awaiting_approval", "review", "failed"]);
const sectorIdsByTask = computed(() => {
  const map = {};
  for (const t of tasks.value) {
    if (!t.agent) continue;
    if (t.status === "draft" && !t.branch && !t.session_id) continue;
    const set = new Set();
    const explicit = taskSectorIds(t);
    for (const sid of explicit) set.add(sid);
    if (t.status === "awaiting_approval" && t.proposal?.sectors?.length) {
      for (const sid of t.proposal.sectors) set.add(sid);
    }
    for (const s of sectors.value) {
      if (t.branch && (s.tasks || []).some((x) => x.branch === t.branch)) set.add(s.id);
      if ((t.changed_files || []).some((f) => fileInSector(f, s))) set.add(s.id);
    }
    if (!explicit.length && !set.size && ACTIVE_SECTOR_STATUS.has(t.status)) {
      for (const s of sectors.value) set.add(s.id);
    }
    if (set.size) map[t.id] = set;
  }
  return map;
});

const sectorTasks = computed(() => {
  const m = {};
  for (const t of tasks.value) {
    if (t.status === "draft" && !t.branch && !t.session_id) continue;
    const ids = sectorIdsByTask.value[t.id];
    if (!ids) continue;
    for (const sid of ids) {
      if (!m[sid]) m[sid] = [];
      m[sid].push(t);
    }
  }
  return m;
});

/* ---- 命令中枢：操作层 / 选择状态 / 右键菜单 ---- */
let actions;
actions = useTaskActions({
  root: () => proj.root,
  tasks: () => tasks.value,
  agents: () => workAgents.value,
  contracts: () => workContracts.value,
  sync: syncTasks,
  rescan: rescanLocal,
  titleOf: (t) => taskTitle(t),
  onStart: () => {},
});

const mergeFlow = useMergeFlow({
  tasks: () => tasks.value,
  titleOf: (t) => taskTitle(t),
  merge: actions.merge,
});
/* useMergeFlow 返回的是普通对象（内部是 ref），模板里必须用解构后的顶层 ref 才能自动解包 */
const {
  gateWarn: mfGateWarn,
  gateWarnTitle: mfGateWarnTitle,
  mergeDlg: mfMergeDlg,
} = mergeFlow;

const detailTasks = computed(() => (detail.value ? sectorTasks.value[detail.value.id] || [] : []));

const selection = useTaskSelection({
  visible: () => detailTasks.value,
  scope: () => `${proj.root || ""}|${detail.value?.id || ""}`,
});

const hub = useTaskCommandHub({
  variant: "task",
  root: () => proj.root,
  tasks: () => tasks.value,
  agents: () => workAgents.value,
  contracts: () => workContracts.value,
  actions,
  mergeFlow,
  applyTaskList,
  applyTaskPatch,
  setPreset: (id, preset) => work.setTaskPermissionPreset(id, preset),
  openTask: (t) => { detailId.value = null; openTask(t.id); },
  openActivity: (t) => { detailId.value = null; openActivity({ sessionId: t?.session_id || "" }); },
  editTask: (t) => { detailId.value = null; openTask(t.id, "edit"); },
  askDispatch: (t) => { dispatchTask.value = t; },
  askResume: (t) => { detailId.value = null; openTask(t.id, "resume"); },
  askRedispatch: (t) => { detailId.value = null; openTask(t.id, "redispatch"); },
  enterSelection: (t) => selection.enterAndSelect(t.id),
  onDeleted: (t) => { if (selection.isSelected(t.id)) selection.prune(); },
  resumeApplicable: canResume,
  canEdit: canEditTask,
  canResume,
  canResumeAgent,
  resumeBlockReason,
  canRedispatch,
  useRedispatchFallback,
  statusOf: (t) => ({ label: statusLabel(t.status) }),
  titleOf: (t) => taskTitle(t),
  archiveTasks,
  deleteTasksRaw,
});

/* 派发确认弹窗（与任务页同一组件；确认 / 重新评估后交回操作层） */
const dispatchTask = ref(null);
function confirmDispatchFromDialog() {
  const t = dispatchTask.value;
  dispatchTask.value = null;
  if (t) void actions.confirmDispatch(t);
}
function reproposeFromDialog() {
  const t = dispatchTask.value;
  dispatchTask.value = null;
  if (t) void actions.repropose(t);
}

/* ---- 任务规则（页面不持有任务页弹窗，会话能力按现有规则如实判定） ---- */
function hasSessionId(t) {
  return !!String(t?.session_id || "").trim();
}
function canEditTask(t) {
  return !!t && !actions.taskBusy(t.id) && t.status !== "running" && !["merged", "completed"].includes(t.status);
}
function canResume(t) {
  return (
    !!t &&
    hasSessionId(t) &&
    ["failed", "terminated", "review", "completed", "merged"].includes(t.status) &&
    !actions.taskBusy(t.id)
  );
}
function canResumeAgent(t) {
  return !!t && agentSupportsLoadSession(t.agent);
}
function resumeBlockReason(t) {
  if (!t) return "";
  if (!hasSessionId(t)) return "该任务没有可续聊的会话（缺少 session_id）";
  if (!canResumeAgent(t)) return `${agentNameOf(t.agent)} 不支持恢复历史会话${canRedispatch(t) ? "，请改用重新派发" : ""}`;
  return "";
}
function canRedispatch(t) {
  return !!t && ["failed", "terminated", "review"].includes(t.status) && !actions.taskBusy(t.id);
}
function useRedispatchFallback(t) {
  return canRedispatch(t) && (!hasSessionId(t) || !canResumeAgent(t));
}

/* ---- 数据回写：本地任务 + 扫描缓存 + 共享层保持一致 ---- */
function applyTaskList(list) {
  const arr = Array.isArray(list) ? list : [];
  work.applyTaskList(arr);
  tasks.value = workTasks.value;
  if (proj.root) writeTasks(proj.root, tasks.value);
}
function applyTaskPatch(id, patch) {
  if (!id || !patch) return;
  const idx = tasks.value.findIndex((x) => x.id === id);
  if (idx >= 0) tasks.value[idx] = { ...tasks.value[idx], ...patch };
}
async function syncTasks(root) {
  const list = await work.refreshTasks(root);
  if (root === proj.root) tasks.value = workTasks.value;
  return list;
}
async function rescanLocal() {
  await work.rescan();
  if (proj.root) {
    info.value = workInfo.value;
    tasks.value = workTasks.value;
  }
}
async function archiveTasks(ids, archived) {
  const list = (Array.isArray(ids) ? ids : [ids]).filter(Boolean);
  if (!list.length) return false;
  try {
    const res = await invokeSafe(
      "task_archive",
      { root: proj.root, ids: list, archived },
      TASK_PREP_TIMEOUT_MS,
      "归档请求超时，请重试"
    );
    applyTaskList(res);
    return true;
  } catch (e) {
    showError(e);
    return false;
  }
}
async function deleteTasksRaw(targets) {
  const list = (Array.isArray(targets) ? targets : [targets]).filter(Boolean);
  if (!list.length) return [];
  const failures = [];
  const archivedList = list.filter((t) => t.archived);
  const activeList = list.filter((t) => !t.archived);
  if (archivedList.length) {
    try {
      const res = await invokeSafe(
        "task_delete_many",
        { root: proj.root, ids: archivedList.map((t) => t.id) },
        TASK_PREP_TIMEOUT_MS,
        "删除请求超时，请重试"
      );
      applyTaskList(res);
    } catch (e) {
      archivedList.forEach((t) => failures.push({ task: t, reason: String(e?.message || e || "删除失败") }));
    }
  }
  for (const t of activeList) {
    try {
      const res = await invokeSafe(
        "task_delete",
        { root: proj.root, id: t.id },
        TASK_PREP_TIMEOUT_MS,
        "删除请求超时，请重试"
      );
      applyTaskList(res);
    } catch (e) {
      failures.push({ task: t, reason: String(e?.message || e || "删除失败") });
    }
  }
  return failures;
}

const AGENT_RECENT_MS = 7 * 24 * 60 * 60 * 1000;

const sectorAgents = computed(() => {
  const m = {};
  const cutoff = nowMs.value - AGENT_RECENT_MS;
  for (const t of tasks.value) {
    if (!t.agent) continue;
    if (t.status === "draft" && !t.branch && !t.session_id) continue;
    const ids = sectorIdsByTask.value[t.id];
    if (!ids) continue;
    const active = t.status === "running";
    const ts = (t.updated_at || t.created_at || 0) * 1000;
    if (!active && (!ts || ts < cutoff)) continue;
    const seenAt = ts || (active ? nowMs.value : 0);
    for (const sid of ids) {
      if (!m[sid]) m[sid] = [];
      let entry = m[sid].find((x) => x.agent === t.agent);
      if (!entry) {
        entry = { agent: t.agent, active: false, tasks: 0, running: 0, lastAt: 0 };
        m[sid].push(entry);
      }
      entry.tasks += 1;
      entry.lastAt = Math.max(entry.lastAt, seenAt);
      if (active) {
        entry.active = true;
        entry.running += 1;
      }
    }
  }
  for (const sid of Object.keys(m)) {
    m[sid].sort(
      (a, b) =>
        b.lastAt - a.lastAt ||
        Number(b.active) - Number(a.active) ||
        b.running - a.running ||
        b.tasks - a.tasks
    );
  }
  return m;
});

/* ---- 关注 / 健康标记 ---- */
const flagsBySector = computed(() => {
  const m = {};
  const now = nowMs.value;
  for (const s of sectors.value) m[s.id] = sectorFlags(s, sectorTasks.value[s.id], now);
  return m;
});

const focusCounts = computed(() => {
  const c = {};
  for (const f of FOCUS_FILTERS) c[f.id] = 0;
  for (const s of sectors.value) {
    const fl = flagsBySector.value[s.id];
    for (const f of FOCUS_FILTERS) if (fl[f.id]) c[f.id] += 1;
  }
  return c;
});

function toggleFocus(id) {
  if (focusSel.value.includes(id)) focusSel.value = focusSel.value.filter((x) => x !== id);
  else focusSel.value = [...focusSel.value, id];
}
function onFocusChange(e) {
  const id = e.target?.dataset?.focus;
  if (id) toggleFocus(id);
}
function onLayerChange(e) {
  const layer = e.target?.dataset?.layer;
  if (layer === "coupling") showCoupling.value = !showCoupling.value;
  else if (layer === "heat") showHeat.value = !showHeat.value;
}

/* 焦点模式 / 实时施工 */
const runningTasks = computed(() => tasks.value.filter((t) => t.status === "running"));
const wholeProjectWritable = computed(() => runningTasks.value.some((t) => taskSectorIds(t).length === 0));
const writableIds = computed(() => {
  const set = new Set();
  for (const t of runningTasks.value) for (const sid of taskSectorIds(t)) set.add(sid);
  return set;
});

const lives = ref({});
const liveFirst = computed(() => runningTasks.value[0] || null);
const liveRest = computed(() => runningTasks.value.slice(1));
function liveStartedAt(t) {
  const l = lives.value[t.id];
  return l?.startedAt || (t.started_at ? t.started_at * 1000 : t.created_at ? t.created_at * 1000 : Date.now());
}
function openLive(t) {
  if (!t) return;
  openActivity({ sessionId: lives.value[t.id]?.sessionId || t.session_id || "" });
}
function onLiveContext(t, ev) {
  if (!t) return;
  hub.compactMenu(ev, "running", t);
}
function onLiveKeydown(t, ev) {
  if (ev.key === "ContextMenu" || (ev.key === "F10" && ev.shiftKey)) {
    ev.preventDefault();
    ev.stopPropagation();
    onLiveContext(t, ev);
  }
}
let unlistenLive = null;
/* 组件存活标记：异步 listen 返回前若已卸载，拿到取消函数后立即退订，避免残留回调 */
let alive = true;
function pushLive(ev) {
  if (!ev || !ev.taskId) return;
  const cur = lives.value[ev.taskId] || {
    startedAt: Date.now(),
    stage: "执行中",
    lastKind: "",
    sessionId: ev.sessionId || "",
  };
  const next = { ...cur, sessionId: ev.sessionId || cur.sessionId };
  const kind = ev.kind || "";
  if (kind === "tool_call" || kind === "tool_call_update") {
    const text = summarize(kind, ev.payload) || "";
    const first = text.split(" · ")[0] || "工具";
    next.stage = `工具 · ${first}`.slice(0, 26);
    next.lastKind = kind;
  } else if (kind === "permission_request") {
    next.stage = "等待权限确认";
    next.lastKind = kind;
  } else if (kind === "agent_message") {
    next.stage = "正在回复";
    next.lastKind = kind;
  } else if (kind === "agent_thought") {
    next.stage = "思考中";
    next.lastKind = kind;
  } else if (kind === "usage") {
    next.lastKind = kind;
  }
  lives.value = { ...lives.value, [ev.taskId]: next };
}

function runningTaskOf(sid) {
  for (const t of runningTasks.value) {
    if (sectorIdsByTask.value[t.id]?.has(sid)) return t;
  }
  return null;
}

function taskTitle(t) {
  const title = String(t?.title || "").trim();
  if (title && title !== "未命名任务") return title;
  return `${t?.category || "任务"}#${t?.id ?? ""}`;
}

function fmtElapsed(ms) {
  const sec = Math.max(0, Math.floor(ms / 1000));
  const m = Math.floor(sec / 60);
  const s = sec % 60;
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

function liveOf(s) {
  const t = runningTaskOf(s.id);
  if (!t) return null;
  const l = lives.value[t.id];
  const startMs = l?.startedAt || (t.started_at ? t.started_at * 1000 : t.created_at * 1000 || Date.now());
  return { stage: l?.stage || "执行中", elapsed: fmtElapsed(nowMs.value - startMs), task: t };
}

/* ---- 知识绑定 ---- */
const knowledgeBySector = computed(() => {
  const m = {};
  for (const k of knowledge.value) {
    if (!k.sector_id) continue;
    if (!m[k.sector_id]) m[k.sector_id] = [];
    m[k.sector_id].push(k);
  }
  return m;
});
const knowledgeCount = computed(() => {
  const m = {};
  for (const [sid, list] of Object.entries(knowledgeBySector.value)) m[sid] = list.length;
  return m;
});
const reviewCount = computed(() => {
  const m = {};
  for (const [sid, list] of Object.entries(knowledgeBySector.value)) {
    const n = list.filter((k) => k.needs_review).length;
    if (n) m[sid] = n;
  }
  return m;
});

/* ---- 关联层（共变 + 任务 refs） ---- */
const relations = computed(() => {
  const pairs = refPairsOf(tasks.value, sectors.value);
  return buildRelations(info.value?.couplings || [], pairs);
});

function relatedCount(sid) {
  if (!showCoupling.value) return 0;
  return (relations.value[sid] || []).length;
}

const detailRelated = computed(() => {
  if (!detail.value) return [];
  return (relations.value[detail.value.id] || []).map((r) => ({
    ...r,
    otherName: sectorLabel(sectors.value.find((s) => s.id === r.other), sectors.value) || r.other,
  }));
});

async function refreshLines() {
  await nextTick();
  const el = atlasRef.value;
  const hid = hoverId.value;
  if (!el || !showCoupling.value || !hid) {
    lineData.value = [];
    return;
  }
  const esc = (v) => (window.CSS?.escape ? window.CSS.escape(v) : String(v).replace(/"/g, '\\"'));
  const fromEl = el.querySelector(`[data-sid="${esc(hid)}"]`);
  if (!fromEl) {
    lineData.value = [];
    return;
  }
  const rect = el.getBoundingClientRect();
  const a = fromEl.getBoundingClientRect();
  const lines = [];
  for (const r of relations.value[hid] || []) {
    const toEl = el.querySelector(`[data-sid="${esc(r.other)}"]`);
    if (!toEl) continue;
    const b = toEl.getBoundingClientRect();
    lines.push({
      to: r.other,
      x1: a.left + a.width / 2 - rect.left,
      y1: a.top + a.height / 2 - rect.top,
      x2: b.left + b.width / 2 - rect.left,
      y2: b.top + b.height / 2 - rect.top,
      w: Math.min(6, 1.5 + (r.count || 0) * 0.7 + (r.refs || 0) * 1.4),
      count: r.count || 0,
      refs: r.refs || 0,
    });
  }
  lineData.value = lines;
}

function onHover(sid) {
  hoverId.value = sid;
  refreshLines();
}
function onLeave() {
  hoverId.value = "";
  lineData.value = [];
}

/* 悬停/关联时是否变淡 */
function isDimmed(s) {
  const fl = flagsBySector.value[s.id];
  if (!matchesFocus(fl, focusSel.value)) return true;
  if (showCoupling.value && hoverId.value && hoverId.value !== s.id) {
    const rel = relations.value[hoverId.value] || [];
    if (!rel.some((r) => r.other === s.id)) return true;
  }
  return false;
}
function isHighlight(s) {
  if (hoverId.value === s.id) return true;
  if (showCoupling.value && hoverId.value) {
    return (relations.value[hoverId.value] || []).some((r) => r.other === s.id);
  }
  return false;
}

/* ---- 卡片尺寸 / 热度 ---- */
const maxFiles = computed(() =>
  mainSectors.value.reduce((m, s) => Math.max(m, s.files || 0), 0)
);
const maxActive = computed(() =>
  mainSectors.value.reduce((m, s) => Math.max(m, (s.commits7 || 0) * 2 + (s.commits30 || 0)), 0)
);

function cardWidthOf(s) {
  return cardWidth(s, maxFiles.value);
}
function cardHeat(s) {
  if (!showHeat.value) return "";
  const t = heatOf(s, maxActive.value);
  return heatColor(t);
}

function badgesOf(s, fl) {
  const out = [];
  const list = sectorTasks.value[s.id] || [];
  const recent = (t) => (t.ended_at || t.updated_at || 0) * 1000 > nowMs.value - 20 * 60 * 1000;
  if (list.some((t) => t.status === "merged" && recent(t))) out.push({ text: "新合并", tone: "ok", icon: "merge" });
  else if (list.some((t) => t.status === "completed" && recent(t))) out.push({ text: "新完成", tone: "ok", icon: "task_alt" });
  if (fl.conflict) out.push({ text: "冲突", tone: "bad", icon: "merge_type" });
  if (fl.gate_failed) out.push({ text: "门禁失败", tone: "bad", icon: "gpp_bad" });
  const kc = knowledgeCount.value[s.id] || 0;
  if (reviewCount.value[s.id]) out.push({ text: "待复核", tone: "warn", icon: "rule" });
  if (kc) out.push({ text: `约定 ${kc}`, tone: "neutral", icon: "menu_book" });
  if (fl.stale) out.push({ text: "冷", tone: "cool", icon: "ac_unit" });
  return out;
}

/* 板块状态优先级：执行中 > 待审批 > 待审查 > 失败 > 未提交改动 > 任务分支 */
function sectorState(s) {
  const list = sectorTasks.value[s.id] || [];
  const has = (st) => list.some((t) => t.status === st);
  if (has("running")) return { cls: "busy", icon: "hourglass_top", fill: true, label: "执行中" };
  if (has("awaiting_approval")) return { cls: "wait", icon: "fact_check", label: "待审批" };
  if (has("review")) return { cls: "review", icon: "rate_review", label: "待审查" };
  if (has("failed")) return { cls: "failed", icon: "error", label: "有任务失败" };
  if ((s.dirty || []).length) return { cls: "dirty", icon: "edit_note", label: "未提交改动" };
  if ((s.tasks || []).length) return { cls: "busy", icon: "call_split", label: "任务分支进行中" };
  return null;
}

function cmpName(a, b) {
  return String(a).localeCompare(String(b), undefined, { numeric: true, sensitivity: "base" });
}

const GROUP_TINTS = [
  "var(--grp-1)",
  "var(--grp-2)",
  "var(--grp-3)",
  "var(--grp-4)",
  "var(--grp-5)",
  "var(--grp-6)",
  "var(--grp-7)",
];

/* ---- 下钻视图：按 zoom 前缀生成当前层级的分组 / 卡片 / 子目录 ---- */
const view = computed(() => {
  const parts = zoom.value;
  const prefix = parts.join("/");
  const list = mainSectors.value;
  const groups = new Map();
  const singles = [];
  let dirCards = [];
  let sectorAt = null;

  if (!prefix) {
    const dirKeys = new Set(
      list.filter((s) => (s.dir || "").includes("/")).map((s) => s.dir.split("/")[0])
    );
    for (const s of list) {
      const seg = (s.dir || "").split("/");
      if (seg.length > 1) {
        const key = seg[0];
        if (!groups.has(key)) groups.set(key, { key, path: key, name: key, items: [] });
        groups.get(key).items.push({ s, label: sectorLabel(s, sectors.value) });
      } else if (dirKeys.has(s.dir)) {
        // 容器目录的「直属文件」板块归入同名分组，显示为 .\
        if (!groups.has(s.dir)) groups.set(s.dir, { key: s.dir, path: s.dir, name: s.dir, items: [] });
        groups.get(s.dir).items.push({ s, label: ".\\" });
      } else {
        singles.push({ s, label: sectorLabel(s, sectors.value) });
      }
    }
  } else {
    sectorAt = list.find((s) => s.dir === prefix) || null;
    for (const s of list) {
      if (!s.dir.startsWith(prefix + "/")) continue;
      const rel = s.dir.slice(prefix.length + 1);
      const segs = rel.split("/");
      if (segs.length > 1) {
        const key = prefix + "/" + segs[0];
        if (!groups.has(key)) groups.set(key, { key, path: key, name: segs[0], items: [] });
        groups.get(key).items.push({ s, label: sectorLabel(s, sectors.value) });
      } else if ((s.children || []).length) {
        // 带子目录的板块：作为可继续下钻的分组（面包屑：项目 › src › components）
        const key = prefix + "/" + rel;
        if (!groups.has(key)) groups.set(key, { key, path: key, name: rel, items: [] });
        groups.get(key).items.push({ s, label: sectorLabel(s, sectors.value) });
      } else {
        singles.push({ s, label: sectorLabel(s, sectors.value) });
      }
    }
    if (sectorAt && !groups.size && !singles.length) {
      dirCards = (sectorAt.children || []).map((c) => ({ ...c, label: c.name }));
    }
  }

  const groupBlocks = [...groups.values()]
    .map((g) => ({
      type: "group",
      key: g.key,
      path: g.path,
      name: g.name,
      items: g.items.slice().sort((a, b) => cmpName(a.s.dir, b.s.dir)),
    }))
    .sort((a, b) => cmpName(a.name, b.name));
  const singleItems = singles.sort((a, b) => cmpName(a.label, b.label));
  const blocks = [...groupBlocks];
  if (singleItems.length) blocks.push({ type: "singles", key: "__singles", items: singleItems });

  const crumbs = [{ label: info.value?.name || "项目", parts: [] }];
  parts.forEach((seg, i) => crumbs.push({ label: seg, parts: parts.slice(0, i + 1) }));

  const title = parts.length ? prefix.replace(/\//g, " › ") : info.value?.name || "";
  return {
    blocks,
    dirCards,
    crumbs,
    title,
    sectorAt,
    totalCards: groupBlocks.reduce((n, g) => n + g.items.length, 0) + singleItems.length,
  };
});

/* 颜色：分组色按当前层级索引 */
const tintOf = (gi) => GROUP_TINTS[gi % GROUP_TINTS.length];

function zoomInto(path) {
  zoom.value = String(path || "").split("/").filter(Boolean);
  hoverId.value = "";
  lineData.value = [];
  nextTick(refreshLines);
}
function crumbTo(parts) {
  zoom.value = [...parts];
  hoverId.value = "";
  lineData.value = [];
  nextTick(refreshLines);
}

/* 进入子目录卡片：有子目录就继续下钻，否则不改层级 */
function pickDirCard(c) {
  if (c.children && c.children.length) zoomInto(c.path);
  else showSnackbar(`${c.path} 没有子目录`);
}

/* 卡片事件：执行中的板块 → 直达实时事件面板；其余打开详情 */
function pickSector(s) {
  const t = runningTaskOf(s.id);
  if (t) {
    const sid = lives.value[t.id]?.sessionId || t.session_id || "";
    openActivity({ sessionId: sid, sectorId: s.id });
    return;
  }
  detailId.value = s.id;
}
function openActivityOfDetail() {
  if (!detail.value) return;
  const sid = detail.value.id;
  detailId.value = null;
  openActivity({ sectorId: sid });
}

function openNewTaskIn(sid) {
  detailId.value = null;
  openNewTask(sid);
}
function openTaskFrom(sid) {
  detailId.value = null;
  openTask(sid);
}
function openTasksOfDetail() {
  if (!detail.value) return;
  const sid = detail.value.id;
  detailId.value = null;
  openTasksForSector(sid);
}
function openKnowledgeFromDetail() {
  detailId.value = null;
  go("knowledge");
}

/* ---- 自定义板块配置 ---- */
function baseCfg() {
  const c = sectorCfg.value || {};
  return JSON.parse(
    JSON.stringify({
      version: 1,
      ignore: c.ignore || [],
      overrides: c.overrides || {},
      custom: c.custom || [],
    })
  );
}
function ensureOverride(cfg, id) {
  if (!cfg.overrides[id]) cfg.overrides[id] = {};
  return cfg.overrides[id];
}
async function persistConfig(cfg) {
  try {
    const next = await invoke("sector_config_save", { root: proj.root, config: cfg });
    sectorCfg.value = cfg;
    writeCached(cacheKey.sectorConfig(proj.root), cfg);
    if (next) {
      applySnap({ info: next, tasks: tasks.value });
      await loadKnowledge();
    }
    showSnackbar("板块配置已保存");
  } catch (e) {
    showError(e);
  }
}
function saveCharter(payload) {
  const s = detail.value;
  if (!s) return;
  const cfg = baseCfg();
  if (s.custom) {
    const c = cfg.custom.find((x) => x.id === s.id);
    if (c) {
      c.desc = payload.desc;
      c.boundary = payload.boundary;
      c.forbidden = payload.forbidden;
    }
  } else {
    const ov = ensureOverride(cfg, s.id);
    ov.desc = payload.desc;
    ov.boundary = payload.boundary;
    ov.forbidden = payload.forbidden;
  }
  persistConfig(cfg);
}
function saveMeta(payload) {
  const s = detail.value;
  if (!s) return;
  const cfg = baseCfg();
  if (s.custom) {
    const c = cfg.custom.find((x) => x.id === s.id);
    if (c) {
      c.name = payload.name || c.name;
      c.icon = payload.icon || "";
      c.pinned = !!payload.pinned;
    }
  } else {
    const ov = ensureOverride(cfg, s.id);
    ov.name = payload.name || "";
    ov.icon = payload.icon || "";
    ov.pinned = !!payload.pinned;
  }
  persistConfig(cfg);
}
function ignoreSector() {
  const s = detail.value;
  if (!s) return;
  const cfg = baseCfg();
  if (!cfg.ignore.includes(s.id)) cfg.ignore.push(s.id);
  detailId.value = null;
  persistConfig(cfg);
}
function restoreSector() {
  const s = detail.value;
  if (!s) return;
  const cfg = baseCfg();
  if (s.custom) cfg.custom = cfg.custom.filter((x) => x.id !== s.id);
  else delete cfg.overrides[s.id];
  detailId.value = null;
  persistConfig(cfg);
}

/* ---- 快照 / 导出 ---- */
const snapshots = computed(() => info.value?.snapshots || []);

async function exportMap(kind) {
  if (!info.value) return;
  const content = kind === "svg" ? exportSvg(info.value) : exportMarkdown(info.value, { knowledge: knowledgeCount.value });
  try {
    const path = await invoke("map_export", { root: proj.root, kind, content });
    showSnackbar(`已导出 ${kind === "svg" ? "SVG" : "Markdown"}：${path}`, { duration: 5000 });
  } catch (e) {
    showError(e);
  }
}

/* ---- 扫描 / 数据流 ---- */
function applySnap(snap) {
  if (!snap) return;
  if (snap.info) info.value = snap.info;
  if (snap.tasks) tasks.value = snap.tasks;
  syncNow();
  tick.value = Date.now();
}

async function loadKnowledge({ force = false } = {}) {
  if (!proj.root) {
    knowledge.value = [];
    return;
  }
  const hit = peekCached(cacheKey.knowledgeList(proj.root), CACHE_TTL.knowledge);
  if (!force && hit !== undefined) {
    knowledge.value = hit || [];
    return;
  }
  try {
    knowledge.value = (await fetchKnowledgeList(proj.root, { force })) || [];
  } catch {
    knowledge.value = [];
  }
}

async function loadConfig({ force = false } = {}) {
  if (!proj.root) {
    sectorCfg.value = null;
    return;
  }
  const hit = peekCached(cacheKey.sectorConfig(proj.root), CACHE_TTL.sectorConfig);
  if (!force && hit !== undefined) {
    sectorCfg.value = hit;
    return;
  }
  try {
    sectorCfg.value = await fetchSectorConfig(proj.root, { force });
  } catch {
    sectorCfg.value = null;
  }
}

async function scan({ manual = false } = {}) {
  const r = proj.root;
  if (!r) return;
  const cached = entryOf(r);
  if (cached) applySnap(cached);
  if (manual) refreshing.value = true;
  else if (!info.value) busy.value = true;
  try {
    /* 扫描、知识库、板块配置互不依赖：并行请求，扫描命中新鲜缓存时整页立即就绪 */
    const [snap] = await Promise.all([
      scanProject(r, { force: manual }),
      loadKnowledge({ force: manual }),
      loadConfig({ force: manual }),
    ]);
    if (proj.root !== r) return;
    loadError.value = "";
    applySnap(snap);
  } catch (e) {
    if (proj.root === r && !cached) loadError.value = String(e?.message || e || "扫描项目失败");
    showError(e);
  } finally {
    busy.value = false;
    refreshing.value = false;
  }
}

async function addFirst() {
  if (adding.value) return;
  adding.value = true;
  try {
    const path = await invoke("pick_project_folder");
    if (!path) return;
    await proj.add(path);
  } catch (e) {
    showError(e);
  } finally {
    adding.value = false;
  }
}

function onKey(e) {
  if (e.key === "Escape" && !detail.value && !snapOpen.value) {
    if (zoom.value.length) crumbTo(zoom.value.slice(0, -1));
  }
}

let resizeObs = null;
function onResize() {
  refreshLines();
}

watch(
  () => proj.root,
  (r) => {
    hub.invalidate();
    actions.reset();
    dispatchTask.value = null;
    detailId.value = null;
    zoom.value = [];
    hoverId.value = "";
    focusSel.value = [];
    const cached = entryOf(r);
    if (cached) applySnap(cached);
    else {
      info.value = null;
      tasks.value = [];
      loadError.value = "";
    }
    if (r) {
      /* 知识库与板块配置由 scan() 并行加载，不再在 watch 里重复请求 */
      void work.loadUnattended(r);
      void work.refreshContracts(r);
      scan();
    } else knowledge.value = [];
  },
  { immediate: true }
);

watch(
  () => entryOf(proj.root),
  (snap) => {
    if (snap) applySnap(snap);
  }
);

watch([showCoupling, zoom, () => info.value?.sectors?.length, () => tasks.value.length], () => {
  nextTick(refreshLines);
});
watch(showCoupling, (v) => {
  if (!v) hoverId.value = "";
  nextTick(refreshLines);
});

let secTimer = null;

onMounted(async () => {
  alive = true;
  window.addEventListener("keydown", onKey);
  window.addEventListener("resize", onResize);
  secTimer = setInterval(() => {
    tick.value = Date.now();
  }, 1000);
  void work.loadAgents();
  if (proj.root) {
    void work.loadUnattended(proj.root);
    void work.refreshContracts(proj.root);
  }
  const off = await listen("task-event", (e) => pushLive(e.payload));
  if (!alive) {
    off();
    return;
  }
  unlistenLive = off;
});

onUnmounted(() => {
  alive = false;
  hub.invalidate();
  window.removeEventListener("keydown", onKey);
  window.removeEventListener("resize", onResize);
  if (secTimer) clearInterval(secTimer);
  secTimer = null;
  if (unlistenLive) {
    unlistenLive();
    unlistenLive = null;
  }
  if (resizeObs) resizeObs.disconnect();
});

function size(b) {
  if (!b) return "0 B";
  if (b < 1024) return `${b} B`;
  if (b < 1024 * 1024) return `${(b / 1024).toFixed(1)} KB`;
  return `${(b / 1024 / 1024).toFixed(1)} MB`;
}

function staleHint() {
  return `超过 ${Math.round(STALE_SECS / 86400)} 天没有提交，也没有进行中的任务`;
}
</script>

<template>
  <m3e-content-pane class="page map-page">
    <PageHeader title="地图">
      <template #actions>
        <div v-if="liveFirst" class="live-head">
          <m3e-button
            variant="filled"
            size="small"
            class="live-head-btn"
            :title="`查看 ${taskTitle(liveFirst)} 的实时事件`"
            @click="openLive(liveFirst)"
            @contextmenu.prevent="onLiveContext(liveFirst, $event)"
            @keydown="onLiveKeydown(liveFirst, $event)"
          >
            <span class="material-symbols-rounded spin" slot="icon" aria-hidden="true">progress_activity</span>
            <span class="lj-title">{{ taskTitle(liveFirst) }}</span>
            <span class="lj-time">{{ fmtElapsed(nowMs - liveStartedAt(liveFirst)) }}</span>
          </m3e-button>
          <template v-if="liveRest.length">
            <m3e-button
              variant="tonal"
              size="small"
              class="live-more-btn"
              :aria-label="`还有 ${liveRest.length} 个执行中任务`"
              :title="`还有 ${liveRest.length} 个执行中任务`"
            >
              <m3e-menu-trigger for="live-more-menu">+{{ liveRest.length }}</m3e-menu-trigger>
            </m3e-button>
            <m3e-menu id="live-more-menu" class="live-more-menu" position-x="before" position-y="below">
              <m3e-menu-item
                v-for="t in liveRest"
                :key="t.id"
                @click="openLive(t)"
                @contextmenu.prevent="onLiveContext(t, $event)"
                @keydown="onLiveKeydown(t, $event)"
              >
                <span slot="icon" class="material-symbols-rounded spin" aria-hidden="true">progress_activity</span>
                <span class="live-more-item">{{ taskTitle(t) }}</span>
                <span class="live-more-time">{{ fmtElapsed(nowMs - liveStartedAt(t)) }}</span>
              </m3e-menu-item>
            </m3e-menu>
          </template>
        </div>
      </template>
    </PageHeader>

    <!-- 右下角 FAB：扫描项目 -->
    <PageFab v-if="proj.root">
      <m3e-fab
        variant="secondary-container"
        size="small"
        :disabled="refreshing"
        :aria-label="refreshing ? '正在扫描' : '扫描项目'"
        :title="refreshing ? '正在扫描' : '扫描项目'"
        @click="scan({ manual: true })"
      >
        <span
          class="material-symbols-rounded"
          :class="{ spin: refreshing }"
          aria-hidden="true"
        >{{ refreshing ? "progress_activity" : "refresh" }}</span>
      </m3e-fab>
    </PageFab>

    <!-- 无项目 -->
    <EmptyState v-if="!proj.root" icon="folder_open" title="添加项目" brand fill>
      <m3e-button variant="filled" :disabled="adding" @click="addFirst">
        {{ adding ? "正在打开…" : "选择本机文件夹" }}
      </m3e-button>
    </EmptyState>

    <template v-else-if="info">
      <p v-if="info.note" class="note">{{ info.note }}</p>

      <SectionLabel title="板块" />

      <!-- 顶部筛选 / 图层工具条 -->
      <div class="map-bar" role="toolbar" aria-label="地图筛选与图层">
        <div class="focus-row">
          <m3e-button-group
            class="focus-group"
            variant="connected"
            size="small"
            multi
            aria-label="按板块状态筛选"
            @change="onFocusChange"
          >
            <m3e-button
              v-for="f in FOCUS_FILTERS"
              :key="f.id"
              class="focus-btn"
              :class="{ none: !focusCounts[f.id] && !focusSel.includes(f.id) }"
              :variant="focusSel.includes(f.id) ? 'tonal' : 'text'"
              size="extra-small"
              toggle
              :data-focus="f.id"
              :selected="focusSel.includes(f.id)"
              :title="f.id === 'stale' ? staleHint() : `只看${f.label}板块`"
            >
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{ f.icon }}</span>
              {{ f.label }}
              <span class="fcnt">{{ focusCounts[f.id] }}</span>
            </m3e-button>
          </m3e-button-group>
          <m3e-button v-if="focusSel.length" variant="text" size="extra-small" @click="focusSel = []">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">close</span>清除
          </m3e-button>
        </div>
        <div class="layer-row">
          <m3e-button-group
            class="layer-group"
            variant="connected"
            size="extra-small"
            multi
            aria-label="地图图层"
            @change="onLayerChange"
          >
            <m3e-button
              :variant="showCoupling ? 'tonal' : 'text'"
              size="extra-small"
              toggle
              data-layer="coupling"
              :selected="showCoupling"
              title="高亮常一起改动的板块并连线（Git 共变提交 + 任务引用）"
            >
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">hub</span>
              关联
            </m3e-button>
            <m3e-button
              :variant="showHeat ? 'tonal' : 'text'"
              size="extra-small"
              toggle
              data-layer="heat"
              :selected="showHeat"
              title="按近 7 / 30 天提交标记活跃度"
            >
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">local_fire_department</span>
              活跃度
            </m3e-button>
          </m3e-button-group>
          <span class="grow"></span>
          <m3e-button
            variant="tonal"
            size="extra-small"
            title="地图快照对比与导出"
            @click="snapOpen = true"
          >
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">compare</span>
            快照
            <span v-if="snapshots.length" class="fcnt">{{ snapshots.length }}</span>
          </m3e-button>
        </div>
      </div>

      <!-- 实时施工：Agent 可写范围 -->
      <div
        v-if="runningTasks.length"
        class="writable-bar"
        @contextmenu.prevent="liveFirst ? onLiveContext(liveFirst, $event) : null"
        @keydown="liveFirst ? onLiveKeydown(liveFirst, $event) : null"
      >
        <span class="material-symbols-rounded" aria-hidden="true">shield</span>
        <b>Agent 可写范围</b>
        <template v-if="wholeProjectWritable">
          <span class="wb-tag">整个项目</span>
        </template>
        <template v-else>
          <span v-for="sid in [...writableIds]" :key="sid" class="wb-tag">
            {{ sectorLabel(sectors.find((s) => s.id === sid), sectors) || sid }}
          </span>
        </template>
        <span class="wb-note">其余板块已置灰</span>
      </div>

      <!-- 嵌套圆角矩形项目地图 -->
      <section
        ref="atlasRef"
        class="atlas"
        :aria-label="`${info.name} 项目地图`"
      >
        <div class="atlas-head">
          <nav v-if="view.crumbs.length > 1" class="crumbs" aria-label="当前位置">
            <template v-for="(c, i) in view.crumbs" :key="i">
              <span v-if="i" class="crumb-sep material-symbols-rounded" aria-hidden="true">chevron_right</span>
              <m3e-button
                v-if="i < view.crumbs.length - 1"
                variant="text"
                size="extra-small"
                class="crumb"
                @click="crumbTo(c.parts)"
              >{{ c.label }}</m3e-button>
              <span v-else class="crumb cur" aria-current="page">{{ c.label }}</span>
            </template>
          </nav>
          <div v-else class="atlas-title">
            <b>{{ info.name }}</b>
            <span class="tiny">{{ mainSectors.length }} 板块</span>
          </div>
          <span v-if="view.crumbs.length > 1" class="grow"></span>
          <span v-if="view.crumbs.length > 1" class="tiny atlas-count">{{ view.totalCards }} 板块</span>
        </div>

        <!-- 关联层连线 -->
        <svg v-if="showCoupling && lineData.length" class="edges" aria-hidden="true">
          <line
            v-for="ln in lineData"
            :key="ln.to"
            :x1="ln.x1"
            :y1="ln.y1"
            :x2="ln.x2"
            :y2="ln.y2"
            :stroke-width="ln.w"
            class="edge"
          />
        </svg>

        <div class="atlas-blocks">
          <template v-for="(blk, bi) in view.blocks" :key="blk.key">
            <div
              v-if="blk.type === 'group'"
              class="grp"
              :style="{ '--grp': tintOf(bi) }"
            >
              <button type="button" class="grp-head nav-item" :title="`放大进入 ${blk.path}`" @click="zoomInto(blk.path)">
                <span class="grp-name">{{ blk.name }}</span>
                <span class="tiny">{{ blk.items.length }}</span>
              </button>
              <div class="grp-kids">
                <SectorCard
                  v-for="k in blk.items"
                  :key="k.s.id"
                  :sector="k.s"
                  :label="k.label"
                  :state="sectorState(k.s)"
                  :agents="sectorAgents[k.s.id] || []"
                  :width="cardWidthOf(k.s)"
                  :dimmed="isDimmed(k.s)"
                  :locked="runningTasks.length > 0 && !wholeProjectWritable && !writableIds.has(k.s.id)"
                  :writable="runningTasks.length > 0 && (wholeProjectWritable || writableIds.has(k.s.id))"
                  :live="liveOf(k.s)"
                  :badges="badgesOf(k.s, flagsBySector[k.s.id])"
                  :heat="cardHeat(k.s)"
                  :related="relatedCount(k.s.id)"
                  :highlight="isHighlight(k.s)"
                  :lang-rank="langRank"
                  @pick="pickSector"
                  @hover="onHover"
                  @leave="onLeave"
                />
              </div>
            </div>
            <div v-else class="solo-row">
              <SectorCard
                v-for="k in blk.items"
                :key="k.s.id"
                :sector="k.s"
                :label="k.label"
                :state="sectorState(k.s)"
                :agents="sectorAgents[k.s.id] || []"
                :width="cardWidthOf(k.s)"
                :dimmed="isDimmed(k.s)"
                :locked="runningTasks.length > 0 && !wholeProjectWritable && !writableIds.has(k.s.id)"
                :writable="runningTasks.length > 0 && (wholeProjectWritable || writableIds.has(k.s.id))"
                :live="liveOf(k.s)"
                :badges="badgesOf(k.s, flagsBySector[k.s.id])"
                :heat="cardHeat(k.s)"
                :related="relatedCount(k.s.id)"
                :highlight="isHighlight(k.s)"
                :lang-rank="langRank"
                @pick="pickSector"
                @hover="onHover"
                @leave="onLeave"
              />
            </div>
          </template>

          <!-- 子目录卡片（只读目录信息，可继续下钻） -->
          <div v-if="view.dirCards.length" class="dir-grid">
            <button
              v-for="c in view.dirCards"
              :key="c.path"
              type="button"
              class="dir-card nav-item"
              :class="{ leaf: !(c.children || []).length }"
              :title="(c.children || []).length ? `放大进入 ${c.path}` : `${c.path} 没有子目录`"
              @click="pickDirCard(c)"
            >
              <span class="material-symbols-rounded dir-icon" aria-hidden="true">
                {{ (c.children || []).length ? "folder" : "folder_open" }}
              </span>
              <span class="dir-main">
                <span class="dir-name">{{ c.name }}</span>
                <span class="dir-meta">{{ c.files }} 文件 · {{ size(c.bytes) }}</span>
              </span>
              <span v-if="(c.children || []).length" class="dir-sub">{{ c.children.length }} 项</span>
            </button>
          </div>

          <p v-if="!view.blocks.length && !view.dirCards.length" class="quiet atlas-empty">
            此目录没有板块
          </p>

          <div v-if="!zoom.length && langRank.length" class="legend-row">
            <span class="legend-items">
              <span v-for="ln in langRank" :key="ln" class="lg">
                <i :style="{ background: `var(--lang-${Math.min(langRank.indexOf(ln), 5) + 1})` }"></i>{{ ln }}
              </span>
            </span>
          </div>
          <div v-if="showHeat" class="legend-row">
            <span class="legend-items heat-legend">
              <span class="lg"><i class="heat-dot" :style="{ background: heatColor(0) }"></i>冷（14 天无提交）</span>
              <span class="lg"><i class="heat-dot" :style="{ background: heatColor(0.5) }"></i>温（近 30 天有提交）</span>
              <span class="lg"><i class="heat-dot" :style="{ background: heatColor(1) }"></i>热（近 7 天活跃）</span>
            </span>
          </div>
          <div v-if="showCoupling" class="legend-row">
            <span class="legend-items">
              <span class="lg"><span class="line-legend"></span>线越粗，两个板块越常一起改动</span>
            </span>
          </div>
        </div>

        <!-- 根目录直属文件入口 -->
        <div v-if="!zoom.length && rootSector" class="root-entry">
          <button type="button" class="root-btn nav-item" title="根目录直属文件" @click="detailId = rootSector.id">
            <span class="material-symbols-rounded" aria-hidden="true">folder_open</span>
            <span>直属文件</span>
            <span class="tiny">{{ rootSector.files }} 文件 · {{ size(rootSector.bytes) }}</span>
            <span v-if="(rootSector.dirty || []).length" class="root-dirty">{{ rootSector.dirty.length }} 处未提交</span>
          </button>
        </div>
      </section>

      <!-- 分支 -->
      <template v-if="info.is_git && info.branches.length">
        <SectionLabel title="分支">
          <template #trailing>
            <m3e-button variant="text" size="extra-small" @click="go('branches')">合并预检</m3e-button>
          </template>
        </SectionLabel>
        <m3e-card>
          <m3e-action-list variant="segmented" class="branches" aria-label="项目分支">
            <m3e-list-action v-for="b in info.branches" :key="b.name" class="brow nav-item" @click="go('branches')">
              <StatusChip
                slot="leading"
                class="brow-state"
                :tone="b.name === info.branch ? 'accent' : b.name.startsWith('task/') ? 'ok' : 'neutral'"
              >
                {{ b.name === info.branch ? "当前" : b.name.startsWith("task/") ? "任务" : "分支" }}
              </StatusChip>
              <span class="mono bname" :title="b.name">{{ b.name }}</span>
              <span slot="supporting-text" class="bsub">{{ b.subject || "无提交" }}</span>
              <span slot="trailing" class="brow-trail">
                <span class="brow-stats">
                  <span v-if="b.ahead" class="tiny">领先 {{ b.ahead }}</span>
                  <span v-if="b.changed" class="tiny">改 {{ b.changed }} 文件</span>
                  <span class="tiny" :title="fullTime(b.time)">{{ ago(b.time) }}</span>
                </span>
              </span>
            </m3e-list-action>
          </m3e-action-list>
        </m3e-card>
      </template>
    </template>

    <EmptyState v-else-if="loadError" icon="error" :title="loadError" fill />
    <PageSkeleton v-else variant="map" />

    <!-- 板块详情弹窗 -->
    <SectorDetailDialog
      :open="!!detail"
      :sector="detail"
      :label="detailLabel"
      :agents="detail ? sectorAgents[detail.id] || [] : []"
      :tasks="detail ? sectorTasks[detail.id] || [] : []"
      :knowledge="detail ? knowledgeBySector[detail.id] || [] : []"
      :lang-rank="langRank"
      :status-label="statusLabel"
      :related="detailRelated"
      :selection="selection"
      :hub="hub"
      @close="detailId = null"
      @new-task="openNewTaskIn(detail ? detail.id : '')"
      @open-task="openTaskFrom"
      @open-tasks="openTasksOfDetail"
      @open-activity="openActivityOfDetail"
      @open-knowledge="openKnowledgeFromDetail"
      @save-charter="saveCharter"
      @save-meta="saveMeta"
      @ignore="ignoreSector"
      @restore="restoreSector"
    />

    <!-- 派发确认弹窗（共享组件） -->
    <TaskDispatchDialog
      :task="dispatchTask"
      :title="dispatchTask ? taskTitle(dispatchTask) : ''"
      :agents="workAgents"
      :info="info"
      :contracts="workContracts"
      :unattended-ids="workUnattendedIds"
      :busy="dispatchTask ? actions.taskBusy(dispatchTask.id) : false"
      @close="dispatchTask = null"
      @confirm="confirmDispatchFromDialog"
      @repropose="reproposeFromDialog"
    />

    <!-- 合并门禁 / 脏改动重叠确认弹窗 -->
    <TaskMergeDialogs
      :gate-warn="mfGateWarn"
      :gate-title="mfGateWarnTitle"
      :merge-dlg="mfMergeDlg"
      @cancel-gate="mergeFlow.cancelGateWarn()"
      @confirm-gate="mergeFlow.confirmGateWarn()"
      @cancel-dirty="mergeFlow.cancelMergeDirty()"
      @confirm-dirty="mergeFlow.confirmMergeDirty($event)"
    />

    <!-- 批量操作确认弹窗 -->
    <BatchConfirmDialog
      :open="!!hub.runner.confirm"
      :plan="hub.runner.confirm"
      @confirm="hub.runner.confirmRun()"
      @cancel="hub.runner.cancelAsk()"
    />

    <!-- 快照对比弹窗 -->
    <MapSnapshotDialog
      :open="snapOpen"
      :snapshots="snapshots"
      @close="snapOpen = false"
      @export="exportMap"
    />
  </m3e-content-pane>
</template>

<style scoped>
.quiet {
  font-size: 14px;
  line-height: 20px;
}

.note {
  margin: 12px 0 0;
  padding: 12px 16px;
  border-radius: var(--r-lg);
  background: var(--warn-container);
  color: var(--on-warn-container);
  font-size: 14px;
  line-height: 20px;
}

/* ---- 顶部筛选 / 图层工具条 ---- */
.map-bar {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-bottom: 12px;
  padding: 10px 12px;
  border-radius: var(--r-xl);
}

.focus-row,
.layer-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.focus-group,
.layer-group {
  --m3e-button-extra-small-container-height: 32px;
  --m3e-button-extra-small-leading-space: 8px;
  --m3e-button-extra-small-trailing-space: 8px;
  --m3e-button-extra-small-icon-label-space: 3px;
  --m3e-button-extra-small-icon-size: 16px;
  --m3e-button-extra-small-label-text-font-size: 12px;
  --m3e-button-extra-small-label-text-line-height: 16px;
  max-width: 100%;
}

.focus-btn {
  transition: opacity var(--dur-effects) var(--ease-effects);
}

.focus-btn.none {
  opacity: 0.45;
}

.fcnt {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 16px;
  height: 16px;
  margin-left: 5px;
  padding: 0 4px;
  border-radius: var(--r-full);
  background: color-mix(in srgb, currentColor 14%, transparent);
  font-size: 11px;
  font-weight: 600;
  line-height: 1;
}

.grow {
  flex: 1;
}

/* ---- Agent 可写范围横幅 ---- */
.writable-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
  margin-bottom: 12px;
  padding: 10px 14px;
  border-radius: var(--r-lg);
  background: color-mix(in srgb, var(--ok-container) 60%, var(--surface-container));
  color: var(--on-ok-container, var(--on-surface));
  font-size: 12px;
  line-height: 18px;
}

.writable-bar .material-symbols-rounded {
  font-size: 16px;
}

.wb-tag {
  padding: 1px 8px;
  border-radius: var(--r-full);
  background: var(--well);
  color: var(--on-surface);
  font-weight: 600;
}

.wb-note {
  margin-left: auto;
  opacity: 0.8;
}

/* ---- 地图 ---- */
.atlas {
  position: relative;
  background: var(--surface-container);
  border-radius: var(--r-2xl);
  padding: 18px 20px 18px;
}

.atlas-head {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 12px;
  padding: 0 4px;
  min-height: 24px;
}

.atlas-title {
  display: flex;
  align-items: baseline;
  gap: 8px;
}

.atlas-title b {
  font-size: 16px;
  line-height: 24px;
  font-weight: 600;
}

.atlas-count {
  flex: none;
}

.crumbs {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 2px;
  min-width: 0;
}

.crumb {
  border: none;
  background: transparent;
  padding: 2px 6px;
  border-radius: var(--r-sm);
  font-size: 14px;
  line-height: 20px;
  color: var(--primary);
}

.crumb:hover {
  background: var(--surface-container-high);
}

.crumb.cur {
  color: var(--on-surface);
  font-weight: 600;
  padding: 2px 6px;
}

.crumb-sep {
  font-size: 16px;
  color: var(--on-surface-variant);
}

.edges {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  pointer-events: none;
  z-index: 6;
  overflow: visible;
}

.edge {
  stroke: var(--primary);
  stroke-opacity: 0.55;
  stroke-linecap: round;
}

.atlas-blocks {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.grp {
  background: color-mix(in srgb, var(--grp) 10%, transparent);
  border-radius: var(--r-xl);
  padding: 0 14px 14px;
}

.grp-head {
  display: flex;
  align-items: center;
  gap: 8px;
  height: 36px;
  padding: 0 4px 0 2px;
  border: none;
  border-radius: var(--r-full);
  background: transparent;
  color: var(--on-surface-variant);
  max-width: 100%;
  cursor: pointer;
}

.grp-name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 12px;
  line-height: 16px;
  font-weight: 600;
  letter-spacing: 0.04em;
}

.grp-head:hover .grp-name {
  color: var(--on-surface);
}

.grp-kids {
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
}

.solo-row {
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
  padding: 1rem;
}

.dir-grid {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  padding: 0 2px;
}

.dir-card {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 200px;
  padding: 10px 8px 10px 12px;
  border: none;
  border-radius: var(--r-lg);
  background: var(--well);
  color: var(--on-surface);
  text-align: left;
  cursor: pointer;
  transition: background var(--dur-effects) var(--ease-effects);
}

.dir-card:hover {
  background: var(--surface-container-high);
}

.dir-card.leaf {
  opacity: 0.72;
}

.dir-icon {
  font-size: 20px;
  color: var(--on-surface-variant);
  flex: none;
}

.dir-main {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
  flex: 1;
}

.dir-name {
  font-size: 13px;
  line-height: 18px;
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.dir-meta {
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.dir-sub {
  font-size: 12px;
  color: var(--on-surface-variant);
  flex: none;
}

.atlas-empty {
  padding: 12px 4px;
}

.legend-row {
  display: flex;
  align-items: flex-start;
  gap: 12px;
  padding: 6px 12px 0;
}

.legend-items {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 14px;
  flex: 1;
  min-width: 0;
  padding-top: 1px;
}

.lg {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.lg i {
  width: 10px;
  height: 10px;
  border-radius: 3px;
  display: inline-block;
  flex: none;
}

.line-legend {
  display: inline-block;
  width: 24px;
  height: 3px;
  border-radius: 2px;
  background: var(--primary);
  opacity: 0.6;
}

.root-entry {
  display: flex;
  justify-content: flex-start;
  margin-top: 12px;
  padding: 0 2px;
}

.root-btn {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  height: 32px;
  padding: 0 3px 0 12px;
  border: none;
  border-radius: var(--r-full);
  background: var(--well);
  color: var(--on-surface-variant);
  font-size: 12px;
  line-height: 16px;
  cursor: pointer;
}

.root-btn:hover {
  background: var(--surface-container-high);
  color: var(--on-surface);
}

.root-btn .material-symbols-rounded {
  font-size: 16px;
}

.root-dirty {
  color: var(--warn);
}

/* ---- 分支 ---- */
.branches {
  display: flex;
  flex-direction: column;
  overflow: visible;
  --m3e-segmented-list-item-container-color: transparent;
}

.brow {
  min-width: 0;
  --m3e-list-item-font-size: 13px;
  --m3e-list-item-line-height: 20px;
}

.brow .status-chip {
  flex: none;
}

.bname {
  display: block;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 13px;
  line-height: 20px;
}

.bsub {
  display: block;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.brow-trail {
  display: flex;
  flex-direction: row;
  align-items: center;
  gap: 8px;
  flex: none;
  font-size: 12px;
  line-height: 16px;
  white-space: nowrap;
}

.brow-stats {
  display: flex;
  flex-direction: column;
  align-items: flex-end;
  gap: 2px;
}

.brow-trail .tiny {
  color: var(--on-surface-variant);
}

/* ---- 实时施工胶囊（页头） ---- */
.live-head {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.live-head-btn {
  max-width: min(300px, 34vw);
  --m3e-button-height: 34px;
  --m3e-button-padding-inline-start: 12px;
  --m3e-button-padding-inline-end: 12px;
  --m3e-button-label-text-size: 12px;
  --m3e-button-label-text-line-height: 16px;
  --m3e-button-container-color: var(--tertiary-container);
  --m3e-button-label-text-color: var(--on-tertiary-container);
}

.live-head-btn .material-symbols-rounded {
  font-size: 15px;
  flex: none;
}

.live-more-btn {
  --m3e-button-height: 34px;
  --m3e-button-padding-inline-start: 10px;
  --m3e-button-padding-inline-end: 10px;
  --m3e-button-label-text-size: 12px;
  --m3e-button-label-text-line-height: 16px;
}

.live-more-item {
  display: inline-block;
  max-width: 220px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  vertical-align: bottom;
}

.live-more-time {
  margin-left: 10px;
  font-size: 11px;
  color: var(--on-surface-variant);
}

.lj-title {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.lj-time {
  flex: none;
  margin-left: 6px;
  font-size: 11px;
}

.spin {
  animation: map-spin 0.9s linear infinite;
}

@keyframes map-spin {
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