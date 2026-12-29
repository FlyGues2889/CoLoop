import { ref, computed, watch, nextTick } from "vue";
import {
  CATEGORIES,
  isInquiryCategory,
  taskCategory,
  taskRefs,
  taskSectors,
} from "../../lib/taskRules.js";
import { buildSectorBlocks } from "../../sectorLayout.js";
import { taskStepsFor, taskStepValidOf, taskStepMissingOf } from "../../lib/taskDraft.js";
import { revealFormField } from "../../lib/formReveal.js";
import {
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
} from "../../lib/collabModes.js";

/* 新建 / 编辑任务弹窗：表单状态、选择器、三步校验与协作成员编辑 */
export function useTaskEditingState(opts, S) {
  const {
    info, agents, memory, memoryLoaded, loadMemory, saveMemory, agentPref,
    contractOf, canEditTask, rawTaskTitle, setResult, setTaskPermissionPreset,
    ensureModels, thoughtInfo,
  } = opts;

  S.editing = ref(null);
  /* 弹窗里的下拉：等宿主挂上再把选项塞进去，m3e-dropdown 才会回填选中项 */
  S.editDdReady = ref(false);
  S.autosaveNote = ref("");
  /* 对比 / 接力成员校验的就地错误文案；空串表示通过 */
  S.collabError = ref("");
  S.customMode = ref(false);
  S.taskStep = ref(0);

  function armEditDd() {
    S.editDdReady.value = false;
    nextTick(() => {
      S.editDdReady.value = true;
    });
  }
  const sectorBlocks = computed(() => buildSectorBlocks(info.value?.sectors || []));

  function isSectorOn(id) {
    return (S.editing.value?.sectors || []).includes(id);
  }
  function toggleSector(id) {
    if (!S.editing.value) return;
    const cur = S.editing.value.sectors || [];
    S.editing.value.sectors = cur.includes(id) ? cur.filter((x) => x !== id) : [...cur, id];
  }
  const selectableAgents = computed(() =>
    agents.value.filter((a) => a.exists && a.ok === true)
  );

  const collabMode = computed(() => {
    const e = S.editing.value;
    return isCollabMode(e?.collabMode) ? e.collabMode : "single";
  });
  const collabMembersValid = computed(() => {
    const e = S.editing.value;
    if (!e) return false;
    if (collabMode.value === "compare" || collabMode.value === "relay") {
      return membersValid(e.collabMembers);
    }
    return true;
  });
  const editingCanSave = computed(() => {
    const e = S.editing.value;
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
    const c = String(S.editing.value?.category || "").trim();
    return !!c && !CATEGORIES.includes(c);
  });
  const showCustomCategory = computed(() => S.customMode.value || editCustomCategory.value);
  const categorySelectValue = computed(() => {
    const c = String(S.editing.value?.category || "").trim();
    if (S.customMode.value) return "__custom__";
    if (c && CATEGORIES.includes(c)) return c;
    if (c) return "__custom__";
    return CATEGORIES[0] || "";
  });
  const editIsInquiry = computed(() => isInquiryCategory(S.editing.value?.category));
  const editContract = computed(() => contractOf(S.editing.value?.contract_id));
  function setEditContract(v) {
    const e = S.editing.value;
    if (!e || e._mode === "edit") return;
    const c = contractOf(!v || v === "__none__" ? null : v);
    e.contract_id = c?.id || null;
    e.contract_version = c?.version || 0;
  }
  const taskSteps = computed(() => taskStepsFor(editIsInquiry.value));
  /* 必填项校验：内容页需要分类或标题 + 任务说明；执行配置页需要已选择 Agent */
  function taskStepValid(idx) {
    const e = S.editing.value;
    if (idx === 1) {
      const mode = isCollabMode(e?.collabMode) ? e.collabMode : "single";
      if (mode === "compare" || mode === "relay") return membersValid(e?.collabMembers);
      if (mode === "collab") return false;
      return !!String(e?.agent || "").trim();
    }
    return taskStepValidOf(e, idx);
  }
  function taskStepMissing(idx) {
    const e = S.editing.value;
    if (idx === 1) {
      const mode = isCollabMode(e?.collabMode) ? e.collabMode : "single";
      if (mode === "compare") return S.collabError.value || "请至少配置 2 位对比成员";
      if (mode === "relay") return S.collabError.value || "请至少配置 2 位接力成员";
      if (mode === "collab") return "协作组任务请在协作组页面创建";
      return "请先选择 Agent";
    }
    return taskStepMissingOf(e, idx);
  }
  /* 定位某一步里第一个缺失的必填项，供底部按钮点击时滚动并强调 */
  function missingFieldOfStep(idx) {
    const e = S.editing.value;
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
    if (S.taskStep.value !== idx) S.taskStep.value = idx;
    nextTick(() => revealFormField(rootEl, field));
    return true;
  }
  function focusFirstMissing(rootEl) {
    if (!S.editing.value) return false;
    const idx = taskSteps.value.findIndex((_, i) => !taskStepValid(i));
    if (idx < 0) return false;
    return focusMissingStep(idx, rootEl);
  }
  const nextStepBlocked = computed(
    () => !!S.editing.value && S.taskStep.value < taskSteps.value.length - 1 && !taskStepValid(S.taskStep.value)
  );
  const nextStepHint = computed(() => taskStepMissing(S.taskStep.value));
  function taskStepEnterable(idx) {
    if (!Number.isFinite(idx) || idx < 0) return false;
    if (idx <= S.taskStep.value) return true;
    for (let i = S.taskStep.value; i < idx; i++) {
      if (!taskStepValid(i)) return false;
    }
    return true;
  }
  function setTaskStep(idx) {
    const max = taskSteps.value.length - 1;
    let target = Math.max(0, Math.min(max, idx));
    if (target > S.taskStep.value) {
      for (let i = S.taskStep.value; i < target; i++) {
        if (!taskStepValid(i)) {
          target = i;
          break;
        }
      }
    }
    S.taskStep.value = Math.max(0, Math.min(max, target));
  }
  function onTaskStepChange(e) {
    const tag = e.target?.tagName;
    let idx = NaN;
    if (tag === "M3E-STEPPER") idx = Number(e.target.selectedIndex);
    else if (tag === "M3E-STEP") idx = Number(e.target.index);
    if (Number.isFinite(idx) && idx >= 0) setTaskStep(idx);
  }
  watch(editIsInquiry, (inquiry) => {
    if (inquiry && S.taskStep.value >= taskSteps.value.length) setTaskStep(taskSteps.value.length - 1);
  });
  watch(
    () => !!S.editing.value,
    (open) => {
      if (!open) S.taskStep.value = 0;
    }
  );
  const editPrimaryAction = computed(() => {
    const e = S.editing.value;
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
    if (!S.editing.value) return;
    S.editing.value.permissionPreset = preset;
    if (S.editing.value.id) {
      if (typeof setTaskPermissionPreset === "function") {
        void setTaskPermissionPreset(S.editing.value.id, preset);
      }
    } else {
      /* 新任务：档位同时记为项目默认，下次新建任务沿用 */
      saveMemory({ default_permission_preset: preset });
    }
  }
  function rememberChoices() {
    const e = S.editing.value;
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
    S.editing.value.agent = a.id;
    const pref = agentPref(a.id);
    S.editing.value.model = pref.model || "";
    S.editing.value.thoughtLevel = pref.thought_level || "";
    ensureModels(a.id);
    rememberChoices();
  }

  function setSectorMode(mode) {
    if (!S.editing.value) return;
    S.editing.value.sectorMode = mode;
    rememberChoices();
  }

  function setEditModel(raw) {
    if (!S.editing.value) return;
    S.editing.value.model = opts.actualValue(raw);
    rememberChoices();
  }

  function setEditThought(raw) {
    if (!S.editing.value) return;
    S.editing.value.thoughtLevel = opts.actualValue(raw);
    rememberChoices();
  }

  /* ---- 对比 / 接力成员编辑（编辑已有任务时只读，避免破坏已派发任务） ---- */
  function setCollabMode(mode) {
    const e = S.editing.value;
    if (!e || e._mode === "edit") return;
    e.collabMode = isCollabMode(mode) ? mode : "single";
    S.collabError.value = "";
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
    const e = S.editing.value;
    if (!e || e._mode === "edit") return;
    const list = (e.collabMembers || []).slice();
    if (idx < 0 || idx >= list.length) return;
    list[idx] = { ...list[idx], ...patch };
    e.collabMembers = list;
    S.collabError.value = normalizeMembers(list).errors[0] || "";
  }
  function moveCollabMember(idx, dir) {
    const e = S.editing.value;
    if (!e || e._mode === "edit") return;
    e.collabMembers = moveMember(e.collabMembers, idx, dir);
  }
  function addCollabMember() {
    const e = S.editing.value;
    if (!e || e._mode === "edit") return;
    e.collabMembers = addMember(e.collabMembers);
  }
  function removeCollabMember(idx) {
    const e = S.editing.value;
    if (!e || e._mode === "edit") return;
    e.collabMembers = removeMember(e.collabMembers, idx);
    S.collabError.value = normalizeMembers(e.collabMembers).errors[0] || "";
  }
  function collabMembersForRpc() {
    return normalizeMembers(S.editing.value?.collabMembers).members.map(memberToRpc);
  }

  async function startNew() {
    if (S.editing.value) return;
    /* 记忆还没读回来（刚切项目 / 刚启动）就等一下，保证回填的是这个项目的选择 */
    if (opts.proj.root && !memoryLoaded.value) await loadMemory(opts.proj.root);
    S.autosaveNote.value = "";
    const usable = agents.value.filter((a) => a.exists && a.ok === true);
    const remembered = usable.find((a) => a.id === memory.value.default_agent);
    const agent = (remembered || usable[0])?.id || "";
    const pref = agentPref(agent);
    const lastCategory = String(memory.value.last_category || "").trim();
    /* 板块记忆只到 chip（指定板块 / Agent 决定），不记具体板块，从空选开始 */
    S.editing.value = {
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
    S.collabError.value = "";
    S.customMode.value = false;
    S.taskStep.value = 0;
    armEditDd();
    ensureModels(S.editing.value.agent);
  }

  /* ---- 编辑已有任务（可修改说明/验收/引用任务等） ---- */
  function startEdit(t) {
    if (!t || !canEditTask(t)) return;
    setResult(t.id, null);
    S.autosaveNote.value = "";
    S.editing.value = {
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
    S.collabError.value = "";
    S.customMode.value = false;
    S.taskStep.value = 0;
    armEditDd();
    ensureModels(t.agent);
  }

  return {
    armEditDd, sectorBlocks, isSectorOn, toggleSector, selectableAgents,
    collabMode, collabMembersValid, editingCanSave, editCustomCategory, showCustomCategory,
    categorySelectValue, editIsInquiry, editContract, setEditContract, taskSteps,
    taskStepValid, taskStepMissing, missingFieldOfStep, focusMissingStep, focusFirstMissing,
    nextStepBlocked, nextStepHint, taskStepEnterable, setTaskStep, onTaskStepChange,
    editPrimaryAction, setPermissionPreset, rememberChoices, rememberTask, pickAgent,
    setSectorMode, setEditModel, setEditThought,
    setCollabMode, updateCollabMember, moveCollabMember, addCollabMember, removeCollabMember,
    collabMembersForRpc, startNew, startEdit,
  };
}
