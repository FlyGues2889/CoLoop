<script setup>
import { ref, computed, watch, onMounted, onDeactivated, onUnmounted, nextTick, inject } from "vue";
import { invoke } from "../lib/tauri.js";
import PageHeader from "./PageHeader.vue";
import PageSkeleton from "./PageSkeleton.vue";
import PageFab from "./PageFab.vue";
import EmptyState from "./EmptyState.vue";
import DetailNotice from "./DetailNotice.vue";
import SetupGuideDialog from "./SetupGuideDialog.vue";
import RemoteAccessCard from "./RemoteAccessCard.vue";
import { showError, showSnackbar } from "../composables/useSnackbar.js";
import { copyWithToast } from "../composables/useCli.js";
import { exportDiagnostics } from "../composables/useDiagnostics.js";
import { useSettingsUpdate } from "../composables/useSettingsUpdate.js";
import { useProjectMemory, DEFAULT_ASK_TIMEOUT_SECS } from "../composables/useProjectMemory.js";
import { getThemeMode, setThemeMode } from "../theme.js";
import { getAiHelperAgent, setAiHelperAgent } from "../lib/aiHelper.js";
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
import AboutPanel from "./settings/AboutPanel.vue";
import SetupStepsPanel from "./settings/SetupStepsPanel.vue";
import SettingsAgentsPanel from "./settings/SettingsAgentsPanel.vue";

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
const aiHelperAgent = ref(getAiHelperAgent());
const settingsDdReady = ref(false);
const diagBusy = ref(false);
const loading = ref(true);
const projectLoading = ref(false);
const loadError = ref("");
let loadSeq = 0;
let projectSeq = 0;

/* ---------- 分组导航：左侧列表，右侧只渲染当前分组 ---------- */
const aiAgentValue = computed(() => {
  const id = aiHelperAgent.value;
  return id && agents.value.some((a) => a.id === id) ? id : "__auto__";
});

const installedCount = computed(() => agents.value.filter((a) => a.exists).length);

function pickAiHelperAgent(value) {
  aiHelperAgent.value = setAiHelperAgent(value === "__auto__" ? "" : value);
}

const SETTINGS_PAGE_KEY = "coloop.settingsPage";
const PAGES = [
  { id: "setup", icon: "rocket_launch", label: "接入" },
  { id: "behavior", icon: "tune", label: "行为" },
  { id: "remote", icon: "lan", label: "远程" },
  { id: "appearance", icon: "palette", label: "外观" },
  { id: "agents", icon: "smart_toy", label: "Agent" },
  { id: "storage", icon: "folder", label: "存储" },
  { id: "about", icon: "info", label: "关于" },
];

function readSettingsPage() {
  try {
    const saved = localStorage.getItem(SETTINGS_PAGE_KEY);
    if (saved && PAGES.some((p) => p.id === saved)) return saved;
  } catch (_) {}
  return "setup";
}

const activePage = ref(readSettingsPage());
const detailPanelRef = ref(null);

function scrollDetailTop() {
  if (detailPanelRef.value) detailPanelRef.value.scrollTop = 0;
}

watch(activePage, (page) => {
  try {
    localStorage.setItem(SETTINGS_PAGE_KEY, page);
  } catch (_) {}
  nextTick(scrollDetailTop);
});

/* ---------- 外观：主题模式存本机（coloop.theme），切换后立即生效并跟随系统变化 ---------- */
const THEME_MODES = [
  { value: "auto", label: "跟随系统", desc: "跟随系统明暗自动切换" },
  { value: "light", label: "浅色", desc: "始终使用浅色界面" },
  { value: "dark", label: "深色", desc: "始终使用深色界面" },
];
const themeMode = ref(getThemeMode());
const themeDesc = computed(() => THEME_MODES.find((m) => m.value === themeMode.value)?.desc || "");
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

function canCopyPath(v) {
  return !!v && v !== "—" && v !== "未选择项目";
}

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

async function loadProject(r, { force = false, track = false } = {}) {
  const mine = ++projectSeq;
  if (track) projectLoading.value = true;
  pinfo.value = null;
  tasks.value = [];
  sessionCount.value = 0;
  paths.value = null;
  try {
    if (!r) {
      try {
        const pa = await fetchAppPaths(null, { force });
        if (mine === projectSeq) paths.value = pa;
      } catch (e) {
        if (mine === projectSeq) loadError.value = loadError.value || errorText(e);
      }
      return;
    }
    /* 项目策略 / 任务 / 路径互不依赖，并行请求且共享缓存；
       会话数只在还没有执行过任务时才需要，避免在已有执行记录时白跑一次全库会话聚合 */
    const [pi, ts, pa] = await Promise.allSettled([
      fetchPolicyInfo(r, { force }),
      cachedInvoke(cacheKey.tasksList(r), "tasks_list", { root: r }, { ttl: CACHE_TTL.tasks, force }),
      fetchAppPaths(r, { force }),
    ]);
    if (mine !== projectSeq) return;
    const errs = [];
    if (pi.status === "fulfilled") pinfo.value = pi.value;
    else errs.push(pi.reason);
    if (ts.status === "fulfilled") tasks.value = ts.value || [];
    else errs.push(ts.reason);
    if (pa.status === "fulfilled") paths.value = pa.value;
    else errs.push(pa.reason);
    if (tasks.value.some((t) => t.status !== "draft")) {
      sessionCount.value = 1;
    } else {
      const [ss] = await Promise.allSettled([fetchAuditSessions(1, { force })]);
      if (mine !== projectSeq) return;
      if (ss.status === "fulfilled") sessionCount.value = (ss.value || []).length;
      else errs.push(ss.reason);
    }
    if (errs.length && !loadError.value) loadError.value = errorText(errs[0]);
  } finally {
    if (track && mine === projectSeq) projectLoading.value = false;
  }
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
      projectLoading.value = false;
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

async function onExportDiagnostics() {
  if (diagBusy.value) return;
  diagBusy.value = true;
  try {
    await exportDiagnostics(proj.root);
  } finally {
    diagBusy.value = false;
  }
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
    loadProject(r, { track: true });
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

/* ---------- 检查更新（状态与动作抽自 useSettingsUpdate） ---------- */
const {
  isDesktop,
  currentVersion,
  updateStage,
  updatePercent,
  updateStatusText,
  canInstallUpdate,
  cancelUpdateDownload,
  onUpdateButtonClick,
  detachUpdateProgress,
} = useSettingsUpdate();

onMounted(async () => {
  await load();
  await nextTick();
  settingsDdReady.value = true;
});

onDeactivated(detachUpdateProgress);
onUnmounted(detachUpdateProgress);
</script>

<template>
  <m3e-content-pane class="page settings-page fixed-layout">
    <div class="settings-body">
      <PageHeader title="设置" />

      <!-- 加载中只显示骨架屏，不渲染 FAB、导航或任何内容 -->
      <PageSkeleton v-if="loading" class="settings-skeleton" variant="settings" />

      <template v-else>
        <!-- 右下角 FAB：刷新设置 -->
        <PageFab>
          <m3e-fab
            variant="secondary-container"
            size="small"
            aria-label="刷新设置"
            title="刷新设置"
            @click="load({ force: true })"
          >
            <span class="material-symbols-rounded" aria-hidden="true">refresh</span>
          </m3e-fab>
        </PageFab>

        <div class="split">
          <!-- 左侧：设置分组导航 -->
          <div class="list">
            <m3e-selection-list
              variant="segmented"
              hide-selection-indicator
              class="settings-nav-list"
              aria-label="设置导航"
              @change="activePage = $event.target.value"
            >
              <m3e-list-option
                v-for="page in PAGES"
                :key="page.id"
                :value="page.id"
                :selected="activePage === page.id"
                class="nav-item"
                :aria-current="activePage === page.id ? 'page' : undefined"
              >
                <span slot="leading" class="material-symbols-rounded" aria-hidden="true">{{ page.icon }}</span>
                {{ page.label }}
              </m3e-list-option>
            </m3e-selection-list>
          </div>

          <!-- 右侧：当前分组内容 -->
          <div class="detail-col">
            <m3e-card class="detail">
              <div v-if="loadError" class="detail-fixed">
                <DetailNotice
                  class="settings-load-error"
                  tone="bad"
                  icon="error"
                  title="部分设置数据加载失败"
                  :detail="loadError"
                >
                  <template #action>
                    <m3e-button variant="tonal" size="extra-small" @click="load({ force: true })">重试</m3e-button>
                  </template>
                </DetailNotice>
              </div>

              <div ref="detailPanelRef" class="detail-panel settings-detail-panel">
                <!-- 切换项目刷新中：依赖项目数据的分组只显示骨架屏 -->
                <div
                  v-if="projectLoading && (activePage === 'setup' || activePage === 'storage')"
                  class="panel-skeleton"
                  role="status"
                  aria-busy="true"
                  aria-label="正在加载项目设置"
                >
                  <m3e-skeleton animation="wave">
                    <div v-for="n in 5" :key="`ps-${n}`" class="panel-sk-row"></div>
                  </m3e-skeleton>
                </div>

                <!-- 接入：初始化步骤 + 配置向导 -->
                <SetupStepsPanel
                  v-else-if="activePage === 'setup'"
                  :steps="steps"
                  :done-count="doneCount"
                  :has-project="!!proj.root"
                  @init-policy="initPolicy"
                  @open-guide="guideOpen = true"
                  @go="go"
                />

                <!-- 行为：权限确认超时 -->
                <m3e-list v-else-if="activePage === 'behavior'" variant="segmented" aria-label="权限与项目记忆">
                  <m3e-list-item>
                    <span slot="leading" class="material-symbols-rounded" aria-hidden="true">timer</span>
                    权限确认超时
                    <m3e-button slot="trailing" variant="tonal" size="small" @click="saveTimeout">
                      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">save</span>
                      保存
                    </m3e-button>
                    <span slot="supporting-text">
                      10–600 秒，超时拒绝 · {{ proj.root ? "随项目记忆保存" : "未选择项目时保存在本机" }}
                    </span>
                  </m3e-list-item>
                  <m3e-list-item>
                    <div class="control-row">
                      <m3e-number-field
                        label="权限确认超时秒数"
                        hide-label
                        variant="filled"
                        autocomplete="off"
                        :value="askTimeout"
                        :min="10"
                        :max="600"
                        @input="askTimeout = $event.target.value"
                      ></m3e-number-field>
                      <span class="muted">秒</span>
                    </div>
                  </m3e-list-item>
                </m3e-list>

                <!-- 远程：远程接入与配对设备 -->
                <RemoteAccessCard v-else-if="activePage === 'remote'" />

                <!-- 外观：主题模式 -->
                <m3e-list v-else-if="activePage === 'appearance'" variant="segmented" aria-label="外观与配色">
                  <m3e-list-item>
                    <span slot="leading" class="material-symbols-rounded" aria-hidden="true">contrast</span>
                    主题模式
                    <span slot="supporting-text">{{ themeDesc }}</span>
                    <m3e-button-group
                      slot="trailing"
                      variant="connected"
                      size="small"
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
                      >{{ m.label }}</m3e-button>
                    </m3e-button-group>
                  </m3e-list-item>
                </m3e-list>

                <!-- Agent：AI 补全 + CLI 检测 -->
                <SettingsAgentsPanel
                  v-else-if="activePage === 'agents'"
                  :agents="agents"
                  :installed-count="installedCount"
                  :ai-agent-value="aiAgentValue"
                  :dd-ready="settingsDdReady"
                  @pick-ai-agent="pickAiHelperAgent"
                  @open-guide="guideOpen = true"
                  @go-agents="go('agents')"
                />

                <!-- 存储：本地路径 -->
                <m3e-list v-else-if="activePage === 'storage'" variant="segmented" aria-label="本地存储路径">
                  <m3e-list-item>
                    <span slot="leading" class="material-symbols-rounded-fill" aria-hidden="true">folder</span>
                    本地存储路径
                    <span slot="supporting-text">审计库、受管配置与项目隔离目录的本机位置</span>
                  </m3e-list-item>
                  <template v-if="pathRows.length">
                    <m3e-list-item v-for="p in pathRows" :key="p.k">
                      {{ p.k }}
                      <span slot="supporting-text" class="mono path-val">{{ p.v }}</span>
                      <m3e-icon-button
                        v-if="canCopyPath(p.v)"
                        slot="trailing"
                        variant="standard"
                        size="small"
                        :aria-label="`复制${p.k}路径`"
                        :title="`复制${p.k}路径`"
                        @click="copyWithToast(p.v, '已复制路径')"
                      >
                        <span class="material-symbols-rounded" aria-hidden="true">content_copy</span>
                      </m3e-icon-button>
                    </m3e-list-item>
                  </template>
                  <m3e-list-item v-else>
                    <EmptyState icon="folder_off" title="暂无存储路径">
                      <m3e-button variant="tonal" size="small" @click="load({ force: true })">刷新设置</m3e-button>
                    </EmptyState>
                  </m3e-list-item>
                </m3e-list>

                <!-- 关于：应用信息、更新与诊断包 -->
                <AboutPanel
                  v-else-if="activePage === 'about'"
                  :is-desktop="isDesktop"
                  :app-version="currentVersion"
                  :update-stage="updateStage"
                  :update-percent="updatePercent"
                  :update-status-text="updateStatusText"
                  :can-install-update="canInstallUpdate"
                  :diag-busy="diagBusy"
                  @update-action="onUpdateButtonClick"
                  @cancel-download="cancelUpdateDownload"
                  @export-diagnostics="onExportDiagnostics"
                />
              </div>
            </m3e-card>
          </div>
        </div>
      </template>

      <Teleport to="body">
        <SetupGuideDialog :open="guideOpen" @close="guideOpen = false" @changed="load" />
      </Teleport>
    </div>
  </m3e-content-pane>
</template>

<style scoped>
/* 设置页对齐任务页：固定布局（左导航 + 右详情），内容面板内部承载 flex 列 */
.settings-page.fixed-layout {
  height: 100%;
  min-height: 0;
  padding-bottom: 0;
}

.settings-page.fixed-layout > .settings-body {
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

.settings-page.fixed-layout > .settings-body > * {
  flex: none;
}

.settings-page.fixed-layout > .settings-body > .settings-skeleton {
  flex: 1 1 0;
  min-height: 0;
}

.settings-page.fixed-layout > .settings-body > .split {
  flex: 1 1 0;
  min-height: 0;
  grid-template-rows: minmax(0, 1fr);
  align-items: stretch;
  overflow: hidden;
}

.settings-page.fixed-layout .list {
  min-width: 0;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  padding-right: 2px;
  padding-bottom: 1rem;
  margin-bottom: 1rem;
}

/* 左侧导航沿用任务列表的 segmented list 令牌（容器色 / 选中态 / 字阶） */
.settings-nav-list {
  flex: none;
  overflow: visible;
  --m3e-segmented-list-item-container-color: var(--surface-container);
  --m3e-list-item-selected-container-color: var(--secondary-container);
  --m3e-list-item-selected-label-text-color: var(--on-secondary-container);
  --m3e-list-item-selected-supporting-text-color: var(--on-secondary-container);
  --m3e-list-item-selected-trailing-color: var(--on-secondary-container);
  --m3e-list-item-font-size: 14px;
  --m3e-list-item-line-height: 20px;
  --m3e-list-item-font-weight: 400;
  --m3e-list-item-tracking: normal;
}

.settings-page.fixed-layout .detail-col {
  min-width: 0;
  min-height: 0;
  height: auto;
  max-height: none;
  margin-bottom: 1rem;
  overflow: hidden;
  display: flex;
  flex-direction: column;
}

.detail {
  display: flex;
  flex-direction: column;
  gap: 0;
  flex: 1 1 0;
  min-height: 0;
  height: auto;
  max-height: 100%;
  overflow: hidden;
}

.detail-fixed {
  flex: none;
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 18px 20px 0;
}

.settings-load-error {
  margin: 0.25rem 0 0.5rem;
}

.detail-panel {
  display: flex;
  flex-direction: column;
  align-self: stretch;
  gap: 14px;
  padding: 16px 20px var(--fab-safe, 104px);
}

.detail-panel > :deep(m3e-list) {
  flex: none;
  overflow: visible;
}

.settings-detail-panel {
  --empty-surface: var(--surface);
  flex: 1 1 0;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  overflow-wrap: anywhere;
  -webkit-user-select: text;
  user-select: text;
  /* 关于页应用图标与其它条目 leading 图标同尺寸（24px） */
  --m3e-list-item-image-width: 24px;
  --m3e-list-item-image-height: 24px;
}

.panel-skeleton {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.panel-sk-row {
  height: 58px;
  border-radius: var(--r-lg);
}

.control-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
}

.path-val {
  overflow-wrap: anywhere;
  font-size: small;
}

.settings-detail-panel m3e-number-field {
  --m3e-form-field-width: 148px;
  flex: none;
}

@container stage (max-width: 680px) {
  .settings-page.fixed-layout {
    height: auto;
    padding-bottom: 64px;
  }

  .settings-page.fixed-layout > .settings-body {
    height: auto;
    display: block;
    overflow: visible;
  }

  .settings-page.fixed-layout > .settings-body > .split {
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: none;
    overflow: visible;
  }

  .settings-page.fixed-layout .list,
  .settings-page.fixed-layout .detail-col {
    height: auto;
    max-height: none;
    overflow: visible;
    padding-bottom: 0;
  }

  .detail {
    flex: none;
    height: auto;
  }

  .settings-detail-panel {
    overflow: visible;
  }
}
</style>
