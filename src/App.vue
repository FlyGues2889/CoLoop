<script setup>
import { ref, reactive, provide, computed, onMounted, onUnmounted } from "vue";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import ProjectsView from "./components/ProjectsView.vue";
import TasksView from "./components/TasksView.vue";
import AgentsView from "./components/AgentsView.vue";
import BranchesView from "./components/BranchesView.vue";
import KnowledgeView from "./components/KnowledgeView.vue";
import SettingsView from "./components/SettingsView.vue";
import PermissionDialog from "./components/PermissionDialog.vue";
import M3Snackbar from "./components/m3/M3Snackbar.vue";
import { showError } from "./composables/useSnackbar.js";
import {
  entryOf,
  scanProject,
  forgetScan,
  startProjectPoller,
  stopProjectPoller,
} from "./composables/useProjectScan.js";

const tab = ref("map");
/* 并行任务可能同时请求权限：按到达顺序排队，一次显示一个 */
const permQueue = ref([]);
const perm = computed(() => permQueue.value[0] || null);
let unlisten = null;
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
  } catch (_) {}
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

function go(id) {
  if (id) tab.value = id;
}
provide("go", go);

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
    } catch (_) {}
    const cached = entryOf(root);
    proj.meta = metaOf(cached?.info);
    try {
      const snap = await scanProject(root);
      if (proj.root === root) proj.meta = metaOf(snap?.info);
      proj.projects = await invoke("projects_list");
    } catch (e) {
      if (!cached) {
        proj.meta = null;
        showError(e);
      }
    }
  },
  async add(path) {
    const r = (path || "").trim();
    if (!r) return;
    const snap = await scanProject(r, { force: true });
    proj.projects = await invoke("projects_list");
    proj.root = snap?.info?.root || r;
    proj.meta = metaOf(snap?.info);
    try {
      localStorage.setItem("coloop.lastProject", proj.root);
    } catch (_) {}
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
      } catch (_) {}
    }
  },
});
provide("project", proj);

const tabs = [
  { id: "map", label: "地图", icon: "map" },
  { id: "tasks", label: "任务", icon: "checklist" },
  { id: "agents", label: "Agent", icon: "smart_toy" },
  { id: "branches", label: "分支", icon: "call_split" },
  { id: "knowledge", label: "知识库", icon: "library_books" },
  { id: "settings", label: "设置", icon: "settings" },
];

/* 活跃会话：已派发、还没跑完的任务会话（执行中）。任务 / 分支标签各显示一个角标 */
const activeSessions = computed(() =>
  (entryOf(proj.root)?.tasks || []).filter((t) => t.status === "running")
);

function badgeOf(id) {
  if (id === "tasks") return activeSessions.value.length;
  if (id === "branches") return activeSessions.value.filter((t) => !!t.branch).length;
  return 0;
}

const VIEWS = {
  map: ProjectsView,
  tasks: TasksView,
  agents: AgentsView,
  branches: BranchesView,
  knowledge: KnowledgeView,
  settings: SettingsView,
};

/* ---- 项目选择器 ---- */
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
  pickerOpen.value = !pickerOpen.value;
  if (pickerOpen.value) proj.refresh().catch(() => {});
}

async function pick(root) {
  pickerOpen.value = false;
  await proj.switchTo(root);
}

async function addFromFolder() {
  if (adding.value) return;
  adding.value = true;
  try {
    const path = await invoke("pick_project_folder");
    if (!path) return;
    await proj.add(path);
    pickerOpen.value = false;
  } catch (e) {
    showError(e);
  } finally {
    adding.value = false;
  }
}

async function removeCurrent() {
  try {
    await proj.removeCurrent();
    pickerOpen.value = false;
  } catch (e) {
    showError(e);
  }
}

/* ---- 权限弹窗 ---- */
provide("perm", perm);

async function answer(allow, remember = false) {
  const req = permQueue.value[0];
  if (!req) return;
  permQueue.value = permQueue.value.slice(1);
  try {
    await invoke("answer_permission", { id: req.id, allow, remember });
  } catch (e) {
    console.error("answer_permission failed", e);
  }
}

onMounted(async () => {
  unlisten = await listen("permission-request", (event) => {
    const p = event.payload;
    if (!p || !p.id) return;
    if (permQueue.value.some((x) => x.id === p.id)) return;
    permQueue.value = [...permQueue.value, p];
  });
  if (appWindow) {
    try {
      await syncMaximized();
      unWinState = await appWindow.onResized(() => syncMaximized());
    } catch (_) {}
  }
  try {
    proj.projects = await invoke("projects_list");
    let last = "";
    try {
      last = localStorage.getItem("coloop.lastProject") || "";
    } catch (_) {}
    const pickItem =
      proj.projects.find((p) => (p.root || "").toLowerCase() === last.toLowerCase()) ||
      proj.projects[0];
    if (pickItem) await proj.switchTo(pickItem.root);
  } catch (e) {
    console.error(e);
  } finally {
    proj.ready = true;
    /* 后台轮询：任务 / 分支 / 地图共用，窗口不可见时暂停 */
    startProjectPoller(() => proj.root);
  }
});

onUnmounted(() => {
  if (unlisten) unlisten();
  if (unWinState) unWinState();
  stopProjectPoller();
});
</script>

<template>
  <div class="shell">
    <!-- 自制标题栏：去掉系统边框，只保留右上角三个窗口操作 -->
    <header class="titlebar" data-tauri-drag-region>
      <div class="tb-brand" data-tauri-drag-region>
        <span class="tb-mark" aria-hidden="true"><img src="/appIcon.png" alt="" /></span>
        <span class="tb-name" data-tauri-drag-region>CoLoop</span>
      </div>
      <div class="tb-actions">
        <button class="win-btn" aria-label="最小化" title="最小化" @click="minimizeWin">
          <span class="msr" aria-hidden="true">remove</span>
        </button>
        <button
          class="win-btn"
          :aria-label="maximized ? '还原' : '最大化'"
          :title="maximized ? '还原' : '最大化'"
          @click="toggleMaxWin"
        >
          <span class="msr" aria-hidden="true">{{ maximized ? "filter_none" : "crop_square" }}</span>
        </button>
        <button class="win-btn close" aria-label="关闭" title="关闭" @click="closeWin">
          <span class="msr" aria-hidden="true">close</span>
        </button>
      </div>
    </header>

    <div class="app">
    <!-- 展开式导航轨道（M3 Expressive 推荐替代 drawer）：标题栏即项目选择器 -->
    <aside class="rail">
      <div class="rail-top">
        <button
          class="proj-btn"
          :class="{ open: pickerOpen }"
          :aria-expanded="pickerOpen"
          aria-haspopup="listbox"
          @click="togglePicker"
        >
          <span class="proj-avatar" aria-hidden="true">{{ initial }}</span>
          <span class="proj-text">
            <span class="proj-name">{{ curName }}</span>
            <span class="proj-sub">{{ curSub }}</span>
          </span>
          <span class="msr caret" aria-hidden="true">{{ pickerOpen ? "close" : "expand_more" }}</span>
        </button>

        <template v-if="pickerOpen">
          <div class="pick-backdrop" @click="pickerOpen = false"></div>
          <div class="picker" role="listbox" aria-label="切换项目">
            <button
              v-for="p in proj.projects"
              :key="p.root"
              class="pick-item"
              :class="{ on: p.root === proj.root }"
              role="option"
              :aria-selected="p.root === proj.root"
              :title="p.root"
              @click="pick(p.root)"
            >
              <span class="pick-avatar" aria-hidden="true">{{ p.name.slice(0, 1).toUpperCase() }}</span>
              <span class="grow pick-name">{{ p.name }}</span>
              <span v-if="p.root === proj.root" class="msr-fill pick-check" aria-hidden="true">check</span>
            </button>

            <div class="pick-sep" aria-hidden="true"></div>
            <button
              class="pick-item pick-add-item"
              :disabled="adding"
              @click="addFromFolder"
            >
              <span class="pick-avatar pick-add-ico" aria-hidden="true">
                <span :class="adding ? 'msr is-spinning' : 'msr'">{{ adding ? "progress_activity" : "add" }}</span>
              </span>
              <span class="grow pick-name">{{ adding ? "正在打开…" : "添加项目" }}</span>
              <span class="msr pick-add-hint" aria-hidden="true">folder_open</span>
            </button>
            <button v-if="proj.root" class="pick-remove" @click="removeCurrent">
              <span class="msr" aria-hidden="true">delete</span>移除项目
            </button>
          </div>
        </template>
      </div>

      <nav class="rail-nav" aria-label="主导航">
        <button
          v-for="t in tabs"
          :key="t.id"
          class="rail-item"
          :class="{ active: tab === t.id }"
          :aria-current="tab === t.id ? 'page' : undefined"
          @click="tab = t.id"
        >
          <span class="ind">
            <span class="rail-ico" :class="tab === t.id ? 'msr-fill' : 'msr'" aria-hidden="true">{{ t.icon }}</span>
            <span class="rl">{{ t.label }}</span>
          </span>
          <span
            v-if="badgeOf(t.id)"
            class="rail-badge"
            :title="`${badgeOf(t.id)} 个未完成的活跃会话`"
            :aria-label="`${badgeOf(t.id)} 个未完成的活跃会话`"
          >
            {{ badgeOf(t.id) }}
          </span>
        </button>
      </nav>
    </aside>

    <main class="main">
      <Transition name="view" mode="out-in">
        <component :is="VIEWS[tab]" :key="tab" />
      </Transition>
    </main>
    </div>

    <PermissionDialog v-if="perm" :req="perm" @answer="answer" />
    <M3Snackbar />
  </div>
</template>

<style scoped>
.shell {
  display: flex;
  flex-direction: column;
  height: 100%;
  background: var(--surface);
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
  align-items: center;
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
  object-fit: cover;
  display: block;
}

.tb-name {
  font-size: 12.5px;
  font-weight: 600;
  letter-spacing: 0.02em;
  color: var(--on-surface);
  flex: none;
}

.tb-div {
  width: 1px;
  height: 12px;
  flex: none;
  background: var(--outline-variant);
}

.tb-proj {
  font-size: 12.5px;
  color: var(--on-surface-variant);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  max-width: 320px;
}

.tb-branch {
  font-size: 11.5px;
  color: var(--on-surface-variant);
  opacity: 0.7;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  max-width: 220px;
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
  transition: background var(--dur-effects) var(--ease-effects),
    color var(--dur-effects) var(--ease-effects);
}

.win-btn .msr {
  font-size: 16px;
}

.win-btn:hover {
  background: var(--surface-container-highest);
  color: var(--on-surface);
}

.win-btn.close:hover {
  background: #c42b1c;
  color: #ffffff;
}

.app {
  display: flex;
  flex: 1;
  min-height: 0;
  background: var(--surface);
}

/* 展开式导航轨道：surface container 色，无分隔线 */
.rail {
  width: var(--rail-w, 236px);
  flex: none;
  display: flex;
  flex-direction: column;
  padding: 16px 12px 18px;
  background: var(--surface-container);
}

.rail-top {
  position: relative;
  margin-bottom: 14px;
}

/* 项目选择器：标题栏 + 项目切换 */
.proj-btn {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  padding: 10px 10px 10px 10px;
  border: none;
  border-radius: var(--r-xl);
  background: transparent;
  color: var(--on-surface);
  text-align: left;
  transition: background var(--dur-effects) var(--ease-effects),
    transform var(--dur-spatial-fast) var(--ease-spatial-fast);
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
  flex: none;
  font-size: 20px;
  color: var(--on-surface-variant);
}

.proj-btn.open .caret {
  color: var(--on-primary-container);
}

.pick-backdrop {
  position: fixed;
  inset: 0;
  z-index: 40;
}

.picker {
  position: absolute;
  top: calc(100% + 6px);
  left: 0;
  width: 324px;
  z-index: 41;
  padding: 8px;
  border-radius: var(--r-xl);
  background: var(--surface-container-high);
  box-shadow: var(--elevation-3);
  display: flex;
  flex-direction: column;
  gap: 2px;
  animation: pick-in var(--dur-spatial-fast) var(--ease-spatial-fast) both;
  transform-origin: top left;
}

@keyframes pick-in {
  from {
    opacity: 0;
    transform: scale(0.94) translateY(-4px);
  }
  to {
    opacity: 1;
    transform: none;
  }
}

.pick-item {
  display: flex;
  align-items: center;
  gap: 10px;
  height: 40px;
  padding: 0 10px;
  border: none;
  border-radius: var(--r-lg);
  background: transparent;
  color: var(--on-surface);
  font-size: 14px;
  text-align: left;
  transition: background var(--dur-effects) var(--ease-effects);
}

.pick-item:hover {
  background: var(--surface-container-highest);
}

.pick-item.on {
  background: var(--secondary-container);
  color: var(--on-secondary-container);
  font-weight: 600;
}

.pick-avatar {
  width: 26px;
  height: 26px;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: var(--r-sm);
  background: var(--surface-container-lowest);
  color: var(--on-surface-variant);
  font-size: 12px;
  font-weight: 600;
}

.pick-name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.pick-sep {
  height: 1px;
  margin: 6px 4px;
  background: var(--outline-variant);
}

.pick-add-item {
  width: 100%;
}

.pick-add-item:disabled {
  opacity: 0.6;
  cursor: default;
}

.pick-add-ico {
  background: var(--primary-container);
  color: var(--on-primary-container);
}

.pick-add-ico .msr {
  font-size: 16px;
}

.pick-add-ico .is-spinning {
  animation: pick-spin 0.9s linear infinite;
}

@keyframes pick-spin {
  to {
    transform: rotate(360deg);
  }
}

.pick-add-hint {
  flex: none;
  font-size: 18px;
  color: var(--on-surface-variant);
}

@media (prefers-reduced-motion: reduce) {
  .pick-add-ico .is-spinning {
    animation: none;
  }
}

.pick-remove {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  margin-top: 4px;
  height: 32px;
  border: none;
  border-radius: var(--r-lg);
  background: transparent;
  color: var(--on-surface-variant);
  font-size: 12.5px;
  text-align: left;
  padding: 0 10px;
  transition: background var(--dur-effects) var(--ease-effects), color var(--dur-effects) var(--ease-effects);
}

.pick-remove .msr {
  font-size: 16px;
}

.pick-remove:hover {
  background: var(--error-container);
  color: var(--on-error-container);
}

/* 导航项：未选中悬停与选中同为整行等宽药丸，不再按文字宽度伸缩 */
.rail-nav {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.rail-item {
  display: flex;
  align-items: center;
  width: 100%;
  height: 48px;
  padding: 0 16px;
  border: none;
  border-radius: var(--r-full);
  background: transparent;
  color: var(--on-surface-variant);
  text-align: left;
  transition: background var(--dur-effects) var(--ease-effects),
    color var(--dur-effects) var(--ease-effects);
}

.rail-item:hover:not(.active),
.rail-item:focus-visible:not(.active) {
  background: var(--surface-container-high);
  color: var(--on-surface);
}

.rail-item .ind {
  display: inline-flex;
  align-items: center;
  gap: 14px;
  min-width: 0;
}

.rail-ico {
  font-size: 22px;
  transition: transform var(--dur-spatial-fast) var(--ease-spatial-fast);
}

.rail-item.active .rail-ico {
  transform: scale(1.06);
}

.rail-item:active .rail-ico {
  transform: scale(0.88);
}

.pick-check {
  font-size: 16px;
  color: var(--primary);
  flex: none;
}

.rail-item.active {
  background: var(--secondary-container);
  color: var(--on-secondary-container);
}

.rail-item .rl {
  font-size: 14px;
  line-height: 20px;
  font-weight: 500;
  letter-spacing: 0.01em;
}

.rail-item.active .rl {
  font-weight: 700;
}

.rail-badge {
  margin-left: auto;
  flex: none;
  min-width: 20px;
  height: 20px;
  padding: 0 6px;
  border-radius: var(--r-full);
  background: var(--primary);
  color: var(--on-primary);
  font-size: 11px;
  font-weight: 700;
  line-height: 20px;
  text-align: center;
}

.main {
  flex: 1;
  min-width: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  scrollbar-gutter: stable;
  background: var(--surface);
}
</style>
