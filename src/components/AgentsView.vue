<script setup>
import { ref, computed, watch, nextTick, onMounted, onUnmounted, inject } from "vue";
import { invoke } from "../lib/tauri.js";
import SecurityView from "./SecurityView.vue";
import UsageSummary from "./UsageSummary.vue";
import AgentLogo from "./AgentLogo.vue";
import PageHeader from "./PageHeader.vue";
import PageFab from "./PageFab.vue";
import StatusChip from "./StatusChip.vue";
import PageSkeleton from "./PageSkeleton.vue";
import EmptyState from "./EmptyState.vue";
import AppDialog from "./AppDialog.vue";
import SetupGuideDialog from "./SetupGuideDialog.vue";
import { showError, showSnackbar, showWarning } from "../composables/useSnackbar.js";
import {
  CACHE_TTL,
  cacheKey,
  peekCached,
  writeCached,
  invalidateCached,
  fetchCliStatus,
} from "../composables/useInvokeCache.js";
import {
  AUTH_LABEL,
  AUTH_TONE,
  CHECK_LABEL,
  CHECK_TONE,
  SOURCE_LABEL,
  copyWithToast,
  primaryState,
  resetOutcome,
  sourceText,
  versionText,
} from "../composables/useCli.js";

const proj = inject("project", null);

/* ---------- 分类导航：左侧列表，右侧按需挂载三个分类（未访问不挂载，切走即卸载；
   列表 / 展开行等状态保留在父级，子页数据走缓存，重挂后可正常恢复） ---------- */
const AGENT_PAGES = [
  { id: "usage", icon: "data_usage", label: "用量" },
  { id: "agents", icon: "smart_toy", label: "Agent 列表" },
  { id: "security", icon: "shield", label: "安全策略" },
];
const AGENT_PAGE_KEY = "coloop.agentsPage";

function readAgentPage() {
  try {
    const saved = localStorage.getItem(AGENT_PAGE_KEY);
    if (saved && AGENT_PAGES.some((p) => p.id === saved)) return saved;
  } catch (_) {}
  return "usage";
}

const activePage = ref(readAgentPage());
const detailPanelRef = ref(null);

function scrollDetailTop() {
  if (detailPanelRef.value) detailPanelRef.value.scrollTop = 0;
}

watch(activePage, (page) => {
  try {
    localStorage.setItem(AGENT_PAGE_KEY, page);
  } catch (_) {}
  nextTick(scrollDetailTop);
});

const items = ref([]);
/* 卸载标记：在途请求回来后不再回写已卸载的页面 */
let disposed = false;
const running = ref({});
const rowBusy = ref({});
const restartBusy = ref({});
const restartReport = ref({});
const openId = ref(null);
const loading = ref(false);
const refreshing = ref(false);
const guideOpen = ref(false);
const securityRef = ref(null);

/* 指定 CLI 对话框 */
const configTarget = ref(null);
const cfgBin = ref("");
const cfgArgs = ref("");
const cfgSaving = ref(false);

/* 重置 CLI 确认框 */
const resetTarget = ref(null);
const resetting = ref(false);

/* 通用 ACP 目录与自定义 ACP */
const acpCatalog = ref([]);
const showUninstalled = ref(false);
const acpDialog = ref(null);
const acpSaving = ref(false);

/* 重置时各 Agent 的退出登录动作说明（与 coloop-core/src/cli.rs 的 logout 保持一致） */
const LOGOUT_NOTE = {
  opencode: "退出登录：调用 opencode auth logout，清除已保存的账号凭据",
  doubao: "退出登录：调用 doubao auth logout，清除豆包 CLI 登录状态",
  dsh: "退出登录：删除 Windows 用户环境变量 DEEPSEEK_API_KEY，并清除当前会话中的密钥",
  workbuddy: "登录状态：由 WorkBuddy 客户端管理，CoLoop 不可代为退出，仅清除 CoLoop 侧状态",
};

function fmt(ts) {
  if (!ts) return "";
  const d = new Date(ts);
  if (isNaN(d)) return ts;
  return d.toLocaleString("zh-CN", {
    month: "numeric",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

const readyCount = computed(
  () => items.value.filter((x) => x.exists && x.check_state === "ok" && x.auth_state !== "missing").length
);
const anyRunning = computed(() => Object.values(running.value).some(Boolean));
const anyBusy = computed(() => refreshing.value || anyRunning.value);

const customIds = computed(() => new Set(acpCatalog.value.filter((c) => c.source === "custom").map((c) => c.id)));
const managedItems = computed(() => items.value.filter((x) => x.managed !== false));
const customItems = computed(() => items.value.filter((x) => x.managed === false && customIds.value.has(x.id)));
const genericItems = computed(() => items.value.filter((x) => x.managed === false && !customIds.value.has(x.id)));
const uninstalledCount = computed(() => genericItems.value.filter((x) => !x.exists).length);
const groups = computed(() =>
  [
    { key: "managed", title: "受管 Agent", items: managedItems.value },
    { key: "custom", title: "自定义 ACP", items: customItems.value },
    {
      key: "generic",
      title: "通用 ACP 目录",
      items: showUninstalled.value ? genericItems.value : genericItems.value.filter((x) => x.exists),
    },
  ].filter((g) => g.items.length)
);

function syncCliCache() {
  writeCached(cacheKey.cliStatus, items.value);
}

async function refresh({ silent = false, force = false } = {}) {
  /* 预热 / 上次刷新还在有效期：直接用缓存，不再跑一遍耗时的 CLI 探测 */
  if (!force) {
    const hit = peekCached(cacheKey.cliStatus, CACHE_TTL.cli);
    if (hit !== undefined && hit !== null) {
      items.value = hit;
      loading.value = false;
      return;
    }
  }
  if (!silent) {
    if (!items.value.length) loading.value = true;
    else refreshing.value = true;
  }
  try {
    const list = await fetchCliStatus({ force: true });
    if (!disposed) items.value = list;
  } catch (e) {
    if (!disposed && !silent) showError(e);
  } finally {
    if (!disposed) {
      loading.value = false;
      refreshing.value = false;
    }
  }
}

/* 右下角刷新：刷新当前分类的数据（Agent 状态 / 安全策略）；用量默认不自动计算 */
let pageRefreshBusy = false;
async function refreshActive() {
  if (activePage.value === "usage" || pageRefreshBusy) return;
  if (activePage.value === "security") {
    pageRefreshBusy = true;
    refreshing.value = true;
    try {
      await securityRef.value?.reload(true);
    } catch (e) {
      showError(e);
    } finally {
      refreshing.value = false;
      pageRefreshBusy = false;
    }
    return;
  }
  await refresh({ force: true });
}

async function refreshOne(s, force = false) {
  if (!force && rowBusy.value[s.id]) return;
  rowBusy.value = { ...rowBusy.value, [s.id]: true };
  try {
    const list = await invoke("cli_status", { agent: s.id });
    const next = list?.[0];
    if (next) items.value = items.value.map((x) => (x.id === s.id ? next : x));
    syncCliCache();
  } catch (e) {
    showError(e);
  } finally {
    rowBusy.value = { ...rowBusy.value, [s.id]: false };
  }
}

async function runOne(s, expand = true) {
  if (running.value[s.id]) return;
  running.value = { ...running.value, [s.id]: true };
  try {
    const res = await invoke("run_check", { agent: s.id, root: proj?.root || null });
    if (expand) openId.value = s.id;
    await refresh({ silent: true, force: true });
    if (res.ok) showSnackbar(`${s.display} 安全自检通过`);
    else showWarning(`${s.display} 自检未通过，展开查看原因`);
  } catch (e) {
    showError(`${s.display} 自检失败：${e}`);
    await refresh({ silent: true, force: true });
  } finally {
    running.value = { ...running.value, [s.id]: false };
  }
}

async function runAll() {
  if (anyRunning.value) return;
  let total = 0;
  for (const s of [...items.value]) {
    if (!s.exists) continue;
    total += 1;
    await runOne(s, false);
  }
  const ok = items.value.filter((x) => x.exists && x.check_state === "ok" && x.auth_state !== "missing").length;
  if (!total) showWarning("没有可自检的 Agent");
  else showSnackbar(`自检完成：${ok}/${total} 个 Agent 可控`);
}

async function probeModel(s) {
  if (rowBusy.value[s.id]) return;
  rowBusy.value = { ...rowBusy.value, [s.id]: true };
  try {
    const m = await invoke("agent_models", { agent: s.id, refresh: true, root: proj?.root || null });
    await refreshOne(s, true);
    if (m?.ok) showSnackbar(`${s.display}：${m.effective || m.model || "模型已读取"}`);
    else showWarning(`${s.display} 模型探测失败`);
  } catch (e) {
    showError(e);
  } finally {
    rowBusy.value = { ...rowBusy.value, [s.id]: false };
  }
}

function warnText(s) {
  if (s.id === "doubao") {
    if (!s.desktop_running) return "";
    return (
      (s.warnings || []).find((w) => w.includes("桌面端")) ||
      "检测到豆包桌面端正在运行，可能与 CLI 抢占本地任务运行时；使用豆包 Agent 前建议先退出桌面端"
    );
  }
  return s.warnings?.[0] || "";
}

async function restartProcesses(s) {
  if (restartBusy.value[s.id]) return;
  restartBusy.value = { ...restartBusy.value, [s.id]: true };
  try {
    const rep = await invoke("cli_restart_processes", { agent: s.id });
    restartReport.value = { ...restartReport.value, [s.id]: rep };
    await refreshOne(s);
    showSnackbar(`${s.display}：${rep.note}`);
  } catch (e) {
    showError(`${s.display} 重启相关进程失败：${e}`);
  } finally {
    restartBusy.value = { ...restartBusy.value, [s.id]: false };
  }
}

function openConfig(s) {
  configTarget.value = s;
  cfgBin.value = s.bin || "";
  cfgArgs.value = (s.args || []).join(" ");
}

async function browseCli() {
  try {
    const p = await invoke("pick_cli_file");
    if (p) cfgBin.value = p;
  } catch (e) {
    showError(e);
  }
}

async function saveConfig(clear = false) {
  const s = configTarget.value;
  if (!s || cfgSaving.value) return;
  cfgSaving.value = true;
  try {
    const next = await invoke("cli_override_save", {
      agent: s.id,
      bin: clear ? "" : cfgBin.value,
      args: clear ? "" : cfgArgs.value,
    });
    if (next) items.value = items.value.map((x) => (x.id === s.id ? next : x));
    syncCliCache();
    invalidateCached(cacheKey.listAgents);
    configTarget.value = null;
    showSnackbar(clear ? `${s.display} 已恢复自动检测` : `${s.display} CLI 配置已保存`);
  } catch (e) {
    showError(e);
  } finally {
    cfgSaving.value = false;
  }
}

function askReset(s) {
  resetTarget.value = s;
}

async function doReset() {
  const s = resetTarget.value;
  if (!s || resetting.value) return;
  resetting.value = true;
  try {
    const rep = await invoke("cli_reset", { agent: s.id, root: proj?.root || null });
    resetTarget.value = null;
    invalidateCached(cacheKey.listAgents);
    await refresh({ silent: true, force: true });
    const outcome = resetOutcome(s.display, rep);
    if (outcome.ok) showSnackbar(outcome.text);
    else showError(outcome.text);
  } catch (e) {
    showError(e);
  } finally {
    resetting.value = false;
  }
}

function toggle(id) {
  openId.value = openId.value === id ? null : id;
}

async function loadCatalog() {
  try {
    const list = await invoke("acp_catalog_list");
    if (!disposed) acpCatalog.value = list || [];
  } catch (_) {
    if (!disposed) acpCatalog.value = [];
  }
}

function openAcpDialog(entry = null) {
  acpDialog.value = {
    id: entry?.id || "",
    display: entry?.display || "",
    bin: entry?.bin || "",
    argsText: (entry?.args || []).join(" "),
    login_command: entry?.login_command || "",
    login_hint: entry?.login_hint || "",
    editing: !!entry,
  };
}

function applyPreset(c) {
  if (!acpDialog.value || !c) return;
  acpDialog.value = {
    ...acpDialog.value,
    display: c.display,
    bin: c.bin,
    argsText: (c.args || []).join(" "),
    login_command: c.login_command || "",
    login_hint: c.login_hint || "",
  };
}

async function browseAcpBin() {
  try {
    const p = await invoke("pick_cli_file");
    if (p && acpDialog.value) acpDialog.value.bin = p;
  } catch (e) {
    showError(e);
  }
}

async function saveAcp() {
  const f = acpDialog.value;
  if (!f || acpSaving.value) return;
  acpSaving.value = true;
  try {
    const saved = await invoke("acp_custom_save", {
      agent: {
        id: f.id.trim(),
        display: f.display.trim(),
        bin: f.bin.trim(),
        args: f.argsText.trim().split(/\s+/).filter(Boolean),
        login_command: f.login_command.trim() || null,
        login_hint: f.login_hint.trim() || null,
      },
    });
    acpDialog.value = null;
    await loadCatalog();
    invalidateCached(cacheKey.listAgents);
    await refresh({ silent: true, force: true });
    showSnackbar(`已保存自定义 ACP：${saved.display}`);
  } catch (e) {
    showError(e);
  } finally {
    acpSaving.value = false;
  }
}

async function deleteAcp() {
  const f = acpDialog.value;
  if (!f?.editing || acpSaving.value) return;
  acpSaving.value = true;
  try {
    await invoke("acp_custom_delete", { id: f.id });
    acpDialog.value = null;
    await loadCatalog();
    invalidateCached(cacheKey.listAgents);
    await refresh({ silent: true, force: true });
    showSnackbar(`已移除自定义 ACP：${f.display}`);
  } catch (e) {
    showError(e);
  } finally {
    acpSaving.value = false;
  }
}

onMounted(() => {
  loadCatalog();
  refresh();
});

onUnmounted(() => {
  disposed = true;
});
</script>

<template>
  <m3e-content-pane class="page agents-page fixed-layout">
    <div class="agents-body">
      <PageHeader title="Agent" />

      <PageFab v-if="activePage !== 'usage'">
        <m3e-fab
          variant="secondary-container"
          size="small"
          :disabled="refreshing || loading"
          :aria-label="refreshing || loading ? '刷新中' : '刷新'"
          :title="refreshing || loading ? '刷新中' : activePage === 'security' ? '刷新安全策略' : '刷新 Agent 状态'"
          @click="refreshActive"
        >
          <span
            class="material-symbols-rounded"
            :class="{ spin: refreshing || loading }"
            aria-hidden="true"
          >{{ refreshing || loading ? "progress_activity" : "refresh" }}</span>
        </m3e-fab>
      </PageFab>

      <div class="split agents-split">
        <!-- 左侧：三个分类导航（沿用设置页 / 知识库页的 segmented list） -->
        <div class="list agents-nav">
          <m3e-selection-list
            variant="segmented"
            hide-selection-indicator
            class="agents-nav-list"
            aria-label="Agent 分类"
            @change="activePage = $event.target.value || activePage"
          >
            <m3e-list-option
              v-for="page in AGENT_PAGES"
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

        <!-- 右侧：当前分类内容 -->
        <div class="detail-col">
          <m3e-card class="detail">
            <div v-if="activePage === 'agents'" class="detail-fixed">
              <div class="row action-row">
                <m3e-button
                  v-if="items.length"
                  variant="tonal"
                  size="small"
                  :disabled="anyBusy"
                  :title="anyRunning ? '自检中' : '全部自检'"
                  @click="runAll"
                >
                  <span
                    class="material-symbols-rounded"
                    slot="icon"
                    :class="{ spin: anyRunning }"
                    aria-hidden="true"
                  >{{ anyRunning ? "progress_activity" : "health_and_safety" }}</span>
                  {{ anyRunning ? "自检中" : "全部自检" }}
                </m3e-button>
                <m3e-button variant="tonal" size="small" @click="guideOpen = true">
                  <span class="material-symbols-rounded" slot="icon" aria-hidden="true">rocket_launch</span>
                  配置向导
                </m3e-button>
                <m3e-button variant="filled" size="small" @click="openAcpDialog()">
                  <span class="material-symbols-rounded" slot="icon" aria-hidden="true">add</span>
                  添加 ACP
                </m3e-button>
              </div>
            </div>

            <div ref="detailPanelRef" class="detail-panel agents-panel">
              <!-- 用量 -->
              <div v-if="activePage === 'usage'" class="agents-pane">
                <UsageSummary />
              </div>

              <!-- Agent 列表 -->
              <div v-if="activePage === 'agents'" class="agents-pane">
                <PageSkeleton v-if="loading && !items.length" variant="agents" />

                <EmptyState
                  v-else-if="!loading && !items.length"
                  icon="smart_toy"
                  title="未检测到 Agent"
                >
                  <m3e-button variant="tonal" size="small" @click="guideOpen = true">打开配置向导</m3e-button>
                  <m3e-button variant="text" size="small" @click="openAcpDialog()">添加 ACP</m3e-button>
                </EmptyState>

                <div v-else class="agents-stack">
                  <m3e-list
                    v-if="items.length && !readyCount"
                    variant="segmented"
                    class="seg-list"
                    aria-label="首次配置"
                  >
                    <m3e-list-item>
                      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">rocket_launch</span>
                      <span class="agent-title">三步完成首次配置</span>
                      <m3e-button slot="trailing" variant="filled" size="small" @click="guideOpen = true">
                        开始配置
                      </m3e-button>
                      <span slot="supporting-text" class="agent-sub">
                        检测或指定 CLI → 登录 / 配置密钥 → 通过安全自检
                      </span>
                    </m3e-list-item>
                  </m3e-list>

                  <template v-for="g in groups" :key="g.key">
                    <div class="group-head">
                      <span class="group-title">{{ g.title }}</span>
                      <span class="grow"></span>
                      <span class="tiny">{{ g.items.length }}</span>
                    </div>
                    <m3e-list variant="segmented" class="seg-list" :aria-label="g.title">
                      <m3e-list-item
                        v-for="s in g.items"
                        :key="s.id"
                        class="agent-item"
                        :class="{ open: openId === s.id }"
                        @click="toggle(s.id)"
                      >
                        <AgentLogo slot="leading" :agent="s.id" :size="24" />
                        <span class="agent-title">{{ s.display }}</span>
                        <span slot="trailing" class="agent-trailing" @click.stop>
                          <StatusChip :tone="primaryState(s, running[s.id]).tone">
                            <m3e-loading-indicator
                              v-if="running[s.id]"
                              class="chip-loader"
                              variant="contained"
                              aria-hidden="true"
                            ></m3e-loading-indicator>
                            {{ primaryState(s, running[s.id]).text }}
                          </StatusChip>
                          <m3e-button
                            variant="filled"
                            size="extra-small"
                            :disabled="running[s.id] || !s.exists"
                            :title="s.exists ? '运行三项安全探测' : '未安装 CLI，无法自检'"
                            @click.stop="runOne(s)"
                          >
                            <span
                              class="material-symbols-rounded"
                              slot="icon"
                              :class="{ spin: running[s.id] }"
                              aria-hidden="true"
                            >{{ running[s.id] ? "progress_activity" : "fact_check" }}</span>
                            {{ running[s.id] ? "自检中" : "自检" }}
                          </m3e-button>
                          <m3e-icon-button
                            variant="standard"
                            size="small"
                            :aria-label="openId === s.id ? '收起详情' : '展开详情'"
                            :title="openId === s.id ? '收起详情' : '展开详情'"
                            @click.stop="toggle(s.id)"
                          >
                            <span class="material-symbols-rounded" aria-hidden="true">{{
                              openId === s.id ? "expand_less" : "expand_more"
                            }}</span>
                          </m3e-icon-button>
                        </span>

                        <div slot="supporting-text" class="agent-support">
                          <div class="agent-chips">
                            <StatusChip
                              v-if="s.model"
                              class="model-pill"
                              tone="neutral"
                              :title="s.model_note || s.model"
                            >
                              {{ s.model }}
                            </StatusChip>
                            <StatusChip v-else tone="neutral" :title="s.model_note || '尚未探测模型'">
                              模型未探测
                            </StatusChip>
                            <StatusChip v-if="s.exists" tone="neutral" :title="`版本：${versionText(s)}`">
                              {{ versionText(s) }}
                            </StatusChip>
                            <StatusChip v-if="s.exists" tone="neutral" :title="s.bin">
                              {{ sourceText(s) }}
                            </StatusChip>
                            <StatusChip
                              v-if="s.managed === false"
                              tone="neutral"
                              title="仅使用 ACP 协议与 CoLoop 侧板块沙箱"
                            >
                              通用 ACP
                            </StatusChip>
                          </div>
                          <span class="tiny mono agent-path" :title="s.bin">{{ s.bin }}</span>

                          <div v-if="warnText(s)" class="agent-warn">
                            <span class="material-symbols-rounded" aria-hidden="true">warning</span>
                            <span>{{ warnText(s) }}</span>
                          </div>

                          <div
                            v-if="openId === s.id || running[s.id]"
                            class="agent-detail"
                            @click.stop
                          >
                            <p v-if="running[s.id]" class="probing">
                              <m3e-loading-indicator
                                class="probe-loader"
                                variant="contained"
                                aria-hidden="true"
                              ></m3e-loading-indicator>
                              正在自检…（首次约 1–2 分钟）
                            </p>

                            <!-- CLI 状态：分段列表条目，与其他详情页保持一致 -->
                            <m3e-list variant="segmented" class="agent-detail-list" aria-label="CLI 状态">
                              <m3e-list-item>
                                <span slot="leading" class="material-symbols-rounded" aria-hidden="true">terminal</span>
                                CLI 状态
                                <div slot="supporting-text" class="agent-actions">
                                  <m3e-button
                                    variant="outlined"
                                    size="extra-small"
                                    :disabled="!!rowBusy[s.id]"
                                    @click="refreshOne(s)"
                                  >
                                    <span
                                      class="material-symbols-rounded"
                                      slot="icon"
                                      :class="{ spin: rowBusy[s.id] }"
                                      aria-hidden="true"
                                    >refresh</span>
                                    刷新
                                  </m3e-button>
                                  <m3e-button variant="text" size="extra-small" @click="openConfig(s)">
                                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">folder_open</span>
                                    指定 CLI
                                  </m3e-button>
                                  <m3e-button
                                    v-if="customIds.has(s.id)"
                                    variant="text"
                                    size="extra-small"
                                    @click="openAcpDialog(acpCatalog.find((c) => c.source === 'custom' && c.id === s.id))"
                                  >
                                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">edit</span>
                                    编辑
                                  </m3e-button>
                                  <m3e-button
                                    variant="text"
                                    size="extra-small"
                                    :disabled="!!restartBusy[s.id]"
                                    title="结束残留或冲突的后台进程"
                                    @click="restartProcesses(s)"
                                  >
                                    <span
                                      class="material-symbols-rounded"
                                      slot="icon"
                                      :class="{ spin: restartBusy[s.id] }"
                                      aria-hidden="true"
                                    >{{ restartBusy[s.id] ? "progress_activity" : "restart_alt" }}</span>
                                    {{ restartBusy[s.id] ? "重启中…" : "重启相关进程" }}
                                  </m3e-button>
                                  <m3e-button variant="text" size="extra-small" @click="askReset(s)">
                                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">restart_alt</span>
                                    重置 CLI
                                  </m3e-button>
                                </div>
                              </m3e-list-item>

                              <m3e-list-item>
                                版本
                                <span slot="supporting-text" class="agent-val">
                                  <span v-if="s.version">{{ s.version }}</span>
                                  <span v-else-if="s.exists" class="muted">{{ s.version_error || "未知" }}</span>
                                  <span v-else class="muted">未安装</span>
                                </span>
                              </m3e-list-item>

                              <m3e-list-item>
                                登录 / 环境
                                <span slot="supporting-text" class="agent-val">
                                  <StatusChip :tone="AUTH_TONE[s.auth_state] || 'neutral'">
                                    {{ AUTH_LABEL[s.auth_state] || s.auth_state }}
                                  </StatusChip>
                                  <span class="cli-note">{{ s.auth_detail }}</span>
                                  <m3e-button
                                    v-if="s.login_command && s.auth_state !== 'ok'"
                                    variant="text"
                                    size="extra-small"
                                    @click="copyWithToast(s.login_command, '已复制登录命令')"
                                  >
                                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">content_copy</span>
                                    复制登录命令
                                  </m3e-button>
                                </span>
                              </m3e-list-item>

                              <m3e-list-item>
                                最近自检
                                <span slot="supporting-text" class="agent-val">
                                  <StatusChip :tone="CHECK_TONE[s.check_state] || 'neutral'">
                                    {{ CHECK_LABEL[s.check_state] || s.check_state }}
                                  </StatusChip>
                                  <span v-if="s.checked_at" class="cli-note">{{ fmt(s.checked_at) }}</span>
                                  <span v-else class="cli-note">尚未自检</span>
                                </span>
                              </m3e-list-item>

                              <m3e-list-item>
                                登录指引
                                <span slot="supporting-text" class="agent-val">
                                  <span v-if="s.login_command" class="mono login-cmd">{{ s.login_command }}</span>
                                  <span v-if="s.login_hint" class="cli-note">{{ s.login_hint }}</span>
                                  <span v-if="!s.login_command && !s.login_hint" class="cli-note">无需额外操作</span>
                                </span>
                              </m3e-list-item>

                              <m3e-list-item v-if="s.exists">
                                模型
                                <span slot="supporting-text" class="agent-val">
                                  <span v-if="s.model">{{ s.model }}</span>
                                  <span v-else class="muted">尚未探测</span>
                                  <span v-if="s.model_note" class="cli-note">{{ s.model_note }}</span>
                                  <m3e-button
                                    variant="text"
                                    size="extra-small"
                                    :disabled="!!rowBusy[s.id]"
                                    @click="probeModel(s)"
                                  >
                                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">travel_explore</span>
                                    探测模型
                                  </m3e-button>
                                </span>
                              </m3e-list-item>

                              <m3e-list-item v-if="restartReport[s.id]">
                                相关进程
                                <span slot="supporting-text" class="agent-val">
                                  <span>{{ restartReport[s.id].note }}</span>
                                  <span v-if="restartReport[s.id].matched?.length" class="cli-note">
                                    {{ restartReport[s.id].matched.join("、") }}
                                  </span>
                                </span>
                              </m3e-list-item>
                            </m3e-list>

                            <!-- 诊断与建议 -->
                            <m3e-list
                              v-if="s.problem !== 'ok'"
                              variant="segmented"
                              class="agent-detail-list"
                              aria-label="诊断与建议"
                            >
                              <m3e-list-item>
                                <span slot="leading" class="material-symbols-rounded" aria-hidden="true">{{
                                  s.problem === "unchecked"
                                    ? "info"
                                    : s.problem === "not_installed"
                                      ? "download"
                                      : "error"
                                }}</span>
                                {{ s.problem_title }}
                                <div slot="supporting-text" class="agent-block">
                                  <div class="diag-desc">{{ s.problem_detail }}</div>
                                  <div v-if="s.suggestion" class="diag-sug">{{ s.suggestion }}</div>
                                  <div class="agent-actions">
                                    <m3e-button
                                      v-if="s.exists"
                                      variant="filled"
                                      size="extra-small"
                                      :disabled="running[s.id] || anyRunning"
                                      @click="runOne(s, true)"
                                    >
                                      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{
                                        running[s.id] ? "progress_activity" : "fact_check"
                                      }}</span>
                                      {{ running[s.id] ? "自检中" : s.check_state === "unchecked" ? "开始自检" : "重新自检" }}
                                    </m3e-button>
                                    <m3e-button
                                      v-if="s.login_command && s.auth_state !== 'ok'"
                                      variant="tonal"
                                      size="extra-small"
                                      @click="copyWithToast(s.login_command, '已复制登录命令')"
                                    >
                                      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">content_copy</span>
                                      复制登录命令
                                    </m3e-button>
                                    <m3e-button variant="text" size="extra-small" @click="openConfig(s)">
                                      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">folder_open</span>
                                      {{ s.exists ? "更换 CLI" : "指定 CLI" }}
                                    </m3e-button>
                                    <m3e-button
                                      v-if="s.check_state !== 'unchecked' || s.custom_bin"
                                      variant="text"
                                      size="extra-small"
                                      @click="askReset(s)"
                                    >
                                      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">restart_alt</span>
                                      重置 CLI
                                    </m3e-button>
                                  </div>
                                </div>
                              </m3e-list-item>
                            </m3e-list>

                            <!-- 三项探测明细 -->
                            <m3e-list v-if="s.check" variant="segmented" class="agent-detail-list" aria-label="三项探测明细">
                              <m3e-list-item>
                                <span slot="leading" class="material-symbols-rounded" aria-hidden="true">fact_check</span>
                                三项探测明细
                                <span slot="trailing" class="tiny">{{ fmt(s.checked_at) }}</span>
                                <div slot="supporting-text" class="agent-block">
                                  <div v-for="p in s.check.probes" :key="p.name" class="probe-row">
                                    <span
                                      class="material-symbols-rounded probe-ic"
                                      :class="p.passed ? 'ok' : 'bad'"
                                      aria-hidden="true"
                                    >{{ p.passed ? "check_circle" : "cancel" }}</span>
                                    <div class="probe-text">
                                      <div class="pname">
                                        {{ p.name }}
                                        <StatusChip :tone="p.passed ? 'ok' : 'bad'">{{ p.passed ? "通过" : "未通过" }}</StatusChip>
                                      </div>
                                      <div class="pdetail">{{ p.detail }}</div>
                                    </div>
                                  </div>
                                  <p v-if="s.expired" class="tiny expired-note">已过期（超过 7 天），请重新自检</p>
                                </div>
                              </m3e-list-item>
                            </m3e-list>
                            <p
                              v-else-if="!running[s.id] && s.problem !== 'unchecked' && s.problem !== 'ok'"
                              class="quiet small"
                            >
                              暂无自检记录
                            </p>
                          </div>
                        </div>
                      </m3e-list-item>
                    </m3e-list>
                  </template>

                  <div v-if="uninstalledCount" class="group-more">
                    <m3e-button variant="text" size="small" @click="showUninstalled = !showUninstalled">
                      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{
                        showUninstalled ? "expand_less" : "expand_more"
                      }}</span>
                      {{ showUninstalled ? `收起未安装（${uninstalledCount}）` : `显示未安装（${uninstalledCount}）` }}
                    </m3e-button>
                  </div>
                </div>
              </div>

              <!-- 安全策略 -->
              <div v-if="activePage === 'security'" class="agents-pane">
                <SecurityView ref="securityRef" embedded />
              </div>
            </div>
          </m3e-card>
        </div>
      </div>

      <!-- 添加 / 编辑自定义 ACP -->
      <AppDialog
        :open="!!acpDialog"
        dismissible
        max-width="620px"
        @close="acpDialog = null"
      >
        <template #header>
          <div class="dlg-title">{{ acpDialog?.editing ? "编辑自定义 ACP" : "添加自定义 ACP" }}</div>
          <div class="dlg-sub">登记本机已安装的 ACP CLI；CoLoop 不代为下载或安装</div>
        </template>
        <div v-if="acpDialog" class="cfg-body">
          <p class="cfg-note">
            通用 ACP 使用协议级权限门禁与板块沙箱，不提供平台级防篡改；保存后需通过三项安全自检才能派发任务。
          </p>
          <label class="cfg-label">从内置目录填入启动参数（可选）</label>
          <div class="preset-list">
            <m3e-button
              v-for="c in acpCatalog.filter((x) => x.source === 'builtin')"
              :key="c.id"
              variant="tonal"
              size="extra-small"
              @click="applyPreset(c)"
            >
              {{ c.display }}
            </m3e-button>
          </div>

          <label class="cfg-label" for="acp-id">ID（小写字母 / 数字 / 连字符）</label>
          <m3e-text-field
            id="acp-id"
            label="ID"
            hide-label
            variant="filled"
            autocomplete="off"
            spellcheck="false"
            :disabled="acpDialog.editing"
            :value="acpDialog.id"
            placeholder="my-acp"
            @input="acpDialog.id = $event.target.value.toLowerCase()"
          ></m3e-text-field>

          <label class="cfg-label" for="acp-display">显示名称</label>
          <m3e-text-field
            id="acp-display"
            label="显示名称"
            hide-label
            variant="filled"
            autocomplete="off"
            :value="acpDialog.display"
            placeholder="My ACP"
            @input="acpDialog.display = $event.target.value"
          ></m3e-text-field>

          <label class="cfg-label" for="acp-bin">可执行文件路径</label>
          <div class="cfg-row">
            <m3e-text-field
              id="acp-bin"
              class="grow"
              label="可执行文件路径"
              hide-label
              variant="filled"
              autocomplete="off"
              spellcheck="false"
              :value="acpDialog.bin"
              placeholder="C:/path/to/agent-acp.exe"
              @input="acpDialog.bin = $event.target.value"
            ></m3e-text-field>
            <m3e-button variant="tonal" size="small" @click="browseAcpBin">
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">folder_open</span>
              浏览
            </m3e-button>
          </div>

          <label class="cfg-label" for="acp-args">启动参数（空格分隔）</label>
          <m3e-text-field
            id="acp-args"
            label="启动参数"
            hide-label
            variant="filled"
            autocomplete="off"
            spellcheck="false"
            :value="acpDialog.argsText"
            placeholder="acp"
            @input="acpDialog.argsText = $event.target.value"
          ></m3e-text-field>

          <label class="cfg-label" for="acp-login">登录命令（可选）</label>
          <m3e-text-field
            id="acp-login"
            label="登录命令"
            hide-label
            variant="filled"
            autocomplete="off"
            spellcheck="false"
            :value="acpDialog.login_command"
            placeholder="agent login"
            @input="acpDialog.login_command = $event.target.value"
          ></m3e-text-field>

          <label class="cfg-label" for="acp-hint">登录提示（可选）</label>
          <m3e-text-field
            id="acp-hint"
            label="登录提示"
            hide-label
            variant="filled"
            autocomplete="off"
            :value="acpDialog.login_hint"
            placeholder="在终端完成登录后重试"
            @input="acpDialog.login_hint = $event.target.value"
          ></m3e-text-field>
        </div>
        <template #actions>
          <m3e-button v-if="acpDialog?.editing" variant="text" :disabled="acpSaving" @click="deleteAcp">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">delete</span>
            删除
          </m3e-button>
          <span class="grow"></span>
          <m3e-button variant="text" :disabled="acpSaving" @click="acpDialog = null">取消</m3e-button>
          <m3e-button variant="filled" :disabled="acpSaving" @click="saveAcp">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">save</span>
            {{ acpSaving ? "保存中…" : "保存" }}
          </m3e-button>
        </template>
      </AppDialog>

      <!-- 指定 CLI 对话框 -->
      <AppDialog
        :open="!!configTarget"
        dismissible
        max-width="560px"
        @close="configTarget = null"
      >
        <template #header>
          <div class="dlg-title">指定 CLI</div>
          <div class="dlg-sub">{{ configTarget?.display }}</div>
        </template>
        <div v-if="configTarget" class="cfg-body">
          <p class="cfg-note">
            默认路径不可用时可在此指定其他可执行文件；保存后需重新自检。
          </p>
          <label class="cfg-label" for="cli-bin">可执行文件</label>
          <div class="cfg-row">
            <m3e-text-field
              id="cli-bin"
              class="grow"
              label="可执行文件路径"
              hide-label
              variant="filled"
              autocomplete="off"
              spellcheck="false"
              :value="cfgBin"
              :placeholder="configTarget.default_bin"
              @input="cfgBin = $event.target.value"
            ></m3e-text-field>
            <m3e-button variant="tonal" size="small" @click="browseCli">
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">folder_open</span>
              浏览
            </m3e-button>
          </div>
          <p class="cfg-hint">留空并保存可恢复自动检测（默认：<span class="mono">{{ configTarget.default_bin }}</span>）</p>

          <label class="cfg-label" for="cli-args">启动参数（空格分隔）</label>
          <m3e-text-field
            id="cli-args"
            label="启动参数"
            hide-label
            variant="filled"
            autocomplete="off"
            spellcheck="false"
            :value="cfgArgs"
            :placeholder="configTarget.default_args.join(' ') || '无需参数'"
            @input="cfgArgs = $event.target.value"
          ></m3e-text-field>
          <p class="cfg-hint">
            当前来源：{{ SOURCE_LABEL[configTarget.source] || configTarget.source }} · 生效参数：
            <span class="mono">{{ configTarget.args.join(" ") || "（无）" }}</span>
          </p>
        </div>
        <template #actions>
          <m3e-button variant="text" :disabled="cfgSaving" @click="saveConfig(true)">恢复自动检测</m3e-button>
          <span class="grow"></span>
          <m3e-button variant="text" :disabled="cfgSaving" @click="configTarget = null">取消</m3e-button>
          <m3e-button variant="filled" :disabled="cfgSaving" @click="saveConfig(false)">
            {{ cfgSaving ? "保存中…" : "保存" }}
          </m3e-button>
        </template>
      </AppDialog>

      <!-- 重置 CLI 确认 -->
      <AppDialog
        :open="!!resetTarget"
        dismissible
        max-width="520px"
        @close="resetTarget = null"
      >
        <template #header>
          <div class="dlg-title">重置 CLI</div>
          <div class="dlg-sub">{{ resetTarget?.display }}</div>
        </template>
        <div v-if="resetTarget" class="reset-body">
          <p class="cfg-note">将重置以下内容：</p>
          <ul class="reset-list">
            <li class="reset-logout">
              {{ LOGOUT_NOTE[resetTarget.id] || "登录由该 ACP CLI 自身管理，CoLoop 不代为退出，仅清除 CoLoop 侧状态" }}
            </li>
            <li>安全自检记录（重置后需重新自检才能派发）</li>
            <li>模型探测缓存</li>
            <li>临时自检工作区</li>
            <li>界面里自定义的 CLI 路径与参数{{ resetTarget.id === "workbuddy" ? "、应用写入的受管设置" : "" }}</li>
          </ul>
          <p class="cfg-note">
            <b>不会</b>删除项目文件、任务、知识或对话历史。{{
              resetTarget.id === "workbuddy"
                ? "WorkBuddy 登录由客户端管理，如需退出请在 WorkBuddy 客户端操作。"
                : "再次使用该 Agent 前需要重新登录并自检。"
            }}
          </p>
        </div>
        <template #actions>
          <m3e-button variant="text" :disabled="resetting" @click="resetTarget = null">取消</m3e-button>
          <m3e-button variant="filled" :disabled="resetting" @click="doReset">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">logout</span>
            {{
              resetting
                ? "重置中…"
                : resetTarget?.id === "workbuddy" || resetTarget?.managed === false
                  ? "确认重置"
                  : "退出登录并重置"
            }}
          </m3e-button>
        </template>
      </AppDialog>

      <SetupGuideDialog
        :open="guideOpen"
        @close="guideOpen = false"
        @changed="refresh({ silent: true })"
      />
    </div>
  </m3e-content-pane>
</template>

<style scoped>
/* 固定布局：页头固定、左导航 + 右详情（与设置页 / 知识库页一致） */
.agents-page.fixed-layout {
  height: 100%;
  min-height: 0;
  padding-bottom: 0;
}

.agents-page.fixed-layout > .agents-body {
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

.agents-page.fixed-layout > .agents-body > * {
  flex: none;
}

.agents-page.fixed-layout > .agents-body > .split {
  flex: 1 1 0;
  min-height: 0;
  grid-template-rows: minmax(0, 1fr);
  align-items: stretch;
  overflow: hidden;
}

.agents-page.fixed-layout .agents-nav {
  min-width: 0;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  padding-right: 2px;
  padding-bottom: 1rem;
  margin-bottom: 1rem;
}

/* 左侧分类导航沿用设置页 / 任务列表的 segmented list 令牌 */
.agents-nav-list {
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

.agents-page.fixed-layout .detail-col {
  min-width: 0;
  min-height: 0;
  height: auto;
  max-height: none;
  margin-bottom: 1rem;
  overflow: hidden;
  display: flex;
  flex-direction: column;
}

/* 右侧详情：固定头部 + 独立滚动正文，与设置页一致 */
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

.detail-panel {
  display: flex;
  flex-direction: column;
  align-self: stretch;
  gap: 14px;
  padding: 16px 20px 96px;
}

.agents-panel {
  flex: 1 1 0;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  overflow-wrap: anywhere;
  scroll-padding-bottom: 64px;
  -webkit-user-select: text;
  user-select: text;
  --m3e-list-item-image-width: 24px;
  --m3e-list-item-image-height: 24px;
}

.agents-pane {
  --empty-surface: var(--surface-container-low);
  flex: none;
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-width: 0;
  width: 100%;
}

.agents-pane:has(> .empty) {
  flex: 1 1 auto;
}

.agents-stack {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}

/* 各分类列表与设置页详情区一致：segmented list + list-item 变体 */
.seg-list {
  flex: none;
  overflow: visible;
  --m3e-segmented-list-item-container-color: var(--surface-container-low);
  --m3e-list-item-font-size: 14px;
  --m3e-list-item-line-height: 20px;
  --m3e-list-item-font-weight: 400;
}

.group-head {
  display: flex;
  align-items: center;
  gap: 8px;
  margin: 2px 2px -4px;
}

.group-title {
  font-size: 14px;
  line-height: 20px;
  font-weight: 600;
}

.group-more {
  display: flex;
  justify-content: center;
}

.agent-item {
  cursor: pointer;
}

.agent-title {
  min-width: 0;
  overflow-wrap: anywhere;
}

.agent-trailing {
  display: inline-flex;
  align-items: center;
  justify-content: flex-end;
  flex-wrap: wrap;
  gap: 4px 6px;
}

.agent-support {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
  margin-top: 4px;
}

.agent-chips {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  min-width: 0;
}

.agent-sub {
  font-size: 12px;
  line-height: 18px;
  color: var(--on-surface-variant);
}

.model-pill {
  max-width: 300px;
  overflow: hidden;
  text-overflow: ellipsis;
}

.agent-path {
  display: block;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  max-width: 100%;
  color: var(--on-surface-variant);
}

.agent-warn {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  padding: 8px 10px;
  border-radius: var(--r-md);
  background: var(--warn-container);
  color: var(--on-warn-container);
  font-size: 12px;
  line-height: 18px;
}

.agent-warn .material-symbols-rounded {
  font-size: 18px;
  flex: none;
  margin-top: 1px;
}

.agent-detail {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-top: 6px;
  padding-top: 10px;
  border-top: 1px solid var(--outline-variant);
  cursor: default;
}

.agent-detail-list {
  flex: none;
  overflow: visible;
  --m3e-segmented-list-item-container-color: var(--surface-container);
}

.agent-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 6px;
  min-width: 0;
}

.agent-val {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
  min-width: 0;
  font-size: 14px;
  line-height: 20px;
  color: var(--on-surface);
  word-break: break-word;
  user-select: text;
}

.agent-block {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}

.cli-note {
  color: var(--on-surface-variant);
  font-size: 12px;
  line-height: 18px;
}

.login-cmd {
  padding: 2px 8px;
  border-radius: var(--r-sm);
  background: var(--surface-container-high);
  font-size: 12px;
  user-select: text;
}

.diag-desc {
  margin-top: 2px;
  font-size: 12.5px;
  line-height: 18px;
  overflow-wrap: anywhere;
}

.diag-sug {
  margin-top: 3px;
  font-size: 12.5px;
  line-height: 18px;
  font-weight: 500;
  opacity: 0.92;
  overflow-wrap: anywhere;
}

.probe-row {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  min-width: 0;
  padding: 8px 0;
  border-bottom: 1px solid var(--outline-variant);
}

.probe-row:last-of-type {
  border-bottom: none;
}

.probe-row .probe-ic {
  margin-top: 1px;
}

/* 非运行状态指示灯改为图标：通过 = check_circle（成功色），未通过 = cancel（错误色） */
.probe-ic {
  flex: none;
  margin-top: 1px;
  font-size: 18px;
  line-height: 20px;
}

.probe-ic.ok {
  color: var(--ok);
}

.probe-ic.bad {
  color: var(--error);
}

.probe-text {
  flex: 1;
  min-width: 0;
}

.pname {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 14px;
  line-height: 20px;
  font-weight: 600;
}

.pdetail {
  margin-top: 3px;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
  word-break: break-word;
  user-select: text;
}

.probing {
  display: flex;
  align-items: center;
  gap: 8px;
  margin: 0;
  padding: 6px 4px;
  font-size: 14px;
  line-height: 20px;
  color: var(--on-surface-variant);
}

.expired-note {
  color: var(--on-warn-container);
  font-weight: 600;
}

/* 运行中指示器：按行内尺寸显示，不撑破状态胶囊 / 提示行 */
.chip-loader {
  --m3e-loading-indicator-container-size: 14px;
  --m3e-loading-indicator-active-indicator-size: 11.1px;
  width: 14px;
  height: 14px;
  flex: none;
  margin-right: 3px;
}

.probe-loader {
  --m3e-loading-indicator-container-size: 16px;
  --m3e-loading-indicator-active-indicator-size: 12.7px;
  width: 16px;
  height: 16px;
  flex: none;
}

.quiet.small {
  font-size: 13px;
}

.spin {
  animation: agent-spin 0.9s linear infinite;
}

@keyframes agent-spin {
  to {
    transform: rotate(360deg);
  }
}

.cfg-body,
.reset-body {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.reset-logout {
  font-weight: 600;
  color: var(--on-surface);
}

.cfg-note {
  margin: 0;
  font-size: 13px;
  line-height: 20px;
  color: var(--on-surface-variant);
}

.cfg-label {
  margin-top: 4px;
  font-size: 12px;
  line-height: 16px;
  font-weight: 600;
  color: var(--on-surface-variant);
}

.cfg-row {
  display: flex;
  align-items: center;
  gap: 8px;
}

.cfg-row .grow {
  min-width: 0;
}

.cfg-hint {
  margin: 0;
  font-size: 12px;
  line-height: 18px;
  color: var(--on-surface-variant);
  word-break: break-all;
}

.dlg-title {
  font-size: 24px;
  line-height: 32px;
  font-weight: 600;
}

.dlg-sub {
  margin-top: 2px;
  font-size: 13px;
  line-height: 18px;
  color: var(--on-surface-variant);
}

.reset-list {
  margin: 0;
  padding-left: 20px;
  font-size: 13px;
  line-height: 22px;
  color: var(--on-surface);
}

.preset-list {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  max-height: 116px;
  overflow-y: auto;
  margin: 2px 0 10px;
}

@media (min-width: 1500px) {
  .agents-page.fixed-layout {
    max-width: var(--page-max-wide);
  }
}

@container stage (max-width: 680px) {
  .agents-page.fixed-layout {
    height: auto;
    padding-bottom: 64px;
  }

  .agents-page.fixed-layout > .agents-body {
    height: auto;
    display: block;
    overflow: visible;
  }

  .agents-page.fixed-layout > .agents-body > .split {
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: none;
    overflow: visible;
  }

  .agents-page.fixed-layout .agents-nav,
  .agents-page.fixed-layout .detail-col {
    height: auto;
    max-height: none;
    overflow: visible;
    padding-bottom: 0;
    margin-bottom: 0;
  }

  .detail {
    flex: none;
    height: auto;
    margin-bottom: 1rem;
  }

  .agents-panel {
    overflow: visible;
  }
}

@media (prefers-reduced-motion: reduce) {
  .spin {
    animation: none;
  }
}
</style>