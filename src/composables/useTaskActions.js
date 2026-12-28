import { ref } from "vue";
import { invoke } from "../lib/tauri.js";
import { showError, showSnackbar } from "./useSnackbar.js";
import { canDispatchTask, canMarkComplete, dispatchActionOf, dispatchBlockReason, isInquiryCategory, taskCategory } from "../lib/taskRules.js";

/* 任务操作的共享实现：评估 / 批准 / 派发 / 继续会话 / 重新派发 / 取消执行 / 合并 / 提交 / 标记完成。
   后端命令与参数、按任务 id 记录的 busy / 结果状态、错误与成功提示都在这里，任务页与协作组共用同一套；
   实时事件、乐观状态、选中项、弹窗开关等纯 UI 状态留在调用方，通过 options 的回调与钩子接入。 */

const TASK_RUN_TIMEOUT_MS = 30 * 60 * 1000;
const TASK_PREP_TIMEOUT_MS = 60 * 1000;
const TASK_PROPOSE_TIMEOUT_MS = 200 * 1000;
const TASK_SYNC_TIMEOUT_MS = 20 * 1000;

function withTimeout(promise, ms, message) {
  if (!ms || ms <= 0) return promise;
  let timer = null;
  const timeout = new Promise((_, reject) => {
    timer = setTimeout(() => reject(new Error(message || "请求超时，请重试")), ms);
  });
  return Promise.race([Promise.resolve(promise), timeout]).finally(() => {
    if (timer) clearTimeout(timer);
  });
}
function invokeSafe(cmd, args, timeout = TASK_PREP_TIMEOUT_MS, timeoutMessage = "") {
  return withTimeout(invoke(cmd, args), timeout, timeoutMessage || "请求超时，请重试");
}
function setFlag(mapRef, id, on) {
  const next = { ...mapRef.value };
  if (on) next[id] = true;
  else delete next[id];
  mapRef.value = next;
}

/* 后端「主工作区脏改动与分支重叠」的结构化拒绝（Dirty 错误对象） */
function dirtyBlockOf(e) {
  return e && typeof e === "object" && Array.isArray(e.overlap) ? e : null;
}
function otherDirtyOfPlan(plan) {
  const keys = new Set((plan.overlap || []).map((p) => String(p).toLowerCase()));
  return (plan.dirty || [])
    .map((e) => e.path)
    .filter((p) => !keys.has(String(p).toLowerCase()));
}
function overlapDirtyMessage(overlap) {
  const list = overlap || [];
  const files = list.slice(0, 6).join("、");
  const more = list.length > 6 ? ` 等 ${list.length} 个文件` : "";
  return `主工作区有未提交的改动与任务分支重叠：${files}${more}；请先到任务详情或分支页处理后再合并`;
}

export function useTaskActions(options = {}) {
  const {
    root: rootOf = () => "",
    tasks: tasksOf = () => [],
    agents: agentsOf = () => [],
    contracts: contractsOf = () => [],
    askTimeout: askTimeoutOf = () => null,
    /* 从后端同步任务列表并落到调用方状态；返回最新列表（取不到可返回 undefined） */
    sync: syncFn = async () => undefined,
    /* 重新扫描项目（板块 / 分支 / 脏文件），可选 */
    rescan: rescanFn = async () => {},
    /* 标记完成提示里的任务名 */
    titleOf = (t) => t?.title || t?.id || "",
    /* 运行前的纯 UI 准备：乐观置执行中、选中任务、重置实时状态、记项目记忆等（kind: propose / approve / dispatch / resume / redispatch） */
    onStart = () => {},
  } = options;

  /* ---- 按任务 id 记录的 busy / 结果状态：多个任务可同时操作，互不阻塞 ---- */
  const cancelling = ref({});
  const dispatching = ref({});
  /* 发起评估前的板块建议快照（按任务 id）：建议有变化就说明本轮评估已产出待审批结果 */
  const dispatchProposalBase = new Map();
  /* 已收到后端「执行结束」推送的任务：此前本地乐观置为执行中的状态不允许被旧快照盖回去 */
  const dispatchEnded = new Set();
  const merging = ref({});
  const committing = ref({});
  const completing = ref({});
  const dresults = ref({});

  function taskOf(id) {
    return (tasksOf() || []).find((t) => t.id === id) || null;
  }

  function setDispatching(id, kind) {
    if (!id) return;
    if (kind === "propose") {
      const p = taskOf(id)?.proposal;
      dispatchProposalBase.set(id, {
        at: p?.at || 0,
        raw: p?.raw || "",
        sectors: JSON.stringify(p?.sectors || []),
      });
    } else {
      dispatchProposalBase.delete(id);
    }
    dispatchEnded.delete(id);
    dispatching.value = { ...dispatching.value, [id]: kind || true };
  }
  function clearDispatching(id) {
    if (!id) return;
    dispatchProposalBase.delete(id);
    dispatchEnded.delete(id);
    if (!(id in dispatching.value)) return;
    const next = { ...dispatching.value };
    delete next[id];
    dispatching.value = next;
  }
  function dispatchKind(id) {
    return dispatching.value[id] || "";
  }
  function isDispatching(id) {
    return actionBusy(id, ["dispatch", "resume", "redispatch", "propose", "approve", "save"]);
  }
  /* 任务的权威状态已经切到本次操作的结果态时，按钮就不能再显示加载中：
     后端可能还在做耗时收尾（自动同步 / AI 验收等）或命令还没返回，加载态必须与状态同步结束 */
  function dispatchReachedResult(id, kind) {
    if (kind === "save") return false; // 短操作，按命令返回结束（由 finally 清除）
    const t = taskOf(id);
    if (!t) return true;
    if (kind === "propose") {
      const p = t.proposal;
      if (!p) return false;
      const base = dispatchProposalBase.get(id);
      if (!base) return t.status === "awaiting_approval";
      return (
        p.at !== base.at ||
        p.raw !== base.raw ||
        JSON.stringify(p.sectors || []) !== base.sectors
      );
    }
    if (kind === "approve") return !!t.sector_approved;
    if (kind === "dispatch" || kind === "resume" || kind === "redispatch") {
      return t.status !== "running";
    }
    return false;
  }
  function actionBusy(id, kinds) {
    const kind = dispatchKind(id);
    return kinds.includes(kind) && !dispatchReachedResult(id, kind);
  }
  function isPrimaryBusy(id) {
    return actionBusy(id, ["dispatch", "approve", "propose", "save"]);
  }
  function isResumeBusy(id) {
    return actionBusy(id, ["resume"]);
  }
  function isRedispatchBusy(id) {
    return actionBusy(id, ["redispatch"]);
  }
  function isMerging(id) {
    return !!merging.value[id];
  }
  function isCommitting(id) {
    return !!committing.value[id];
  }
  function isCompleting(id) {
    return !!completing.value[id];
  }
  function taskBusy(id) {
    return !!(
      isDispatching(id) ||
      merging.value[id] ||
      committing.value[id] ||
      completing.value[id]
    );
  }
  function setResult(id, res) {
    if (res) dresults.value = { ...dresults.value, [id]: res };
    else {
      const next = { ...dresults.value };
      delete next[id];
      dresults.value = next;
    }
  }
  function resultOf(id) {
    return dresults.value[id] || null;
  }
  function clearCancelling(id) {
    if (!(id in cancelling.value)) return;
    const next = { ...cancelling.value };
    delete next[id];
    cancelling.value = next;
  }
  /* 执行结束推送已到达：解除对本地乐观执行中状态的保护（applySnap 用） */
  function markDispatchEnded(taskId) {
    if (taskId) dispatchEnded.add(taskId);
  }
  /* 切换项目时清空全部操作状态 */
  function reset() {
    dresults.value = {};
    dispatching.value = {};
    merging.value = {};
    committing.value = {};
    completing.value = {};
    dispatchProposalBase.clear();
    dispatchEnded.clear();
  }

  async function syncQuiet(root) {
    try {
      await syncFn(root);
    } catch (_) {}
  }
  async function rescanQuiet() {
    try {
      await rescanFn();
    } catch (_) {}
  }
  function actionContext(t) {
    return {
      agents: agentsOf(),
      contracts: contractsOf(),
      busy: !!t && taskBusy(t.id),
    };
  }

  /* ---- 评估 / 批准 / 派发 ---- */
  async function propose(t) {
    if (!t || isDispatching(t.id) || taskBusy(t.id)) return false;
    const root = rootOf();
    setResult(t.id, null);
    setDispatching(t.id, "propose");
    onStart(t, "propose");
    try {
      await invokeSafe("task_propose", { root, id: t.id }, TASK_PROPOSE_TIMEOUT_MS, "Agent 评估超时，请重试");
      showSnackbar("已生成板块建议");
      return true;
    } catch (e) {
      showError(e);
      return false;
    } finally {
      clearDispatching(t.id);
      await syncQuiet(root);
    }
  }

  async function approveAndStart(t) {
    if (!t || isDispatching(t.id) || taskBusy(t.id)) return false;
    const root = rootOf();
    setResult(t.id, null);
    onStart(t, "approve");
    setDispatching(t.id, "approve");
    try {
      await invokeSafe("task_approve", { root, id: t.id, sectors: null }, TASK_PREP_TIMEOUT_MS, "批准请求超时，请重试");
    } catch (e) {
      clearDispatching(t.id);
      showError(e);
      await syncQuiet(root);
      return false;
    }
    await syncQuiet(root);
    if (rootOf() !== root) {
      clearDispatching(t.id);
      return false;
    }
    onStart(t, "approve");
    const fresh = taskOf(t.id);
    if (!fresh) {
      clearDispatching(t.id);
      showError("任务不存在或已被删除");
      return false;
    }
    return await dispatch({ ...fresh, sector_approved: true }, true);
  }

  async function dispatch(t, approved = false, opts = {}) {
    if (!t) return false;
    if (!approved && (isDispatching(t.id) || taskBusy(t.id))) return false;
    if (
      !approved &&
      !isInquiryCategory(taskCategory(t)) &&
      (t.sector_mode || "fixed") === "agent" &&
      !t.sector_approved
    ) {
      return await propose(t);
    }
    const root = rootOf();
    setResult(t.id, null);
    setDispatching(t.id, "dispatch");
    onStart(t, "dispatch");
    /* 权限确认超时跟着项目记忆走；没记住就交给后端用默认值 */
    const askTimeout = askTimeoutOf();
    /* 接力模式：有序 Agent / 模型列表，同一任务顺序执行回合；单个模式为空 */
    const relayAgents = Array.isArray(opts.relayAgents) && opts.relayAgents.length ? opts.relayAgents : null;
    try {
      const res = await invokeSafe("task_dispatch", { root, id: t.id, askTimeout, note: null, relayAgents }, TASK_RUN_TIMEOUT_MS, "派发请求等待超时，任务可能仍在执行，请刷新确认");
      setResult(t.id, res);
      await syncQuiet(root);
      if (rootOf() === root) await rescanQuiet();
      return true;
    } catch (e) {
      showError(e);
      return false;
    } finally {
      clearDispatching(t.id);
      clearCancelling(t.id);
      await syncQuiet(root);
    }
  }

  /* 派发确认：按任务当前应执行的动作（评估 / 批准 / 派发）调用对应流程；不满足前置条件时提示原因 */
  async function confirmDispatch(t) {
    if (!t) return false;
    const blocked = dispatchBlockReason(t, actionContext(t));
    if (!canDispatchTask(t, { agents: agentsOf(), busy: !!t && taskBusy(t.id) })) {
      showError(blocked || "任务正在处理中");
      return false;
    }
    const kind = dispatchActionOf(t).kind;
    if (kind === "propose") return await propose(t);
    if (kind === "approve") return await approveAndStart(t);
    return await dispatch(t);
  }

  /* 把已有的板块建议作废，重新让 Agent 评估 */
  async function repropose(t) {
    if (!t) return false;
    const blocked = dispatchBlockReason(t, actionContext(t));
    if (!canDispatchTask(t, { agents: agentsOf(), busy: !!t && taskBusy(t.id) })) {
      showError(blocked || "任务正在处理中");
      return false;
    }
    return await propose(t);
  }

  /* ---- 取消执行：轮询同步直到状态落定 ---- */
  async function cancel(t) {
    if (!t || cancelling.value[t.id]) return false;
    cancelling.value = { ...cancelling.value, [t.id]: true };
    try {
      await invokeSafe("task_cancel", { root: rootOf(), id: t.id }, TASK_PREP_TIMEOUT_MS, "取消请求超时，请重试");
      showSnackbar("已请求取消，正在等待 Agent 停止…");
      if (!isDispatching(t.id)) pollUntilSettled(t.id);
      return true;
    } catch (e) {
      showError(e);
      clearCancelling(t.id);
      return false;
    }
  }

  /* 不是本页面发起的派发（例如刷新过页面）没有 invoke 回调可等，轮询同步直到状态落定 */
  async function pollUntilSettled(id) {
    for (let i = 0; i < 40; i++) {
      await new Promise((r) => setTimeout(r, 1500));
      try {
        const list = await syncFn(rootOf());
        const cur = (list || []).find((x) => x.id === id);
        if (!cur || cur.status !== "running") break;
      } catch (_) {
        break;
      }
    }
    clearCancelling(id);
  }

  /* ---- 继续会话 / 带补充说明重新派发 ---- */
  async function startResume(t, note, overrides, reuse = "previous") {
    const root = rootOf();
    setResult(t.id, null);
    setDispatching(t.id, "resume");
    onStart(t, "resume", { overrides });
    const askTimeout = askTimeoutOf();
    const reuseMode = reuse === "fresh" ? "fresh" : "previous";
    try {
      const res = await invokeSafe("task_resume", { root, id: t.id, askTimeout, note, overrides, reuse: reuseMode }, TASK_RUN_TIMEOUT_MS, "继续会话请求等待超时，任务可能仍在执行，请刷新确认");
      setResult(t.id, res);
      await syncQuiet(root);
      if (rootOf() === root) await rescanQuiet();
      showSnackbar(overrides?.agent && overrides.agent !== t.agent ? "已切换平台，新会话已开始执行" : "已继续上次会话");
    } catch (e) {
      showError(e);
    } finally {
      clearDispatching(t.id);
      clearCancelling(t.id);
      await syncQuiet(root);
    }
  }

  async function startRedispatch(t, note, overrides, reuse = "previous") {
    const root = rootOf();
    setResult(t.id, null);
    setDispatching(t.id, "redispatch");
    onStart(t, "redispatch", { overrides });
    const askTimeout = askTimeoutOf();
    const reuseMode = reuse === "fresh" ? "fresh" : "previous";
    try {
      const res = await invokeSafe("task_redispatch", { root, id: t.id, askTimeout, note, overrides, reuse: reuseMode }, TASK_RUN_TIMEOUT_MS, "重新派发请求等待超时，任务可能仍在执行，请刷新确认");
      setResult(t.id, res);
      await syncQuiet(root);
      if (rootOf() === root) await rescanQuiet();
      showSnackbar(overrides?.agent && overrides.agent !== t.agent ? "已切换平台并重新派发" : "已重新派发");
      return true;
    } catch (e) {
      showError(e);
      return false;
    } finally {
      clearDispatching(t.id);
      clearCancelling(t.id);
      await syncQuiet(root);
    }
  }

  /* ---- 合并 ---- */
  async function gateConfiguredNow() {
    try {
      const c = await invokeSafe("gate_config_get", { root: rootOf() }, 15000, "读取测试门禁配置超时");
      return !!(String(c?.test_command || "").trim() || String(c?.lint_command || "").trim());
    } catch (_) {
      return false;
    }
  }

  /* 合并：先取合并计划；重叠的本地改动交给调用方的 dirtyOverlap 弹窗三选一，冲突则中止。
     未配置验证命令时先问调用方 gateUnconfigured 弹警告确认；conflicts 预检失败时回调 onConflict 供协作组提示去任务页处理。
     钩子由 useMergeFlow 统一提供，任务页与协作组走同一套；成功返回 true，其余（被拒绝 / 等待弹窗）返回 false。 */
  async function merge(t, opt = null, hooks = {}) {
    if (!t || isMerging(t.id) || taskBusy(t.id)) return false;
    const { gateUnconfigured, dirtyOverlap, onMerged, onConflict } = hooks;
    // 未配置验证命令：先弹警告确认，确认后带 allow_unconfigured_gate 继续
    if (!opt?.allow_unconfigured_gate && gateUnconfigured && !(await gateConfiguredNow())) {
      gateUnconfigured(t.id, opt);
      return false;
    }
    const root = rootOf();
    setFlag(merging, t.id, true);
    try {
      const plan = await invokeSafe("branch_merge_plan", { root, branch: t.branch }, TASK_PREP_TIMEOUT_MS, "合并预检超时，请重试");
      if ((plan.conflicts || []).length || plan.conflict_message) {
        const list = plan.conflicts || [];
        const conflicts = list.join("、");
        const message = `已中止合并：${plan.conflict_message || "冲突预检未通过"}${conflicts ? `（${conflicts}）` : ""}`;
        if (onConflict) onConflict({ taskId: t.id, message, conflicts: list });
        showError(message);
        return false;
      }
      if ((plan.overlap || []).length && !opt) {
        const payload = {
          taskId: t.id,
          branch: t.branch,
          overlap: plan.overlap,
          other_dirty: otherDirtyOfPlan(plan),
          allow_unconfigured_gate: !!opt?.allow_unconfigured_gate,
        };
        if (dirtyOverlap) {
          dirtyOverlap(payload);
          return false;
        }
        showError(overlapDirtyMessage(plan.overlap));
        return false;
      }
      const res = await invokeSafe("task_merge", {
        root,
        id: t.id,
        opt: opt || undefined,
      }, TASK_RUN_TIMEOUT_MS, "合并请求等待超时，请刷新确认结果");
      showSnackbar(res.merge.message);
      if (onMerged) onMerged();
      await syncQuiet(root);
      await rescanQuiet();
      return true;
    } catch (e) {
      const block = dirtyBlockOf(e);
      if (block) {
        if (dirtyOverlap) {
          dirtyOverlap({
            taskId: t.id,
            branch: t.branch,
            overlap: block.overlap,
            other_dirty: block.other_dirty || [],
            allow_unconfigured_gate: !!opt?.allow_unconfigured_gate,
          });
          if (opt) showError("主工作区改动有变化，请重新选择处理方式");
        } else {
          showError(overlapDirtyMessage(block.overlap));
        }
      } else {
        showError(e);
      }
      return false;
    } finally {
      setFlag(merging, t.id, false);
      await syncQuiet(root);
    }
  }

  /* ---- 提交：把 Agent 改动落到任务分支，并提交 .project-os 状态文件 ---- */
  async function commit(t) {
    if (!t || isCommitting(t.id) || taskBusy(t.id)) return false;
    setFlag(committing, t.id, true);
    const root = rootOf();
    try {
      const res = await invokeSafe("task_commit", { root, id: t.id }, TASK_RUN_TIMEOUT_MS, "提交请求等待超时，请刷新确认结果");
      showSnackbar(res.note || "已提交");
      await syncQuiet(root);
      return true;
    } catch (e) {
      showError(e);
      return false;
    } finally {
      setFlag(committing, t.id, false);
      await syncQuiet(root);
    }
  }

  /* ---- 标记完成：系统未识别到完成时的手动兜底（引用的旧任务由后端一并完成） ---- */
  async function markComplete(t) {
    if (!t || !canMarkComplete(t.status) || isCompleting(t.id)) return false;
    if (isDispatching(t.id) || isMerging(t.id) || isCommitting(t.id)) return false;
    setFlag(completing, t.id, true);
    const root = rootOf();
    try {
      const res = await invokeSafe("task_mark_complete", { root, id: t.id }, TASK_PREP_TIMEOUT_MS, "标记完成超时，请重试");
      showSnackbar(`「${res.title || titleOf(t)}」已标记完成`);
      await syncQuiet(root);
      await rescanQuiet();
      return true;
    } catch (e) {
      showError(e);
      return false;
    } finally {
      setFlag(completing, t.id, false);
    }
  }

  return {
    /* 状态（任务页 applySnap / 事件监听直接读取） */
    cancelling,
    dispatching,
    dispatchEnded,
    dresults,
    /* busy / 结果查询 */
    dispatchKind,
    isDispatching,
    isPrimaryBusy,
    isResumeBusy,
    isRedispatchBusy,
    isMerging,
    isCommitting,
    isCompleting,
    taskBusy,
    setResult,
    resultOf,
    setDispatching,
    clearDispatching,
    clearCancelling,
    markDispatchEnded,
    reset,
    /* 操作 */
    propose,
    approveAndStart,
    dispatch,
    confirmDispatch,
    repropose,
    cancel,
    pollUntilSettled,
    startResume,
    startRedispatch,
    merge,
    commit,
    markComplete,
  };
}

export {
  TASK_RUN_TIMEOUT_MS,
  TASK_PREP_TIMEOUT_MS,
  TASK_PROPOSE_TIMEOUT_MS,
  TASK_SYNC_TIMEOUT_MS,
  withTimeout,
  invokeSafe,
  setFlag,
};