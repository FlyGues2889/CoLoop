<script setup>
import { ref, reactive, provide, computed, onMounted, onUnmounted } from "vue";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import ProjectsView from "./components/ProjectsView.vue";
import TasksView from "./components/TasksView.vue";
import AgentsView from "./components/AgentsView.vue";
import BranchesView from "./components/BranchesView.vue";
import KnowledgeView from "./components/KnowledgeView.vue";
import SettingsView from "./components/SettingsView.vue";
import PermissionDialog from "./components/PermissionDialog.vue";

const tab = ref("map");
const perm = ref(null);
let unlisten = null;

function go(id) {
  if (id) tab.value = id;
}
provide("go", go);

/* ---- 项目状态：应用以项目为主导，标题栏即项目选择器 ---- */
const proj = reactive({
  root: "",
  projects: [],
  meta: null, // { name, branch, is_git }
  ready: false,
  async switchTo(root) {
    if (!root) return;
    proj.root = root;
    try {
      localStorage.setItem("coloop.lastProject", root);
    } catch (_) {}
    try {
      const info = await invoke("project_open", { root });
      proj.root = info.root;
      proj.meta = { name: info.name, branch: info.branch, is_git: info.is_git };
      proj.projects = await invoke("projects_list");
    } catch (e) {
      proj.meta = null;
    }
  },
  async add(path) {
    const r = (path || "").trim();
    if (!r) return;
    const info = await invoke("project_open", { root: r });
    proj.projects = await invoke("projects_list");
    proj.root = info.root;
    proj.meta = { name: info.name, branch: info.branch, is_git: info.is_git };
    try {
      localStorage.setItem("coloop.lastProject", info.root);
    } catch (_) {}
  },
  async removeCurrent() {
    if (!proj.root) return;
    proj.projects = await invoke("project_forget", { root: proj.root });
    proj.root = "";
    proj.meta = null;
    if (proj.projects.length) await proj.switchTo(proj.projects[0].root);
  },
  async refresh() {
    proj.projects = await invoke("projects_list");
    if (proj.root) {
      try {
        const info = await invoke("project_open", { root: proj.root });
        proj.meta = { name: info.name, branch: info.branch, is_git: info.is_git };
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
  { id: "knowledge", label: "知识", icon: "menu_book" },
  { id: "settings", label: "设置", icon: "settings" },
];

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
const newPath = ref("");
const pickerErr = ref("");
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
  pickerErr.value = "";
  if (pickerOpen.value) proj.refresh().catch(() => {});
}

async function pick(root) {
  pickerOpen.value = false;
  await proj.switchTo(root);
}

async function addFromInput() {
  if (!newPath.value.trim() || adding.value) return;
  adding.value = true;
  pickerErr.value = "";
  try {
    await proj.add(newPath.value);
    newPath.value = "";
    pickerOpen.value = false;
  } catch (e) {
    pickerErr.value = String(e);
  } finally {
    adding.value = false;
  }
}

async function removeCurrent() {
  try {
    await proj.removeCurrent();
    pickerOpen.value = false;
  } catch (e) {
    pickerErr.value = String(e);
  }
}

/* ---- 权限弹窗 ---- */
async function answer(allow) {
  const req = perm.value;
  perm.value = null;
  if (req) {
    try {
      await invoke("answer_permission", { id: req.id, allow });
    } catch (e) {
      console.error("answer_permission failed", e);
    }
  }
}

onMounted(async () => {
  unlisten = await listen("permission-request", (event) => {
    perm.value = event.payload;
  });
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
  }
});

onUnmounted(() => {
  if (unlisten) unlisten();
});
</script>

<template>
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

            <form class="pick-add" @submit.prevent="addFromInput">
              <input
                v-model="newPath"
                class="input mono pick-input"
                placeholder="本地仓库路径"
                spellcheck="false"
                autocomplete="off"
              />
              <button class="btn btn-primary btn-sm" type="submit" :disabled="!newPath.trim() || adding">
                <span class="msr" aria-hidden="true">add</span>
                {{ adding ? "打开中" : "添加" }}
              </button>
            </form>
            <p v-if="pickerErr" class="pick-err">{{ pickerErr }}</p>
            <button v-if="proj.root" class="pick-remove" @click="removeCurrent">
              <span class="msr" aria-hidden="true">delete</span>移除当前项目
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
        </button>
      </nav>
    </aside>

    <main class="main">
      <component :is="VIEWS[tab]" />
    </main>

    <PermissionDialog v-if="perm" :req="perm" @answer="answer" />
  </div>
</template>

<style scoped>
.app {
  display: flex;
  height: 100%;
  background: var(--surface);
}

/* 展开式导航轨道：surface container 色，无分隔线 */
.rail {
  width: 236px;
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

.pick-add {
  display: flex;
  gap: 6px;
  margin-top: 6px;
  padding-top: 8px;
  border-top: 1px solid var(--outline-variant);
}

.pick-input {
  flex: 1;
  min-width: 0;
  height: 32px;
  padding: 0 10px;
  font-size: 12px;
  border-radius: var(--r-sm);
}

.pick-err {
  margin: 4px 2px 0;
  font-size: 12px;
  line-height: 16px;
  color: var(--error);
  word-break: break-word;
  user-select: text;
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

.main {
  flex: 1;
  min-width: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  scrollbar-gutter: stable;
  background: var(--surface);
}
</style>
