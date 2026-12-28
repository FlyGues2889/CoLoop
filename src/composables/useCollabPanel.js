/* 候选对比视图数据：批次索引加载、晋升主任务、整批终止；操作后合并候选并刷新任务列表。 */

import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { collabIndex, collabPromote, collabBatchCancel } from "../lib/collabRpc.js";
import { compareRoleLabel, isPrimaryTask, modeOfTask } from "../lib/collabModes.js";

export function useCollabPanel({ root, tasks, showError, showSnackbar, refreshTasks }) {
  const batches = ref([]);
  const loading = ref(false);
  /* 忙标记集合：promote:<taskId> / cancel:<batchId> */
  const acting = ref(new Set());
  let watchTimer = null;

  const rootOf = () => {
    const r = typeof root === "function" ? root() : root?.value ?? root;
    return r || "";
  };

  const hasBatches = computed(() => batches.value.length > 0);

  async function load({ quiet = false } = {}) {
    const r = rootOf();
    if (!r) {
      batches.value = [];
      return;
    }
    if (!quiet) loading.value = true;
    try {
      const res = await collabIndex(r);
      batches.value = Array.isArray(res?.batches) ? res.batches : [];
    } catch (err) {
      if (!quiet) showError(err);
    } finally {
      loading.value = false;
    }
  }

  function busyKey(kind, id) {
    return `${kind}:${id}`;
  }
  function isBusy(kind, id) {
    return acting.value.has(busyKey(kind, id));
  }

  async function promote(taskId) {
    if (!taskId || isBusy("promote", taskId)) return;
    const r = rootOf();
    acting.value.add(busyKey("promote", taskId));
    try {
      const res = await collabPromote(r, taskId);
      const fresh = Array.isArray(res?.tasks) ? res.tasks : [];
      if (fresh.length) mergeFreshTasks(fresh);
      showSnackbar("已采用该候选为主任务");
      await load();
      if (typeof refreshTasks === "function") await refreshTasks(r);
    } catch (err) {
      showError(err);
    } finally {
      acting.value.delete(busyKey("promote", taskId));
    }
  }

  async function cancelBatch(batchId) {
    if (!batchId || isBusy("cancel", batchId)) return;
    const r = rootOf();
    acting.value.add(busyKey("cancel", batchId));
    try {
      const res = await collabBatchCancel(r, batchId);
      const fresh = Array.isArray(res?.tasks) ? res.tasks : [];
      if (fresh.length) mergeFreshTasks(fresh);
      showSnackbar("已终止整批候选");
      await load();
      if (typeof refreshTasks === "function") await refreshTasks(r);
    } catch (err) {
      showError(err);
    } finally {
      acting.value.delete(busyKey("cancel", batchId));
    }
  }

  function mergeFreshTasks(fresh) {
    if (!Array.isArray(tasks?.value)) return;
    const ids = new Set(fresh.map((t) => t.id));
    tasks.value = [...tasks.value.filter((t) => !ids.has(t.id)), ...fresh];
  }

  /* 任务列表变化（状态 / 结算更新）时安静刷新批次索引，避免弹窗与重复拉取 */
  function scheduleReload() {
    if (watchTimer) clearTimeout(watchTimer);
    watchTimer = setTimeout(() => load({ quiet: true }), 600);
  }

  onMounted(() => load());
  onBeforeUnmount(() => {
    if (watchTimer) clearTimeout(watchTimer);
  });

  if (tasks?.value) {
    watch(
      () => tasks.value.map((t) => [t.id, t.status, t.updated_at, t.settlement].join("|")).join("\n"),
      () => scheduleReload()
    );
  }

  return {
    batches,
    loading,
    hasBatches,
    load,
    promote,
    cancelBatch,
    isBusy,
    compareRoleLabel,
    isPrimaryTask,
    modeOfTask,
  };
}
