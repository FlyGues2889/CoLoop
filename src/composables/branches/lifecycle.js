import { watch, onActivated, onDeactivated } from "vue";
import { invoke } from "../../lib/tauri.js";
import { showError, showSnackbar } from "../useSnackbar.js";
import { entryOf } from "../useProjectScan.js";

/* 分支视图：合并 / 删除 / 标记完成动作，以及监听、KeepAlive 生命周期 */
export function useBranchesLifecycle(S) {
  const {
    proj, pre, merging, deleting, gateWarn, mergeDlg, resolveStates,
    selectedKey, tasks, filter, search, memory, info,
  } = S;

  async function gateConfiguredNow() {
    try {
      const c = await invoke("gate_config_get", { root: proj.root });
      return !!(String(c?.test_command || "").trim() || String(c?.lint_command || "").trim());
    } catch (_) {
      return false;
    }
  }

  async function mergeBranch(branch, opt = null) {
    if (merging.value || deleting.value) return;
    const reason = S.mergeBlockReason(branch);
    if (reason) {
      showError(reason);
      return;
    }
    // 任务分支未配置验证命令：先弹警告确认，用户确认后带 allow_unconfigured_gate 继续
    if (!opt?.allow_unconfigured_gate && S.taskFor(branch) && !(await gateConfiguredNow())) {
      gateWarn.value = { branch, opt };
      return;
    }
    merging.value = branch;
    try {
      const plan = await invoke("branch_merge_plan", { root: proj.root, branch });
      pre.value = {
        ...pre.value,
        [branch]: {
          loading: false,
          clean: !(plan.conflicts || []).length && !plan.conflict_message,
          conflicts: plan.conflicts || [],
          message: plan.conflict_message || "",
        },
      };
      if ((plan.conflicts || []).length || plan.conflict_message) {
        const conflicts = (plan.conflicts || []).join("、");
        showError(`已中止合并：${plan.conflict_message || "冲突预检未通过"}${conflicts ? `（${conflicts}）` : ""}`);
        return;
      }
      if ((plan.overlap || []).length && !opt) {
        mergeDlg.value = {
          branch,
          overlap: plan.overlap,
          other_dirty: S.otherDirtyOfPlan(plan),
          allow_unconfigured_gate: !!opt?.allow_unconfigured_gate,
        };
        return;
      }
      const res = await invoke("branch_merge_run", {
        root: proj.root,
        branch,
        opt: opt || undefined,
      });
      showSnackbar(res.message);
      selectedKey.value = "";
      mergeDlg.value = null;
      resolveStates.value = {};
      S.stopResolvePoll();
      await S.refresh({ recheck: true });
    } catch (e) {
      const block = S.dirtyBlockOf(e);
      if (block) {
        mergeDlg.value = {
          branch,
          overlap: block.overlap,
          other_dirty: block.other_dirty || [],
          allow_unconfigured_gate: !!opt?.allow_unconfigured_gate,
        };
        if (opt) showError("主工作区改动有变化，请重新选择处理方式");
      } else {
        showError(e);
      }
    } finally {
      merging.value = null;
    }
  }

  function confirmMergeDirty(payload) {
    const dlg = mergeDlg.value;
    if (!dlg) return;
    mergeDlg.value = null;
    const next = { ...(payload || {}) };
    if (dlg.allow_unconfigured_gate) next.allow_unconfigured_gate = true;
    mergeBranch(dlg.branch, next);
  }

  function confirmGateWarn() {
    const w = gateWarn.value;
    if (!w) return;
    gateWarn.value = null;
    mergeBranch(w.branch, { ...(w.opt || {}), allow_unconfigured_gate: true });
  }

  async function markCompleteBranch(branch) {
    if (!branch || S.isCompleting(branch)) return;
    S.setCompleting(branch, true);
    try {
      const res = await invoke("branch_mark_complete", { root: proj.root, branch });
      showSnackbar(res.message || `已标记完成：${branch}`);
      await S.refresh({ recheck: true });
    } catch (e) {
      showError(e);
    } finally {
      S.setCompleting(branch, false);
    }
  }

  async function markCompleteTask(t) {
    if (!t || !S.canMarkComplete(t.status) || S.isCompleting(t.id)) return;
    S.setCompleting(t.id, true);
    try {
      const res = await invoke("task_mark_complete", { root: proj.root, id: t.id });
      showSnackbar(`「${res.title || S.taskTitle(t)}」已标记完成`);
      await S.refresh({ recheck: true });
    } catch (e) {
      showError(e);
    } finally {
      S.setCompleting(t.id, false);
    }
  }

  function askDelete(branch) {
    if (!branch) return;
    S.confirmDel.value = { branch };
  }

  async function removeBranch(force) {
    const branch = S.confirmDel.value?.branch;
    if (!branch || deleting.value) return;
    S.confirmDel.value = null;
    deleting.value = branch;
    try {
      const res = await invoke("branch_delete_run", { root: proj.root, branch, force });
      showSnackbar(res.message);
      selectedKey.value = "";
      await S.refresh({ recheck: true });
    } catch (e) {
      showError(e);
    } finally {
      deleting.value = null;
    }
  }

  /* ---------- 监听与初始化 ---------- */
  watch(
    () => S.selBranchName.value,
    async (b) => {
      if (!b) return;
      S.refreshResolveState(b);
      if (info.value?.is_git && !pre.value[b]) await S.precheckOne(b, proj.root);
    }
  );

  watch(
    () => S.sel.value?.key,
    (k) => {
      S.flags.graphSeq++;
      S.flags.detailSeq++;
      S.flags.wsSeq++;
      S.selectedCommit.value = "";
      S.commitDetail.value = null;
      S.graphState.value = { loading: false, error: "", commits: [], extended: false, key: "" };
      S.graphScope.value = "branch";
      S.selectedChange.value = null;
      S.commitMessage.value = "";
      S.stashNote.value = "";
      S.wsBusy.value = {};
      if (!k) return;
      if (!S.selTabs.value.some((t) => t.id === S.activeTab.value)) S.activeTab.value = "overview";
      if (S.activeTab.value === "graph") S.loadGraph();
    }
  );

  watch(
    () => {
      const b = S.sel.value?.kind === "branch" ? S.sel.value.ref : null;
      return b ? `${b.name}|${b.ahead}|${b.subject}|${b.hash}` : "";
    },
    (sig, prev) => {
      if (!sig || !prev || sig === prev) return;
      const name = sig.split("|")[0];
      if (name === prev.split("|")[0] && S.activeTab.value === "graph") S.loadGraph({ force: true });
    }
  );

  watch([filter, () => search.value.trim()], () => {
    S.resetSectionLimits();
    const first = S.visibleSections.value[0]?.items[0];
    selectedKey.value = first ? first.key : "";
  });

  watch(
    memory,
    (m) => {
      const f = S.normFilter(m?.branch_filter);
      if (f && f !== filter.value) filter.value = f;
    },
    { immediate: true }
  );

  watch(
    () => proj.root,
    (r) => {
      selectedKey.value = "";
      S.resetSectionLimits();
      pre.value = {};
      S.gateRunning.value = {};
      S.gateDlg.value = false;
      mergeDlg.value = null;
      resolveStates.value = {};
      S.stopResolvePoll();
      S.flags.gitReqSeq++;
      S.gitOverview.value = { extended: false, refs: [], state: null, error: "" };
      S.gitLoading.value = false;
      S.flags.graphSeq++;
      S.flags.detailSeq++;
      S.flags.wsSeq++;
      S.graphState.value = { loading: false, error: "", commits: [], extended: false, key: "" };
      S.selectedCommit.value = "";
      S.commitDetail.value = null;
      S.graphScope.value = "branch";
      S.activeTab.value = "overview";
      S.selectedChange.value = null;
      S.commitMessage.value = "";
      S.stashNote.value = "";
      S.wsBusy.value = {};
      S.branchDlg.value = null;
      S.renameDlg.value = null;
      S.tagDlg.value = null;
      S.tagDelDlg.value = null;
      S.discardTarget.value = null;
      S.stashDropDlg.value = null;
      S.confirmGit.value = null;
      S.resetDlg.value = null;
      S.dispatchFor.value = null;
      S.taskActions.reset();
      S.taskHub.invalidate();
      S.loadAgents();
      S.loadGateCfg(r);
      const cached = entryOf(r);
      if (cached) S.applySnap(cached);
      else {
        info.value = null;
        tasks.value = [];
      }
      S.refresh();
    },
    { immediate: true }
  );

  watch(
    () => entryOf(proj.root),
    async (snap) => {
      if (!snap || S.flags.syncing || !S.flags.pageActive) return;
      const sig = JSON.stringify(snap.info || null);
      const changed = sig !== S.flags.lastGitSig;
      S.flags.lastGitSig = sig;
      S.applySnap(snap);
      await S.syncChecks();
      S.ensureSelection();
      S.refreshResolveState(S.selBranchName.value);
      /* 只有仓库信息真的变了（提交/切分支/文件变动）才重新拉 git 概览，普通任务轮询不再重复请求 */
      if (changed) S.loadGitData(true);
    }
  );

  /* 被 KeepAlive 缓存：离开页面时停掉后台轮询刷新，回来时按需补一次 */
  onActivated(() => {
    if (!S.flags.activatedOnce) {
      S.flags.activatedOnce = true;
      return;
    }
    S.flags.pageActive = true;
    const snap = proj.root ? entryOf(proj.root) : null;
    if (snap?.info) S.applySnap(snap);
    if (proj.root && (!info.value || Date.now() - (snap?.at || 0) > 8000)) S.refresh();
  });

  onDeactivated(() => {
    S.flags.pageActive = false;
    S.stopResolvePoll();
  });

  return {
    gateConfiguredNow, mergeBranch, confirmMergeDirty, confirmGateWarn,
    markCompleteBranch, markCompleteTask, askDelete, removeBranch,
  };
}
