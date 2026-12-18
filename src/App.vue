<script setup>
import { ref, provide, onMounted, onUnmounted } from "vue";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import DashboardView from "./components/DashboardView.vue";
import ProjectsView from "./components/ProjectsView.vue";
import TasksView from "./components/TasksView.vue";
import ActivityView from "./components/ActivityView.vue";
import AgentsView from "./components/AgentsView.vue";
import BranchesView from "./components/BranchesView.vue";
import MergeView from "./components/MergeView.vue";
import KnowledgeView from "./components/KnowledgeView.vue";
import SecurityView from "./components/SecurityView.vue";
import SettingsView from "./components/SettingsView.vue";
import SetupView from "./components/SetupView.vue";
import PermissionDialog from "./components/PermissionDialog.vue";

const tab = ref("dashboard");
const perm = ref(null);
let unlisten = null;

function go(id) {
  if (id) tab.value = id;
}
provide("go", go);

const groups = [
  { label: "总览", items: [{ id: "dashboard", label: "总览" }] },
  {
    label: "工作",
    items: [
      { id: "projects", label: "项目" },
      { id: "tasks", label: "任务" },
      { id: "activity", label: "活动" },
    ],
  },
  {
    label: "协作",
    items: [
      { id: "agents", label: "Agent" },
      { id: "branches", label: "分支" },
      { id: "merge", label: "合并" },
    ],
  },
  {
    label: "治理",
    items: [
      { id: "knowledge", label: "知识" },
      { id: "security", label: "安全" },
      { id: "settings", label: "设置" },
      { id: "setup", label: "引导" },
    ],
  },
];

const ICONS = {
  dashboard: "M2.8 8.6 8 4l5.2 4.6M4.4 8.2v4h2.5V9.6h2.2v2.6h2.5v-4",
  projects: "M3 3.2h3.8v3.8H3zM9.2 3.2H13v3.8H9.2zM3 9.2h3.8V13H3zM9.2 9.2H13V13H9.2z",
  tasks: "M3.2 4.6h9.6M3.2 8h9.6M3.2 11.4h5.4",
  activity: "M2.2 8.4h2.8l1.4-4.2 3 8 1.4-3.8h3",
  agents:
    "M8 7.6a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5zM3.2 13.4c.5-2.5 2.5-4 4.8-4s4.3 1.5 4.8 4",
  branches: "M4.6 3v10M4.6 5.4c3 0 5.8 1 5.8 5.2M11.4 3.2v2.6M11.4 12.6v.4",
  merge: "M4 3v4.4a4 4 0 0 0 4 4h4.4M9.8 8.8l2.6 2.6-2.6 2.6",
  knowledge: "M4 3.2h8v9.6H4zM6 6.2h4M6 8.6h4M6 11h2.2",
  security: "M8 2.4 12.4 4v4.2c0 2.7-1.8 4.3-4.4 5.2-2.6-.9-4.4-2.5-4.4-5.2V4z",
  settings:
    "M8 9.9a1.9 1.9 0 1 0 0-3.8 1.9 1.9 0 0 0 0 3.8zM8 2.4v1.6M8 12v1.6M2.4 8h1.6M12 8h1.6M4 4l1.1 1.1M10.9 10.9 12 12M12 4l-1.1 1.1M5.1 10.9 4 12",
  setup: "M8 2.4l1.2 3.2 3.2 1.2-3.2 1.2L8 11.2 6.8 8 3.6 6.8 6.8 5.6zM12.4 11.2l.5 1.3 1.3.5-1.3.5",
};

const VIEWS = {
  dashboard: DashboardView,
  projects: ProjectsView,
  tasks: TasksView,
  activity: ActivityView,
  agents: AgentsView,
  branches: BranchesView,
  merge: MergeView,
  knowledge: KnowledgeView,
  security: SecurityView,
  settings: SettingsView,
  setup: SetupView,
};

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
});

onUnmounted(() => {
  if (unlisten) unlisten();
});
</script>

<template>
  <div class="app">
    <aside class="sidebar">
      <div class="brand">
        <span class="mark" aria-hidden="true">C</span>
        <span class="brand-name">CoLoop</span>
      </div>

      <nav class="nav" aria-label="主导航">
        <template v-for="g in groups" :key="g.label">
          <div class="nav-group">{{ g.label }}</div>
          <button
            v-for="t in g.items"
            :key="t.id"
            class="nav-item"
            :class="{ active: tab === t.id }"
            :aria-current="tab === t.id ? 'page' : undefined"
            @click="tab = t.id"
          >
            <svg
              class="ico"
              viewBox="0 0 16 16"
              fill="none"
              stroke="currentColor"
              stroke-width="1.4"
              stroke-linecap="round"
              stroke-linejoin="round"
              aria-hidden="true"
            >
              <path :d="ICONS[t.id]" />
            </svg>
            <span>{{ t.label }}</span>
          </button>
        </template>
      </nav>

      <p class="side-note">本地优先 · 数据只在本机</p>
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
  background: var(--bg);
}

/* 侧栏：只靠色差与主区区分，无分隔线 */
.sidebar {
  width: 208px;
  flex: none;
  display: flex;
  flex-direction: column;
  padding: 22px 12px 16px;
  background: var(--sidebar);
  overflow-y: auto;
}

.brand {
  display: flex;
  align-items: center;
  gap: 9px;
  padding: 0 10px 16px;
}

.mark {
  width: 24px;
  height: 24px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: 7px;
  background: var(--accent);
  color: #fff;
  font-size: 13px;
  font-weight: 700;
  letter-spacing: -0.02em;
}

.brand-name {
  font-size: 15px;
  font-weight: 650;
  letter-spacing: -0.01em;
}

.nav {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.nav-group {
  padding: 12px 10px 4px;
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.04em;
  color: var(--text-3);
}

.nav-group:first-child {
  padding-top: 2px;
}

.nav-item {
  display: flex;
  align-items: center;
  gap: 10px;
  height: 32px;
  padding: 0 10px;
  border: none;
  border-radius: 8px;
  background: transparent;
  color: var(--text-2);
  font-size: 13.5px;
  font-weight: 500;
  text-align: left;
  transition: background 0.15s ease, color 0.15s ease;
}

.nav-item:hover {
  background: var(--hover);
  color: var(--text);
}

.nav-item.active {
  background: var(--accent-soft);
  color: var(--accent-text);
  font-weight: 600;
}

.ico {
  width: 16px;
  height: 16px;
  flex: none;
}

.side-note {
  margin: auto 0 0;
  padding: 12px 10px 0;
  font-size: 11.5px;
  color: var(--text-3);
}

.main {
  flex: 1;
  min-width: 0;
  overflow-y: auto;
  background: var(--bg);
}
</style>
