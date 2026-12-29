import { computed, watch, onUnmounted } from "vue";
import { normRefs } from "../../lib/taskRules.js";
import { splitAcceptanceLines, buildDraftTask } from "../../lib/taskDraft.js";
import { TASK_PREP_TIMEOUT_MS, invokeSafe } from "../useTaskActions.js";
import { showError, showSnackbar } from "../useSnackbar.js";
import { getAiHelperAgent } from "../../lib/aiHelper.js";
import { collabBatch } from "../../lib/collabRpc.js";

/* 新建 / 编辑任务弹窗：引用任务、草稿自动暂存、验收生成与最终提交 */
export function useTaskEditingSubmit(opts, S) {
  const {
    proj, tasks, memory, taskById, selectedId, setTasks, setDispatching,
    clearDispatching, dispatch, saveMemory, thoughtInfo,
  } = opts;

  /* 后端 AI 验收生成最多等待 90s 后回退本地模板；前端多留余量，且低于 RPC 层 150s 上限 */
  const TASK_ACCEPTANCE_TIMEOUT_MS = 120 * 1000;

  const refCandidates = computed(() =>
    tasks.value.filter((t) => t.id !== S.editing.value?.id)
  );
  const selectedRefTasks = computed(() =>
    normRefs(S.editing.value?.refs).map(
      (id) => taskById(id) || { id, title: "已删除任务", status: "" }
    )
  );
  function isRefOn(id) {
    return (S.editing.value?.refs || []).includes(id);
  }
  function toggleRef(id) {
    if (!S.editing.value) return;
    const cur = normRefs(S.editing.value.refs);
    S.editing.value.refs = cur.includes(id) ? cur.filter((x) => x !== id) : [...cur, id];
  }
  function onCategoryBeforeInput(e) {
    if (e.target?.selected) e.preventDefault();
  }
  function onCategoryChange(e) {
    if (!S.editing.value) return;
    const v = String(e?.target?.value || "");
    if (!v) return;
    if (v === "__custom__") {
      S.customMode.value = true;
      S.editing.value.category = "";
    } else {
      S.customMode.value = false;
      S.editing.value.category = v;
    }
  }
  function hasDraftContent(e) {
    return !!(e && String(e.goal || "").trim());
  }
  function draftTask(e) {
    return buildDraftTask(e, { thoughtInfo });
  }

  S.autosaveTimer = null;
  S.autosavePromise = null;
  S.autosaveQueued = false;
  async function saveDraftNow(e, root) {
    const task = draftTask(e);
    const wasNew = !task.id;
    const list = await invokeSafe("task_upsert", { root, task }, TASK_PREP_TIMEOUT_MS, "保存任务超时，请重试");
    if (wasNew && list.length) e.id = list[0].id;
    if (proj.root === root) setTasks(list);
    if (e.id && typeof opts.setTaskPermissionPreset === "function") {
      await opts.setTaskPermissionPreset(e.id, e.permissionPreset || "supervised", root);
    }
    return list;
  }

  /* 串行执行暂存，避免连续输入时并发创建出多个草稿 */
  function requestDraftSave() {
    S.autosaveQueued = true;
    if (!S.autosavePromise) {
      S.autosavePromise = (async () => {
        let ok = true;
        try {
          while (S.autosaveQueued) {
            S.autosaveQueued = false;
            const e = S.editing.value;
            if (!e || e._mode === "edit" || !hasDraftContent(e) || !proj.root) break;
            if (e.collabMode === "compare" || e.collabMode === "relay") break;
            S.autosaveNote.value = "自动暂存中…";
            await saveDraftNow(e, proj.root);
            S.autosaveNote.value = "已自动暂存";
          }
        } catch (err) {
          ok = false;
          S.autosaveNote.value = "";
          showError(err);
        } finally {
          S.autosavePromise = null;
        }
        return ok;
      })();
    }
    return S.autosavePromise;
  }

  function scheduleAutosave() {
    clearTimeout(S.autosaveTimer);
    S.autosaveTimer = null;
    if (!S.editing.value || S.editing.value._mode === "edit") return;
    if (S.editing.value.collabMode === "compare" || S.editing.value.collabMode === "relay") return;
    S.autosaveNote.value = "";
    S.autosaveTimer = setTimeout(() => {
      S.autosaveTimer = null;
      if (S.editing.value && S.editing.value._mode !== "edit" && hasDraftContent(S.editing.value)) {
        requestDraftSave();
      }
    }, 600);
  }

  async function cancelEdit() {
    const e = S.editing.value;
    if (!e) return;
    clearTimeout(S.autosaveTimer);
    S.autosaveTimer = null;
    if (!e._submitting && e._mode !== "edit" && hasDraftContent(e)) {
      await requestDraftSave();
    }
    S.editing.value = null;
    S.autosaveNote.value = "";
  }
  function setAcceptanceMode(mode) {
    const e = S.editing.value;
    if (!e) return;
    e.acceptanceMode = mode === "manual" ? "manual" : "ai";
    e.acceptanceError = "";
    if (e.acceptanceMode === "ai" && !String(e.acceptanceText || "").trim() && (String(e.goal || "").trim() || String(e.title || "").trim())) {
      void generateAcceptance();
    }
  }
  async function generateAcceptance(silent = false, target = null) {
    const e = target || S.editing.value;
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
    clearTimeout(S.autosaveTimer);
    S.autosaveTimer = null;
    S.editing.value = null;
    S.autosaveNote.value = "";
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
      const members = S.collabMembersForRpc();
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
      if (S.autosavePromise) await S.autosavePromise.catch(() => { });
      await saveDraftNow(e, proj.root);
      if (!e.id) throw new Error("保存任务失败，请重试");
      const t = taskById(e.id);
      if (!t) throw new Error("任务保存后未找到，请重试");
      const members = S.collabMembersForRpc();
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
    const e = S.editing.value;
    if (!e || !S.editingCanSave.value || e._submitting) return;
    e._submitting = true;
    clearTimeout(S.autosaveTimer);
    S.autosaveTimer = null;
    S.rememberChoices();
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
        if (S.autosavePromise) await S.autosavePromise.catch(() => { });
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
    const e = S.editing.value;
    if (!e || !S.editingCanSave.value || e._submitting) return;
    e._submitting = true;
    clearTimeout(S.autosaveTimer);
    S.autosaveTimer = null;
    S.rememberChoices();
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
        if (S.autosavePromise) await S.autosavePromise.catch(() => { });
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
      S.editing.value
        ? JSON.stringify([
          S.editing.value.category,
          S.editing.value.title,
          S.editing.value.goal,
          S.editing.value.acceptanceText,
          S.editing.value.agent,
          S.editing.value.model,
          S.editing.value.thoughtLevel,
          S.editing.value.sectorMode,
          S.editing.value.sectors || [],
          S.editing.value.refs || [],
        ])
        : "",
    () => {
      if (S.editing.value && S.editing.value._mode !== "edit") scheduleAutosave();
    }
  );

  onUnmounted(() => {
    clearTimeout(S.autosaveTimer);
    S.autosaveTimer = null;
    if (S.editing.value && S.editing.value._mode !== "edit" && hasDraftContent(S.editing.value)) {
      void requestDraftSave();
    }
  });

  return {
    refCandidates, selectedRefTasks, isRefOn, toggleRef,
    onCategoryBeforeInput, onCategoryChange,
    hasDraftContent, draftTask,
    requestDraftSave, cancelEdit, setAcceptanceMode, generateAcceptance, ensureAiAcceptance,
    closeEditing, finishSubmitTask, saveNew, saveOnly,
  };
}
