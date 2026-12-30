import { ref, computed, watch, inject } from "vue";
import { invoke } from "../lib/tauri.js";
import { showError, showSnackbar, showWarning } from "./useSnackbar.js";
import {
  CACHE_TTL,
  cacheKey,
  peekCached,
  writeCached,
  invalidateCached,
  fetchCliStatus,
} from "./useInvokeCache.js";
import {
  AUTH_LABEL,
  AUTH_TONE,
  copyWithToast,
  primaryState,
  resetOutcome,
  sourceText,
  versionText,
} from "./useCli.js";

export function useSetupGuide(props, emit) {
  const proj = inject("project", null);

  const step = ref(1);
  const items = ref([]);
  const loading = ref(false);
  const running = ref({});
  const refreshing = ref(false);
  const checkingAll = ref(false);

  /* 内联指定 CLI */
  const editingId = ref("");
  const editBin = ref("");
  const editArgs = ref("");
  const editSaving = ref(false);

  /* 内联安装 CLI（白名单支持的平台） */
  const installId = ref("");
  const installDir = ref("");
  const installing = ref({});

  /* 重置确认（内联） */
  const resetId = ref("");
  const resetting = ref(false);

  const installed = computed(() => items.value.filter((x) => x.exists));
  const customAcpIds = ref([]);
  const showAll = ref(false);
  const visibleItems = computed(() =>
    showAll.value
      ? items.value
      : items.value.filter((x) => x.managed !== false || x.exists || customAcpIds.value.includes(x.id))
  );
  const hiddenCount = computed(() => items.value.length - visibleItems.value.length);
  const anyInstalling = computed(() => Object.values(installing.value).some(Boolean));

  async function loadCustomIds() {
    try {
      const list = (await invoke("acp_catalog_list")) || [];
      customAcpIds.value = list.filter((c) => c.source === "custom").map((c) => c.id);
    } catch (_) {
      customAcpIds.value = [];
    }
  }
  const readyCount = computed(
    () => items.value.filter((x) => x.exists && x.check_state === "ok" && x.auth_state !== "missing").length
  );
  const anyRunning = computed(() => Object.values(running.value).some(Boolean));

  function fmt(ts) {
    if (!ts) return "";
    const d = new Date(ts);
    if (isNaN(d)) return ts;
    return d.toLocaleString("zh-CN", { month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit" });
  }

  function preferStep() {
    if (!items.value.some((x) => x.exists)) return 1;
    if (readyCount.value > 0) return 3;
    const inst = items.value.filter((x) => x.exists);
    if (inst.length && inst.every((x) => x.auth_state === "missing")) return 2;
    return 3;
  }

  async function load({ silent = false, force = false } = {}) {
    if (!force) {
      const hit = peekCached(cacheKey.cliStatus, CACHE_TTL.cli);
      if (hit !== undefined && hit !== null) {
        items.value = hit;
        loading.value = false;
        return;
      }
    }
    if (!silent) loading.value = true;
    try {
      items.value = await fetchCliStatus({ force: true });
    } catch (e) {
      showError(e);
    } finally {
      loading.value = false;
    }
  }

  async function reloadOne(id) {
    try {
      const list = await invoke("cli_status", { agent: id });
      const next = list?.[0];
      if (next) items.value = items.value.map((x) => (x.id === id ? next : x));
      writeCached(cacheKey.cliStatus, items.value);
    } catch (e) {
      showError(e);
    }
  }

  async function refreshAll() {
    if (refreshing.value) return;
    refreshing.value = true;
    try {
      await load({ silent: true, force: true });
      showSnackbar("已刷新 CLI 状态");
    } finally {
      refreshing.value = false;
    }
  }

  async function runCheck(s) {
    if (running.value[s.id] || checkingAll.value) return;
    running.value = { ...running.value, [s.id]: true };
    try {
      const res = await invoke("run_check", { agent: s.id, root: proj?.root || null });
      await reloadOne(s.id);
      emit("changed");
      if (res.ok) showSnackbar(`${s.display} 安全自检通过`);
      else showWarning(`${s.display} 自检未通过，可查看诊断后重试`);
    } catch (e) {
      showError(`${s.display} 自检失败：${e}`);
      await reloadOne(s.id);
    } finally {
      running.value = { ...running.value, [s.id]: false };
    }
  }

  async function runAll() {
    if (checkingAll.value || anyRunning.value) return;
    const targets = installed.value.slice();
    if (!targets.length) {
      showWarning("暂无可自检的 CLI，请先完成第 1 步");
      return;
    }
    checkingAll.value = true;
    try {
      for (const s of targets) {
        running.value = { ...running.value, [s.id]: true };
        try {
          await invoke("run_check", { agent: s.id, root: proj?.root || null });
          await reloadOne(s.id);
        } catch (e) {
          showError(`${s.display} 自检失败：${e}`);
        } finally {
          running.value = { ...running.value, [s.id]: false };
        }
      }
      emit("changed");
      const ok = items.value.filter((x) => x.exists && x.check_state === "ok" && x.auth_state !== "missing").length;
      showSnackbar(`自检完成：${ok}/${targets.length} 个 Agent 可控`);
    } finally {
      checkingAll.value = false;
    }
  }

  function startEdit(s) {
    editingId.value = s.id;
    editBin.value = s.bin || "";
    editArgs.value = (s.args || []).join(" ");
    installId.value = "";
    resetId.value = "";
  }

  function cancelEdit() {
    editingId.value = "";
  }

  function startInstall(s) {
    installId.value = s.id;
    installDir.value = "";
    editingId.value = "";
    resetId.value = "";
  }

  function cancelInstall() {
    installId.value = "";
    installDir.value = "";
  }

  async function runInstall(s) {
    if (!s || installing.value[s.id]) return;
    installing.value = { ...installing.value, [s.id]: true };
    try {
      const targetDir = s.install_supports_dir ? installDir.value.trim() : "";
      const rep = await invoke("cli_install", {
        agent: s.id,
        target_dir: targetDir || null,
      });
      await reloadOne(s.id);
      invalidateCached(cacheKey.listAgents);
      emit("changed");
      if (rep?.ok) {
        installId.value = "";
        installDir.value = "";
        showSnackbar(rep.note || `已安装 ${s.display}`);
      } else {
        const detail = rep?.output ? `（${String(rep.output).split("\n")[0]}）` : "";
        showError(`${rep?.note || `安装 ${s.display} 失败`}${detail}`);
      }
    } catch (e) {
      showError(`${s.display} 安装失败：${e}`);
    } finally {
      installing.value = { ...installing.value, [s.id]: false };
    }
  }

  async function browseCli() {
    try {
      const p = await invoke("pick_cli_file");
      if (p) editBin.value = p;
    } catch (e) {
      showError(e);
    }
  }

  async function saveOverride(clear = false) {
    const id = editingId.value;
    if (!id || editSaving.value) return;
    editSaving.value = true;
    try {
      const next = await invoke("cli_override_save", {
        agent: id,
        bin: clear ? "" : editBin.value,
        args: clear ? "" : editArgs.value,
      });
      if (next) items.value = items.value.map((x) => (x.id === id ? next : x));
      writeCached(cacheKey.cliStatus, items.value);
      invalidateCached(cacheKey.listAgents);
      editingId.value = "";
      emit("changed");
      showSnackbar(clear ? "已恢复自动检测" : "CLI 配置已保存，请重新自检");
    } catch (e) {
      showError(e);
    } finally {
      editSaving.value = false;
    }
  }

  async function doReset(s) {
    if (resetting.value) return;
    resetting.value = true;
    try {
      const rep = await invoke("cli_reset", { agent: s.id, root: proj?.root || null });
      resetId.value = "";
      invalidateCached(cacheKey.listAgents);
      await reloadOne(s.id);
      emit("changed");
      const outcome = resetOutcome(s.display, rep);
      if (outcome.ok) showSnackbar(outcome.text);
      else showError(outcome.text);
    } catch (e) {
      showError(e);
    } finally {
      resetting.value = false;
    }
  }

  function finish(message) {
    try {
      localStorage.setItem("coloop.setupSeen", "1");
    } catch (_) {}
    emit("close");
    if (message) showSnackbar(message);
  }

  function close() {
    finish("");
  }

  function finishReady() {
    finish(`配置完成：${readyCount.value} 个 Agent 可派发任务`);
  }

  function goStep(n) {
    if (n === 1) step.value = 1;
    else if ((n === 2 || n === 3) && installed.value.length) step.value = n;
  }

  /* 写回 setter（避免模板直接对解构 ref 赋值） */
  const setStep = (n) => { step.value = n; };
  const setEditBin = (v) => { editBin.value = v; };
  const setEditArgs = (v) => { editArgs.value = v; };
  const setInstallDir = (v) => { installDir.value = v; };
  const setResetId = (v) => { resetId.value = v; };
  const toggleShowAll = () => { showAll.value = !showAll.value; };

  watch(
    () => props.open,
    (open) => {
      if (open) {
        editingId.value = "";
        installId.value = "";
        installDir.value = "";
        resetId.value = "";
        step.value = 1;
        loadCustomIds();
        load().then(() => {
          step.value = preferStep();
        });
      }
    }
  );

  return {
    step,
    items,
    loading,
    running,
    refreshing,
    checkingAll,
    editingId,
    editBin,
    editArgs,
    editSaving,
    installId,
    installDir,
    installing,
    anyInstalling,
    resetId,
    resetting,
    installed,
    customAcpIds,
    showAll,
    visibleItems,
    hiddenCount,
    readyCount,
    anyRunning,
    fmt,
    reloadOne,
    refreshAll,
    runCheck,
    runAll,
    startEdit,
    cancelEdit,
    startInstall,
    cancelInstall,
    runInstall,
    browseCli,
    saveOverride,
    doReset,
    close,
    finishReady,
    goStep,
    setStep,
    setEditBin,
    setEditArgs,
    setInstallDir,
    setResetId,
    toggleShowAll,
    AUTH_LABEL,
    AUTH_TONE,
    copyWithToast,
    primaryState,
    sourceText,
    versionText,
  };
}
