import { computed, nextTick } from "vue";
import { invoke } from "../../lib/tauri.js";
import { showError, showSnackbar } from "../useSnackbar.js";
import { getAiHelperAgent } from "../../lib/aiHelper.js";
import { revealFormField } from "../../lib/formReveal.js";
import { isUnexecutedTask } from "../../lib/taskRules.js";

/* 契约编辑草稿：新建 / 编辑 / AI 生成 / 保存升版 / 审批 / 删除 / 联合验收 */
export function useContractEditor(S) {
  const editDirty = computed(() => {
    const e = S.editing.value;
    if (!e) return false;
    if (!e.locked) return true;
    if (!e._base) return true;
    return (
      String(e.title || "").trim() !== e._base.title ||
      String(e.goal || "").trim() !== e._base.goal ||
      String(e.body || "").trim() !== e._base.body ||
      S.clausesKey(e.clausesText) !== e._base.clauses
    );
  });

  function startNew() {
    if (!S.opStatus.value?.busy) S.clearOpStatus();
    S.editing.value = {
      _mode: "new",
      _base: null,
      locked: false,
      id: "",
      title: "",
      goal: "",
      body: "",
      clausesText: "",
      version: 0,
      status: "draft",
      generating: false,
      error: "",
      errorField: "", aiError: "",
    };
    S.editStep.value = 0;
  }
  function startEdit(c) {
    if (!S.opStatus.value?.busy) S.clearOpStatus();
    S.editing.value = {
      _mode: "edit",
      _base: S.contractSnapshot(c),
      locked: c.status === "locked",
      id: c.id,
      title: c.title,
      goal: c.goal || "",
      body: c.body || "",
      clausesText: S.clausesToForm(c.clauses),
      version: c.version || 0,
      status: c.status || "draft",
      generating: false,
      error: "",
      errorField: "", aiError: "",
    };
    S.editStep.value = 0;
  }

  async function generateContract() {
    const e = S.editing.value;
    if (!e) return;
    if (!e.goal.trim()) {
      e.aiError = "请先填写需求说明，再让 Agent 生成方案与契约";
      return;
    }
    e.aiError = "";
    S.generating.value = true;
    try {
      const c = await invoke("contract_generate", {
        root: S.root.value,
        title: e.title || "协作契约",
        goal: e.goal,
        agent: getAiHelperAgent() || null,
      });
      S.editing.value = {
        ...e,
        title: c.title || e.title,
        goal: c.goal || e.goal,
        body: c.body || "",
        clausesText: S.clausesToForm(c.clauses),
        aiError: "",
      };
      showSnackbar("已生成契约草稿，请核对后人工审批锁定");
    } catch (err) {
      e.aiError = String(err);
    } finally {
      S.generating.value = false;
    }
  }

  function reopenEditDraft(draft) {
    if (!draft) return;
    S.clearOpStatus();
    S.editing.value = draft;
    S.editStep.value = 0;
    draft.error = "";
    draft.errorField = "";
  }

  async function saveContract(rootEl = null) {
    const e = S.editing.value;
    if (!e || S.saving.value) return false;
    if (e.locked && !editDirty.value) return false;
    e.error = "";
    e.errorField = "";
    if (!String(e.title || "").trim()) {
      e.error = "请填写契约名称";
      e.errorField = "title";
      nextTick(() => revealFormField(rootEl, "title"));
      return false;
    }
    const clauses = S.formToClauses(e.clausesText);
    if (!String(e.body || "").trim() && !clauses.length) {
      e.error = "请填写方案正文或至少一条可检条款";
      e.errorField = "body";
      nextTick(() => revealFormField(rootEl, "body"));
      return false;
    }
    const locked = !!e.locked;
    const nextVersion = locked ? (e.version || 1) + 1 : 0;
    const targetRoot = S.root.value;
    const beforeId = e.id || "";
    /* 升版会顺带清理绑定旧版本的未执行任务（草稿 / 待审批），用于状态条反馈清理数量 */
    const stalePendingCount = locked && beforeId
      ? S.tasks.value.filter((t) => t.contract_id === beforeId && isUnexecutedTask(t)).length
      : 0;
    const item = {
      id: beforeId,
      title: e.title.trim(),
      goal: e.goal.trim(),
      body: e.body.trim(),
      clauses,
      version: nextVersion,
      status: locked ? "locked" : "draft",
    };
    /* 弹窗只负责配置：校验通过立即关闭，保存 / 升版进度与结果统一显示在详情页状态条 */
    S.editing.value = null;
    S.editStep.value = 0;
    S.saving.value = true;
    S.setOpStatus({
      contractId: beforeId || "__new__",
      busy: true,
      tone: "info",
      icon: "progress_activity",
      title: locked ? `正在保存并升版 v${nextVersion}` : "正在保存契约草稿",
      detail: `《${item.title}》`,
    });
    try {
      const list = await invoke("contract_save", { root: targetRoot, item });
      if (S.root.value !== targetRoot) return true;
      S.work.setContracts(list);
      const saved = beforeId
        ? (list || []).find((c) => c.id === beforeId)
        : (list || []).find((c) => c.title === item.title);
      const savedId = saved?.id || beforeId || "__new__";
      const savedTitle = saved?.title || item.title;
      if (saved) S.selectContract(saved.id);
      if (locked) {
        S.work.setVerify(savedId, null);
        S.patchOpStatus({
          contractId: savedId,
          title: `契约已升版为 v${saved?.version || nextVersion}`,
          detail: `《${savedTitle}》· 正在同步任务状态…`,
        });
        await Promise.all([
          S.work.refreshTasks(targetRoot),
          S.work.loadUnattended(targetRoot, { force: true }),
        ]);
      } else {
        await S.work.refreshVerify();
      }
      if (S.root.value !== targetRoot) return true;
      S.setOpStatus({
        contractId: savedId,
        busy: false,
        tone: "ok",
        icon: "check_circle",
        title: locked
          ? `契约《${savedTitle}》已升版为 v${saved?.version || nextVersion}`
          : "契约草稿已保存",
        detail: locked
          ? (stalePendingCount > 0
            ? `已清理 ${stalePendingCount} 个旧版未执行任务，可重新拆分并派发`
            : "已按新版本保存，可重新拆分并派发任务")
          : `《${savedTitle}》`,
        dismissible: true,
      });
      return true;
    } catch (err) {
      if (S.root.value === targetRoot) {
        const msg = String(err?.message || err || "保存失败，请重试");
        S.setOpStatus({
          contractId: beforeId || "__new__",
          busy: false,
          tone: "bad",
          icon: "error",
          title: locked ? "契约升版失败" : "契约保存失败",
          detail: `《${item.title}》：${msg}`,
          action: { label: "重新编辑", run: () => reopenEditDraft(e) },
          dismissible: true,
        });
      }
      return false;
    } finally {
      S.saving.value = false;
    }
  }

  async function approveContract(c) {
    if (c.status === "locked") {
      startEdit(c);
      return;
    }
    const r = S.root.value;
    try {
      await invoke("contract_approve", { root: r, id: c.id, version: 1 });
      showSnackbar(`契约《${c.title}》已审批并锁定 v1`);
      /* 契约状态与任务绑定关系都变了：刷新两份共享数据，任务页与协作组同时看到新版本 / 版本过期 */
      await Promise.all([
        S.work.refreshContracts(r),
        S.work.refreshTasks(r),
        S.work.loadUnattended(r, { force: true }),
      ]);
    } catch (err) {
      showError(err);
    }
  }

  async function removeContract() {
    const c = S.confirmDelete.value;
    if (!c) return;
    const r = S.root.value;
    const pendingCount = S.tasks.value.filter(
      (t) => t.contract_id === c.id && isUnexecutedTask(t)
    ).length;
    try {
      const list = await invoke("contract_delete", { root: r, id: c.id });
      S.confirmDelete.value = null;
      showSnackbar(
        pendingCount > 0 ? `已删除契约，并清理 ${pendingCount} 个未执行任务` : "已删除契约"
      );
      S.work.setContracts(list);
      S.selectContract(null);
      await Promise.all([S.work.refreshTasks(r), S.work.refreshVerify()]);
    } catch (err) {
      showError(err);
    }
  }

  async function runVerify() {
    const c = S.sel.value;
    if (!c) return;
    S.verifying.value = true;
    try {
      const res = await invoke("contract_verify", { root: S.root.value, id: c.id, agent: getAiHelperAgent() || null });
      S.verifyResult.value = res;
      S.work.setVerify(c.id, res);
      showSnackbar(res.passed ? "契约联合验收全部通过" : "发现违约条款，合并已被阻断");
    } catch (err) {
      showError(err);
    } finally {
      S.verifying.value = false;
    }
  }

  return {
    editDirty, startNew, startEdit, generateContract, reopenEditDraft,
    saveContract, approveContract, removeContract, runVerify,
  };
}
