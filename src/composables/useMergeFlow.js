import { computed, ref } from "vue";

/* 合并交互的共享流程：未配置测试门禁的警告确认（gateWarn）、主工作区脏改动重叠的三选一（MergeDirtyDialog）、
   冲突阻断提示。后端合并仍走 useTaskActions().merge，这里通过 gateUnconfigured / dirtyOverlap / onConflict
   钩子接管弹窗与提示状态，弹窗统一由 TaskMergeDialogs.vue 渲染；任务页与协作组共用同一套。 */
export function useMergeFlow(options = {}) {
  const {
    tasks: tasksOf = () => [],
    titleOf = (t) => t?.title || "",
    /* useTaskActions().merge(t, opt, hooks) */
    merge: mergeFn = null,
  } = options;

  const gateWarn = ref(null);
  const mergeDlg = ref(null);
  const mergeConflict = ref(null);

  function taskOf(id) {
    return (tasksOf() || []).find((t) => t.id === id) || null;
  }
  const gateWarnTitle = computed(() => {
    const w = gateWarn.value;
    const t = w ? taskOf(w.taskId) : null;
    return t ? titleOf(t) : "";
  });

  function gateUnconfigured(taskId, opt) {
    gateWarn.value = { taskId, opt: opt || null };
    return true;
  }
  function dirtyOverlap(payload) {
    mergeDlg.value = payload;
    return true;
  }
  function onMerged() {
    mergeDlg.value = null;
  }
  function onConflict(info) {
    mergeConflict.value = info ? { ...info } : null;
  }
  function clearConflict() {
    mergeConflict.value = null;
  }

  /* 发起合并：统一挂上同一套钩子；返回 merge 的 Promise（成功 true，被拒绝 / 等待弹窗 false） */
  function merge(t, opt = null) {
    if (!mergeFn) return Promise.resolve(false);
    if (t && mergeConflict.value?.taskId === t.id) mergeConflict.value = null;
    return mergeFn(t, opt, { gateUnconfigured, dirtyOverlap, onMerged, onConflict });
  }

  async function confirmGateWarn() {
    const w = gateWarn.value;
    if (!w) return;
    gateWarn.value = null;
    const t = taskOf(w.taskId);
    if (t) await merge(t, { ...(w.opt || {}), allow_unconfigured_gate: true });
  }
  function cancelGateWarn() {
    gateWarn.value = null;
  }

  async function confirmMergeDirty(payload) {
    const dlg = mergeDlg.value;
    if (!dlg) return;
    const t = taskOf(dlg.taskId);
    mergeDlg.value = null;
    const next = { ...(payload || {}) };
    if (dlg.allow_unconfigured_gate) next.allow_unconfigured_gate = true;
    if (t) await merge(t, next);
  }
  function cancelMergeDirty() {
    mergeDlg.value = null;
  }

  return {
    gateWarn,
    mergeDlg,
    mergeConflict,
    gateWarnTitle,
    merge,
    clearConflict,
    gateUnconfigured,
    dirtyOverlap,
    confirmGateWarn,
    cancelGateWarn,
    confirmMergeDirty,
    cancelMergeDirty,
  };
}