import { ref, computed, watch, inject, onMounted, onUnmounted, nextTick } from "vue";
import { invoke } from "../lib/tauri.js";
import { listen } from "../lib/events.js";
import { showError, showSnackbar } from "./useSnackbar.js";
import { useNow, ago, fullTime, syncNow } from "./useClock.js";
import { entryOf, scanProject, writeTasks } from "./useProjectScan.js";
import { injectProjectWork } from "./useProjectWork.js";
import { useTaskActions, invokeSafe, TASK_PREP_TIMEOUT_MS } from "./useTaskActions.js";
import { useMergeFlow } from "./useMergeFlow.js";
import { useTaskSelection } from "./useTaskSelection.js";
import { useTaskCommandHub } from "./useTaskCommandHub.js";
import { agentSupportsLoadSession } from "./useAgentCapabilities.js";
import {
  CACHE_TTL,
  cacheKey,
  peekCached,
  writeCached,
  fetchKnowledgeList,
  fetchSectorConfig,
} from "./useInvokeCache.js";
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

export function useProjectsView() {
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

  /* 写回 setter（避免模板直接对解构 ref 赋值） */
  const setFocusSel = (v) => { focusSel.value = v; };
  const setSnapOpen = (v) => { snapOpen.value = v; };
  const setDetailId = (v) => { detailId.value = v; };
  const setDispatchTask = (v) => { dispatchTask.value = v; };

  return {
    proj,
    go,
    FOCUS_FILTERS,
    work,
    workAgents,
    workContracts,
    workUnattendedIds,
    info,
    tasks,
    knowledge,
    busy,
    refreshing,
    loadError,
    adding,
    detailId,
    snapOpen,
    focusSel,
    showCoupling,
    showHeat,
    zoom,
    hoverId,
    lineData,
    atlasRef,
    statusLabel,
    sectors,
    rootSector,
    mainSectors,
    detail,
    detailLabel,
    langRank,
    sectorTasks,
    actions,
    mergeFlow,
    mfGateWarn,
    mfGateWarnTitle,
    mfMergeDlg,
    selection,
    hub,
    dispatchTask,
    confirmDispatchFromDialog,
    reproposeFromDialog,
    sectorAgents,
    flagsBySector,
    focusCounts,
    onFocusChange,
    onLayerChange,
    runningTasks,
    wholeProjectWritable,
    writableIds,
    liveFirst,
    liveRest,
    liveStartedAt,
    openLive,
    onLiveContext,
    onLiveKeydown,
    taskTitle,
    fmtElapsed,
    nowMs,
    liveOf,
    knowledgeBySector,
    detailRelated,
    onHover,
    onLeave,
    isDimmed,
    isHighlight,
    cardWidthOf,
    cardHeat,
    relatedCount,
    badgesOf,
    sectorLabel,
    sectorState,
    view,
    tintOf,
    heatColor,
    zoomInto,
    crumbTo,
    pickDirCard,
    pickSector,
    openActivityOfDetail,
    openNewTaskIn,
    openTaskFrom,
    openTasksOfDetail,
    openKnowledgeFromDetail,
    saveCharter,
    saveMeta,
    ignoreSector,
    restoreSector,
    snapshots,
    exportMap,
    scan,
    addFirst,
    size,
    staleHint,
    ago,
    fullTime,
    setFocusSel,
    setSnapOpen,
    setDetailId,
    setDispatchTask,
  };
}
