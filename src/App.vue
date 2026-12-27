<script setup>
import {
  ref,
  reactive,
  provide,
  computed,
  onMounted,
  onUnmounted,
} from "vue";
import { listen } from "./lib/events.js";
import { invoke } from "./lib/tauri.js";
import { initService, retryConnect } from "./lib/service.js";
import { isTauri } from "./lib/platform.js";
import { getCurrentWindow } from "@tauri-apps/api/window";
import RemotePairGate from "./components/RemotePairGate.vue";
import ProjectsView from "./components/ProjectsView.vue";
import TasksView from "./components/TasksView.vue";
import ContractView from "./components/ContractView.vue";
import AgentsView from "./components/AgentsView.vue";
import BranchesView from "./components/BranchesView.vue";
import KnowledgeView from "./components/KnowledgeView.vue";
import SettingsView from "./components/SettingsView.vue";
import PermissionDialog from "./components/PermissionDialog.vue";
import ScopeRequestDialog from "./components/ScopeRequestDialog.vue";
import ElicitationDialog from "./components/ElicitationDialog.vue";
import AppDialog, { hasOpenModalDialog } from "./components/AppDialog.vue";
import AppContextMenu from "./components/AppContextMenu.vue";
import AppSnackbar from "./components/AppSnackbar.vue";
import GlobalLoader from "./components/GlobalLoader.vue";
import SetupGuideDialog from "./components/SetupGuideDialog.vue";
import { dismissSnackbar, showError, snackState } from "./composables/useSnackbar.js";
import { checkUpdateOnStartup } from "./lib/updater.js";
import { useProjectWork, PROJECT_WORK } from "./composables/useProjectWork.js";
import { showContractTasks } from "./composables/useTasksData.js";
import { bootProgress, setBootProgress, listenBootProgress } from "./composables/useBootProgress.js";
import { fetchCliStatus, warmPageCaches } from "./composables/useInvokeCache.js";
import { ensureIntegrations, applyIntegrations } from "./composables/useIntegrations.js";
import {
  entryOf,
  scanProject,
  forgetScan,
  startProjectPoller,
  stopProjectPoller,
} from "./composables/useProjectScan.js";

const tab = ref("map");
/* 服务桥是否在 Tauri 壳内：浏览器环境不渲染窗口控制按钮，也不调用窗口 API */
const inTauri = isTauri();
/* 启动服务桥状态：connecting / pairing / failed / ready。
   服务未连上时在标题栏以下展示连接中 / 重试 / 配对界面，标题栏始终保留可拖动与操作。 */
const bootGate = reactive({ phase: "connecting", error: "", detail: "" });

async function bootService() {
  const svc = await initService();
  if (svc.state === "need_pairing") {
    bootGate.phase = "pairing";
    bootGate.error = "";
    bootGate.detail = "";
    return;
  }
  if (svc.state === "failed") {
    bootGate.phase = "failed";
    bootGate.error = svc.lastError;
    bootGate.detail = svc.lastDetail || "";
    return;
  }
  bootGate.phase = "ready";
  bootGate.error = "";
  bootGate.detail = "";
}

async function onRetryService() {
  bootGate.phase = "connecting";
  bootGate.error = "";
  bootGate.detail = "";
  const svc = await retryConnect();
  if (svc.state === "need_pairing") {
    bootGate.phase = "pairing";
  } else if (svc.state === "failed") {
    bootGate.phase = "failed";
    bootGate.error = svc.lastError;
    bootGate.detail = svc.lastDetail || "";
  } else {
    bootGate.phase = "ready";
  }
}

/* 重连成功后各视图由 composable 自行刷新；这里补一次项目列表与当前项目快照 */
function onServiceReconnected() {
  proj.refresh().catch(() => {});
}

/* 首次使用且还没有可控 Agent 时自动打开配置向导 */
const guideOpen = ref(false);
/* 权限请求 / 范围申请 / 结构化提问共用到达顺序队列：同一时刻只显示一个弹窗 */
const permQueue = ref([]);
const scopeQueue = ref([]);
/* 结构化提问（elicitation/create）：按到达顺序排队，一次显示一个 */
const elicitQueue = ref([]);
const dialogOrder = ref([]); // [{ type: "perm" | "scope" | "elicit", id }]
function enqueueDialog(type, queueRef, item) {
  if (!item || !item.id) return;
  if (queueRef.value.some((x) => x.id === item.id)) return;
  dialogOrder.value = [...dialogOrder.value, { type, id: item.id }];
  queueRef.value = [...queueRef.value, item];
}
function headOf(type, queueRef) {
  const head = dialogOrder.value[0];
  if (!head || head.type !== type) return null;
  return queueRef.value.find((x) => x.id === head.id) || null;
}
function removeDialog(type, id) {
  if (!id) return;
  dialogOrder.value = dialogOrder.value.filter((x) => !(x.type === type && x.id === id));
  if (type === "perm") permQueue.value = permQueue.value.filter((x) => x.id !== id);
  else if (type === "scope") scopeQueue.value = scopeQueue.value.filter((x) => x.id !== id);
  else if (type === "elicit") {
    urlWaitComplete.delete(id);
    elicitQueue.value = elicitQueue.value.filter((x) => x.id !== id);
  }
}
const perm = computed(() => headOf("perm", permQueue));
const scopeReq = computed(() => headOf("scope", scopeQueue));
const elicitReq = computed(() => headOf("elicit", elicitQueue));
/* URL 模式已 accept、正在等 elicitation/complete 的提问 id：这段时间不能因 elicitation-resolved 提前关闭 */
const urlWaitComplete = new Set();
let unlisten = null;
let unlistenScope = null;
let unlistenElicit = null;
let unlistenElicitDone = null;
let unlistenTaskEvent = null;
let unlistenBoot = null;
let unlistenIntegrations = null;
let unWinState = null;

/* ---- 自制标题栏：只留右上角三个窗口操作 ---- */
const appWindow = (() => {
  try {
    return getCurrentWindow();
  } catch (_) {
    return null;
  }
})();
const maximized = ref(false);

async function syncMaximized() {
  if (!appWindow) return;
  try {
    maximized.value = await appWindow.isMaximized();
  } catch (_) { }
}

async function minimizeWin() {
  try {
    await appWindow?.minimize();
  } catch (e) {
    console.error(e);
  }
}

async function toggleMaxWin() {
  try {
    await appWindow?.toggleMaximize();
    await syncMaximized();
  } catch (e) {
    console.error(e);
  }
}

async function closeWin() {
  try {
    await appWindow?.close();
  } catch (e) {
    console.error(e);
  }
}

/* ---- 模态弹窗打开时标题栏仍可拖动 / 操作 ----
   m3e-dialog 走 <dialog>.showModal()，打开期间对话框以外的文档内容全部 inert：
   标题栏虽然可见（scrim 从标题栏下沿开始），但 DOM 事件到不了它的按钮与拖动区。
   这里在 document 捕获阶段兜底：模态弹窗打开且按在标题栏区域内时，按坐标转成
   拖动窗口 / 最小化 / 最大化 / 关闭。弹窗未打开时完全不介入。 */
const titlebarEl = ref(null);
const WIN_BTN_W = 46; // 与 .win-btn 宽度一致
function onTitlebarPointerDownWhenModal(e) {
  if (e.button !== 0 || !hasOpenModalDialog()) return;
  const bar = titlebarEl.value;
  if (!bar) return;
  const rect = bar.getBoundingClientRect();
  if (
    e.clientY < rect.top ||
    e.clientY >= rect.bottom ||
    e.clientX < rect.left ||
    e.clientX > rect.right
  ) {
    return;
  }
  const path = typeof e.composedPath === "function" ? e.composedPath() : [];
  /* 事件本来就落在标题栏或弹窗内（非 inert 情况）：交给正常路径，不重复处理 */
  if (path.includes(bar) || path.some((n) => n && n.tagName === "DIALOG")) return;
  e.preventDefault();
  e.stopPropagation();
  const fromRight = rect.right - e.clientX;
  if (inTauri && fromRight <= WIN_BTN_W * 3) {
    if (fromRight <= WIN_BTN_W) closeWin();
    else if (fromRight <= WIN_BTN_W * 2) toggleMaxWin();
    else minimizeWin();
    return;
  }
  try {
    appWindow?.startDragging?.();
  } catch (_) { }
}

function go(id) {
  if (id) tab.value = id;
}
provide("go", go);

/* 跨页打开指定任务：其他页面点「去任务」时直接选中对应任务。
   action 可选：edit / resume / redispatch —— 选中后由任务页打开对应弹窗（板块详情右键用） */
const taskFocus = ref({ id: "", ts: 0, action: "" });
function openTask(id, action = "") {
  if (!id) return;
  taskFocus.value = { id, ts: Date.now(), action: typeof action === "string" ? action : "" };
  tab.value = "tasks";
}
provide("openTask", openTask);
provide("taskFocus", taskFocus);

/* 从地图直接派活：指定板块后跳到任务页打开新建弹窗 */
const newTaskFocus = ref({ sectorId: "", ts: 0 });
function openNewTask(sectorId) {
  newTaskFocus.value = { sectorId: sectorId || "", ts: Date.now() };
  tab.value = "tasks";
}
provide("newTaskFocus", newTaskFocus);
provide("openNewTask", openNewTask);

/* 从地图跳到任务页并按板块筛选任务 */
const sectorTaskFocus = ref({ sectorId: "", ts: 0 });
function openTasksForSector(sectorId) {
  sectorTaskFocus.value = { sectorId: sectorId || "", ts: Date.now() };
  tab.value = "tasks";
}
provide("sectorTaskFocus", sectorTaskFocus);
provide("openTasksForSector", openTasksForSector);

/* 跳到任务页的活动面板：可指定会话或板块（实时施工态点击直达） */
const activityFocus = ref({ sessionId: "", sectorId: "", ts: 0 });
function openActivity(opts = {}) {
  activityFocus.value = {
    sessionId: opts.sessionId || "",
    sectorId: opts.sectorId || "",
    ts: Date.now(),
  };
  tab.value = "tasks";
}
provide("activityFocus", activityFocus);
provide("openActivity", openActivity);

/* ---- 项目状态：应用以项目为主导，标题栏即项目选择器 ---- */
function metaOf(info) {
  return info ? { name: info.name, branch: info.branch, is_git: info.is_git } : null;
}

const proj = reactive({
  root: "",
  projects: [],
  meta: null, // { name, branch, is_git }
  ready: false,
  /* 切换项目：先拿上次扫描的结果把标题栏填上，再后台静默重扫 */
  async switchTo(root) {
    if (!root) return;
    proj.root = root;
    try {
      localStorage.setItem("coloop.lastProject", root);
    } catch (_) { }
    const cached = entryOf(root);
    proj.meta = metaOf(cached?.info);
    if (!proj.ready) setBootProgress("正在打开项目…");
    /* 项目列表与扫描互不依赖，并行请求；扫描命中缓存时切项目也无需等待 */
    const [snapRes, listRes] = await Promise.allSettled([
      scanProject(root),
      invoke("projects_list"),
    ]);
    if (proj.root !== root) return;
    if (listRes.status === "fulfilled") proj.projects = listRes.value;
    if (snapRes.status === "fulfilled") {
      proj.meta = metaOf(snapRes.value?.info) || proj.meta;
    } else if (!cached) {
      proj.meta = null;
      showError(snapRes.reason);
    }
  },
  async add(path) {
    const r = (path || "").trim();
    if (!r) return;
    const [snap, list] = await Promise.all([
      scanProject(r, { force: true }),
      invoke("projects_list"),
    ]);
    proj.projects = list;
    proj.root = snap?.info?.root || r;
    proj.meta = metaOf(snap?.info);
    try {
      localStorage.setItem("coloop.lastProject", proj.root);
    } catch (_) { }
  },
  async removeCurrent() {
    if (!proj.root) return;
    forgetScan(proj.root);
    proj.projects = await invoke("project_forget", { root: proj.root });
    proj.root = "";
    proj.meta = null;
    if (proj.projects.length) await proj.switchTo(proj.projects[0].root);
  },
  async refresh() {
    proj.projects = await invoke("projects_list");
    if (proj.root) {
      try {
        const snap = await scanProject(proj.root);
        proj.meta = metaOf(snap?.info) || proj.meta;
      } catch (_) { }
    }
  },
});
provide("project", proj);

/* 项目工作数据提到应用层：任务页与协作组共用同一份任务 / 契约 / 验收 / Agent / 无人值守数据，
   从地图直接进入协作组时也能正常加载 */
const work = useProjectWork({ root: () => proj.root });
provide(PROJECT_WORK, work);

const tabs = [
  { id: "map", label: "地图", icon: "map" },
  { id: "tasks", label: "任务", icon: "checklist" },
  { id: "contracts", label: "协作组", icon: "handshake" },
  { id: "branches", label: "分支", icon: "call_split" },
  { id: "knowledge", label: "知识库", icon: "library_books" },
];
/* 配置类入口沉到侧边栏底部：Agent 与设置一组 */
const bottomTabs = [
  { id: "agents", label: "Agent", icon: "smart_toy" },
  { id: "settings", label: "设置", icon: "settings" },
];

/* 任务角标：所有未完成、未合并的任务（除「已合并 / 已完成」和已归档外的全部状态都要计数），
   与任务页「显示协作组任务」开关保持一致 */
const navTasks = computed(() => {
  const tasks = entryOf(proj.root)?.tasks || [];
  return showContractTasks.value ? tasks : tasks.filter((t) => !t.contract_id);
});
const unfinishedTasks = computed(() =>
  navTasks.value.filter((t) => !t.archived && !["merged", "completed"].includes(t.status))
);
const runningCount = computed(() => {
  return navTasks.value.filter((t) => !t.archived && t.status === "running").length;
});
/* 分支角标只数「待处理分支」：有任务对应的按任务状态判断（已合并 / 已完成不算，
   待审查、已终止等都算）；没有任务对应的孤立分支，只有 ahead > 0 或 changed > 0 才计数 */
const pendingBranches = computed(() => {
  const entry = entryOf(proj.root);
  const info = entry?.info;
  if (!info?.is_git) return [];
  const tasks = entry?.tasks || [];
  return (info.branches || []).filter((b) => {
    if (!b.name || b.name === info.main_branch) return false;
    const t = tasks.find((x) => x.branch === b.name);
    if (t) return !["merged", "completed"].includes(t.status);
    return (b.ahead || 0) > 0 || (b.changed || 0) > 0;
  });
});

function badgeOf(id) {
  if (id === "tasks") return unfinishedTasks.value.length;
  if (id === "branches") return pendingBranches.value.length;
  /* 协作组不显示角标 */
  return 0;
}
function badgeDetailOf(id) {
  if (id === "tasks") {
    return runningCount.value
      ? ` 个未完成 / 未合并的任务，其中 ${runningCount.value} 个正在执行`
      : " 个未完成 / 未合并的任务";
  }
  if (id === "branches") return " 个待处理分支";
  return "";
}
function badgeTitleOf(id) {
  return badgeOf(id) ? `${badgeOf(id)}${badgeDetailOf(id)}` : "";
}

const VIEWS = {
  map: ProjectsView,
  tasks: TasksView,
  contracts: ContractView,
  agents: AgentsView,
  branches: BranchesView,
  knowledge: KnowledgeView,
  settings: SettingsView,
};

/* ---- 项目选择器：m3e-menu 锚在触发按钮上 ---- */
const projBtn = ref(null);
const projMenu = ref(null);
const pickerOpen = ref(false);
const adding = ref(false);

const curName = computed(
  () => proj.meta?.name || proj.projects.find((p) => p.root === proj.root)?.name || "选择项目"
);
const curSub = computed(() => {
  if (!proj.meta) return proj.root ? "扫描中…" : "未选择";
  if (!proj.meta.is_git) return "非 Git 仓库";
  return proj.meta.branch || "无分支";
});
const initial = computed(() => (curName.value || "C").slice(0, 1).toUpperCase());

function togglePicker() {
  projMenu.value?.toggle(projBtn.value);
}

function onMenuToggle(e) {
  pickerOpen.value = e.newState === "open";
  if (pickerOpen.value) proj.refresh().catch(() => { });
}

async function pick(root) {
  projMenu.value?.hide();
  await proj.switchTo(root);
}

async function addFromFolder() {
  if (adding.value) return;
  adding.value = true;
  try {
    const path = await invoke("pick_project_folder");
    if (!path) return;
    await proj.add(path);
    projMenu.value?.hide();
  } catch (e) {
    showError(e);
  } finally {
    adding.value = false;
  }
}

/* 移除项目前先确认（只移出列表，不删除本机文件） */
const confirmRemove = ref(false);
function askRemoveCurrent() {
  if (!proj.root) return;
  projMenu.value?.hide();
  confirmRemove.value = true;
}
async function removeCurrent() {
  confirmRemove.value = false;
  try {
    await proj.removeCurrent();
  } catch (e) {
    showError(e);
  }
}


/* ---- 权限弹窗 ---- */
provide("perm", perm);

async function answer(allow, remember = false) {
  const req = perm.value;
  if (!req) return;
  removeDialog("perm", req.id);
  try {
    await invoke("answer_permission", { id: req.id, allow, remember });
  } catch (e) {
    console.error("answer_permission failed", e);
  }
}

/* ---- 申请额外修改范围弹窗 ---- */
async function answerScope(allow) {
  const req = scopeReq.value;
  if (!req) return;
  removeDialog("scope", req.id);
  try {
    await invoke("answer_scope_request", { id: req.id, allow });
  } catch (e) {
    console.error("answer_scope_request failed", e);
  }
}

/* ---- 结构化提问弹窗 ---- */
provide("elicit", elicitReq);

async function answerElicit(action, content = null) {
  const req = elicitReq.value;
  if (!req) return;
  removeDialog("elicit", req.id);
  try {
    await invoke("answer_elicitation", { id: req.id, action, content });
  } catch (e) {
    console.error("answer_elicitation failed", e);
  }
}
/* URL 模式：用户点击打开浏览器后先 accept，弹窗保留到收到 elicitation/complete 再关闭 */
async function acceptElicitUrl() {
  const req = elicitReq.value;
  if (!req) return;
  urlWaitComplete.add(req.id);
  try {
    const ok = await invoke("answer_elicitation", { id: req.id, action: "accept", content: {} });
    if (!ok) removeDialog("elicit", req.id);
  } catch (e) {
    console.error("answer_elicitation failed", e);
    removeDialog("elicit", req.id);
  }
}
/* URL 已打开后的关闭 / ESC：只移出队列，后端请求已 accept */
function dismissElicit() {
  const req = elicitReq.value;
  if (!req) return;
  removeDialog("elicit", req.id);
}

onMounted(async () => {
  document.addEventListener("pointerdown", onTitlebarPointerDownWhenModal, true);
  /* 先等本地服务桥连上（或进入配对 / 失败兜底态），再订阅事件与加载首屏数据 */
  await bootService();
  if (bootGate.phase !== "ready") return;
  window.addEventListener("coloop:reconnected", onServiceReconnected);
  /* 先订阅后台启动阶段事件，再执行后续步骤，保证 project_open 的实时进度不丢 */
  setBootProgress("正在连接后台事件通道…");
  unlistenBoot = await listenBootProgress();
  /* 启动自动探测：后端启动后台扫描所有 Agent 平台，完成后推送 integrations-updated；
     前端同时主动拉取一次，确保扫描已完成时立即拿到结果，失败也不影响其它功能 */
  unlistenIntegrations = await listen("integrations-updated", (event) => {
    applyIntegrations(event.payload);
  });
  ensureIntegrations().catch(() => { });
  setBootProgress("正在注册后台事件监听…");
  unlisten = await listen("permission-request", (event) => {
    enqueueDialog("perm", permQueue, event.payload);
  });
  unlistenScope = await listen("scope-request", (event) => {
    enqueueDialog("scope", scopeQueue, event.payload);
  });
  unlistenElicit = await listen("elicitation-request", (event) => {
    enqueueDialog("elicit", elicitQueue, event.payload);
  });
  /* 超时 / 取消 / 答案已投递：移除仍在队列里的提问；URL 已 accept 等 complete 通知的除外 */
  unlistenElicitDone = await listen("elicitation-resolved", (event) => {
    const p = event.payload;
    if (!p || !p.id) return;
    if (urlWaitComplete.has(p.id)) return;
    removeDialog("elicit", p.id);
  });
  /* URL 模式：后台收到 elicitation/complete 后关闭对应弹窗 */
  unlistenTaskEvent = await listen("task-event", (event) => {
    const ev = event.payload;
    if (!ev || ev.kind !== "elicitation_complete") return;
    let data = null;
    try {
      data = JSON.parse(ev.payload || "{}");
    } catch (_) {
      data = null;
    }
    const eid = data?.elicitationId;
    if (!eid) return;
    const hit = elicitQueue.value.filter((x) => x.url && x.url.elicitationId === eid).map((x) => x.id);
    for (const id of hit) removeDialog("elicit", id);
  });
  if (appWindow) {
    try {
      await syncMaximized();
      unWinState = await appWindow.onResized(() => syncMaximized());
    } catch (_) { }
  }
  try {
    setBootProgress("正在读取已保存的项目列表…");
    proj.projects = await invoke("projects_list");
    let last = "";
    try {
      last = localStorage.getItem("coloop.lastProject") || "";
    } catch (_) { }
    const pickItem =
      proj.projects.find((p) => (p.root || "").toLowerCase() === last.toLowerCase()) ||
      proj.projects[0];
    if (pickItem) await proj.switchTo(pickItem.root);
  } catch (e) {
    console.error(e);
  } finally {
    setBootProgress("正在准备界面…");
    proj.ready = true;
    /* 首帧已渲染：通知壳显示主窗口（浏览器环境下为空操作） */
    invoke("app_ready").catch(() => {});
    /* 后台轮询：任务 / 分支 / 地图共用，窗口不可见时暂停 */
    startProjectPoller(() => proj.root);
    scheduleWarmCaches();
    /* 启动时后台静默检查一次更新（不阻塞首屏；结果供设置页「关于」接手） */
    checkUpdateOnStartup();
  }
  /* 首次启动引导：本地没有配置完成的记录，且当前没有任何可控 Agent 时打开向导 */
  try {
    const seen = localStorage.getItem("coloop.setupSeen") === "1";
    if (!seen) {
      const st = await fetchCliStatus();
      const anyReady = Array.isArray(st)
        && st.some((s) => s.exists && s.check_state === "ok" && s.auth_state !== "missing");
      if (anyReady) localStorage.setItem("coloop.setupSeen", "1");
      else guideOpen.value = true;
    }
  } catch (_) { }
});

/* 空闲时预热其它分页的数据缓存：不阻塞首屏，首次切页也能直接出内容 */
let warmTimer = 0;
let warmIdle = 0;
function scheduleWarmCaches() {
  const run = () => {
    warmTimer = 0;
    warmIdle = 0;
    warmPageCaches(proj.root);
  };
  if (typeof window !== "undefined" && typeof window.requestIdleCallback === "function") {
    warmIdle = window.requestIdleCallback(run, { timeout: 2000 });
  } else {
    warmTimer = setTimeout(run, 600);
  }
}

onUnmounted(() => {
  document.removeEventListener("pointerdown", onTitlebarPointerDownWhenModal, true);
  if (warmTimer) clearTimeout(warmTimer);
  if (warmIdle && typeof window.cancelIdleCallback === "function") window.cancelIdleCallback(warmIdle);
  window.removeEventListener("coloop:reconnected", onServiceReconnected);
  if (unlisten) unlisten();
  if (unlistenScope) unlistenScope();
  if (unlistenElicit) unlistenElicit();
  if (unlistenElicitDone) unlistenElicitDone();
  if (unlistenTaskEvent) unlistenTaskEvent();
  if (unlistenBoot) unlistenBoot();
  if (unlistenIntegrations) unlistenIntegrations();
  if (unWinState) unWinState();
  stopProjectPoller();
});
</script>

<template>
  <div class="shell" :class="{ 'is-booting': !proj.ready, 'gate-active': bootGate.phase !== 'ready' }">
    <!-- 自制标题栏：始终渲染，去掉系统边框，只保留右上角三个窗口操作；浏览器环境不渲染按钮 -->
    <header ref="titlebarEl" class="titlebar" data-tauri-drag-region>
      <div class="tb-brand" data-tauri-drag-region>
        <span class="tb-name" data-tauri-drag-region>CoLoop</span>
      </div>
      <div class="tb-actions" v-if="inTauri">
        <button class="win-btn" aria-label="最小化" title="最小化" @click="minimizeWin">
          <span class="material-symbols-rounded" aria-hidden="true">remove</span>
        </button>
        <button class="win-btn middle-btn" :aria-label="maximized ? '还原' : '最大化'" :title="maximized ? '还原' : '最大化'"
          @click="toggleMaxWin">
          <span class="material-symbols-rounded" aria-hidden="true">{{ maximized ? "filter_none" : "crop_square"
            }}</span>
        </button>
        <button class="win-btn close" aria-label="关闭" title="关闭" @click="closeWin">
          <span class="material-symbols-rounded" aria-hidden="true">close</span>
        </button>
      </div>
    </header>

    <RemotePairGate v-if="bootGate.phase === 'pairing'" class="below-titlebar" @paired="bootService" />

    <div v-else-if="bootGate.phase !== 'ready'" class="gate-screen below-titlebar">
      <m3e-loading-indicator
        v-if="bootGate.phase === 'connecting'"
        class="gate-indicator"
        variant="contained"
        aria-hidden="true"
      ></m3e-loading-indicator>
      <span v-else class="material-symbols-rounded gate-fail-icon" aria-hidden="true">cloud_off</span>
      <p class="gate-title">{{ bootGate.phase === "connecting" ? "正在连接 CoLoop 本地服务" : "本地服务连接失败" }}</p>
      <p v-if="bootGate.phase === 'connecting'" class="gate-hint">首次启动或服务正在重新编译时可能需要稍候，可点击下方重试。</p>
      <p v-if="bootGate.error" class="gate-error">{{ bootGate.error }}</p>
      <p v-if="bootGate.detail" class="gate-detail">{{ bootGate.detail }}</p>
      <m3e-button
        v-if="bootGate.phase !== 'pairing'"
        :variant="bootGate.phase === 'failed' ? 'filled' : 'text'"
        class="gate-retry"
        @click="onRetryService"
      >
        重试
      </m3e-button>
    </div>

    <div v-if="bootGate.phase === 'ready'" class="app">
      <!-- 展开式导航轨道（M3 Expressive 推荐替代 drawer）：顶部即项目选择器 -->
      <aside class="rail">
        <div class="rail-top">
          <button ref="projBtn" class="proj-btn" :class="{ open: pickerOpen }" :aria-label="`选择项目：${curName}`"
            :aria-expanded="pickerOpen" aria-haspopup="menu" @click="togglePicker">
            <span class="proj-avatar" aria-hidden="true">{{ initial }}</span>
            <span class="proj-text">
              <span class="proj-name">{{ curName }}</span>
              <span class="proj-sub">{{ curSub }}</span>
            </span>
            <span class="material-symbols-rounded caret" aria-hidden="true">{{ pickerOpen ? "expand_less" :
              "expand_more" }}</span>
          </button>

          <m3e-menu id="proj-menu" ref="projMenu" class="proj-menu" @toggle="onMenuToggle">
            <m3e-menu-item v-for="p in proj.projects" :key="p.root" :title="p.root" @click="pick(p.root)">
              <span slot="icon" class="pick-avatar" aria-hidden="true">{{
                p.name.slice(0, 1).toUpperCase()
              }}</span>
              <span class="pick-name">{{ p.name }}</span>
              <span v-if="p.root === proj.root" class="material-symbols-rounded-fill" slot="trailing-icon"
                aria-hidden="true">check</span>
            </m3e-menu-item>

            <m3e-divider></m3e-divider>

            <m3e-menu-item :disabled="adding" @click="addFromFolder">
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{ adding ? "progress_activity" :
                "add" }}</span>
              {{ adding ? "正在打开…" : "添加项目" }}
            </m3e-menu-item>
            <m3e-menu-item v-if="proj.root" @click="askRemoveCurrent">
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">delete</span>
              移除项目
            </m3e-menu-item>
          </m3e-menu>
        </div>

        <m3e-nav-rail class="rail-nav" mode="expanded" aria-label="主导航">
          <m3e-nav-item v-for="t in tabs" :id="`nav-${t.id}`" :key="t.id" :selected="tab === t.id" @click="tab = t.id">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{ t.icon }}</span>
            <span class="material-symbols-rounded-fill" slot="selected-icon" aria-hidden="true">{{ t.icon }}</span>
            <span class="nav-label">
              <span>{{ t.label }}</span>
              <m3e-badge v-if="badgeOf(t.id)" class="nav-badge" :title="badgeTitleOf(t.id)">{{ badgeOf(t.id) }}<span class="sr-only">{{ badgeDetailOf(t.id) }}</span></m3e-badge>
            </span>
          </m3e-nav-item>
        </m3e-nav-rail>

        <div class="rail-bottom">
          <m3e-nav-rail class="rail-nav" mode="expanded" aria-label="配置">
            <m3e-nav-item v-for="t in bottomTabs" :id="`nav-${t.id}`" :key="t.id" :selected="tab === t.id"
              @click="tab = t.id">
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{ t.icon }}</span>
              <span class="material-symbols-rounded-fill" slot="selected-icon" aria-hidden="true">{{ t.icon }}</span>
              {{ t.label }}
            </m3e-nav-item>
          </m3e-nav-rail>
        </div>
      </aside>

      <m3e-content-pane class="stage">
        <!-- 分页离开即卸载：释放对应页面的 DOM、定时器与事件订阅；
           任务 / 契约等共享数据在应用级 useProjectWork 与扫描缓存中，
           重新挂载时靠缓存快速铺出内容。加载中的页面各自展示骨架屏。 -->
      <component v-if="proj.ready" :is="VIEWS[tab]" :key="tab" />
      </m3e-content-pane>
    </div>

    <!-- 全局加载器：挂在 .shell 下（与标题栏平级），只覆盖标题栏以下区域，启动期间仍可拖动和操作窗口 -->
    <GlobalLoader v-if="bootGate.phase === 'ready'" :show="!proj.ready" :text="bootProgress.text" />

    <PermissionDialog v-if="perm" :req="perm" @answer="answer" />
    <ScopeRequestDialog v-if="scopeReq" :key="scopeReq.id" :req="scopeReq" @answer="answerScope" />
    <ElicitationDialog
      v-if="elicitReq"
      :key="elicitReq.id"
      :req="elicitReq"
      @answer="answerElicit"
      @url-accept="acceptElicitUrl"
      @dismiss="dismissElicit"
    />
    <SetupGuideDialog :open="guideOpen" @close="guideOpen = false" />

    <!-- 移除项目确认：只移出列表，不动本机文件 -->
    <AppDialog :open="confirmRemove" dismissible max-width="460px" @close="confirmRemove = false">
      <template #header>
        <div class="dlg-title">移除项目</div>
        <div class="dlg-sub">{{ curName }}</div>
      </template>
      <p class="dlg-text">仅移出列表，不删除本机文件。</p>
      <template #actions>
        <m3e-button variant="text" @click="confirmRemove = false">取消</m3e-button>
        <m3e-button variant="filled" @click="removeCurrent">移除</m3e-button>
      </template>
    </AppDialog>

    <AppContextMenu />

    <AppSnackbar
      v-if="snackState.current"
      :key="snackState.current.id"
      :kind="snackState.current.kind"
      :message="snackState.current.message"
      :duration="snackState.current.duration"
      @close="dismissSnackbar"
    />
  </div>
</template>

<style scoped>
.shell {
  position: relative;
  display: flex;
  flex-direction: column;
  height: 100%;
}

/* 启动遮罩未撤下前，只隐藏标题栏以下的侧栏与主区；标题栏保持可见可操作 */
.shell.is-booting > .app {
  visibility: hidden;
}

/* 服务桥未就绪期间，标题栏以下的业务视图隐藏，标题栏仍保留可拖动与操作 */
.shell.gate-active > .app {
  visibility: hidden;
}

/* 服务桥连接中 / 失败兜底面板：位置由 .below-titlebar 限定在标题栏以下 */
.gate-screen {
  z-index: 20;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 12px;
  padding: 24px;
  background: var(--surface-container-low);
  color: var(--on-surface);
}

.gate-indicator {
  scale: 1.2;
}

.gate-fail-icon {
  font-size: 32px;
  color: var(--error);
}

.gate-title {
  margin: 0;
  font-size: 17px;
  line-height: 24px;
  font-weight: 600;
  text-align: center;
}

.gate-hint {
  margin: 0;
  max-width: 420px;
  font-size: 13px;
  line-height: 18px;
  color: var(--on-surface-variant);
  text-align: center;
}

.gate-error {
  margin: 0;
  max-width: 420px;
  font-size: 13px;
  line-height: 18px;
  color: var(--error);
  text-align: center;
  word-break: break-all;
}

.gate-detail {
  margin: 0;
  max-width: 420px;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
  text-align: center;
  word-break: break-all;
}

.gate-retry {
  margin-top: 8px;
}


/* ---- 标题栏（高 40px，除右上三个按钮外全部可拖动） ---- */
.titlebar {
  flex: none;
  height: var(--titlebar-h, 40px);
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding-left: 14px;
  background: var(--surface-container-low);
  user-select: none;
}

.tb-brand {
  display: flex;
  gap: 8px;
  min-width: 0;
  flex: 1;
}

.tb-mark {
  width: 22px;
  height: 22px;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: 6px;
  overflow: hidden;
}

.tb-mark img {
  width: 100%;
  height: 100%;
  object-fit: contain;
  display: block;
}

.tb-name {
  font-size: 1rem;
  font-weight: 700;
  letter-spacing: 0.02em;
  color: var(--secondary);
  flex: none;

  margin-left: 0.5rem;
}

.tb-actions {
  display: flex;
  align-items: stretch;
  height: 100%;
  flex: none;
}

.win-btn {
  width: 46px;
  height: 100%;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: none;
  background: transparent;
  color: var(--on-surface-variant);
  transition:
    background var(--spring-effects),
    color var(--spring-effects);
}

.win-btn .material-symbols-rounded {
  font-size: 1.25rem;
}

.middle-btn .material-symbols-rounded {
  font-size: 1rem;
}

.win-btn:hover {
  background: var(--surface-container-highest);
  color: var(--on-surface);
}

.win-btn.close:hover {
  background: var(--error);
  color: var(--on-error);
}

.app {
  position: relative;
  display: flex;
  flex: 1;
  min-height: 0;
  background: var(--surface-container-low);
}

/* 展开式导航轨道：surface container 色，无分隔线 */
.rail {
  width: var(--rail-w, 236px);
  flex: none;
  display: flex;
  flex-direction: column;
  padding: 16px 12px 18px;
  background: var(--surface-container-low);
  overflow: hidden;
}

.rail-top {
  margin-bottom: 14px;
}

/* 项目选择器：标题栏 + 项目切换 */
.proj-btn {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  padding: 10px;
  border: none;
  border-radius: var(--r-xl);
  background: transparent;
  color: var(--on-surface);
  text-align: left;
  transition: background var(--spring-effects);
}

.proj-btn:hover {
  background: var(--surface-container-high);
}

.proj-btn.open {
  background: var(--primary-container);
  color: var(--on-primary-container);
}

.proj-avatar {
  width: 36px;
  height: 36px;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: var(--r-md);
  background: var(--tertiary-container);
  color: var(--on-tertiary-container);
  font-size: 16px;
  font-weight: 600;
}

.proj-btn.open .proj-avatar {
  background: var(--primary);
  color: var(--on-primary);
}

.proj-text {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
}

.proj-name {
  font-size: 16px;
  line-height: 22px;
  font-weight: 600;
  letter-spacing: 0.01em;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.proj-sub {
  font-size: 12px;
  line-height: 16px;
  letter-spacing: 0.03em;
  color: var(--on-surface-variant);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.proj-btn.open .proj-sub {
  color: var(--on-primary-container);
  opacity: 0.8;
}

.caret {
  font-size: 20px;
  flex: none;
  color: var(--on-surface-variant);
}

.proj-btn.open .caret {
  color: var(--on-primary-container);
}

/* 项目菜单：最小宽度对齐触发按钮，最大宽度由菜单项文本截断自然撑开，不再溢出菜单表面 */
.proj-menu {
  --m3e-menu-container-min-width: 212px;
  --m3e-menu-container-max-width: none;
}

.pick-name {
  display: inline-block;
  max-width: 168px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  vertical-align: bottom;
}

.pick-avatar {
  width: 24px;
  height: 24px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: var(--r-sm);
  background: var(--well);
  color: var(--on-surface-variant);
  font-size: 12px;
  font-weight: 600;
}

.rail-nav {
  --m3e-nav-rail-expanded-width: 100%;
  --m3e-nav-rail-top-space: 0;
  --m3e-nav-rail-bottom-space: 0;
  --m3e-nav-rail-inline-padding: 0.5rem;
  --m3e-nav-bar-container-color: transparent;
  flex: none;
}

.nav-label {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.nav-badge {
  display: inline-flex;
  align-items: center;
  height: 1rem;
  pointer-events: auto;
  user-select: none;
  --m3e-badge-container-color: var(--error);
  --m3e-badge-color: var(--on-error);
  --m3e-badge-medium-size: 18px;
  --m3e-badge-medium-font-size: 11px;
  --m3e-badge-medium-line-height: 16px;
  --m3e-badge-medium-font-weight: 600;
  --m3e-badge-medium-tracking: 0.02em;
  font-variant-numeric: tabular-nums;
}

.sr-only {
  position: absolute;
  width: 1px;
  height: 1px;
  margin: -1px;
  padding: 0;
  overflow: hidden;
  clip-path: inset(50%);
  white-space: nowrap;
  border: 0;
}

/* 配置入口贴底：由剩余空间的自动外边距顶到侧边栏底部，divider + 小标题与主导航分隔 */
.rail-bottom {
  margin-top: auto;
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding-top: 4px;
}

.rail-subhead {
  padding: 0 12px;
  font-size: 12px;
  line-height: 16px;
  letter-spacing: 0.04em;
  color: var(--on-surface-variant);
}

/* 移除项目确认弹窗正文 */
.dlg-text {
  margin: 0;
  font-size: 13px;
  line-height: 20px;
  color: var(--on-surface-variant);
}

/* 内容区舞台：m3e-content-pane 承载圆角表面与纵向滚动，加载遮罩绝对定位铺满舞台 */
.stage {
  position: relative;
  flex: 1;
  min-width: 0;
  min-height: 0;
  margin: 0 0.5rem 0.5rem 0;
  --m3e-content-pane-container-shape: var(--r-2xl);
  --m3e-content-pane-container-color: var(--surface);
  --m3e-content-pane-container-padding: 0px;
  /* 页面内布局按内容区实际宽度响应（侧栏占掉宽度后窗口媒体查询不再准确） */
  container-type: inline-size;
  container-name: stage;
}
</style>
