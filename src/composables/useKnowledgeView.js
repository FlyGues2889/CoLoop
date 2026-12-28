import { ref, computed, watch, onUnmounted, inject } from "vue";
import { invoke } from "../lib/tauri.js";
import { showError, showSnackbar, showWarning } from "../composables/useSnackbar.js";
import { entryOf, scanProject } from "../composables/useProjectScan.js";
import {
  CACHE_TTL,
  cacheKey,
  peekCached,
  writeCached,
  fetchKnowledgeList,
} from "../composables/useInvokeCache.js";
import {
  integrationsState,
  ensureIntegrations,
  refreshIntegrations,
} from "../composables/useIntegrations.js";
import { sectorDisplayName } from "../sectorLayout.js";
import { markdownToPlain } from "../lib/markdown.js";

export function useKnowledgeView() {
  const proj = inject("project");
  const go = inject("go", () => {});

  const sectors = computed(() => entryOf(proj.root)?.info?.sectors || []);
  function sectorName(id) {
    return sectorDisplayName(sectors.value, id) || id;
  }
  function ensureSectors(r) {
    if (!r || entryOf(r)?.info) return;
    scanProject(r).catch(() => {});
  }

  /* 知识库：存放项目共同规范和共识，派发任务时随任务书交给 Agent 遵守 */
  const KINDS = {
    norm: { label: "规范", icon: "rule" },
    consensus: { label: "共识", icon: "handshake" },
  };
  const FILTERS = [
    { id: "all", label: "全部" },
    { id: "norm", label: "规范" },
    { id: "consensus", label: "共识" },
    { id: "review", label: "待复核" },
  ];
  const SORTS = [
    { id: "new", label: "最近更新" },
    { id: "old", label: "最早更新" },
  ];

  const items = ref([]);
  const search = ref("");
  const filter = ref("all");
  const sortBy = ref("new");
  const selectedId = ref("");
  const loading = ref(false);
  const refreshing = ref(false);
  const saving = ref(false);

  const detail = ref(null); // 详情弹窗中的条目
  const editor = ref(null); // { base: 原条目 | null, text, kind }
  const confirmDel = ref(null);

  /* 知识库三类展示（参考设置页的左导航 + 右详情）：规范与共识条目 / MCP / Skill */
  const KB_PAGES = [
    { id: "knowledge", label: "规范与共识", icon: "library_books" },
    { id: "mcp", label: "MCP", icon: "extension" },
    { id: "skill", label: "Skill", icon: "auto_awesome" },
  ];
  const KB_PAGE_KEY = "coloop.kbPage";
  function loadKbPage() {
    try {
      const saved = localStorage.getItem(KB_PAGE_KEY);
      if (KB_PAGES.some((p) => p.id === saved)) return saved;
    } catch (_) {}
    return "knowledge";
  }
  const kbPage = ref(loadKbPage());
  watch(kbPage, (v) => {
    try {
      localStorage.setItem(KB_PAGE_KEY, v);
    } catch (_) {}
  });

  const sharedData = computed(() => integrationsState.data);
  const sharedPlatforms = computed(() => sharedData.value?.platforms || []);
  const availablePlatforms = computed(() => sharedPlatforms.value.filter((p) => p && p.available));
  const sharedMcps = computed(() => sharedData.value?.mcps || []);
  const sharedSkills = computed(() => sharedData.value?.skills || []);
  const sharedWarnings = computed(() => sharedData.value?.warnings || []);
  const sharedLoading = computed(() => integrationsState.loading || integrationsState.refreshing);
  const sharedError = computed(() => integrationsState.error);
  const sharedScannedAt = computed(() => {
    const ts = Number(sharedData.value?.scanned_at || 0);
    if (!ts) return "";
    return new Date(ts * 1000).toLocaleTimeString("zh-CN", {
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
    });
  });

  async function refreshShared() {
    if (sharedLoading.value) return;
    try {
      await refreshIntegrations();
      const warns = sharedWarnings.value.length;
      if (warns) showWarning("探测完成，部分配置读取失败");
      else showSnackbar("已重新探测本机 Agent 平台");
    } catch (_) {
      /* 错误显示在共享面板内，不影响知识库列表 */
    }
  }

  async function refreshAll() {
    refreshIntegrations().catch(() => {});
    await load(proj.root, { manual: true });
  }

  /* 每个条目的「更多」菜单：点菜单项后先关掉菜单，再执行对应操作 */
  const menuEls = new Map();
  /* 卸载标记：在途请求回来后不再回写已卸载的页面 */
  let disposed = false;
  function setMenu(id, el) {
    if (el) menuEls.set(id, el);
    else menuEls.delete(id);
  }
  function hideMenus() {
    for (const el of menuEls.values()) el.hide?.();
  }

  function normKind(k) {
    return k === "consensus" ? "consensus" : "norm";
  }

  function when(ts) {
    if (!ts) return "";
    return new Date(ts * 1000).toLocaleString("zh-CN", {
      month: "numeric",
      day: "numeric",
      hour: "2-digit",
      minute: "2-digit",
    });
  }

  function sourceLabel(it) {
    return it.source === "manual" ? "手动添加" : `来自任务 ${it.source || "—"}`;
  }

  const counts = computed(() => {
    const c = { all: items.value.length, norm: 0, consensus: 0, review: 0 };
    for (const it of items.value) {
      c[normKind(it.kind)] += 1;
      if (it.needs_review) c.review += 1;
    }
    return c;
  });

  const shown = computed(() => {
    const q = search.value.trim().toLowerCase();
    const list = items.value.filter((it) => {
      const k = normKind(it.kind);
      if (filter.value === "review") {
        if (!it.needs_review) return false;
      } else if (filter.value !== "all" && k !== filter.value) return false;
      if (!q) return true;
      return `${it.text}\n${KINDS[k].label}\n${sourceLabel(it)}\n${it.sector_id ? sectorName(it.sector_id) : ""}`.toLowerCase().includes(q);
    });
    return list.slice().sort((a, b) => {
      const d = (a.updated_at || a.created_at || 0) - (b.updated_at || b.created_at || 0);
      return sortBy.value === "old" ? d : -d;
    });
  });

  const emptyState = computed(() => {
    if (search.value.trim()) return { icon: "search_off", title: "没有匹配的条目" };
    if (!items.value.length) return { icon: "library_books", title: "暂无知识条目" };
    if (filter.value === "review") return { icon: "task_alt", title: "没有待复核的条目" };
    if (filter.value !== "all") {
      return { icon: "filter_alt_off", title: `暂无${KINDS[filter.value].label}条目` };
    }
    return { icon: "library_books", title: "暂无知识条目" };
  });

  function cacheItems(r) {
    if (r) writeCached(cacheKey.knowledgeList(r), items.value);
  }

  async function load(r, { manual = false } = {}) {
    if (!r) {
      items.value = [];
      return;
    }
    ensureSectors(r);
    if (!manual) {
      const hit = peekCached(cacheKey.knowledgeList(r), CACHE_TTL.knowledge);
      if (hit !== undefined) {
        items.value = hit || [];
        loading.value = false;
        return;
      }
    }
    if (manual) refreshing.value = true;
    else loading.value = true;
    try {
      const list = await fetchKnowledgeList(r, { force: manual });
      if (!disposed && proj.root === r) items.value = list || [];
    } catch (e) {
      if (!disposed) showError(e);
    } finally {
      if (!disposed) {
        loading.value = false;
        refreshing.value = false;
      }
    }
  }

  /* 列表项被选中（点击）时打开详情弹窗；关闭弹窗时同时清掉选中态 */
  function pickItem(id) {
    hideMenus();
    const it = items.value.find((x) => x.id === id);
    if (!it) return;
    selectedId.value = it.id;
    detail.value = it;
  }

  function closeDetail() {
    detail.value = null;
    selectedId.value = "";
  }

  function openAdd() {
    editor.value = {
      base: null,
      text: "",
      kind: filter.value === "consensus" ? "consensus" : "norm",
      sectorId: "",
    };
  }

  function openEdit(it) {
    hideMenus();
    if (!it) return;
    if (detail.value) closeDetail();
    editor.value = { base: it, text: it.text, kind: normKind(it.kind), sectorId: it.sector_id || "" };
  }

  function editFromDetail() {
    if (detail.value) openEdit(detail.value);
  }

  /* 保存后若当前筛选 / 搜索看不到该条目，自动切到能看到它的状态 */
  function revealAfterSave(text, kind) {
    if (filter.value !== "all" && filter.value !== kind) filter.value = kind;
    const q = search.value.trim().toLowerCase();
    if (q && !text.toLowerCase().includes(q) && !KINDS[kind].label.toLowerCase().includes(q)) {
      search.value = "";
    }
  }

  async function saveEditor() {
    const e = editor.value;
    if (!e || saving.value) return;
    const text = e.text.trim();
    if (!text) return;
    saving.value = true;
    try {
      const sectorId = e.sectorId || "";
      const item = e.base
        ? { ...e.base, text, kind: e.kind, sector_id: sectorId || null }
        : { id: "", text, kind: e.kind, source: "manual", sector_id: sectorId || null, needs_review: false };
      const saved = await invoke("knowledge_upsert", { root: proj.root, item });
      if (disposed) return;
      items.value = saved;
      cacheItems(proj.root);
      const wasEdit = !!e.base;
      editor.value = null;
      if (wasEdit) {
        if (detail.value?.id === item.id) detail.value = items.value.find((x) => x.id === item.id) || null;
        showSnackbar("已保存");
      } else {
        revealAfterSave(text, e.kind);
        showSnackbar("已添加到知识库");
      }
    } catch (err) {
      showError(err);
    } finally {
      saving.value = false;
    }
  }

  async function toggleKind(it) {
    hideMenus();
    if (!it) return;
    const next = normKind(it.kind) === "norm" ? "consensus" : "norm";
    try {
      const saved = await invoke("knowledge_upsert", {
        root: proj.root,
        item: { ...it, kind: next },
      });
      if (disposed) return;
      items.value = saved;
      cacheItems(proj.root);
      if (detail.value?.id === it.id) {
        detail.value = items.value.find((x) => x.id === it.id) || null;
      }
      revealAfterSave(it.text, next);
      showSnackbar(`已转为${KINDS[next].label}`);
    } catch (e) {
      showError(e);
    }
  }

  async function markReviewed(it) {
    hideMenus();
    if (!it || !it.needs_review) return;
    try {
      const saved = await invoke("knowledge_upsert", {
        root: proj.root,
        item: { ...it, needs_review: false, review_note: null },
      });
      if (disposed) return;
      items.value = saved;
      cacheItems(proj.root);
      if (detail.value?.id === it.id) {
        detail.value = items.value.find((x) => x.id === it.id) || null;
      }
      showSnackbar("已标为已复核");
    } catch (e) {
      showError(e);
    }
  }

  async function duplicate(it) {
    hideMenus();
    if (!it) return;
    const kind = normKind(it.kind);
    try {
      const saved = await invoke("knowledge_upsert", {
        root: proj.root,
        item: { id: "", text: it.text, kind, source: "manual", sector_id: it.sector_id || null, needs_review: false },
      });
      if (disposed) return;
      items.value = saved;
      cacheItems(proj.root);
      revealAfterSave(it.text, kind);
      showSnackbar("已复制为新条目");
    } catch (e) {
      showError(e);
    }
  }

  function askRemove(it) {
    hideMenus();
    if (!it) return;
    confirmDel.value = { id: it.id, text: it.text };
  }

  async function doRemove() {
    const target = confirmDel.value;
    confirmDel.value = null;
    if (!target) return;
    try {
      const saved = await invoke("knowledge_delete", { root: proj.root, id: target.id });
      if (disposed) return;
      items.value = saved;
      cacheItems(proj.root);
      if (detail.value?.id === target.id) closeDetail();
      showSnackbar("已删除");
    } catch (e) {
      showError(e);
    }
  }

  watch(
    () => proj.root,
    (r) => {
      load(r);
      ensureIntegrations().catch(() => {});
    },
    { immediate: true }
  );

  onUnmounted(() => {
    disposed = true;
    menuEls.clear();
  });

  return {
    proj,
    go,
    sectors,
    sectorName,
    KINDS,
    FILTERS,
    SORTS,
    items,
    search,
    filter,
    sortBy,
    selectedId,
    loading,
    refreshing,
    saving,
    detail,
    editor,
    confirmDel,
    KB_PAGES,
    kbPage,
    sharedData,
    availablePlatforms,
    sharedMcps,
    sharedSkills,
    sharedWarnings,
    sharedLoading,
    sharedError,
    sharedScannedAt,
    integrationsState,
    refreshShared,
    refreshAll,
    setMenu,
    normKind,
    when,
    sourceLabel,
    counts,
    shown,
    emptyState,
    markdownToPlain,
    pickItem,
    closeDetail,
    openAdd,
    openEdit,
    editFromDetail,
    saveEditor,
    toggleKind,
    markReviewed,
    duplicate,
    askRemove,
    doRemove,
  };
}
