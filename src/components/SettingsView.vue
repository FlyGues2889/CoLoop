<script setup>
import { ref, computed, watch, onMounted, nextTick, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";
import PageHeader from "./PageHeader.vue";
import StatusChip from "./StatusChip.vue";
import MetaList from "./MetaList.vue";
import PageSkeleton from "./PageSkeleton.vue";
import PageFab from "./PageFab.vue";
import EmptyState from "./EmptyState.vue";
import SetupGuideDialog from "./SetupGuideDialog.vue";
import AgentLogo from "./AgentLogo.vue";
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

const proj = inject("project", { root: "", projects: [] });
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
const loaded = ref(false);
const loadError = ref("");
let loadSeq = 0;
let projectSeq = 0;

/* ---------- 分组导航：左侧列表，右侧只渲染当前分组 ---------- */
const SETTINGS_PAGE_KEY = "coloop.settingsPage";
const PAGES = [
  { id: "setup", icon: "rocket_launch", label: "接入", subtitle: "初始化步骤与配置向导" },
  { id: "behavior", icon: "tune", label: "行为", subtitle: "权限确认超时与项目记忆" },
  { id: "appearance", icon: "palette", label: "外观", subtitle: "主题模式与显示" },
  { id: "agents", icon: "smart_toy", label: "Agent", subtitle: "本机 Agent 与 CLI 检测" },
  { id: "storage", icon: "folder", label: "存储", subtitle: "本地数据与存储路径" },
  { id: "about", icon: "info", label: "关于", subtitle: "版本信息" },
];

function readSettingsPage() {
  try {
    const saved = localStorage.getItem(SETTINGS_PAGE_KEY);
    if (saved && PAGES.some((p) => p.id === saved)) return saved;
  } catch (_) {}
  return "setup";
}

const activePage = ref(readSettingsPage());
const currentPage = computed(() => PAGES.find((p) => p.id === activePage.value) || PAGES[0]);
const paneRef = ref(null);

function scrollPaneTop() {
  const sc = paneRef.value?.shadowRoot?.querySelector(".scroll-container");
  if (sc) sc.scrollTop = 0;
}

watch(activePage, (page) => {
  try {
    localStorage.setItem(SETTINGS_PAGE_KEY, page);
  } catch (_) {}
  nextTick(scrollPaneTop);
});

/* ---------- 外观：主题模式存本机（coloop.theme），切换后立即生效并跟随系统变化 ---------- */
const THEME_MODES = [
  { value: "auto", label: "跟随系统", shortLabel: "系统" },
  { value: "light", label: "浅色", shortLabel: "浅色" },
  { value: "dark", label: "深色", shortLabel: "深色" },
];
const themeMode = ref(getThemeMode());
function pickTheme(mode) {
  if (!THEME_MODES.some((m) => m.value === mode)) return;
  themeMode.value = setThemeMode(mode);
}

/* ---------- 接入步骤 ---------- */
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
    desc: okAgents.value.length ? `${okAgents.value.length} 个可控` : "暂无通过自检的 Agent",
    done: okAgents.value.length > 0,
    action: "去自检",
    tab: "agents",
  },
  {
    n: 3,
    title: "项目接入",
    desc: proj.projects.length ? `${proj.projects.length} 个项目` : "未接入项目",
    done: proj.projects.length > 0,
    action: "打开地图",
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
    desc: executed.value ? "已有执行记录" : "暂无执行记录",
    done: executed.value,
    action: "打开任务",
    tab: "tasks",
  },
]);

const doneCount = computed(() => steps.value.filter((s) => s.done).length);

/* ---------- 存储路径 ---------- */
const pathRows = computed(() => {
  const p = paths.value;
  if (!p) return [];
  return [
    { k: "审计库", v: p.audit_db || "—", icon: "inventory_2" },
    { k: "自检记录", v: p.checks_dir || "—", icon: "fact_check" },
    { k: "项目注册表", v: p.projects_file || "—", icon: "list_alt" },
    { k: "隔离目录", v: p.worktrees_dir || "未选择项目", icon: "account_tree" },
    { k: "受管配置", v: p.managed_dir || "—", icon: "tune" },
    { k: "探测工作区", v: p.probe_dir || "—", icon: "travel_explore" },
    { k: "自检工作区", v: p.check_dir || "—", icon: "verified_user" },
  ];
});

function errorText(e) {
  if (e == null) return "未知错误";
  if (typeof e === "string") return e;
  if (typeof e === "object" && typeof e.message === "string") return e.message;
  try {
    return JSON.stringify(e);
  } catch (_) {
    return String(e);
  }
}

async function loadProject(r, { force = false } = {}) {
  const mine = ++projectSeq;
  pinfo.value = null;
  tasks.value = [];
  sessionCount.value = 0;
  paths.value = null;
  if (!r) {
    try {
      const pa = await fetchAppPaths(null, { force });
      if (mine === projectSeq) paths.value = pa;
    } catch (e) {
      if (mine === projectSeq) loadError.value = loadError.value || errorText(e);
    }
    return;
  }
  /* 项目策略 / 任务 / 会话数 / 路径互不依赖，并行请求且共享缓存 */
  const [pi, ts, ss, pa] = await Promise.allSettled([
    fetchPolicyInfo(r, { force }),
    cachedInvoke(cacheKey.tasksList(r), "tasks_list", { root: r }, { ttl: CACHE_TTL.tasks, force }),
    fetchAuditSessions(1, { force }),
    fetchAppPaths(r, { force }),
  ]);
  if (mine !== projectSeq) return;
  const errs = [];
  if (pi.status === "fulfilled") pinfo.value = pi.value;
  else errs.push(pi.reason);
  if (ts.status === "fulfilled") tasks.value = ts.value || [];
  else errs.push(ts.reason);
  if (ss.status === "fulfilled") sessionCount.value = (ss.value || []).length;
  else errs.push(ss.reason);
  if (pa.status === "fulfilled") paths.value = pa.value;
  else errs.push(pa.reason);
  if (errs.length && !loadError.value) loadError.value = errorText(errs[0]);
}

async function load({ force = false } = {}) {
  const forced = force === true;
  const seq = ++loadSeq;
  loading.value = true;
  loadError.value = "";
  try {
    if (!proj.root) {
      const v = Number(localStorage.getItem("coloop.askTimeout") || DEFAULT_ASK_TIMEOUT_SECS);
      if (v >= 10 && v <= 600) askTimeout.value = v;
    }
    const [ag, cli] = await Promise.all([
      fetchListAgents({ force: forced }),
      fetchCliStatus({ force: forced }),
    ]);
    if (seq !== loadSeq) return;
    agents.value = ag || [];
    cliItems.value = cli || [];
    await loadProject(proj.root, { force: forced });
  } catch (e) {
    if (seq === loadSeq) {
      loadError.value = errorText(e);
      showError(e);
    }
  } finally {
    if (seq === loadSeq) {
      loading.value = false;
      loaded.value = true;
    }
  }
}

async function saveTimeout() {
  const v = Math.min(600, Math.max(10, Number(askTimeout.value) || DEFAULT_ASK_TIMEOUT_SECS));
  askTimeout.value = v;
  if (proj.root) {
    const saved = await saveMemory({ ask_timeout_secs: v });
    if (!saved) {
      showError("保存失败：无法写入项目记忆");
      return;
    }
    showSnackbar(`已保存 · ${v} 秒`);
    return;
  }
  try {
    localStorage.setItem("coloop.askTimeout", String(v));
  } catch (e) {
    showError("保存失败：无法写入本机存储");
    return;
  }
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

watch(
  () => proj.root,
  (r) => {
    loadError.value = "";
    loadProject(r);
  }
);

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
  <div class="settings-shell">
    <div class="settings-main-view">
      <!-- 左侧设置导航：单级分组列表 -->
      <aside class="settings-nav" aria-label="设置导航">
        <div class="settings-nav-header">设置</div>
        <div class="settings-nav-scroll">
          <m3e-action-list class="settings-action-list">
            <m3e-list-action
              v-for="page in PAGES"
              :key="page.id"
              class="settings-nav-item"
              :class="{ 'is-active': activePage === page.id }"
              :aria-current="activePage === page.id ? 'page' : undefined"
              @click="activePage = page.id"
            >
              <span
                slot="leading"
                :class="activePage === page.id ? 'material-symbols-rounded-fill' : 'material-symbols-rounded'"
                aria-hidden="true"
              >{{ page.icon }}</span>
              <span class="settings-nav-label">{{ page.label }}</span>
            </m3e-list-action>
          </m3e-action-list>
        </div>
      </aside>

      <!-- 右侧正文：只渲染当前分组 -->
      <m3e-content-pane ref="paneRef" class="settings-content-pane">
        <div class="settings-content-wrapper">
          <PageHeader :title="currentPage.label" :subtitle="currentPage.subtitle" />

          <div v-if="loadError && !loading" class="settings-alert" role="alert">
            <span class="material-symbols-rounded" aria-hidden="true">error</span>
            <div class="grow">
              <b>部分设置数据加载失败</b>
              <span class="settings-alert-detail">{{ loadError }}</span>
            </div>
            <m3e-button variant="tonal" size="small" @click="load({ force: true })">重试</m3e-button>
          </div>

          <PageSkeleton v-if="loading && !loaded" variant="settings" />

          <!-- 接入：初始化步骤 + 配置向导 -->
          <div v-else-if="activePage === 'setup'" class="settings-page settings-page--setup">
            <section class="settings-group">
              <div class="settings-group-head">
                <h3 class="settings-group-title">初始化步骤</h3>
                <div class="settings-group-trailing">
                  <span class="settings-count">{{ doneCount }}/{{ steps.length }}</span>
                  <m3e-button variant="tonal" size="small" @click="guideOpen = true">
                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">rocket_launch</span>
                    配置向导
                  </m3e-button>
                </div>
              </div>
              <m3e-linear-progress-indicator
                class="setup-track"
                :value="doneCount"
                :max="steps.length"
                aria-label="接入进度"
              ></m3e-linear-progress-indicator>
              <m3e-list variant="segmented">
                <m3e-list-item v-for="s in steps" :key="s.n" class="setup-step">
                  <span slot="leading" class="step-no" :class="{ done: s.done }" aria-hidden="true">
                    <span v-if="s.done" class="material-symbols-rounded-fill step-check">check</span>
                    <span v-else class="step-num">{{ s.n }}</span>
                  </span>
                  <div class="row-main">
                    <span class="row-label">{{ s.title }}</span>
                    <div class="row-control">
                      <m3e-button
                        v-if="s.n === 4 && !s.done && proj.root"
                        variant="filled"
                        size="small"
                        @click="initPolicy"
                      >
                        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">description</span>
                        生成模板
                      </m3e-button>
                      <m3e-button v-else-if="s.action" variant="text" size="small" @click="go(s.tab)">
                        {{ s.action }}
                      </m3e-button>
                    </div>
                  </div>
                  <span slot="supporting-text" class="row-desc">{{ s.desc }}</span>
                </m3e-list-item>
              </m3e-list>
            </section>
          </div>

          <!-- 行为：权限确认超时（项目记忆 / 本机兜底） -->
          <div v-else-if="activePage === 'behavior'" class="settings-page settings-page--behavior">
            <section class="settings-group">
              <h3 class="settings-group-title">权限与项目记忆</h3>
              <m3e-list variant="segmented">
                <m3e-list-item>
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">timer</span>
                  <div class="row-main">
                    <span class="row-label">权限确认超时</span>
                    <div class="row-control timeout-control">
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
                      <span class="unit">秒</span>
                      <m3e-button variant="filled" size="small" @click="saveTimeout">
                        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">save</span>
                        保存
                      </m3e-button>
                    </div>
                  </div>
                  <span slot="supporting-text" class="row-desc">
                    10–600 秒，超时拒绝 · {{ proj.root ? "随项目记忆保存" : "未选择项目时保存在本机" }}
                  </span>
                </m3e-list-item>
              </m3e-list>
            </section>
          </div>

          <!-- 外观：主题模式 -->
          <div v-else-if="activePage === 'appearance'" class="settings-page settings-page--appearance">
            <section class="settings-group">
              <h3 class="settings-group-title">外观与配色</h3>
              <m3e-list variant="segmented">
                <m3e-list-item>
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">contrast</span>
                  <div class="row-main">
                    <span class="row-label">主题模式</span>
                    <div class="row-control">
                      <m3e-button-group
                        variant="connected"
                        size="small"
                        class="settings-btn-group"
                        aria-label="主题模式"
                        @change="pickTheme($event.target.dataset.theme)"
                      >
                        <m3e-button
                          v-for="m in THEME_MODES"
                          :key="m.value"
                          variant="tonal"
                          shape="square"
                          size="small"
                          toggle
                          :data-theme="m.value"
                          :selected="themeMode === m.value"
                          :title="m.label"
                          :aria-label="m.label"
                        ><span class="theme-long">{{ m.label }}</span><span class="theme-short">{{ m.shortLabel }}</span></m3e-button>
                      </m3e-button-group>
                    </div>
                  </div>
                  <span slot="supporting-text" class="row-desc">跟随系统明暗自动切换</span>
                </m3e-list-item>
              </m3e-list>
            </section>
          </div>

          <!-- Agent：CLI 检测结果 -->
          <div v-else-if="activePage === 'agents'" class="settings-page settings-page--agents">
            <section class="settings-group">
              <div class="settings-group-head">
                <h3 class="settings-group-title">CLI 检测</h3>
                <span v-if="cliItems.length" class="settings-count">
                  {{ installed.length }}/{{ cliItems.length }} 已安装
                </span>
              </div>
              <m3e-list v-if="agents.length" variant="segmented">
                <m3e-list-item v-for="a in agents" :key="a.id">
                  <span slot="leading" class="agent-logo">
                    <AgentLogo :agent="a.id" :size="24" />
                  </span>
                  <div class="row-main agent-head">
                    <div class="agent-title">
                      <b class="row-label">{{ a.display }}</b>
                      <StatusChip :tone="a.exists ? 'ok' : 'bad'">
                        {{ a.exists ? "已安装" : "未安装" }}
                      </StatusChip>
                      <StatusChip v-if="a.model" tone="neutral" mono>{{ a.model }}</StatusChip>
                    </div>
                  </div>
                  <span slot="supporting-text" class="agent-meta">
                    <MetaList
                      :items="[
                        { k: '可执行', v: a.bin || '—', mono: true },
                        { k: '参数', v: (a.args || []).join(' ') || '—', mono: true },
                      ]"
                    />
                  </span>
                </m3e-list-item>
              </m3e-list>
              <div v-else class="settings-empty">
                <EmptyState
                  icon="smart_toy"
                  title="未检测到 Agent"
                  sub="本机暂未发现可检测的 CLI，可打开配置向导手动指定可执行文件。"
                >
                  <m3e-button variant="tonal" size="small" @click="guideOpen = true">打开配置向导</m3e-button>
                  <m3e-button variant="text" size="small" @click="go('agents')">去 Agent 页</m3e-button>
                </EmptyState>
              </div>
            </section>
          </div>

          <!-- 存储：本地数据路径 -->
          <div v-else-if="activePage === 'storage'" class="settings-page settings-page--storage">
            <section class="settings-group">
              <h3 class="settings-group-title">本地存储路径</h3>
              <m3e-list v-if="pathRows.length" variant="segmented">
                <m3e-list-item v-for="p in pathRows" :key="p.k">
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">{{ p.icon }}</span>
                  <span class="row-label">{{ p.k }}</span>
                  <span slot="supporting-text" class="row-desc path-value mono" :title="p.v">{{ p.v }}</span>
                </m3e-list-item>
              </m3e-list>
              <div v-else class="settings-empty">
                <EmptyState icon="folder_off" title="暂无存储路径" sub="接入项目或刷新设置后显示本机存储位置。">
                  <m3e-button variant="tonal" size="small" @click="load({ force: true })">刷新设置</m3e-button>
                </EmptyState>
              </div>
            </section>
          </div>

          <!-- 关于 -->
          <div v-else class="settings-page settings-page--about">
            <section class="settings-group">
              <h3 class="settings-group-title">关于应用</h3>
              <m3e-list variant="segmented">
                <m3e-list-item>
                  <span slot="leading" class="about-logo">
                    <img src="/appIcon.svg" alt="" aria-hidden="true" />
                  </span>
                  <div class="row-main">
                    <span class="row-label">CoLoop</span>
                    <div class="row-control">
                      <span class="about-version">v0.3.0</span>
                    </div>
                  </div>
                  <span slot="supporting-text" class="row-desc">本地优先的个人多 Agent 协作桌面端</span>
                </m3e-list-item>
              </m3e-list>
            </section>
          </div>
        </div>
      </m3e-content-pane>
    </div>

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

    <SetupGuideDialog :open="guideOpen" @close="guideOpen = false" @changed="load" />
  </div>
</template>

<style scoped>
.settings-shell {
  width: 100%;
  height: 100%;
  overflow: hidden;
}

.settings-main-view {
  display: flex;
  width: 100%;
  height: 100%;
  overflow: hidden;
  position: relative;
  background-color: var(--surface-container-low);
}

/* 左侧导航：与正文同一套 M3 List 令牌，选中项走 secondary-container */
.settings-nav {
  width: 232px;
  min-width: 232px;
  height: 100%;
  display: flex;
  flex-direction: column;
  background-color: var(--surface-container-low);
  user-select: none;
}

.settings-nav-header {
  height: 48px;
  padding: 0 16px;
  display: flex;
  align-items: center;
  font-size: 16px;
  line-height: 24px;
  font-weight: 700;
  color: var(--on-surface);
}

.settings-nav-scroll {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  overflow-x: hidden;
  padding: 4px 12px 16px;
  scrollbar-width: thin;
}

.settings-action-list {
  width: 100%;
  overflow: visible;
  --m3e-list-item-one-line-height: 2.75rem;
  --m3e-list-item-one-line-top-space: 0px;
  --m3e-list-item-one-line-bottom-space: 0px;
  --m3e-list-item-font-size: 15px;
  --m3e-list-item-icon-size: 20px;
  --m3e-list-item-leading-space: 12px;
  --m3e-list-item-trailing-space: 8px;
  --m3e-list-item-between-space: 8px;
  --m3e-list-item-container-color: transparent;
  --m3e-list-item-container-shape: 4px;
  --m3e-list-item-hover-container-shape: 8px;
  --m3e-list-item-focus-container-shape: 8px;
}

.settings-nav-item {
  --m3e-list-item-label-text-color: var(--on-surface-variant);
  --m3e-list-item-leading-color: var(--on-surface-variant);
}

.settings-nav-item.is-active {
  --m3e-list-item-container-color: var(--secondary-container);
  --_list-item-container-color: var(--secondary-container);
  --m3e-list-item-label-text-color: var(--on-secondary-container);
  --m3e-list-item-leading-color: var(--on-secondary-container);
  --m3e-list-item-container-shape: 16px;
  --m3e-list-item-hover-container-shape: 16px;
  --m3e-list-item-focus-container-shape: 16px;
  --m3e-list-item-font-weight: 600;
}

.settings-nav-label {
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* 右侧正文：内容面独立滚动，背景与左侧形成层次 */
.settings-content-pane {
  flex: 1;
  min-width: 0;
  min-height: 0;
  height: 100%;
  margin: 0 12px 0;
  --m3e-content-pane-container-shape: 1rem;
  --m3e-content-pane-container-color: var(--surface);
  --m3e-content-pane-container-padding: 32px;
  -webkit-user-select: text;
  user-select: text;
}

.settings-content-wrapper {
  width: 100%;
  max-width: 56rem;
  margin: 0 auto;
  padding-bottom: 64px;
}

.settings-content-wrapper :deep(.page-head) {
  margin-bottom: 24px;
}

.settings-alert {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-bottom: 16px;
  padding: 12px 14px;
  border-radius: var(--r-lg);
  background: var(--error-container);
  color: var(--on-error-container);
  font-size: 13px;
  line-height: 18px;
}

.settings-alert > .material-symbols-rounded {
  font-size: 20px;
}

.settings-alert b {
  display: block;
  font-weight: 600;
}

.settings-alert-detail {
  display: block;
  overflow-wrap: anywhere;
  opacity: 0.9;
}

.settings-page {
  display: flex;
  flex-direction: column;
  gap: 20px;
  min-width: 0;
}

.settings-group {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
}

.settings-group-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 8px 12px;
  min-width: 0;
}

.settings-group-trailing {
  display: flex;
  align-items: center;
  gap: 8px;
  flex: none;
}

.settings-group-title {
  margin: 0;
  padding: 0 4px;
  font-size: 13px;
  line-height: 18px;
  font-weight: 600;
  color: var(--secondary);
  letter-spacing: 0.02em;
}

.settings-group-head .settings-group-title {
  padding: 0;
}

.settings-count {
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
  font-variant-numeric: tabular-nums;
}

/* segmented 列表：条目底色比正文面深一档，拉开层次 */
.settings-content-wrapper m3e-list {
  width: 100%;
  min-width: 0;
  --m3e-segmented-list-item-container-color: var(--surface-container-low);
}

.settings-page :deep(m3e-list-item) > [slot="leading"] {
  font-size: 22px;
  color: var(--on-surface-variant);
}

.row-main {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 8px 12px;
  width: 100%;
  min-width: 0;
}

.row-label {
  font-size: 14px;
  line-height: 20px;
  font-weight: 500;
  color: var(--on-surface);
}

.row-control {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  justify-content: flex-end;
  gap: 8px;
  flex: none;
  max-width: 100%;
  min-width: 0;
}

.row-desc {
  display: block;
  font-size: 12px;
  line-height: 18px;
  color: var(--on-surface-variant);
  overflow-wrap: anywhere;
}

.setup-track {
  --m3e-linear-progress-indicator-thickness: 6px;
  --m3e-linear-progress-indicator-shape: var(--r-full);
  display: block;
  width: 100%;
}

.step-no {
  width: 26px;
  height: 26px;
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

.step-no.done {
  background: var(--primary);
}

.step-check {
  color: var(--on-primary);
  font-size: 16px;
}

.step-num {
  color: var(--on-surface-variant);
}

.timeout-control {
  flex-wrap: wrap;
}

.num {
  --m3e-form-field-width: 148px;
  flex: none;
}

.unit {
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.settings-btn-group {
  max-width: 100%;
}

.theme-short {
  display: none;
}

.agent-logo {
  width: 28px;
  height: 28px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
}

.agent-head {
  min-width: 0;
}

.agent-title {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px 8px;
  min-width: 0;
}

.agent-meta {
  display: block;
  min-width: 0;
  max-width: 100%;
}

.agent-meta :deep(.meta-list) {
  max-width: 100%;
}

.path-value {
  word-break: normal;
  overflow-wrap: anywhere;
  user-select: text;
}

.settings-empty {
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 12px;
  border-radius: var(--r-lg);
  background: var(--surface-container-low);
}

.about-logo {
  width: 32px;
  height: 32px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
}

.about-logo img {
  width: 100%;
  height: 100%;
  object-fit: contain;
  display: block;
}

.about-version {
  font-size: 13px;
  line-height: 18px;
  color: var(--on-surface-variant);
  font-variant-numeric: tabular-nums;
}

.spin {
  animation: set-spin 0.9s linear infinite;
}

@keyframes set-spin {
  to {
    transform: rotate(360deg);
  }
}

/* 窄窗口：导航收窄、正文留白收紧，行内控件自动换行，不出现横向溢出 */
@container stage (max-width: 900px) {
  .settings-nav {
    width: 184px;
    min-width: 184px;
  }

  .settings-nav-scroll {
    padding: 4px 8px 12px;
  }

  .settings-content-pane {
    margin: 0 8px 0;
    --m3e-content-pane-container-padding: 24px;
  }
}

@container stage (max-width: 680px) {
  .settings-nav {
    width: 116px;
    min-width: 116px;
  }

  .settings-nav-header {
    padding: 0 10px;
    height: 44px;
    font-size: 15px;
  }

  .settings-nav-scroll {
    padding: 4px 6px 12px;
  }

  .settings-action-list {
    --m3e-list-item-font-size: 13px;
    --m3e-list-item-icon-size: 18px;
    --m3e-list-item-leading-space: 8px;
    --m3e-list-item-trailing-space: 6px;
    --m3e-list-item-between-space: 6px;
  }

  .settings-content-pane {
    margin: 0 6px 0;
    --m3e-content-pane-container-padding: 18px;
  }

  .settings-content-wrapper :deep(.page-head) {
    margin-bottom: 18px;
  }

  .row-control {
    justify-content: flex-start;
  }

  .settings-btn-group m3e-button {
    --m3e-button-small-label-text-font-size: 12px;
    --m3e-button-small-leading-space: 10px;
    --m3e-button-small-trailing-space: 10px;
  }

  .theme-long {
    display: none;
  }

  .theme-short {
    display: inline;
  }

  .num {
    --m3e-form-field-width: 136px;
  }
}

@media (prefers-reduced-motion: reduce) {
  .spin {
    animation: none;
  }
}
</style>