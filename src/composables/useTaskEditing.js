import { ref, computed, watch, nextTick, onUnmounted } from "vue";
import {
  CATEGORIES,
  isInquiryCategory,
  normRefs,
  taskCategory,
  taskRefs,
  taskSectors,
} from "../lib/taskRules.js";
import { buildSectorBlocks } from "../sectorLayout.js";
import { showError, showSnackbar } from "./useSnackbar.js";
import { getAiHelperAgent } from "../lib/aiHelper.js";
import {
  splitAcceptanceLines,
  taskStepsFor,
  taskStepValidOf,
  taskStepMissingOf,
  buildDraftTask,
} from "../lib/taskDraft.js";
import { TASK_PREP_TIMEOUT_MS, invokeSafe } from "./useTaskActions.js";
import { revealFormField } from "../lib/formReveal.js";
import {
  COLLAB_MODES,
  isCollabMode,
  normalizeFormMember,
  normalizeMembers,
  membersValid,
  moveMember,
  addMember,
  removeMember,
  memberToRpc,
  relayPlanOf,
  modeOfTask,
} from "../lib/collabModes.js";
import { collabBatch } from "../lib/collabRpc.js";

/* 新建 / 编辑任务弹窗：表单状态、三步校验、草稿自动暂存、引用任务选择、板块与验收标准生成 */
export function useTaskEditing({
  proj,
  info,
  tasks,
  agents,
  memory,
  memoryLoaded,
  loadMemory,
  saveMemory,
  agentPref,
  taskById,
  contractOf,
  isUnattended,
  setTaskUnattended,
  syncUnattended,
  setTaskPermissionPreset,
  canEditTask,
  rawTaskTitle,
  selectedId,
  setTasks,
  setResult,
  setDispatching,
  clearDispatching,
  dispatch,
  ensureModels,
  actualValue,
  thoughtInfo,
}) {
  const editing = ref(null);
  /* 弹窗里的下拉：等宿主挂上再把选项塞进去，m3e-dropdown 才会回填选中项 */
  const editDdReady = ref(false);
  const autosaveNote = ref("");
  /* 对比 / 接力成员校验的就地错误文案；空串表示通过 */
  const collabError = ref("");
  /* 后端 AI 验收生成最多等待 90s 后回退本地模板；前端多留余量，且低于 RPC 层 150s 上限 */
  const TASK_ACCEPTANCE_TIMEOUT_MS = 120 * 1000;
  const customMode = ref(false);

function armEditDd() {
  editDdReady.value = false;
  nextTick(() => {
    editDdReady.value = true;
  });
}
const sectorBlocks = computed(() => buildSectorBlocks(info.value?.sectors || []));

function isSectorOn(id) {
  return (editing.value?.sectors || []).includes(id);
}
function toggleSector(id) {
  if (!editing.value) return;
  const cur = editing.value.sectors || [];
  editing.value.sectors = cur.includes(id) ? cur.filter((x) => x !== id) : [...cur, id];
}
const selectableAgents = computed(() =>
  agents.value.filter((a) => a.exists && a.ok === true)
);

const collabMode = computed(() => {
  const e = editing.value;
  return isCollabMode(e?.collabMode) ? e.collabMode : "single";
});
const collabMembersValid = computed(() => {
  const e = editing.value;
  if (!e) return false;
  if (collabMode.value === "compare" || collabMode.value === "relay") {
    return membersValid(e.collabMembers);
  }
  return true;
});
const editingCanSave = computed(() => {
  const e = editing.value;
  if (!e) return false;
  const hasContent =
    (String(e.category || "").trim().length > 0 || e.title.trim().length > 0) &&
    e.goal.trim().length > 0;
  if (!hasContent) return false;
  const mode = collabMode.value;
  if (mode === "collab") return false;
  if (mode === "compare" || mode === "relay") return collabMembersValid.value;
  return !!e.agent;
});
const editCustomCategory = computed(() => {
  const c = String(editing.value?.category || "").trim();
  return !!c && !CATEGORIES.includes(c);
});
const showCustomCategory = computed(() => customMode.value || editCustomCategory.value);
const categorySelectValue = computed(() => {
  const c = String(editing.value?.category || "").trim();
  if (customMode.value) return "__custom__";
  if (c && CATEGORIES.includes(c)) return c;
  if (c) return "__custom__";
  return CATEGORIES[0] || "";
});
const editIsInquiry = computed(() => isInquiryCategory(editing.value?.category));
const editContract = computed(() => contractOf(editing.value?.contract_id));
function setEditContract(v) {
  const e = editing.value;
  if (!e || e._mode === "edit") return;
  const c = contractOf(!v || v === "__none__" ? null : v);
  e.contract_id = c?.id || null;
  e.contract_version = c?.version || 0;
}
const taskSteps = computed(() => taskStepsFor(editIsInquiry.value));
const taskStep = ref(0);
/* 必填项校验：内容页需要分类或标题 + 任务说明；执行配置页需要已选择 Agent */
function taskStepValid(idx) {
  const e = editing.value;
  if (idx === 1) {
    const mode = isCollabMode(e?.collabMode) ? e.collabMode : "single";
    if (mode === "compare" || mode === "relay") return membersValid(e?.collabMembers);
    if (mode === "collab") return false;
    return !!String(e?.agent || "").trim();
  }
  return taskStepValidOf(e, idx);
}
function taskStepMissing(idx) {
  const e = editing.value;
  if (idx === 1) {
    const mode = isCollabMode(e?.collabMode) ? e.collabMode : "single";
    if (mode === "compare") return collabError.value || "请至少配置 2 位对比成员";
    if (mode === "relay") return collabError.value || "请至少配置 2 位接力成员";
    if (mode === "collab") return "协作组任务请在协作组页面创建";
    return "请先选择 Agent";
  }
  return taskStepMissingOf(e, idx);
}
/* 定位某一步里第一个缺失的必填项，供底部按钮点击时滚动并强调 */
function missingFieldOfStep(idx) {
  const e = editing.value;
  if (!e) return "";
  if (idx === 0) {
    if (!String(e.category || "").trim() && !String(e.title || "").trim()) return "category";
    if (!String(e.goal || "").trim()) return "goal";
  } else if (idx === 1) {
    const mode = isCollabMode(e.collabMode) ? e.collabMode : "single";
    if (mode === "compare" || mode === "relay") return "collabMembers";
    if (!String(e.agent || "").trim()) return "agent";
  }
  return "";
}
function focusMissingStep(idx, rootEl) {
  const field = missingFieldOfStep(idx);
  if (!field) return false;
  if (taskStep.value !== idx) taskStep.value = idx;
  nextTick(() => revealFormField(rootEl, field));
  return true;
}
function focusFirstMissing(rootEl) {
  if (!editing.value) return false;
  const idx = taskSteps.value.findIndex((_, i) => !taskStepValid(i));
  if (idx < 0) return false;
  return focusMissingStep(idx, rootEl);
}
const nextStepBlocked = computed(
  () => !!editing.value && taskStep.value < taskSteps.value.length - 1 && !taskStepValid(taskStep.value)
);
const nextStepHint = computed(() => taskStepMissing(taskStep.value));
function taskStepEnterable(idx) {
  if (!Number.isFinite(idx) || idx < 0) return false;
  if (idx <= taskStep.value) return true;
  for (let i = taskStep.value; i < idx; i++) {
    if (!taskStepValid(i)) return false;
  }
  return true;
}
function setTaskStep(idx) {
  const max = taskSteps.value.length - 1;
  let target = Math.max(0, Math.min(max, idx));
  if (target > taskStep.value) {
    for (let i = taskStep.value; i < target; i++) {
      if (!taskStepValid(i)) {
        target = i;
        break;
      }
    }
  }
  taskStep.value = Math.max(0, Math.min(max, target));
}
function onTaskStepChange(e) {
  const tag = e.target?.tagName;
  let idx = NaN;
  if (tag === "M3E-STEPPER") idx = Number(e.target.selectedIndex);
  else if (tag === "M3E-STEP") idx = Number(e.target.index);
  if (Number.isFinite(idx) && idx >= 0) setTaskStep(idx);
}
watch(editIsInquiry, (inquiry) => {
  if (inquiry && taskStep.value >= taskSteps.value.length) setTaskStep(taskSteps.value.length - 1);
});
watch(
  () => !!editing.value,
  (open) => {
    if (!open) taskStep.value = 0;
  }
);
const editPrimaryAction = computed(() => {
  const e = editing.value;
  if (!e) return { label: "", icon: "send" };
  if (e.collabMode === "compare") return { label: "派发对比", icon: "groups" };
  if (e.collabMode === "relay") return { label: "接力派发", icon: "route" };
  if (editIsInquiry.value) return { label: "派发", icon: "send" };
  const baseApproved = e._mode === "edit" ? !!e._base?.sector_approved : false;
  if ((e.sectorMode || "fixed") === "agent" && !baseApproved) {
    return {
      label: e._mode === "edit" && e._base?.proposal ? "重新评估" : "评估",
      icon: "psychology",
    };
  }
  return { label: "派发", icon: "send" };
});
function setPermissionPreset(preset) {
  if (!editing.value) return;
  editing.value.permissionPreset = preset;
  if (editing.value.id) {
    if (typeof setTaskPermissionPreset === "function") {
      void setTaskPermissionPreset(editing.value.id, preset);
    }
  } else {
    /* 新任务：档位同时记为项目默认，下次新建任务沿用 */
    saveMemory({ default_permission_preset: preset });
  }
}
function rememberChoices() {
  const e = editing.value;
  if (!e || !e.agent) return;
  const agents = { ...(memory.value.agents || {}) };
  agents[e.agent] = {
    model: e.model || null,
    thought_config_id: e.thoughtLevel ? thoughtInfo(e.agent)?.id || e.thoughtConfigId || null : null,
    thought_level: e.thoughtLevel || null,
  };
  const patch = {
    default_agent: e.agent,
    agents,
  };
  if (!isInquiryCategory(e.category)) patch.sector_mode = e.sectorMode || "fixed";
  saveMemory(patch);
}

/* 实际派发时用的选择也记下来（询问任务同样不动板块记忆） */
function rememberTask(t) {
  if (!t) return;
  const patch = {
    default_agent: t.agent || "",
  };
  const cat = taskCategory(t);
  if (cat) patch.last_category = cat;
  if (!isInquiryCategory(cat)) patch.sector_mode = t.sector_mode || "fixed";
  saveMemory(patch);
}

function pickAgent(a) {
  if (!a || !(a.exists && a.ok === true)) return;
  editing.value.agent = a.id;
  const pref = agentPref(a.id);
  editing.value.model = pref.model || "";
  editing.value.thoughtLevel = pref.thought_level || "";
  ensureModels(a.id);
  rememberChoices();
}

function setSectorMode(mode) {
  if (!editing.value) return;
  editing.value.sectorMode = mode;
  rememberChoices();
}

function setEditModel(raw) {
  if (!editing.value) return;
  editing.value.model = actualValue(raw);
  rememberChoices();
}

function setEditThought(raw) {
  if (!editing.value) return;
  editing.value.thoughtLevel = actualValue(raw);
  rememberChoices();
}

/* ---- 对比 / 接力成员编辑（编辑已有任务时只读，避免破坏已派发任务） ---- */
function setCollabMode(mode) {
  const e = editing.value;
  if (!e || e._mode === "edit") return;
  e.collabMode = isCollabMode(mode) ? mode : "single";
  collabError.value = "";
  if ((e.collabMode === "compare" || e.collabMode === "relay") && !(e.collabMembers || []).length) {
    e.collabMembers = [
      normalizeFormMember({
        agent: e.agent,
        model: e.model,
        thought_level: e.thoughtLevel,
        thought_config_id: e.thoughtConfigId,
      }),
    ];
  }
}
function updateCollabMember(idx, patch) {
  const e = editing.value;
  if (!e || e._mode === "edit") return;
  const list = (e.collabMembers || []).slice();
  if (idx < 0 || idx >= list.length) return;
  list[idx] = { ...list[idx], ...patch };
  e.collabMembers = list;
  collabError.value = normalizeMembers(list).errors[0] || "";
}
function moveCollabMember(idx, dir) {
  const e = editing.value;
  if (!e || e._mode === "edit") return;
  e.collabMembers = moveMember(e.collabMembers, idx, dir);
}
function addCollabMember() {
  const e = editing.value;
  if (!e || e._mode === "edit") return;
  e.collabMembers = addMember(e.collabMembers);
}
function removeCollabMember(idx) {
  const e = editing.value;
  if (!e || e._mode === "edit") return;
  e.collabMembers = removeMember(e.collabMembers, idx);
  collabError.value = normalizeMembers(e.collabMembers).errors[0] || "";
}
function collabMembersForRpc() {
  return normalizeMembers(editing.value?.collabMembers).members.map(memberToRpc);
}
async function startNew() {
  if (editing.value) return;
  /* 记忆还没读回来（刚切项目 / 刚启动）就等一下，保证回填的是这个项目的选择 */
  if (proj.root && !memoryLoaded.value) await loadMemory(proj.root);
  autosaveNote.value = "";
  const usable = agents.value.filter((a) => a.exists && a.ok === true);
  const remembered = usable.find((a) => a.id === memory.value.default_agent);
  const agent = (remembered || usable[0])?.id || "";
  const pref = agentPref(agent);
  const lastCategory = String(memory.value.last_category || "").trim();
  /* 板块记忆只到 chip（指定板块 / Agent 决定），不记具体板块，从空选开始 */
  editing.value = {
    _mode: "new",
    id: "",
    category: lastCategory || "新增",
    title: "",
    goal: "",
    acceptanceText: "",
    acceptanceMode: "ai",
    acceptanceBusy: false,
    acceptanceError: "",
    agent,
    model: pref.model || "",
    thoughtLevel: pref.thought_level || "",
    sectorMode: memory.value.sector_mode === "agent" ? "agent" : "fixed",
    sectors: [],
    refs: [],
    contract_id: null,
    contract_version: 0,
    contract_clause: null,
    permissionPreset: memory.value.default_permission_preset || "supervised",
    collabMode: "single",
    collabMembers: [],
  };
  collabError.value = "";
  customMode.value = false;
  taskStep.value = 0;
  armEditDd();
  ensureModels(editing.value.agent);
}

/* ---- 编辑已有任务（可修改说明/验收/引用任务等） ---- */
function startEdit(t) {
  if (!t || !canEditTask(t)) return;
  setResult(t.id, null);
  autosaveNote.value = "";
  editing.value = {
    _mode: "edit",
    _base: { ...t },
    id: t.id,
    category: taskCategory(t),
    title: rawTaskTitle(t),
    goal: t.goal || "",
    acceptanceText: (t.acceptance || []).map((a) => a.text).join("\n"),
    acceptanceMode:
      t.acceptance_mode === "ai"
        ? "ai"
        : t.acceptance_mode === "manual"
          ? "manual"
          : (t.acceptance || []).length
            ? "manual"
            : "ai",
    acceptanceBusy: false,
    acceptanceError: "",
    agent: t.agent || "",
    model: t.model || "",
    thoughtLevel: t.thought_level || "",
    thoughtConfigId: t.thought_config_id || null,
    sectorMode: t.sector_mode || "fixed",
    sectors: taskSectors(t),
    refs: taskRefs(t),
    contract_id: t.contract_id || null,
    contract_version: t.contract_version || 0,
    contract_clause: t.contract_clause || null,
    permissionPreset: t.permission_preset || "supervised",
    collabMode: modeOfTask(t),
    collabMembers:
      modeOfTask(t) === "relay"
        ? relayPlanOf(t)
        : [
            normalizeFormMember({
              agent: t.agent,
              model: t.model,
              thought_level: t.thought_level,
              thought_config_id: t.thought_config_id,
            }),
          ],
  };
  collabError.value = "";
  customMode.value = false;
  taskStep.value = 0;
  armEditDd();
  ensureModels(t.agent);
}
const refCandidates = computed(() =>
  tasks.value.filter((t) => t.id !== editing.value?.id)
);
const selectedRefTasks = computed(() =>
  normRefs(editing.value?.refs).map(
    (id) => taskById(id) || { id, title: "已删除任务", status: "" }
  )
);
function isRefOn(id) {
  return (editing.value?.refs || []).includes(id);
}
function toggleRef(id) {
  if (!editing.value) return;
  const cur = normRefs(editing.value.refs);
  editing.value.refs = cur.includes(id) ? cur.filter((x) => x !== id) : [...cur, id];
}
function onCategoryBeforeInput(e) {
  if (e.target?.selected) e.preventDefault();
}
function onCategoryChange(e) {
  if (!editing.value) return;
  const v = String(e?.target?.value || "");
  if (!v) return;
  if (v === "__custom__") {
    customMode.value = true;
    editing.value.category = "";
  } else {
    customMode.value = false;
    editing.value.category = v;
  }
}
function hasDraftContent(e) {
  return !!(e && String(e.goal || "").trim());
}
function draftTask(e) {
  return buildDraftTask(e, { thoughtInfo });
}
let autosaveTimer = null;
let autosavePromise = null;
let autosaveQueued = false;
async function saveDraftNow(e, root) {
  const task = draftTask(e);
  const wasNew = !task.id;
  const list = await invokeSafe("task_upsert", { root, task }, TASK_PREP_TIMEOUT_MS, "保存任务超时，请重试");
  if (wasNew && list.length) e.id = list[0].id;
  if (proj.root === root) setTasks(list);
  if (e.id && typeof setTaskPermissionPreset === "function") {
    await setTaskPermissionPreset(e.id, e.permissionPreset || "supervised", root);
  }
  return list;
}

/* 串行执行暂存，避免连续输入时并发创建出多个草稿 */
function requestDraftSave() {
  autosaveQueued = true;
  if (!autosavePromise) {
    autosavePromise = (async () => {
      let ok = true;
      try {
        while (autosaveQueued) {
          autosaveQueued = false;
          const e = editing.value;
          if (!e || e._mode === "edit" || !hasDraftContent(e) || !proj.root) break;
          if (e.collabMode === "compare" || e.collabMode === "relay") break;
          autosaveNote.value = "自动暂存中…";
          await saveDraftNow(e, proj.root);
          autosaveNote.value = "已自动暂存";
        }
      } catch (err) {
        ok = false;
        autosaveNote.value = "";
        showError(err);
      } finally {
        autosavePromise = null;
      }
      return ok;
    })();
  }
  return autosavePromise;
}

function scheduleAutosave() {
  clearTimeout(autosaveTimer);
  autosaveTimer = null;
  if (!editing.value || editing.value._mode === "edit") return;
  if (editing.value.collabMode === "compare" || editing.value.collabMode === "relay") return;
  autosaveNote.value = "";
  autosaveTimer = setTimeout(() => {
    autosaveTimer = null;
    if (editing.value && editing.value._mode !== "edit" && hasDraftContent(editing.value)) {
      requestDraftSave();
    }
  }, 600);
}

async function cancelEdit() {
  const e = editing.value;
  if (!e) return;
  clearTimeout(autosaveTimer);
  autosaveTimer = null;
  if (!e._submitting && e._mode !== "edit" && hasDraftContent(e)) {
    await requestDraftSave();
  }
  editing.value = null;
  autosaveNote.value = "";
}
function setAcceptanceMode(mode) {
  const e = editing.value;
  if (!e) return;
  e.acceptanceMode = mode === "manual" ? "manual" : "ai";
  e.acceptanceError = "";
  if (e.acceptanceMode === "ai" && !String(e.acceptanceText || "").trim() && (String(e.goal || "").trim() || String(e.title || "").trim())) {
    void generateAcceptance();
  }
}
async function generateAcceptance(silent = false, target = null) {
  const e = target || editing.value;
  if (!e || e.acceptanceBusy) return false;
  if (!String(e.goal || "").trim() && !String(e.title || "").trim()) {
    e.acceptanceError = "请先填写标题或任务说明";
    return false;
  }
  e.acceptanceBusy = true;
  e.acceptanceError = "";
  try {
    const items = await invokeSafe("task_acceptance_generate", {
      root: proj.root,
      category: String(e.category || ""),
      title: String(e.title || "").trim(),
      goal: String(e.goal || "").trim(),
      sectors: (e.sectorMode || "fixed") === "agent" ? [] : e.sectors || [],
      agent: getAiHelperAgent() || e.agent || null,
    }, TASK_ACCEPTANCE_TIMEOUT_MS, "AI 生成验收标准超时，可切换到「手工填写」后重试");
    const lines = splitAcceptanceLines((Array.isArray(items) ? items : []).join("\n"))
      .filter((t, i, arr) => arr.indexOf(t) === i);
    e.acceptanceText = lines.join("\n");
    if (!silent) showSnackbar("已由 AI 生成验收标准");
    return lines.length > 0;
  } catch (err) {
    e.acceptanceError = String(err?.message || err || "AI 生成验收标准失败");
    return false;
  } finally {
    e.acceptanceBusy = false;
  }
}
async function ensureAiAcceptance(e) {
  if (!e || e.acceptanceMode === "manual" || String(e.acceptanceText || "").trim()) return true;
  const ok = await generateAcceptance(true, e);
  if (!ok) {
    const msg = e.acceptanceError || "AI 生成验收标准失败，可切换到「手工填写」";
    showError(msg);
    return false;
  }
  return true;
}
function closeEditing() {
  clearTimeout(autosaveTimer);
  autosaveTimer = null;
  editing.value = null;
  autosaveNote.value = "";
}

/* 批次返回的新候选合并进当前列表（按 id 去重） */
function mergeFreshTasks(fresh) {
  const freshList = Array.isArray(fresh) ? fresh : [];
  const ids = new Set(freshList.map((t) => t.id));
  setTasks([...tasks.value.filter((t) => !ids.has(t.id)), ...freshList]);
}

/* 对比模式：collab_batch 一次性生成 N 个候选；dispatch=true 并发派发，false 仅建草稿 */
async function submitCompare(e, dispatch) {
  try {
    const ok = await ensureAiAcceptance(e);
    if (!ok) {
      e._submitting = false;
      return;
    }
    const members = collabMembersForRpc();
    const res = await collabBatch(proj.root, draftTask(e), members, dispatch);
    const fresh = res?.tasks || [];
    mergeFreshTasks(fresh);
    e._submitting = false;
    closeEditing();
    if (fresh[0]) selectedId.value = fresh[0].id;
    showSnackbar(dispatch ? `已派发 ${fresh.length} 个候选任务` : `已保存 ${fresh.length} 个候选草稿`);
  } catch (err) {
    e._submitting = false;
    showError(err);
  }
}

/* 接力模式：先落单任务草稿，再带 relay_agents 顺序派发；仅保存时只落草稿 */
async function submitRelay(e, dispatch) {
  try {
    const ok = await ensureAiAcceptance(e);
    if (!ok) {
      e._submitting = false;
      return;
    }
    if (autosavePromise) await autosavePromise.catch(() => { });
    await saveDraftNow(e, proj.root);
    if (!e.id) throw new Error("保存任务失败，请重试");
    const t = taskById(e.id);
    if (!t) throw new Error("任务保存后未找到，请重试");
    const members = collabMembersForRpc();
    e._submitting = false;
    closeEditing();
    selectedId.value = t.id;
    if (dispatch) {
      await dispatch(t, false, { relayAgents: members });
    } else {
      showSnackbar("已保存接力草稿");
    }
  } catch (err) {
    e._submitting = false;
    showError(err);
  }
}

/* 弹窗只负责把任务落盘并立即关闭；AI 验收生成与派发/评估在后台继续，
   加载态记在任务 id 上，由详情区标题栏的操作按钮展示。 */
async function finishSubmitTask(e, id) {
  const root = proj.root;
  setDispatching(id, "save");
  try {
    const ok = await ensureAiAcceptance(e);
    if (!ok) {
      clearDispatching(id);
      return;
    }
    const list = await invokeSafe("task_upsert", { root, task: draftTask(e) }, TASK_PREP_TIMEOUT_MS, "保存任务超时，请重试");
    if (proj.root === root) setTasks(list);
  } catch (err) {
    clearDispatching(id);
    showError(err);
    return;
  }
  if (proj.root !== root) {
    clearDispatching(id);
    return;
  }
  const t = taskById(id);
  clearDispatching(id);
  if (!t) {
    showError("任务保存后未找到，请重试");
    return;
  }
  await dispatch(t);
}
async function saveNew() {
  const e = editing.value;
  if (!e || !editingCanSave.value || e._submitting) return;
  e._submitting = true;
  clearTimeout(autosaveTimer);
  autosaveTimer = null;
  rememberChoices();
  const isEdit = e._mode === "edit";
  const id = isEdit ? e.id : "";
  const newCat = String(e.category || "").trim();
  if (!isEdit && e.collabMode === "compare") {
    await submitCompare(e, true);
    return;
  }
  if (!isEdit && e.collabMode === "relay") {
    await submitRelay(e, true);
    return;
  }
  try {
    if (id) setDispatching(id, "save");
    if (isEdit) {
      const task = draftTask(e);
      const list = await invokeSafe("task_upsert", { root: proj.root, task }, TASK_PREP_TIMEOUT_MS, "保存修改超时，请重试");
      if (proj.root) setTasks(list);
    } else {
      if (autosavePromise) await autosavePromise.catch(() => { });
      await saveDraftNow(e, proj.root);
      if (!e.id && !tasks.value.length) throw new Error("保存任务失败，请重试");
      if (newCat) void saveMemory({ last_category: newCat });
    }
    const taskId = isEdit ? id : e.id || tasks.value[0]?.id || "";
    if (!taskId) throw new Error("保存任务失败，请重试");
    e._submitting = false;
    closeEditing();
    selectedId.value = taskId;
    void finishSubmitTask(e, taskId);
  } catch (err) {
    e._submitting = false;
    if (id) clearDispatching(id);
    showError(err);
  }
}

/* 仅保存草稿 / 修改，不派发也不评估 */
async function saveOnly() {
  const e = editing.value;
  if (!e || !editingCanSave.value || e._submitting) return;
  e._submitting = true;
  clearTimeout(autosaveTimer);
  autosaveTimer = null;
  rememberChoices();
  const isEdit = e._mode === "edit";
  const id = isEdit ? e.id : "";
  const newCat = String(e.category || "").trim();
  if (!isEdit && e.collabMode === "compare") {
    await submitCompare(e, false);
    return;
  }
  if (!isEdit && e.collabMode === "relay") {
    await submitRelay(e, false);
    return;
  }
  try {
    if (id) setDispatching(id, "save");
    if (isEdit) {
      const task = draftTask(e);
      const list = await invokeSafe("task_upsert", { root: proj.root, task }, TASK_PREP_TIMEOUT_MS, "保存修改超时，请重试");
      if (proj.root) setTasks(list);
      selectedId.value = task.id;
    } else {
      if (autosavePromise) await autosavePromise.catch(() => { });
      await saveDraftNow(e, proj.root);
      const taskId = e.id || tasks.value[0]?.id || "";
      if (!taskId) throw new Error("保存任务失败，请重试");
      selectedId.value = taskId;
      if (newCat) void saveMemory({ last_category: newCat });
    }
    e._submitting = false;
    closeEditing();
    showSnackbar(isEdit ? "已保存修改" : "已保存草稿");
  } catch (err) {
    e._submitting = false;
    showError(err);
  } finally {
    if (id) clearDispatching(id);
  }
}
watch(
  () =>
    editing.value
      ? JSON.stringify([
        editing.value.category,
        editing.value.title,
        editing.value.goal,
        editing.value.acceptanceText,
        editing.value.agent,
        editing.value.model,
        editing.value.thoughtLevel,
        editing.value.sectorMode,
        editing.value.sectors || [],
        editing.value.refs || [],
      ])
      : "",
  () => {
    if (editing.value && editing.value._mode !== "edit") scheduleAutosave();
  }
);

  onUnmounted(() => {
    clearTimeout(autosaveTimer);
    autosaveTimer = null;
    if (editing.value && editing.value._mode !== "edit" && hasDraftContent(editing.value)) {
      void requestDraftSave();
    }
  });

  return {
    root: proj.root,
    ensureModels,
    CATEGORIES,
    editing,
    editDdReady,
    armEditDd,
    autosaveNote,
    customMode,
    taskStep,
    sectorBlocks,
    isSectorOn,
    toggleSector,
    selectableAgents,
    editingCanSave,
    editCustomCategory,
    showCustomCategory,
    categorySelectValue,
    editIsInquiry,
    editContract,
    setEditContract,
    taskSteps,
    taskStepValid,
    taskStepMissing,
    nextStepBlocked,
    nextStepHint,
    focusMissingStep,
    focusFirstMissing,
    taskStepEnterable,
    setTaskStep,
    onTaskStepChange,
    editPrimaryAction,
    setPermissionPreset,
    rememberChoices,
    rememberTask,
    pickAgent,
    setSectorMode,
    setEditModel,
    setEditThought,
    startNew,
    startEdit,
    refCandidates,
    selectedRefTasks,
    isRefOn,
    toggleRef,
    onCategoryBeforeInput,
    onCategoryChange,
    hasDraftContent,
    splitAcceptanceLines,
    draftTask,
    collabError,
    collabMode,
    collabMembersValid,
    setCollabMode,
    updateCollabMember,
    moveCollabMember,
    addCollabMember,
    removeCollabMember,
    COLLAB_MODES,
    requestDraftSave,
    cancelEdit,
    setAcceptanceMode,
    generateAcceptance,
    ensureAiAcceptance,
    closeEditing,
    finishSubmitTask,
    saveNew,
    saveOnly,
  };
}
