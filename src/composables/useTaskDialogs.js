import { ref, computed, watch, nextTick } from "vue";
import { showError, showSnackbar } from "./useSnackbar.js";
import { TASK_PREP_TIMEOUT_MS, invokeSafe } from "./useTaskActions.js";
import { agentSupportsLoadSession } from "./useAgentCapabilities.js";
import { fetchTaskDetail, mergeDetailIntoTask } from "./useTaskDetailCache.js";

/* 任务页弹窗编排：派发确认、执行中插话、继续会话、带补充说明重新派发 */
export function useTaskDialogs({
  proj,
  tasks,
  agents,
  selectedId,
  taskBusy,
  isDispatching,
  dispatchKind,
  confirmDispatchAction,
  repropose,
  startResume,
  startRedispatch,
  ensureModels,
  actualValue,
  thoughtInfo,
  agentPref,
  agentName,
  canDispatchTask,
}) {
  const dispatchFor = ref("");
  const resumeFor = ref("");
  const resumeForm = ref({ note: "", agent: "", model: "", thoughtLevel: "", thoughtConfigId: null });
  /* 复用范围：previous 复用上次结果与上下文，fresh 全新开始；默认 previous */
  const resumeReuse = ref("previous");
  const resumeDdReady = ref(false);
  const redispatchFor = ref("");
  const redispatchForm = ref({ note: "", agent: "", model: "", thoughtLevel: "", thoughtConfigId: null });
  const redispatchReuse = ref("previous");
  const redispatchDdReady = ref(false);

function armResumeDd() {
  resumeDdReady.value = false;
  nextTick(() => {
    resumeDdReady.value = true;
  });
}
function armRedispatchDd() {
  redispatchDdReady.value = false;
  nextTick(() => {
    redispatchDdReady.value = true;
  });
}
const dispatchTask = computed(
  () => tasks.value.find((t) => t.id === dispatchFor.value) || null
);

function askDispatch(t) {
  if (!t || !canDispatchTask(t)) return;
  dispatchFor.value = t.id;
}

/* 派发确认：关闭弹窗后把后端流程交给 useTaskActions（评估 / 批准 / 派发按任务状态推导） */
function confirmDispatch() {
  const t = dispatchTask.value;
  dispatchFor.value = "";
  if (!t) return;
  void confirmDispatchAction(t);
}

function reproposeFromDialog() {
  const t = dispatchTask.value;
  dispatchFor.value = "";
  if (!t) return;
  void repropose(t);
}
function dispatchBusyLabel(t) {
  const kind = dispatchKind(t?.id);
  if (kind === "propose") return "评估中";
  if (kind === "approve") return "启动中";
  if (kind === "save") return "保存中…";
  if (kind === "resume") return "继续中…";
  if (kind === "redispatch") return "重新派发中…";
  return "执行中";
}
const interjectFor = ref("");
const interjectNote = ref("");
const sendingInterject = ref(false);
const interjectTarget = computed(() => tasks.value.find((t) => t.id === interjectFor.value) || null);
function askInterject(t) {
  if (!t || t.status !== "running" || sendingInterject.value) return;
  interjectFor.value = t.id;
  interjectNote.value = "";
}
function closeInterject() {
  if (sendingInterject.value) return;
  interjectFor.value = "";
  interjectNote.value = "";
}
async function confirmInterject() {
  const t = interjectTarget.value;
  const text = interjectNote.value.trim();
  if (!t) {
    interjectFor.value = "";
    return;
  }
  if (!text) {
    showError("请输入要补充的信息");
    return;
  }
  if (sendingInterject.value) return;
  sendingInterject.value = true;
  try {
    await invokeSafe("task_interject", { root: proj.root, id: t.id, text }, TASK_PREP_TIMEOUT_MS, "发送指令超时，请重试");
    interjectNote.value = "";
    interjectFor.value = "";
    showSnackbar("已发送插话");
  } catch (e) {
    showError(e);
  } finally {
    sendingInterject.value = false;
  }
}
const resumeTarget = computed(() => tasks.value.find((t) => t.id === resumeFor.value) || null);
function canResume(t) {
  return (
    !!t &&
    hasSessionId(t) &&
    ["failed", "terminated", "review", "completed", "merged"].includes(t.status) &&
    !taskBusy(t.id)
  );
}
function canResumeAgent(t) {
  return !!t && agentSupportsLoadSession(t.agent, agents.value);
}
function resumeBlockReason(t) {
  if (!t) return "";
  if (!hasSessionId(t)) return "该任务没有可续聊的会话（缺少 session_id）";
  if (!canResumeAgent(t)) {
    return `${agentName(t.agent)} 不支持恢复历史会话${canRedispatch(t) ? "，请改用重新派发" : ""}`;
  }
  return "";
}
function runFormOf(t) {
  return {
    note: "",
    agent: t.agent || "",
    model: t.model || "",
    thoughtLevel: t.thought_level || "",
    thoughtConfigId: t.thought_config_id || null,
  };
}
function pickRunAgent(formRef, a) {
  if (!a || !(a.exists && a.ok === true)) return;
  const f = formRef.value;
  f.agent = a.id;
  const pref = agentPref(a.id);
  f.model = pref.model || "";
  f.thoughtLevel = pref.thought_level || "";
  f.thoughtConfigId = pref.thought_config_id || null;
  ensureModels(a.id);
}
function runOverridesOf(t, form) {
  const agent = String(form.agent || t.agent || "").trim();
  if (!agent) {
    showError("请选择执行 Agent");
    return null;
  }
  const picked = agents.value.find((a) => a.id === agent);
  if (picked && !(picked.exists && picked.ok === true)) {
    const why = picked.expired ? "自检已过期，请到 Agent 页重新自检" : "尚未通过自检，请到 Agent 页完成自检";
    showError(`${picked.display || agentName(agent)} ${why}`);
    return null;
  }
  const model = String(form.model || "").trim();
  const thoughtLevel = String(form.thoughtLevel || "").trim();
  const thoughtConfigId = thoughtLevel
    ? (thoughtInfo(agent)?.id || form.thoughtConfigId || (agent === t.agent ? t.thought_config_id : null) || null)
    : null;
  return { agent, model, thoughtConfigId, thoughtLevel };
}
function pickResumeAgent(a) {
  pickRunAgent(resumeForm, a);
}
function setResumeModel(raw) {
  resumeForm.value.model = actualValue(raw);
}
function setResumeThought(raw) {
  resumeForm.value.thoughtLevel = actualValue(raw);
}
function setResumeReuse(v) {
  resumeReuse.value = v === "fresh" ? "fresh" : "previous";
}
function askResume(t) {
  if (!canResume(t) || !canResumeAgent(t)) return;
  resumeFor.value = t.id;
  resumeForm.value = runFormOf(t);
  setResumeReuse("previous");
  armResumeDd();
  ensureModels(resumeForm.value.agent);
}
/* 继续会话确认：关闭弹窗后把后端流程交给 useTaskActions */
function confirmResume() {
  const t = resumeTarget.value;
  if (!t) {
    resumeFor.value = "";
    return;
  }
  const form = resumeForm.value;
  const note = form.note.trim() || null;
  if (!canResumeAgent(t)) {
    showError(resumeBlockReason(t) || "该 Agent 不支持继续会话");
    return;
  }
  if (isDispatching(t.id) || taskBusy(t.id)) {
    showError("任务正在处理中");
    return;
  }
  const overrides = runOverridesOf(t, form);
  if (!overrides) return;
  resumeFor.value = "";
  void startResume(t, note, overrides, resumeReuse.value);
}
function hasSessionId(t) {
  return !!String(t?.session_id || "").trim();
}
function canRedispatch(t) {
  return !!t && ["failed", "terminated", "review"].includes(t.status) && !taskBusy(t.id);
}
function useRedispatchFallback(t) {
  if (!canRedispatch(t)) return false;
  return !hasSessionId(t) || !canResumeAgent(t);
}
function redispatchFallbackReason(t) {
  if (!t) return "";
  if (!canResumeAgent(t)) {
    return `${agentName(t.agent)} 不支持恢复历史会话，改为重新派发`;
  }
  if (!hasSessionId(t)) return "该任务缺少会话记录，改为重新派发";
  return "";
}
const redispatchTarget = computed(() => tasks.value.find((t) => t.id === redispatchFor.value) || null);
/* 重派发目标不在当前选中项时，详情可能还没拉过：打开弹窗时按需补拉，合并回共享列表 */
async function ensureRedispatchDetail(id) {
  if (!id) return;
  const root = proj.root;
  try {
    await fetchTaskDetail(root, id);
    // 切项目后的过期响应不回写
    if (proj.root !== root) return;
    tasks.value = tasks.value.map((x) => mergeDetailIntoTask(root, x));
  } catch (_) {
    /* 详情取不到不阻塞弹窗：引用留空，用户仍可填写补充说明 */
  }
}
const redispatchReplyRef = computed(() => {
  const t = redispatchTarget.value;
  if (!t) return "";
  let s = String(t.last_reply || "").trim();
  // 最近回复为空时回退到历史回复的最新一条
  if (!s && Array.isArray(t.replies) && t.replies.length) {
    s = String(t.replies[t.replies.length - 1]?.text || "").trim();
  }
  if (!s) return "";
  const chars = Array.from(s);
  return chars.length > 1200 ? `${chars.slice(0, 1200).join("")}…（引用已截断，完整回复见回复区）` : s;
});
function pickRedispatchAgent(a) {
  pickRunAgent(redispatchForm, a);
}
function setRedispatchModel(raw) {
  redispatchForm.value.model = actualValue(raw);
}
function setRedispatchThought(raw) {
  redispatchForm.value.thoughtLevel = actualValue(raw);
}
function setRedispatchReuse(v) {
  redispatchReuse.value = v === "fresh" ? "fresh" : "previous";
}
function askRedispatch(t) {
  if (!canRedispatch(t)) return;
  redispatchFor.value = t.id;
  redispatchForm.value = runFormOf(t);
  setRedispatchReuse("previous");
  armRedispatchDd();
  ensureModels(redispatchForm.value.agent);
  // 详情（最近回复）按需补拉，弹窗先打开，文案等合并回来再展示
  void ensureRedispatchDetail(t.id);
}
function confirmRedispatch() {
  const t = redispatchTarget.value;
  if (!t) {
    redispatchFor.value = "";
    return;
  }
  const form = redispatchForm.value;
  const note = form.note.trim() || null;
  if (isDispatching(t.id) || taskBusy(t.id)) {
    showError("任务正在处理中");
    return;
  }
  const overrides = runOverridesOf(t, form);
  if (!overrides) return;
  redispatchFor.value = "";
  void startRedispatch(t, note, overrides, redispatchReuse.value);
}

  watch(selectedId, () => {
    interjectFor.value = "";
    interjectNote.value = "";
  });

  return {
    dispatchFor,
    dispatchTask,
    askDispatch,
    confirmDispatch,
    reproposeFromDialog,
    dispatchBusyLabel,
    interjectFor,
    interjectNote,
    sendingInterject,
    interjectTarget,
    askInterject,
    closeInterject,
    confirmInterject,
    resumeFor,
    resumeForm,
    resumeReuse,
    setResumeReuse,
    resumeDdReady,
    resumeTarget,
    canResume,
    canResumeAgent,
    resumeBlockReason,
    runFormOf,
    pickRunAgent,
    runOverridesOf,
    pickResumeAgent,
    setResumeModel,
    setResumeThought,
    askResume,
    confirmResume,
    hasSessionId,
    canRedispatch,
    useRedispatchFallback,
    redispatchFallbackReason,
    redispatchFor,
    redispatchForm,
    redispatchReuse,
    setRedispatchReuse,
    redispatchDdReady,
    redispatchTarget,
    redispatchReplyRef,
    pickRedispatchAgent,
    setRedispatchModel,
    setRedispatchThought,
    askRedispatch,
    confirmRedispatch,
  };
}
