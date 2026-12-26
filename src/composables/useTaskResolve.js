import { ref, computed, watch, onUnmounted } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { showError, showSnackbar } from "./useSnackbar.js";
import { TASK_PREP_TIMEOUT_MS, invokeSafe } from "./useTaskActions.js";

/* 冲突解决进度：选中任务有 merge_state 时轮询，结束后自动停 */
export function useTaskResolve({ proj, work, tasks, sel, selectedId, setTasks, rescan }) {
  const resolveInfo = ref(null);
  const abortingResolve = ref({});
  let resolvePoll = null;

const selResolveConflicts = computed(() =>
  resolveInfo.value ? resolveInfo.value.conflicts || [] : sel.value?.merge_state?.conflicts || []
);
const selResolveUnresolved = computed(() =>
  resolveInfo.value ? resolveInfo.value.unresolved || [] : sel.value?.merge_state?.conflicts || []
);

function stopResolvePoll() {
  if (resolvePoll) {
    clearInterval(resolvePoll);
    resolvePoll = null;
  }
}

async function loadResolveInfo(id) {
  if (!id || !proj.root) return;
  try {
    resolveInfo.value = await invoke("task_resolve_state", { root: proj.root, id });
  } catch (_) { }
}

function startResolvePoll(id) {
  stopResolvePoll();
  resolvePoll = setInterval(async () => {
    if (selectedId.value !== id) {
      stopResolvePoll();
      return;
    }
    const cur = tasks.value.find((t) => t.id === id);
    if (!cur || !cur.merge_state) {
      stopResolvePoll();
      resolveInfo.value = null;
      return;
    }
    try {
      setTasks(await work.refreshTasks());
    } catch (_) { }
    await loadResolveInfo(id);
  }, 2000);
}

watch(
  () => `${sel.value?.id || ""}|${sel.value?.merge_state ? "1" : ""}`,
  async (sig) => {
    stopResolvePoll();
    resolveInfo.value = null;
    const [id, has] = sig.split("|");
    if (!id || has !== "1") return;
    await loadResolveInfo(id);
    if (sel.value?.id === id && sel.value?.merge_state) startResolvePoll(id);
  }
);

async function abortResolve(t) {
  if (!t || abortingResolve.value[t.id]) return;
  abortingResolve.value = { ...abortingResolve.value, [t.id]: true };
  try {
    const res = await invokeSafe("task_abort_resolve", { root: proj.root, id: t.id }, TASK_PREP_TIMEOUT_MS, "中止解决冲突超时，请重试");
    showSnackbar(res.message || "已放弃解决冲突");
    resolveInfo.value = null;
    stopResolvePoll();
    setTasks(await work.refreshTasks());
    await rescan();
  } catch (e) {
    showError(e);
  } finally {
    const next = { ...abortingResolve.value };
    delete next[t.id];
    abortingResolve.value = next;
  }
}

  onUnmounted(stopResolvePoll);

  return {
    resolveInfo,
    abortingResolve,
    selResolveConflicts,
    selResolveUnresolved,
    stopResolvePoll,
    abortResolve,
  };
}
