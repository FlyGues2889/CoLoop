<script setup>
import { ref, computed, watch, onMounted, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";
import PageHeader from "./PageHeader.vue";
import SectionLabel from "./SectionLabel.vue";
import StatusChip from "./StatusChip.vue";
import MetaList from "./MetaList.vue";
import PageSkeleton from "./PageSkeleton.vue";
import PageFab from "./PageFab.vue";
import SetupGuideDialog from "./SetupGuideDialog.vue";
import { showError, showSnackbar } from "../composables/useSnackbar.js";
import { useProjectMemory, DEFAULT_ASK_TIMEOUT_SECS } from "../composables/useProjectMemory.js";
import { getThemeMode, setThemeMode } from "../theme.js";
import {
  CACHE_TTL,
  cacheKey,
  cachedInvoke,
  invalidateCached,
  fetchListAgents,
  fetchCliStatus,
  fetchPolicyInfo,
  fetchAppPaths,
  fetchAuditSessions,
} from "../composables/useInvokeCache.js";

const proj = inject("project");
const go = inject("go", () => {});

/* 权限确认超时跟着项目记忆走；没选项目时退回本机默认值 */
const { memory, save: saveMemory } = useProjectMemory(() => proj.root);

const agents = ref([]);
const cliItems = ref([]);
const guideOpen = ref(false);
const paths = ref(null);
const pinfo = ref(null);
const tasks = ref([]);
const sessionCount = ref(0);
const askTimeout = ref(DEFAULT_ASK_TIMEOUT_SECS);
const loading = ref(false);

/* 外观：主题模式存本机（coloop.theme），切换后立即生效并跟随系统变化 */
const THEME_MODES = [
  { value: "auto", label: "跟随系统" },
  { value: "light", label: "浅色" },
  { value: "dark", label: "深色" },
];
const themeMode = ref(getThemeMode());
function pickTheme(mode) {
  if (!THEME_MODES.some((m) => m.value === mode)) return;
  themeMode.value = setThemeMode(mode);
}

const installed = computed(() => cliItems.value.filter((a) => a.exists));
const okAgents = computed(() =>
  cliItems.value.filter((a) => a.exists && a.check_state === "ok" && a.auth_state !== "missing")
);
const executed = computed(() => tasks.value.some((t) => t.status !== "draft") || sessionCount.value > 0);

const steps = computed(() => [
  {
    n: 1,
    title: "扫描本机 Agent",
    desc: installed.value.length ? `${installed.value.length}/${cliItems.value.length} 已找到` : "未发现 CLI",
    done: installed.value.length > 0,
    action: "去 Agent",
    tab: "agents",
  },
  {
    n: 2,
    title: "安全自检",
    desc: okAgents.value.length ? `${okAgents.value.length} 个可控` : "还没有通过自检的 Agent",
    done: okAgents.value.length > 0,
    action: "去自检",
    tab: "agents",
  },
  {
    n: 3,
    title: "项目接入",
    desc: proj.projects.length ? `${proj.projects.length} 个项目` : "未接入项目",
    done: proj.projects.length > 0,
    action: "去地图",
    tab: "map",
  },
  {
    n: 4,
    title: "安全策略",
    desc: pinfo.value?.exists ? "使用项目策略文件" : "使用内置默认策略",
    done: !!pinfo.value?.exists,
    action: pinfo.value?.exists ? "去安全" : "",
    tab: "agents",
  },
  {
    n: 5,
    title: "跑通任务",
    desc: executed.value ? "已有执行记录" : "还没有执行记录",
    done: executed.value,
    action: "去任务",
    tab: "tasks",
  },
]);

const doneCount = computed(() => steps.value.filter((s) => s.done).length);

async function loadProject(r, { force = false } = {}) {
  pinfo.value = null;
  tasks.value = [];
  sessionCount.value = 0;
  if (!r) {
    try {
      paths.value = await fetchAppPaths(null, { force });
    } catch (_) {}
    return;
  }
  /* 项目策略 / 任务 / 会话数 / 路径互不依赖，并行请求且共享缓存 */
  const [pi, ts, ss, pa] = await Promise.allSettled([
    fetchPolicyInfo(r, { force }),
    cachedInvoke(cacheKey.tasksList(r), "tasks_list", { root: r }, { ttl: CACHE_TTL.tasks, force }),
    fetchAuditSessions(1, { force }),
    fetchAppPaths(r, { force }),
  ]);
  if (pi.status === "fulfilled") pinfo.value = pi.value;
  if (ts.status === "fulfilled") tasks.value = ts.value || [];
  if (ss.status === "fulfilled") sessionCount.value = (ss.value || []).length;
  if (pa.status === "fulfilled") paths.value = pa.value;
}

async function load({ force = false } = {}) {
  const forced = force === true;
  loading.value = true;
  try {
    if (!proj.root) {
      const v = Number(localStorage.getItem("coloop.askTimeout") || DEFAULT_ASK_TIMEOUT_SECS);
      if (v >= 10 && v <= 600) askTimeout.value = v;
    }
    const [ag, cli] = await Promise.all([
      fetchListAgents({ force: forced }),
      fetchCliStatus({ force: forced }),
    ]);
    agents.value = ag;
    cliItems.value = cli;
    await loadProject(proj.root, { force: forced });
  } catch (e) {
    showError(e);
  } finally {
    loading.value = false;
  }
}

async function saveTimeout() {
  const v = Math.min(600, Math.max(10, Number(askTimeout.value) || DEFAULT_ASK_TIMEOUT_SECS));
  askTimeout.value = v;
  if (proj.root) {
    await saveMemory({ ask_timeout_secs: v });
    showSnackbar(`已保存 · ${v} 秒`);
    return;
  }
  try {
    localStorage.setItem("coloop.askTimeout", String(v));
  } catch (_) {}
  showSnackbar(`已保存 · ${v} 秒`);
}

async function initPolicy() {
  if (!proj.root) return;
  try {
    const p = await invoke("policy_init", { root: proj.root });
    showSnackbar(`已生成策略模板：${p}`);
    invalidateCached(cacheKey.policyInfo(proj.root));
    pinfo.value = await fetchPolicyInfo(proj.root, { force: true });
  } catch (e) {
    showError(e);
  }
}

watch(() => proj.root, (r) => loadProject(r));
/* 项目记忆里的超时回来后填进输入框 */
watch(
  memory,
  (m) => {
    if (m?.ask_timeout_secs) askTimeout.value = m.ask_timeout_secs;
  },
  { immediate: true }
);
onMounted(load);
</script>

<template>
  <div class="page set-page">
    <PageHeader title="设置" />

    <!-- 右下角 FAB：刷新设置 -->
    <PageFab>
      <m3e-fab
        variant="secondary-container"
        size="small"
        :disabled="loading"
        :aria-label="loading ? '加载中' : '刷新设置'"
        :title="loading ? '加载中' : '刷新设置'"
        @click="load({ force: true })"
      >
        <span
          class="material-symbols-rounded"
          :class="{ spin: loading }"
          aria-hidden="true"
        >{{ loading ? "progress_activity" : "refresh" }}</span>
      </m3e-fab>
    </PageFab>

    <PageSkeleton v-if="loading && !agents.length && !cliItems.length" variant="settings" />

    <template v-else>
    <!-- 接入 -->
    <SectionLabel title="接入">
      <template #trailing>
        <span class="tiny">{{ doneCount }}/{{ steps.length }}</span>
        <m3e-button variant="tonal" size="extra-small" @click="guideOpen = true">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">rocket_launch</span>
          配置向导
        </m3e-button>
      </template>
    </SectionLabel>
    <m3e-card>
<div class="setup-panel">
      <m3e-linear-progress-indicator
        class="track"
        :value="doneCount"
        :max="steps.length"
        aria-label="接入进度"
      ></m3e-linear-progress-indicator>
      <div v-for="s in steps" :key="s.n" class="step">
        <span class="no" :class="{ done: s.done }" aria-hidden="true">
          <span v-if="s.done" class="material-symbols-rounded-fill" aria-hidden="true">check</span>
          <template v-else>{{ s.n }}</template>
        </span>
        <div class="grow">
          <div class="srow">
            <b class="stitle">{{ s.title }}</b>
            <span class="tiny">{{ s.desc }}</span>
          </div>
        </div>
        <m3e-button
          v-if="s.n === 4 && !s.done && proj.root"
          variant="filled"
          size="extra-small"
          @click="initPolicy"
        >
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">description</span>
          生成模板
        </m3e-button>
        <m3e-button v-else-if="s.action" variant="text" size="extra-small" @click="go(s.tab)">
          {{ s.action }}
        </m3e-button>
      </div>
    </div></m3e-card>

    <!-- 行为 -->
    <SectionLabel title="行为" />
    <m3e-card>
<div class="set-panel">
      <div class="row wrap">
        <div class="grow">
          <b class="rowtitle">权限确认超时</b>
          <p class="desc">10–600 秒，超时拒绝</p>
        </div>
        <m3e-number-field
          class="num"
          label="权限确认超时秒数"
          hide-label
          variant="filled"
          autocomplete="off"
          :value="askTimeout"
          :min="10"
          :max="600"
          @input="askTimeout = $event.target.value"
        ></m3e-number-field>
        <span class="tiny">秒</span>
        <m3e-button variant="filled" size="extra-small" @click="saveTimeout">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">save</span>
          保存
        </m3e-button>
      </div>
    </div></m3e-card>

    <!-- 外观 -->
    <SectionLabel title="外观" />
    <m3e-card>
<div class="set-panel">
      <div class="row wrap">
        <div class="grow">
          <b class="rowtitle">主题</b>
          <p class="desc">跟随系统时随系统明暗自动切换</p>
        </div>
        <m3e-button-group
          variant="connected"
          size="small"
          aria-label="主题模式"
          @change="pickTheme($event.target.dataset.theme)"
        >
          <m3e-button
            v-for="m in THEME_MODES"
            :key="m.value"
            variant="tonal"
            size="small"
            toggle
            :data-theme="m.value"
            :selected="themeMode === m.value"
          >{{ m.label }}</m3e-button>
        </m3e-button-group>
      </div>
    </div></m3e-card>

    <!-- Agent -->
    <SectionLabel title="Agent" />
    <m3e-card>
<div class="set-panel">
      <div v-for="a in agents" :key="a.id" class="agent">
        <div class="row wrap">
          <b class="rowtitle">{{ a.display }}</b>
          <StatusChip :tone="a.exists ? 'ok' : 'bad'">{{ a.exists ? "已安装" : "未安装" }}</StatusChip>
          <StatusChip v-if="a.model" tone="neutral" mono>{{ a.model }}</StatusChip>
        </div>
        <MetaList
          :items="[
            { k: '可执行', v: a.bin, mono: true },
            { k: '参数', v: a.args.join(' ') || '—', mono: true },
          ]"
        />
      </div>
    </div></m3e-card>

    <!-- 存储 -->
    <SectionLabel title="存储" />
    <m3e-card v-if="paths">
<div class="set-panel">
      <MetaList
        :items="[
          { k: '审计库', v: paths.audit_db, mono: true },
          { k: '自检记录', v: paths.checks_dir, mono: true },
          { k: '项目注册表', v: paths.projects_file, mono: true },
          { k: '隔离目录', v: paths.worktrees_dir || '选择项目后显示', mono: true },
          { k: '受管配置', v: paths.managed_dir, mono: true },
          { k: '探测工作区', v: paths.probe_dir, mono: true },
          { k: '自检工作区', v: paths.check_dir, mono: true },
        ]"
      />
    </div></m3e-card>

    <div class="about">
      <img class="about-logo" src="/appIcon.svg" alt="" aria-hidden="true" />
      <div class="about-text">
        <b class="about-name">CoLoop</b>
        <span class="tiny">v0.3.0 · 本地优先的个人多 Agent 协作桌面端</span>
      </div>
    </div>
    </template>

    <SetupGuideDialog :open="guideOpen" @close="guideOpen = false" @changed="load" />
  </div>
</template>

<style scoped>
.set-page {
  padding-bottom: 96px;
}

.setup-panel {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 16px;
}

.track {
  --m3e-linear-progress-indicator-thickness: 6px;
  --m3e-linear-progress-indicator-shape: var(--r-full);
  margin-bottom: 8px;
}

.step {
  display: flex;
  align-items: center;
  gap: 12px;
  min-height: 44px;
  padding: 4px 6px;
  border-radius: var(--r-lg);
  transition: background var(--spring-effects);
}

.step:hover {
  background: var(--surface-container-high);
}

.no {
  width: 28px;
  height: 28px;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: 50%;
  background: var(--surface-container-highest);
  color: var(--on-surface-variant);
  font-size: 12px;
  line-height: 16px;
  font-weight: 600;
}

.no.done {
  background: var(--primary);
  color: var(--on-primary);
}

.no .material-symbols-rounded-fill {
  font-size: 16px;
}

.srow {
  display: flex;
  align-items: baseline;
  flex-wrap: wrap;
  gap: 4px 10px;
}

.stitle {
  font-size: 14px;
  line-height: 20px;
  font-weight: 600;
}

.set-panel {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 16px;
}

.wrap {
  flex-wrap: wrap;
}

.rowtitle {
  font-size: 14px;
  line-height: 20px;
  font-weight: 600;
}

.desc {
  margin: 2px 0 0;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.num {
  /* 右侧带一对步进图标按钮，留出足够宽度让数字可见 */
  --m3e-form-field-width: 168px;
  flex: none;
}

.agent {
  display: flex;
  flex-direction: column;
  gap: 5px;
  padding: 12px 14px;
  border-radius: var(--r-md);
  background: var(--well);
}

.about {
  margin: 24px 4px 0;
  display: flex;
  align-items: center;
  gap: 12px;
}

.about-logo {
  width: 44px;
  height: 44px;
  flex: none;
  object-fit: contain;
}

.about-text {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.about-name {
  font-size: 15px;
  line-height: 20px;
  font-weight: 600;
  color: var(--on-surface);
}

.spin {
  animation: set-spin 0.9s linear infinite;
}

@keyframes set-spin {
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
