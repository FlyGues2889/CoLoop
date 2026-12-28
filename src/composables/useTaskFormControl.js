import { ref, computed, watch, nextTick } from "vue";
import { markdownToPlain } from "../lib/markdown.js";
import { CATEGORIES, isInquiryCategory, normRefs, taskCategory } from "../lib/taskRules.js";
import { buildSectorBlocks } from "../sectorLayout.js";
import { getAiHelperAgent } from "../lib/aiHelper.js";
import { showSnackbar } from "./useSnackbar.js";
import { invokeSafe } from "./useTaskActions.js";
import { revealFormField } from "../lib/formReveal.js";
import {
  CATEGORY_ICONS,
  splitAcceptanceLines,
  taskDisplayTitle,
  taskStepsFor,
  taskStepValidOf,
  taskStepMissingOf,
} from "../lib/taskDraft.js";

/* 后端 AI 验收生成最多等待 90s 后回退本地模板；前端多留余量，且低于 RPC 层 150s 上限 */
const TASK_ACCEPTANCE_TIMEOUT_MS = 120 * 1000;

/* 为任意表单行生成验收标准：普通 / 契约编辑 / 拆分批量共用。
   出错写回该行的 acceptanceError，由表单字段附近就地展示。 */
export async function generateAcceptanceForRow(row, deps, { silent = false, notify = false } = {}) {
  const e = row?.form;
  if (!e || e.acceptanceBusy) return false;
  if (!String(e.goal || "").trim() && !String(e.title || "").trim()) {
    e.acceptanceError = "请先填写标题或任务说明";
    return false;
  }
  e.acceptanceBusy = true;
  e.acceptanceError = "";
  try {
    const items = await invokeSafe(
      "task_acceptance_generate",
      {
        root: deps.root(),
        category: String(e.category || ""),
        title: String(e.title || "").trim(),
        goal: String(e.goal || "").trim(),
        sectors: (e.sectorMode || "fixed") === "agent" ? [] : e.sectors || [],
        agent: getAiHelperAgent() || e.agent || null,
      },
      TASK_ACCEPTANCE_TIMEOUT_MS,
      "AI 生成验收标准超时，可切换到「手工填写」后重试"
    );
    const lines = splitAcceptanceLines((Array.isArray(items) ? items : []).join("\n"))
      .filter((t, i, arr) => arr.indexOf(t) === i);
    e.acceptanceText = lines.join("\n");
    if (notify && !silent) showSnackbar("已由 AI 生成验收标准");
    return lines.length > 0;
  } catch (err) {
    e.acceptanceError = String(err?.message || err || "AI 生成验收标准失败");
    return false;
  } finally {
    e.acceptanceBusy = false;
  }
}

/* 单表单控制器：普通任务编辑弹窗使用 useTaskEditing，本控制器为协作组拆分 / 契约任务编辑提供
   与 TaskFormFields / TaskFormFooter 完全一致的字段状态与交互。 */
export function createTaskFormControl({ getActive, deps }) {
  const editDdReady = ref(false);
  const autosaveNote = ref("");
  const customModeRef = ref(false); // 仅在 active row 缺少 customMode 字段时兜底

  function rowOf() {
    return typeof getActive === "function" ? getActive() : null;
  }
  function formOf() {
    return rowOf()?.form || null;
  }
  function armEditDd() {
    editDdReady.value = false;
    nextTick(() => {
      editDdReady.value = true;
    });
  }
  function isCustomMode() {
    const r = rowOf();
    return r && "customMode" in r ? !!r.customMode : customModeRef.value;
  }
  function setCustomMode(v) {
    const r = rowOf();
    if (r && "customMode" in r) r.customMode = !!v;
    else customModeRef.value = !!v;
  }

  const editing = computed(() => formOf());
  const taskStep = computed({
    get: () => rowOf()?.step || 0,
    set: (v) => {
      const r = rowOf();
      if (r) r.step = Math.max(0, Number(v) || 0);
    },
  });
  const selectableAgents = computed(() =>
    (deps.agents.value || []).filter((a) => a.exists && a.ok === true)
  );
  const sectorBlocks = computed(() => buildSectorBlocks(deps.info.value?.sectors || []));
  const editIsInquiry = computed(() => isInquiryCategory(formOf()?.category));
  const taskSteps = computed(() => taskStepsFor(editIsInquiry.value));
  const editCustomCategory = computed(() => {
    const c = String(formOf()?.category || "").trim();
    return !!c && !CATEGORIES.includes(c);
  });
  const showCustomCategory = computed(() => isCustomMode() || editCustomCategory.value);
  const categorySelectValue = computed(() => {
    const c = String(formOf()?.category || "").trim();
    if (isCustomMode()) return "__custom__";
    if (c && CATEGORIES.includes(c)) return c;
    if (c) return "__custom__";
    return CATEGORIES[0] || "";
  });
  const editingCanSave = computed(() => {
    const e = formOf();
    return !!(
      e &&
      (String(e.category || "").trim().length > 0 || String(e.title || "").trim().length > 0) &&
      String(e.goal || "").trim().length > 0 &&
      String(e.agent || "").trim().length > 0
    );
  });
  function stepValidFor(idx) {
    const e = formOf();
    if (!e) return false;
    if (idx === 0 && rowOf()?.splitGoal && !String(e.title || "").trim()) return false;
    return taskStepValidOf(e, idx);
  }
  const nextStepBlocked = computed(() => {
    const e = formOf();
    return !!e && taskStep.value < taskSteps.value.length - 1 && !stepValidFor(taskStep.value);
  });
  const nextStepHint = computed(() => {
    const e = formOf();
    if (!e) return "";
    if (taskStep.value === 0 && rowOf()?.splitGoal && !String(e.title || "").trim()) {
      return "请先填写子任务标题";
    }
    return taskStepMissingOf(e, taskStep.value);
  });
  const editContract = computed(() => deps.contractOf?.(formOf()?.contract_id) || null);

  function taskStepValid(idx) {
    return stepValidFor(idx);
  }
  function taskStepMissing(idx) {
    const e = formOf();
    if (e && idx === 0 && rowOf()?.splitGoal && !String(e.title || "").trim()) {
      return "请先填写子任务标题";
    }
    return taskStepMissingOf(formOf(), idx);
  }
  function taskStepEnterable(idx) {
    if (!Number.isFinite(idx) || idx < 0) return false;
    if (idx <= taskStep.value) return true;
    for (let i = taskStep.value; i < idx; i++) {
      if (!taskStepValid(i)) return false;
    }
    return true;
  }
  /* 定位某一步里第一个缺失的必填项，供底部按钮点击时滚动并强调 */
  function missingFieldOfStep(idx) {
    const e = formOf();
    if (!e) return "";
    if (idx === 0) {
      if (rowOf()?.splitGoal && !String(e.title || "").trim()) return "title";
      if (!String(e.category || "").trim() && !String(e.title || "").trim()) return "category";
      if (!String(e.goal || "").trim()) return "goal";
    } else if (idx === 1 && !String(e.agent || "").trim()) {
      return "agent";
    }
    return "";
  }
  function focusMissingStep(idx, rootEl) {
    const field = missingFieldOfStep(idx);
    if (!field) return false;
    const r = rowOf();
    if (r && (r.step || 0) !== idx) r.step = idx;
    nextTick(() => revealFormField(rootEl, field));
    return true;
  }
  function focusFirstMissing(rootEl) {
    if (!formOf()) return false;
    const idx = taskSteps.value.findIndex((_, i) => !stepValidFor(i));
    if (idx < 0) return false;
    return focusMissingStep(idx, rootEl);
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

  function onCategoryBeforeInput(e) {
    if (e.target?.selected) e.preventDefault();
  }
  function onCategoryChange(e) {
    const f = formOf();
    if (!f) return;
    const v = String(e?.target?.value || "");
    if (!v) return;
    if (v === "__custom__") {
      setCustomMode(true);
      f.category = "";
    } else {
      setCustomMode(false);
      f.category = v;
    }
    clearFieldError("category");
  }
  function pickAgent(a) {
    const f = formOf();
    if (!f || !a || !(a.exists && a.ok === true)) return;
    f.agent = a.id;
    const pref = deps.agentPref?.(a.id) || {};
    f.model = pref.model || "";
    f.thoughtLevel = pref.thought_level || "";
    clearFieldError("agent");
    deps.ensureModels?.(a.id);
  }
  function setEditModel(raw) {
    const f = formOf();
    if (!f) return;
    f.model = deps.actualValue ? deps.actualValue(raw) : raw && raw !== "__default__" ? raw : "";
  }
  function setEditThought(raw) {
    const f = formOf();
    if (!f) return;
    f.thoughtLevel = deps.actualValue ? deps.actualValue(raw) : raw && raw !== "__default__" ? raw : "";
  }
  function setSectorMode(mode) {
    const f = formOf();
    if (!f) return;
    f.sectorMode = mode === "agent" ? "agent" : "fixed";
  }
  function isSectorOn(id) {
    return (formOf()?.sectors || []).includes(id);
  }
  function toggleSector(id) {
    const f = formOf();
    if (!f) return;
    const cur = f.sectors || [];
    f.sectors = cur.includes(id) ? cur.filter((x) => x !== id) : [...cur, id];
  }
  function setEditContract(v) {
    const f = formOf();
    if (!f || f._mode === "edit") return;
    const c = (deps.contracts.value || []).find((x) => x.id === v) || null;
    f.contract_id = c?.id || null;
    f.contract_version = c?.version || 0;
  }
  function clearFieldError(field) {
    const r = rowOf();
    const f = formOf();
    if (!r) return;
    if (r.fieldErrors && r.fieldErrors[field]) {
      r.fieldErrors = { ...r.fieldErrors, [field]: "" };
    }
    if (r.submitError) r.submitError = "";
    if (field === "acceptance" && f) f.acceptanceError = "";
  }
  function setGoalExtra(v) {
    const r = rowOf();
    if (!r?.form) return;
    r.form.goalExtra = String(v ?? "");
    const constraint = String(r.constraint || "").trim();
    const extra = r.form.goalExtra.trim();
    r.form.goal = [constraint, extra].filter(Boolean).join("\n\n");
    clearFieldError("goal");
  }
  function toggleUnattended(on) {
    const f = formOf();
    if (f) f.unattended = !!on;
  }
  async function generateAcceptance(silent = false) {
    const r = rowOf();
    if (!r) return false;
    return generateAcceptanceForRow(r, deps, { silent, notify: !silent });
  }
  function setAcceptanceMode(mode) {
    const f = formOf();
    if (!f) return;
    f.acceptanceMode = mode === "manual" ? "manual" : "ai";
    f.acceptanceError = "";
    if (
      f.acceptanceMode === "ai" &&
      !String(f.acceptanceText || "").trim() &&
      (String(f.goal || "").trim() || String(f.title || "").trim())
    ) {
      void generateAcceptance();
    }
  }

  const refCandidates = computed(() =>
    (deps.tasks.value || []).filter((t) => t.id !== formOf()?.id)
  );
  const selectedRefTasks = computed(() =>
    normRefs(formOf()?.refs).map(
      (id) => deps.taskById?.(id) || { id, title: "已删除任务", status: "" }
    )
  );
  function isRefOn(id) {
    return (formOf()?.refs || []).includes(id);
  }
  function toggleRef(id) {
    const f = formOf();
    if (!f) return;
    const cur = normRefs(f.refs);
    f.refs = cur.includes(id) ? cur.filter((x) => x !== id) : [...cur, id];
  }
  function refContent(t) {
    if (t?.title === "已删除任务") return "已删除任务";
    const raw = markdownToPlain(t?.goal || "").replace(/\s+/g, " ").trim();
    return raw || taskTitle(t);
  }
  function taskTitle(t) {
    return deps.taskTitle ? deps.taskTitle(t) : taskDisplayTitle(t);
  }

  return {
    CATEGORIES,
    CATEGORY_ICONS,
    editing,
    taskStep,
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
    sectorBlocks,
    isSectorOn,
    toggleSector,
    selectableAgents,
    agents: deps.agents,
    contracts: deps.contracts,
    editingCanSave,
    editCustomCategory,
    showCustomCategory,
    categorySelectValue,
    editIsInquiry,
    editContract,
    setEditContract,
    editDdReady,
    armEditDd,
    autosaveNote,
    onCategoryBeforeInput,
    onCategoryChange,
    pickAgent,
    setEditModel,
    setEditThought,
    setSectorMode,
    setAcceptanceMode,
    generateAcceptance,
    toggleUnattended,
    refCandidates,
    selectedRefTasks,
    isRefOn,
    toggleRef,
    refContent,
    taskTitle,
    statusOf: deps.statusOf,
    agentName: deps.agentName,
    taskCategory,
    DEFAULT_OPT: deps.DEFAULT_OPT,
    modelSelectOptions: deps.modelSelectOptions,
    thoughtSelectOptions: deps.thoughtSelectOptions,
    thoughtInfo: deps.thoughtInfo,
    thoughtOptions: deps.thoughtOptions,
    root: deps.root,
    ensureModels: deps.ensureModels,
    contractForm: true,
    splitGoal: computed(() => !!rowOf()?.splitGoal),
    contractInfo: computed(() => rowOf()?.contractInfo || null),
    goalConstraint: computed(() => rowOf()?.constraint || ""),
    fieldErrors: computed(() => rowOf()?.fieldErrors || {}),
    clearFieldError,
    setGoalExtra,
  };
}