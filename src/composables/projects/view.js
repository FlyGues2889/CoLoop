import { ref, computed, watch, onMounted, onUnmounted, nextTick } from "vue";
import { invoke } from "../../lib/tauri.js";
import { listen } from "../../lib/events.js";
import { showError, showSnackbar } from "../useSnackbar.js";
import { syncNow } from "../useClock.js";
import { entryOf, scanProject, writeTasks } from "../useProjectScan.js";
import {
  CACHE_TTL,
  cacheKey,
  peekCached,
  writeCached,
  fetchKnowledgeList,
  fetchSectorConfig,
} from "../useInvokeCache.js";
import { summarize } from "../../eventFormat.js";
import {
  STALE_SECS,
  taskSectorIds,
  matchesFocus,
  buildRelations,
  refPairsOf,
  heatOf,
  heatColor,
  cardWidth,
  exportMarkdown,
  exportSvg,
} from "../../sectorInsights.js";
import { sectorLabel } from "../../sectorLayout.js";

/* 项目视图：实时事件、关联层、下钻视图、板块配置、快照导出与生命周期 */
export function useProjectsView(S) {
  const {
    proj, go, openTask, openNewTask, openTasksForSector, openActivity,
    work, tasks, info, knowledge, sectorCfg, busy, refreshing, loadError, adding, detailId, snapOpen,
    focusSel, showCoupling, showHeat, zoom, hoverId, lineData,
    sectors, mainSectors, detail, sectorTasks, nowMs, hub,
  } = S;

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
      if (S.sectorIdsByTask.value[t.id]?.has(sid)) return t;
    }
    return null;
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
    const el = S.atlasRef.value;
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
    const fl = S.flagsBySector.value[s.id];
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
    S.tick.value = Date.now();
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
      S.actions.reset();
      S.dispatchTask.value = null;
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
      S.tick.value = Date.now();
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

  return {
    runningTasks, wholeProjectWritable, writableIds,
    lives, liveFirst, liveRest, liveStartedAt, openLive, onLiveContext, onLiveKeydown,
    pushLive, runningTaskOf, fmtElapsed, liveOf,
    knowledgeBySector, knowledgeCount, reviewCount, relations, relatedCount, detailRelated,
    refreshLines, onHover, onLeave, isDimmed, isHighlight,
    maxFiles, maxActive, cardWidthOf, cardHeat, badgesOf, sectorState,
    view, tintOf, zoomInto, crumbTo, pickDirCard, pickSector,
    openActivityOfDetail, openNewTaskIn, openTaskFrom, openTasksOfDetail, openKnowledgeFromDetail,
    saveCharter, saveMeta, ignoreSector, restoreSector, snapshots, exportMap,
    applySnap, loadKnowledge, loadConfig, scan, addFirst, size, staleHint,
  };
}
