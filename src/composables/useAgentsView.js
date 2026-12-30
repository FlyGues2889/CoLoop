import { ref, computed, watch, nextTick, onMounted, onUnmounted, inject } from "vue";
import { invoke } from "../lib/tauri.js";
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

export function useAgentsView() {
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
      else showWarning(m?.note ? `${s.display} 模型探测失败：${m.note}` : `${s.display} 模型探测失败`);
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

  return {
    proj,
    AGENT_PAGES,
    activePage,
    detailPanelRef,
    items,
    running,
    rowBusy,
    restartBusy,
    restartReport,
    openId,
    loading,
    refreshing,
    guideOpen,
    securityRef,
    configTarget,
    cfgBin,
    cfgArgs,
    cfgSaving,
    resetTarget,
    resetting,
    acpCatalog,
    showUninstalled,
    acpDialog,
    acpSaving,
    LOGOUT_NOTE,
    fmt,
    readyCount,
    anyRunning,
    anyBusy,
    customIds,
    uninstalledCount,
    groups,
    refresh,
    refreshActive,
    refreshOne,
    runOne,
    runAll,
    probeModel,
    warnText,
    restartProcesses,
    openConfig,
    browseCli,
    saveConfig,
    askReset,
    doReset,
    toggle,
    openAcpDialog,
    applyPreset,
    browseAcpBin,
    saveAcp,
    deleteAcp,
    AUTH_LABEL,
    AUTH_TONE,
    CHECK_LABEL,
    CHECK_TONE,
    SOURCE_LABEL,
    copyWithToast,
    primaryState,
    sourceText,
    versionText,
  };
}
