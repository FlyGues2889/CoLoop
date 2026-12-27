<script setup>
import { ref, computed, watch, onMounted, onDeactivated, onUnmounted, nextTick, inject } from "vue";
import { invoke } from "../lib/tauri.js";
import PageHeader from "./PageHeader.vue";
import StatusChip from "./StatusChip.vue";
import MetaList from "./MetaList.vue";
import PageSkeleton from "./PageSkeleton.vue";
import PageFab from "./PageFab.vue";
import EmptyState from "./EmptyState.vue";
import DetailNotice from "./DetailNotice.vue";
import SetupGuideDialog from "./SetupGuideDialog.vue";
import RemoteAccessCard from "./RemoteAccessCard.vue";
import AgentLogo from "./AgentLogo.vue";
import { showError, showSnackbar } from "../composables/useSnackbar.js";
import {
  appUpdate,
  available as updateAvailable,
  checkUpdate,
  downloadUpdate,
  cancelDownload,
  replaceAndRestart,
  onUpdateProgress,
} from "../lib/updater.js";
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
const loading = ref(false);
const loaded = ref(false);
const loadError = ref("");
let loadSeq = 0;
let projectSeq = 0;

/* ---------- 分组导航：左侧列表，右侧只渲染当前分组 ---------- */
const aiAgentValue = computed(() => {
  const id = aiHelperAgent.value;
  return id && agents.value.some((a) => a.id === id) ? id : "__auto__";
});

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

/* ---------- 检查更新 ---------- */
const isDesktop = updateAvailable();
const updateStage = ref("idle"); // idle | checking | latest | available | downloading | preparing | error
const updateInfo = ref(appUpdate.info);
const updateError = ref("");
const updatePercent = ref(null);
let downloadToken = 0;
let stopProgress = null;

function stopUpdateProgress() {
  if (stopProgress) {
    stopProgress();
    stopProgress = null;
  }
}

const updateStatusText = computed(() => {
  switch (updateStage.value) {
    case "checking":
      return "正在检查…";
    case "latest":
      return `已是最新（v${updateInfo.value?.currentVersion ?? ""}）`;
    case "available":
      return `发现新版本 v${updateInfo.value?.latestVersion ?? ""}`;
    case "downloading":
      return updatePercent.value != null ? `正在下载 ${updatePercent.value}%` : "正在下载…";
    case "preparing":
      return "已下载，即将重启安装…";
    case "error":
      return updateError.value || "检查更新失败";
    default:
      return updateInfo.value?.hasUpdate
        ? `发现新版本 v${updateInfo.value?.latestVersion ?? ""}`
        : `当前版本 v${updateInfo.value?.currentVersion ?? ""}`;
  }
});

const canInstallUpdate = computed(
  () => updateStage.value === "available" && !!updateInfo.value?.hasUpdate
);

async function checkUpdateNow() {
  updateStage.value = "checking";
  updateError.value = "";
  try {
    const info = await checkUpdate();
    updateInfo.value = info;
    appUpdate.info = info;
    updateStage.value = info.hasUpdate ? "available" : "latest";
    if (!info.hasUpdate) showSnackbar(`已是最新版本 v${info.currentVersion}`);
  } catch (e) {
    updateError.value = errorText(e);
    updateStage.value = "error";
    showError(e);
  }
}

async function startUpdate() {
  const info = updateInfo.value;
  if (!info) return;
  updateStage.value = "downloading";
  updatePercent.value = null;
  updateError.value = "";
  const token = ++downloadToken;
  stopUpdateProgress();
  try {
    stopProgress = await onUpdateProgress((p) => {
      if (token !== downloadToken) return;
      const percent = Math.min(100, Math.max(0, Math.round(p)));
      if (updatePercent.value != null && percent < updatePercent.value) return;
      updatePercent.value = percent;
    });
    await downloadUpdate(info.downloadUrl, info.expectedSha256);
    if (token !== downloadToken) return;
    stopUpdateProgress();
    updateStage.value = "preparing";
    await replaceAndRestart();
  } catch (e) {
    stopUpdateProgress();
    if (token !== downloadToken) return;
    const msg = errorText(e);
    updateError.value = msg;
    updateStage.value = msg === "已取消下载" ? "available" : "error";
    if (msg !== "已取消下载") showError(e);
  }
}

async function cancelUpdateDownload() {
  try {
    await cancelDownload();
  } catch (_) {
    /* 取消失败就让下载继续跑完 */
  }
}

function onUpdateButtonClick() {
  if (canInstallUpdate.value) {
    startUpdate();
  } else {
    checkUpdateNow();
  }
}

/* 设置页先于启动检查打开时，结果回来再补显示（用户没在手动检查/下载中才接管） */
watch(
  () => appUpdate.info,
  (info) => {
    if (!info || updateStage.value !== "idle") return;
    updateInfo.value = info;
    if (info.hasUpdate) updateStage.value = "available";
  }
);

onMounted(async () => {
  await load();
  await nextTick();
  settingsDdReady.value = true;
});

/* 离开设置页时摘掉进度监听（下载本身在后端继续，回到页面时按状态续显示）；
   脱离 KeepAlive 卸载时同样执行，避免进度监听回调残留在已卸载页面上 */
function detachUpdateProgress() {
  stopUpdateProgress();
  downloadToken++; // 让在途回调失效
}
onDeactivated(detachUpdateProgress);
onUnmounted(detachUpdateProgress);
</script>

<template>
  <m3e-content-pane class="page settings-page fixed-layout">
    <div class="settings-body">
      <PageHeader title="设置" />

      <!-- 右下角 FAB：刷新设置 -->
      <PageFab>
        <m3e-fab
          variant="secondary-container"
          size="small"
          :disabled="loading"
          :aria-label="loading ? '刷新中' : '刷新设置'"
          :title="loading ? '刷新中' : '刷新设置'"
          @click="load({ force: true })"
        >
          <span class="material-symbols-rounded" :class="{ spin: loading }" aria-hidden="true">{{
            loading ? "progress_activity" : "refresh"
          }}</span>
        </m3e-fab>
      </PageFab>

      <div class="split">
        <!-- 左侧：设置分组导航（与任务页左列同一套 segmented list） -->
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

        <!-- 右侧：当前分组内容（与任务页详情一致的卡片 + 固定头部 + 滚动正文） -->
        <div class="detail-col">
          <m3e-card class="detail">
            <div v-if="activePage === 'setup' || (loadError && !loading)" class="detail-fixed">
              <DetailNotice
                v-if="loadError && !loading"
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

              <div v-if="activePage === 'setup'" class="row action-row">
                <m3e-button variant="tonal" size="small" @click="guideOpen = true">
                  <span class="material-symbols-rounded" slot="icon" aria-hidden="true">rocket_launch</span>
                  配置向导
                </m3e-button>
              </div>
            </div>

            <div ref="detailPanelRef" class="detail-panel settings-detail-panel">
              <PageSkeleton v-if="loading && !loaded" variant="settings" />

              <!-- 接入：初始化步骤 + 配置向导 -->
              <template v-else-if="activePage === 'setup'">
                <m3e-list variant="segmented" aria-label="接入进度">
                  <m3e-list-item>
                    <span slot="leading" class="material-symbols-rounded" aria-hidden="true">rocket_launch</span>
                    初始化步骤
                    <m3e-linear-progress-indicator
                      slot="supporting-text"
                      :value="doneCount"
                      :max="steps.length"
                      aria-label="接入进度"
                    ></m3e-linear-progress-indicator>
                  </m3e-list-item>
                </m3e-list>

                <m3e-list variant="segmented" aria-label="初始化步骤">
                  <m3e-list-item v-for="s in steps" :key="s.n">
                    <span slot="leading" class="material-symbols-rounded" aria-hidden="true">{{
                      s.done ? "check_circle" : "radio_button_unchecked"
                    }}</span>
                    {{ s.title }}
                    <m3e-button
                      v-if="s.n === 4 && !s.done && proj.root"
                      slot="trailing"
                      variant="filled"
                      size="small"
                      @click="initPolicy"
                    >
                      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">description</span>
                      生成模板
                    </m3e-button>
                    <m3e-button
                      v-else-if="s.action"
                      slot="trailing"
                      variant="text"
                      size="small"
                      @click="go(s.tab)"
                    >{{ s.action }}</m3e-button>
                    <span slot="supporting-text">{{ s.desc }}</span>
                  </m3e-list-item>
                </m3e-list>
              </template>

              <!-- 行为：权限确认超时 -->
              <m3e-list v-else-if="activePage === 'behavior'" variant="segmented" aria-label="权限与项目记忆">
                <m3e-list-item>
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">timer</span>
                  权限确认超时
                  <div slot="supporting-text">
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
                      <span>秒</span>
                      <m3e-button variant="filled" size="small" @click="saveTimeout">
                        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">save</span>
                        保存
                      </m3e-button>
                    </div>
                    <div>10–600 秒，超时拒绝 · {{ proj.root ? "随项目记忆保存" : "未选择项目时保存在本机" }}</div>
                  </div>
                </m3e-list-item>
              </m3e-list>

              <!-- 远程：远程接入与配对设备 -->
              <template v-else-if="activePage === 'remote'">
                <RemoteAccessCard />
              </template>

              <!-- 外观：主题模式 -->
              <m3e-list v-else-if="activePage === 'appearance'" variant="segmented" aria-label="外观与配色">
                <m3e-list-item>
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">contrast</span>
                  主题模式
                  <div slot="supporting-text">
                    <div class="control-row">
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
                          shape="square"
                          size="small"
                          toggle
                          :data-theme="m.value"
                          :selected="themeMode === m.value"
                          :title="m.label"
                          :aria-label="m.label"
                        >{{ m.label }}</m3e-button>
                      </m3e-button-group>
                    </div>
                    <div v-if="themeMode === 'auto'">跟随系统明暗自动切换</div>
                  </div>
                </m3e-list-item>
              </m3e-list>

              <!-- Agent：CLI 检测 -->
              <template v-else-if="activePage === 'agents'">
                <m3e-list variant="segmented" aria-label="AI 补全">
                  <m3e-list-item>
                    <span slot="leading" class="material-symbols-rounded" aria-hidden="true">auto_awesome</span>
                    AI 补全 Agent
                    <div slot="supporting-text" class="ai-agent-row">
                      <m3e-dropdown
                        label="AI 补全 Agent"
                        hide-label
                        hide-subscript="always"
                        :value="aiAgentValue"
                        @change="pickAiHelperAgent($event.target.value)"
                      >
                        <template v-if="settingsDdReady">
                          <m3e-option value="__auto__">自动选择</m3e-option>
                          <m3e-option
                            v-for="a in agents"
                            :key="a.id"
                            :value="a.id"
                            :disabled="!a.exists"
                          >{{ a.display }}{{ a.exists ? "" : "（未安装）" }}</m3e-option>
                        </template>
                      </m3e-dropdown>
                    </div>
                  </m3e-list-item>
                </m3e-list>
                <m3e-list v-if="agents.length" variant="segmented" aria-label="CLI 检测">
                  <m3e-list-item v-for="a in agents" :key="a.id">
                    <AgentLogo slot="leading" :agent="a.id" :size="24" />
                    {{ a.display }}
                    <StatusChip
                      slot="trailing"
                      plain
                      :tone="a.exists ? 'ok' : 'bad'"
                      :icon="a.exists ? 'check_circle' : 'cancel'"
                    >{{ a.exists ? "已安装" : "未安装" }}</StatusChip>
                    <MetaList
                      slot="supporting-text"
                      :items="[
                        ...(a.model ? [{ k: '模型', v: a.model }] : []),
                        { k: '可执行', v: a.bin || '—', mono: true },
                        { k: '参数', v: (a.args || []).join(' ') || '—', mono: true },
                      ]"
                    />
                  </m3e-list-item>
                </m3e-list>
                <EmptyState
                  v-else
                  icon="smart_toy"
                  title="未检测到 Agent"
                >
                  <m3e-button variant="tonal" size="small" @click="guideOpen = true">打开配置向导</m3e-button>
                  <m3e-button variant="text" size="small" @click="go('agents')">去 Agent 页</m3e-button>
                </EmptyState>
              </template>

              <!-- 存储：本地路径 -->
              <template v-else-if="activePage === 'storage'">
                <m3e-list v-if="pathRows.length" variant="segmented" aria-label="本地存储路径">
                  <m3e-list-item v-for="p in pathRows" :key="p.k">
                    <span slot="leading" class="material-symbols-rounded" aria-hidden="true">{{ p.icon }}</span>
                    {{ p.k }}
                    <span slot="supporting-text">{{ p.v }}</span>
                  </m3e-list-item>
                </m3e-list>
                <EmptyState
                  v-else
                  icon="folder_off"
                  title="暂无存储路径"
                >
                  <m3e-button variant="tonal" size="small" @click="load({ force: true })">刷新设置</m3e-button>
                </EmptyState>
              </template>

              <!-- 关于 -->
              <m3e-list v-else variant="segmented" aria-label="关于应用">
                <m3e-list-item>
                  <img slot="leading" src="/appIcon.svg" alt="" aria-hidden="true" />
                  CoLoop
                  <span slot="trailing">v0.3.0</span>
                  <span slot="supporting-text">本地优先的个人多 Agent 协作桌面端</span>
                </m3e-list-item>
                <m3e-list-item v-if="isDesktop">
                  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">system_update_alt</span>
                  检查更新
                  <span slot="supporting-text">
                    <div>{{ updateStatusText }}</div>
                    <m3e-linear-progress-indicator
                      v-if="updateStage === 'downloading' && updatePercent != null"
                      :value="updatePercent"
                      :max="100"
                      aria-label="下载进度"
                    ></m3e-linear-progress-indicator>
                  </span>
                  <m3e-button
                    v-if="updateStage === 'downloading'"
                    slot="trailing"
                    variant="outlined"
                    size="small"
                    @click="cancelUpdateDownload"
                  >
                    取消
                  </m3e-button>
                  <m3e-button
                    v-else
                    slot="trailing"
                    :variant="canInstallUpdate ? 'filled' : 'outlined'"
                    size="small"
                    :disabled="updateStage === 'checking' || updateStage === 'preparing'"
                    @click="onUpdateButtonClick"
                  >
                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{
                      canInstallUpdate ? "system_update_alt" : "refresh"
                    }}</span>
                    {{ canInstallUpdate ? "立即更新" : "检查更新" }}
                  </m3e-button>
                </m3e-list-item>
              </m3e-list>
            </div>
          </m3e-card>
        </div>
      </div>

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

/* 右侧详情：固定头部 + 独立滚动的正文，与任务页详情一致 */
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

.action-row {
  flex-wrap: wrap;
  gap: 8px;
  margin: 0.5rem 0;
}

.settings-load-error {
  margin: 0.75rem 0;
}

.detail-panel {
  display: flex;
  flex-direction: column;
  align-self: stretch;
  gap: 14px;
  padding: 16px 20px 96px;
}

.detail-panel > m3e-list {
  flex: none;
  overflow: visible;
}

.ai-agent-row {
  max-width: 320px;
  padding-top: 6px;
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

.control-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  margin: 8px 0 4px;
}

.settings-detail-panel m3e-number-field {
  --m3e-form-field-width: 148px;
  flex: none;
}

.spin {
  animation: set-spin 900ms linear infinite;
}

@keyframes set-spin {
  to {
    transform: rotate(360deg);
  }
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

@media (prefers-reduced-motion: reduce) {
  .spin {
    animation: none;
  }
}
</style>