import { ref, reactive, computed, nextTick } from "vue";
import { LEGACY_CATEGORY_TITLES, taskCategory, taskRefs, taskSectors } from "../lib/taskRules.js";
import { buildDraftTask } from "../lib/taskDraft.js";
import { showError, showSnackbar } from "./useSnackbar.js";
import { TASK_PREP_TIMEOUT_MS, invokeSafe } from "./useTaskActions.js";
import { createTaskFormControl, generateAcceptanceForRow } from "./useTaskFormControl.js";
import { fieldStepOf, flashElement, revealFormField } from "../lib/formReveal.js";

/* 协作组的任务表单状态：按契约拆分（多条款 / 同条款多子任务 / 批量完整编辑）与组内任务直接编辑。
   表单字段渲染复用 TaskFormFields，校验 / 落盘字段复用 lib/taskDraft.js。 */

function buildContractInfo(contract, clauseId) {
  const clause = (contract?.clauses || []).find((x) => x.id === clauseId) || null;
  return {
    title: contract?.title || "",
    version: contract?.version || 1,
    clause: clause?.id || clauseId || "",
    clauseTitle: clause?.title || "",
    owner: clause?.owner || "",
    assertion: clause?.assertion || "",
    body: String(contract?.body || contract?.goal || "").trim(),
  };
}

function buildConstraint(contract, clause) {
  const lines = [];
  if (!contract) return "";
  lines.push(`所属协作契约：《${contract.title || "未命名契约"}》v${contract.version || 1}`);
  if (clause) {
    lines.push(
      `负责条款：${clause.id || ""} ${clause.title || ""}${clause.owner ? `（归属：${clause.owner}）` : ""}`.trim()
    );
    if (clause.assertion) lines.push(`契约断言：${clause.assertion}`);
  }
  if (contract.goal) lines.push(`契约目标：${contract.goal}`);
  else if (contract.body) lines.push(`契约方案：${contract.body}`);
  return lines.join("\n");
}

function rawTaskTitle(t) {
  const title = String(t?.title || "").trim();
  if (!title || title === "未命名任务" || LEGACY_CATEGORY_TITLES.includes(title)) return "";
  return title;
}

function formSignature(form) {
  return JSON.stringify([
    form.category,
    form.title,
    form.goal,
    form.acceptanceText,
    form.acceptanceMode,
    form.agent,
    form.model,
    form.thoughtLevel,
    form.sectorMode,
    form.sectors || [],
    form.refs || [],
    form.unattended,
  ]);
}

export function useContractTaskForms(deps) {
  let seq = 0;
  const splitFor = ref(null);
  const splitRows = ref([]);
  const splitClauses = ref([]);
  const splitActiveIdx = ref(0);
  const splitError = ref("");
  const splitStage = ref("");
  const splitting = ref(false);
  const confirmDiscardSplit = ref(false);
  const splitBaseline = ref({ keys: [], sigs: [] });

  const editRow = ref(null);
  const editError = ref("");
  const editSaving = ref(false);

  function usableAgents() {
    return (deps.agents.value || []).filter((a) => a.exists && a.ok === true);
  }
  function defaultAgentForIndex(i) {
    const list = usableAgents();
    return list[i % Math.max(1, list.length)]?.id || "";
  }
  function prefOfAgent(id) {
    return deps.agentPref?.(id) || {};
  }

  const controlDeps = {
    root: () => deps.root.value,
    agents: deps.agents,
    info: deps.info,
    tasks: deps.tasks,
    contracts: deps.contracts,
    taskById: deps.taskById,
    contractOf: deps.contractOf,
    statusOf: deps.statusOf,
    taskTitle: deps.taskTitle,
    agentName: deps.agentName,
    agentPref: deps.agentPref,
    ensureModels: deps.models.ensureModels,
    DEFAULT_OPT: deps.models.DEFAULT_OPT,
    modelSelectOptions: deps.models.modelSelectOptions,
    thoughtSelectOptions: deps.models.thoughtSelectOptions,
    thoughtInfo: deps.models.thoughtInfo,
    thoughtOptions: deps.models.thoughtOptions,
    actualValue: deps.models.actualValue,
  };

  const splitActiveRow = computed(() => splitRows.value[splitActiveIdx.value] || null);
  const splitControl = createTaskFormControl({
    getActive: () => splitActiveRow.value,
    deps: controlDeps,
  });
  const splitCtx = reactive(splitControl);

  const editControl = createTaskFormControl({
    getActive: () => editRow.value,
    deps: controlDeps,
  });
  const editCtx = reactive(editControl);

  const splitGroups = computed(() =>
    splitClauses.value.map((cl) => ({
      ...cl,
      rows: splitRows.value
        .map((row, index) => ({ row, index }))
        .filter((x) => x.row.clauseId === cl.id),
    }))
  );

  const splitDirty = computed(() => {
    if (!splitFor.value) return false;
    const base = splitBaseline.value;
    const rows = splitRows.value;
    if (rows.length !== base.keys.length) return true;
    for (let i = 0; i < rows.length; i++) {
      if (rows[i].key !== base.keys[i]) return true;
      if (formSignature(rows[i].form) !== base.sigs[i]) return true;
    }
    return false;
  });

  function makeSplitRow(c, clause, globalIndex, { clauseCount = 0 } = {}) {
    const constraint = buildConstraint(c, clause);
    const agent = defaultAgentForIndex(globalIndex);
    const pref = prefOfAgent(agent);
    const title =
      clauseCount === 0
        ? `${clause.title || clause.id}：${clause.assertion || clause.owner}`.slice(0, 60)
        : `${clause.title || c.title || "子任务"} · 子任务 ${clauseCount + 1}`.slice(0, 60);
    const form = {
      _mode: "new",
      _base: null,
      id: "",
      category: "新增",
      title,
      goalExtra: "",
      goal: constraint,
      acceptanceText: "",
      acceptanceMode: "ai",
      acceptanceBusy: false,
      acceptanceError: "",
      agent,
      model: pref.model || "",
      thoughtLevel: pref.thought_level || "",
      thoughtConfigId: null,
      sectorMode: deps.memory.value?.sector_mode === "agent" ? "agent" : "fixed",
      sectors: [],
      refs: [],
      contract_id: c.id,
      contract_version: c.version || 1,
      contract_clause: clause.id || null,
      unattended: deps.memory.value?.unattended === true,
      status: "draft",
    };
    return {
      key: `split-${++seq}`,
      clauseId: clause.id,
      enabled: true,
      step: 0,
      customMode: false,
      constraint,
      splitGoal: true,
      contractInfo: buildContractInfo(c, clause.id),
      fieldErrors: {},
      submitError: "",
      form,
    };
  }

  function snapshotBaseline() {
    splitBaseline.value = {
      keys: splitRows.value.map((r) => r.key),
      sigs: splitRows.value.map((r) => formSignature(r.form)),
    };
  }

  function resetSplit() {
    splitFor.value = null;
    splitRows.value = [];
    splitClauses.value = [];
    splitActiveIdx.value = 0;
    splitError.value = "";
    splitStage.value = "";
    confirmDiscardSplit.value = false;
    splitBaseline.value = { keys: [], sigs: [] };
  }

  function openSplit(c) {
    if (!c) return;
    if (c.status !== "locked") {
      showError("请先审批锁定契约，再拆分任务");
      return;
    }
    editRow.value = null;
    editError.value = "";
    void deps.loadMemory?.(deps.root.value);
    splitFor.value = c;
    splitError.value = "";
    splitStage.value = "";
    confirmDiscardSplit.value = false;
    const clauses = (c.clauses || []).length
      ? c.clauses.map((cl, i) => ({
          id: cl.id || `C${i + 1}`,
          title: cl.title || "",
          owner: cl.owner || "",
          assertion: cl.assertion || "",
        }))
      : [{ id: "C1", title: "待补充条款", owner: "", assertion: "" }];
    splitClauses.value = clauses;
    const rows = [];
    clauses.forEach((cl, i) => rows.push(makeSplitRow(c, cl, i, { clauseCount: 0 })));
    splitRows.value = rows;
    splitActiveIdx.value = 0;
    snapshotBaseline();
    nextTick(() => {
      splitControl.armEditDd();
      for (const r of rows) if (r.form.agent) deps.models.ensureModels(r.form.agent);
    });
  }

  function selectSplitRow(index) {
    if (index < 0 || index >= splitRows.value.length) return;
    splitActiveIdx.value = index;
    splitError.value = "";
    nextTick(() => splitControl.armEditDd());
  }
  function selectRowByRef(row) {
    const idx = splitRows.value.findIndex((x) => x.key === row.key);
    if (idx >= 0) splitActiveIdx.value = idx;
    nextTick(() => splitControl.armEditDd());
  }

  function addSplitRow(clauseId) {
    if (splitting.value) return;
    const c = splitFor.value;
    const clause = splitClauses.value.find((x) => x.id === clauseId);
    if (!c || !clause) return;
    const count = splitRows.value.filter((r) => r.clauseId === clauseId).length;
    const row = makeSplitRow(c, clause, splitRows.value.length, { clauseCount: count });
    splitRows.value.push(row);
    splitActiveIdx.value = splitRows.value.length - 1;
    splitError.value = "";
    nextTick(() => {
      splitControl.armEditDd();
      if (row.form.agent) deps.models.ensureModels(row.form.agent);
    });
  }

  function removeSplitRow(row) {
    if (!row) return;
    const idx = splitRows.value.findIndex((x) => x.key === row.key);
    if (idx < 0) return;
    splitRows.value = splitRows.value.filter((x) => x.key !== row.key);
    if (!splitRows.value.length) splitActiveIdx.value = 0;
    else splitActiveIdx.value = Math.min(idx, splitRows.value.length - 1);
    splitError.value = "";
    nextTick(() => splitControl.armEditDd());
  }

  function toggleSplitEnabled(row, checked) {
    if (!row || splitting.value) return;
    row.enabled = !!checked;
    if (!row.enabled) {
      row.fieldErrors = {};
      row.submitError = "";
      if (row.form) row.form.acceptanceError = "";
    }
    splitError.value = "";
  }

  function splitErrorField(row) {
    if (!row) return "";
    const errs = row.fieldErrors || {};
    const key = ["category", "title", "goal", "acceptance", "agent"].find((k) => errs[k]);
    if (key) return key;
    if (row.form?.acceptanceError) return "acceptance";
    return "";
  }

  function rowErrorText(row) {
    if (!row) return "";
    const errs = row.fieldErrors || {};
    const first = ["title", "goal", "category", "agent", "acceptance", "submit"]
      .map((k) => errs[k])
      .find(Boolean);
    return first || row.form?.acceptanceError || row.submitError || "";
  }

  function validateSplitRow(row) {
    const f = row.form;
    const errors = {};
    if (!String(f.title || "").trim()) errors.title = "请填写子任务标题";
    if (!String(f.category || "").trim()) errors.category = "请选择或填写分类";
    if (!String(f.goal || "").trim()) errors.goal = "请填写任务补充说明";
    if (!String(f.agent || "").trim()) errors.agent = "请选择执行 Agent";
    row.fieldErrors = errors;
    return !Object.keys(errors).length && !f.acceptanceError;
  }

  function requestCloseSplit() {
    if (splitting.value) return;
    if (splitDirty.value) confirmDiscardSplit.value = true;
    else resetSplit();
  }
  function closeSplitNow() {
    resetSplit();
  }

  async function submitSplit({ root = null, pane = null } = {}) {
    const c = splitFor.value;
    if (!c || splitting.value) return;
    const enabled = splitRows.value.filter((r) => r.enabled);
    splitError.value = "";
    if (!enabled.length) {
      flashElement(pane, "split-attention", 1600);
      return;
    }
    for (const r of splitRows.value) {
      r.submitError = "";
      if (r.enabled) {
        r.fieldErrors = {};
        r.form.acceptanceError = "";
      }
    }
    let bad = null;
    for (const r of enabled) {
      if (!validateSplitRow(r) && !bad) bad = r;
    }
    if (bad) {
      selectRowByRef(bad);
      const field = splitErrorField(bad) || "title";
      bad.step = fieldStepOf(field);
      nextTick(() => revealFormField(root, field));
      return;
    }
    splitting.value = true;
    let created = 0;
    try {
      /* 先统一生成 AI 验收标准：任一失败则不创建任何任务，避免半途留下缺验收的草稿 */
      const pendingAcceptance = enabled.filter(
        (r) => r.form.acceptanceMode !== "manual" && !String(r.form.acceptanceText || "").trim()
      );
      for (let i = 0; i < pendingAcceptance.length; i++) {
        const r = pendingAcceptance[i];
        splitStage.value = `正在生成验收标准（${i + 1}/${pendingAcceptance.length}）…`;
        selectRowByRef(r);
        const ok = await generateAcceptanceForRow(r, controlDeps, { silent: true });
        if (!ok) {
          splitError.value = `「${r.form.title || "未命名"}」的验收标准生成失败，可切换到手工填写后重试`;
          selectRowByRef(r);
          r.step = 0;
          nextTick(() => revealFormField(root, "acceptance"));
          return;
        }
      }
      splitStage.value = "正在创建子任务…";
      for (const r of enabled) {
        const f = r.form;
        try {
          const task = buildDraftTask(f, { thoughtInfo: deps.models.thoughtInfo });
          const list = await invokeSafe(
            "task_upsert",
            { root: deps.root.value, task },
            TASK_PREP_TIMEOUT_MS,
            "保存子任务超时，请重试"
          );
          deps.applyTaskList(list, deps.root.value);
          const newId = list[0]?.id;
          if (newId && f.unattended) {
            await deps.syncUnattended(deps.root.value, newId, true);
          }
          created += 1;
          splitRows.value = splitRows.value.filter((x) => x.key !== r.key);
          if (splitActiveIdx.value >= splitRows.value.length) {
            splitActiveIdx.value = Math.max(0, splitRows.value.length - 1);
          }
        } catch (err) {
          const msg = String(err?.message || err || "创建失败");
          r.submitError = msg;
          r.fieldErrors = { ...(r.fieldErrors || {}), submit: msg };
          selectRowByRef(r);
          splitError.value = `已创建 ${created} 个，创建「${f.title || "未命名"}」失败：${msg}`;
          return;
        }
      }
      if (created === enabled.length) {
        resetSplit();
        showSnackbar(`已按契约创建 ${created} 个草稿任务`);
      }
    } finally {
      splitting.value = false;
      splitStage.value = "";
    }
  }

  /* ---- 协作组内直接编辑 ---- */
  function canEditTask(t) {
    if (!t || t.status === "running") return false;
    if (["merged", "completed"].includes(t.status)) return false;
    if (deps.isTaskBusy?.(t.id)) return false;
    return true;
  }

  function startEditTask(t) {
    if (!canEditTask(t)) return;
    const contract = deps.contractOf?.(t.contract_id);
    const contractInfo = contract ? buildContractInfo(contract, t.contract_clause) : null;
    const form = {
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
      unattended: (deps.unattendedIds?.value || []).includes(t.id),
      status: t.status || "draft",
    };
    splitFor.value = null;
    splitRows.value = [];
    splitClauses.value = [];
    confirmDiscardSplit.value = false;
    editError.value = "";
    editRow.value = {
      form,
      step: 0,
      customMode: false,
      splitGoal: false,
      contractInfo,
      constraint: "",
      fieldErrors: {},
    };
    nextTick(() => {
      editControl.armEditDd();
      if (form.agent) deps.models.ensureModels(form.agent);
    });
  }

  function cancelEditTask() {
    if (editSaving.value) return;
    editRow.value = null;
    editError.value = "";
  }

  async function saveEditTask(rootEl = null) {
    const row = editRow.value;
    if (!row || editSaving.value) return;
    const f = row.form;
    const errors = {};
    if (!String(f.title || "").trim() && !String(f.category || "").trim()) {
      errors.title = "请填写标题或分类";
    }
    if (!String(f.goal || "").trim()) errors.goal = "请填写任务说明";
    if (!String(f.agent || "").trim()) errors.agent = "请选择执行 Agent";
    row.fieldErrors = errors;
    if (Object.keys(errors).length) {
      editError.value = "";
      const field = ["title", "goal", "agent"].find((k) => errors[k]) || "title";
      row.step = fieldStepOf(field);
      nextTick(() => revealFormField(rootEl, field));
      return;
    }
    editSaving.value = true;
    editError.value = "";
    try {
      const task = buildDraftTask(f, { thoughtInfo: deps.models.thoughtInfo });
      const list = await invokeSafe(
        "task_upsert",
        { root: deps.root.value, task },
        TASK_PREP_TIMEOUT_MS,
        "保存修改超时，请重试"
      );
      deps.applyTaskList(list, deps.root.value);
      if (task.id) await deps.syncUnattended(deps.root.value, task.id, !!f.unattended);
      editRow.value = null;
      showSnackbar("已保存修改");
    } catch (err) {
      editError.value = String(err?.message || err || "保存失败，请重试");
    } finally {
      editSaving.value = false;
    }
  }

  function resetForms() {
    resetSplit();
    editRow.value = null;
    editError.value = "";
  }

  return {
    splitFor,
    splitRows,
    splitClauses,
    splitGroups,
    splitActiveIdx,
    splitActiveRow,
    splitCtx,
    splitError,
    splitStage,
    splitting,
    splitDirty,
    confirmDiscardSplit,
    openSplit,
    requestCloseSplit,
    closeSplitNow,
    selectSplitRow,
    addSplitRow,
    removeSplitRow,
    toggleSplitEnabled,
    submitSplit,
    rowErrorText,
    editRow,
    editCtx,
    editError,
    editSaving,
    canEditTask,
    startEditTask,
    cancelEditTask,
    saveEditTask,
    resetForms,
  };
}

export { buildContractInfo, buildConstraint, rawTaskTitle, formSignature };