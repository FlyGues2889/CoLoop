import { ref, computed, watch, onUnmounted } from "vue";
import { invoke } from "../../lib/tauri.js";
import { showError, showSnackbar } from "../useSnackbar.js";
import { fetchListAgents } from "../useInvokeCache.js";
import { agentSupportsLoadSession } from "../useAgentCapabilities.js";
import { entryOf, scanProject } from "../useProjectScan.js";
import { loadGitOverview, gitErrorText } from "../../gitRepo.js";

/* 分支视图：冲突解决、分支合并阻断判定、预检与扫描 / Git 概览刷新 */
export function useBranchesResolve(S) {
  const {
    proj, pre, resolveStates, resolveBusy, tasks, agents, memory,
    localBranches, currentBranchName, taskFor, sel, selBranchName,
    taskBranches, info, loading, refreshing, loadError,
  } = S;

  function findLocalBranch(branch) {
    return localBranches.value.find((x) => x.name === branch) || null;
  }

  function blockReason(branch) {
    const b = findLocalBranch(branch);
    if (!b) return "分支不存在";
    if (b.current || b.name === currentBranchName.value) return "当前所在分支";
    const t = taskFor(branch);
    if (t && t.status === "running") return "任务执行中，等执行结束";
    return "";
  }

  function mergeBlockReason(branch) {
    const b = findLocalBranch(branch);
    const base = blockReason(branch);
    if (base) return base;
    const t = taskFor(branch);
    if (t) {
      if (t.merge_state) return "分支正在解决合并冲突：先完成或放弃冲突解决";
      if (t.status !== "review") {
        if (t.status === "merged" || t.status === "completed") return "关联任务已结束，无需再次合并";
        return `关联任务当前为「${S.statusOf(t.status).label}」，仅待审查的任务分支可以合并`;
      }
    }
    if (b?.ahead && S.gateConfigured.value) {
      if (t && !t.gate_result) return "测试门禁尚未运行";
      if (t && !t.gate_result.passed) return "测试门禁未通过：修复后重新运行测试";
    }
    return "";
  }

  function dirtyBlockOf(e) {
    return e && typeof e === "object" && Array.isArray(e.overlap) ? e : null;
  }

  function otherDirtyOfPlan(plan) {
    const keys = new Set((plan.overlap || []).map((p) => String(p).toLowerCase()));
    return (plan.dirty || [])
      .map((e) => e.path)
      .filter((p) => !keys.has(String(p).toLowerCase()));
  }

  async function loadAgents() {
    try {
      agents.value = await fetchListAgents();
    } catch (_) {
      agents.value = [];
    }
  }

  function agentReady(t) {
    return agents.value.some((a) => a.id === t?.agent && a.exists && a.ok === true);
  }

  function canAgentResolve(t) {
    return !!t && !!t.branch && ["review", "failed", "terminated"].includes(t.status);
  }

  function canResumeAgent(t) {
    return !!t && agentSupportsLoadSession(t.agent, agents.value);
  }

  const selResolve = computed(() => {
    const b = selBranchName.value;
    return b ? resolveStates.value[b] || null : null;
  });

  const selConflictFiles = computed(() => {
    const st = selResolve.value;
    if (st?.in_progress) return st.conflicts || [];
    const s = sel.value;
    if (!s || s.kind !== "branch") return [];
    const p = pre.value[s.ref.name];
    if (p && !p.loading && !p.error && !p.clean) {
      return (p.conflicts || []).length ? p.conflicts : [p.message || "冲突预检未通过"];
    }
    return [];
  });

  function resolvedCount(st) {
    const total = (st?.conflicts || []).length;
    const left = (st?.unresolved || []).length;
    return Math.max(0, total - left);
  }

  async function refreshResolveState(branch) {
    if (!branch || !proj.root) return;
    const t = taskFor(branch);
    try {
      if (t) {
        if (!t.merge_state) {
          if (S.resolvePending[branch]) return;
          const next = { ...resolveStates.value };
          if (next[branch]) {
            delete next[branch];
            resolveStates.value = next;
          }
          return;
        }
        const st = await invoke("task_resolve_state", { root: proj.root, id: t.id });
        resolveStates.value = { ...resolveStates.value, [branch]: st };
      } else {
        const st = await invoke("branch_resolve_state", { root: proj.root, branch });
        const next = { ...resolveStates.value };
        if (!st.in_progress && !st.path) delete next[branch];
        else next[branch] = st;
        resolveStates.value = next;
      }
    } catch (_) {
      /* 进度读取失败不打断页面 */
    }
  }

  function stopResolvePoll() {
    if (S.flags.resolvePoll) {
      clearInterval(S.flags.resolvePoll);
      S.flags.resolvePoll = null;
    }
  }

  function syncResolvePoll() {
    const b = selBranchName.value;
    const active = !!b && !!resolveStates.value[b]?.in_progress;
    if (!active) {
      stopResolvePoll();
      return;
    }
    if (S.flags.resolvePoll) return;
    S.flags.resolvePoll = setInterval(async () => {
      const name = selBranchName.value;
      if (!name) {
        stopResolvePoll();
        return;
      }
      try {
        applySnap(await scanProject(proj.root));
      } catch (_) { }
      await refreshResolveState(name);
      const st = resolveStates.value[name] || null;
      if (!st?.in_progress && !S.resolvePending[name]) {
        stopResolvePoll();
        await refresh({ recheck: true });
      }
    }, 2000);
  }

  watch(resolveStates, syncResolvePoll, { deep: true });
  onUnmounted(stopResolvePoll);

  async function resolveWithAgent(s) {
    const t = s?.task;
    const branch = s?.kind === "branch" ? s.ref?.name : s?.task?.branch;
    if (!t || !branch || resolveBusy.value || S.merging.value) return;
    if (!canAgentResolve(t)) {
      showError("当前任务状态不能自动解决冲突");
      return;
    }
    resolveBusy.value = true;
    S.resolvePending[branch] = true;
    const files = (selConflictFiles.value || []).slice();
    resolveStates.value = {
      ...resolveStates.value,
      [branch]: { in_progress: true, conflicts: files, unresolved: files, main_head: "", pending: true },
    };
    try {
      const askTimeout = memory.value.ask_timeout_secs || null;
      const res = await invoke("task_resolve_conflict", { root: proj.root, id: t.id, askTimeout });
      if (res?.dispatched === false) {
        showSnackbar(res.message || "无冲突，可直接合并");
      } else if (res?.task?.status === "review") {
        showSnackbar("冲突已解决，请重新运行测试后再合并");
      } else {
        showError(res?.task?.last_error || "冲突解决未完成，请打开任务查看详情");
      }
    } catch (e) {
      showError(e);
    } finally {
      delete S.resolvePending[branch];
      resolveBusy.value = false;
      const next = { ...resolveStates.value };
      delete next[branch];
      resolveStates.value = next;
      await refresh({ recheck: true });
      await refreshResolveState(branch);
    }
  }

  async function abortResolve(t) {
    if (!t || resolveBusy.value) return;
    resolveBusy.value = true;
    try {
      const res = await invoke("task_abort_resolve", { root: proj.root, id: t.id });
      showSnackbar(res.message || "已放弃解决冲突");
      const branch = t.branch || selBranchName.value;
      const next = { ...resolveStates.value };
      if (branch) delete next[branch];
      resolveStates.value = next;
      stopResolvePoll();
      await refresh({ recheck: true });
      if (branch) await refreshResolveState(branch);
    } catch (e) {
      showError(e);
    } finally {
      resolveBusy.value = false;
    }
  }

  async function openTempResolve(branch) {
    if (!branch || resolveBusy.value) return;
    resolveBusy.value = true;
    try {
      const res = await invoke("branch_resolve_open", { root: proj.root, branch });
      resolveStates.value = {
        ...resolveStates.value,
        [branch]: {
          in_progress: true,
          path: res.path || "",
          conflicts: res.conflicts || [],
          unresolved: res.conflicts || [],
          main_head: "",
        },
      };
      showSnackbar("已创建临时 worktree，请在编辑器里解决冲突并提交");
    } catch (e) {
      showError(e);
    } finally {
      resolveBusy.value = false;
    }
  }

  async function closeTempResolve(branch) {
    if (!branch || resolveBusy.value) return;
    resolveBusy.value = true;
    try {
      const res = await invoke("branch_resolve_close", { root: proj.root, branch });
      showSnackbar(res.message || "已关闭临时解决 worktree");
      const next = { ...resolveStates.value };
      delete next[branch];
      resolveStates.value = next;
      stopResolvePoll();
      await refresh({ recheck: true });
    } catch (e) {
      showError(e);
    } finally {
      resolveBusy.value = false;
    }
  }

  async function precheckOne(branch, root) {
    const cur = pre.value[branch];
    if (cur?.loading) return;
    pre.value = { ...pre.value, [branch]: { loading: true } };
    try {
      const res = await invoke("branch_check", { root, branch });
      pre.value = {
        ...pre.value,
        [branch]: { loading: false, clean: res.clean, conflicts: res.conflicts, message: res.message },
      };
    } catch (e) {
      pre.value = { ...pre.value, [branch]: { loading: false, error: String(e) } };
    }
  }

  /* ---------- 扫描与 Git 概览刷新 ---------- */
  function applySnap(snap) {
    if (!snap) return;
    if (snap.info) info.value = snap.info;
    if (snap.tasks) tasks.value = snap.tasks;
    S.syncNow();
  }

  async function syncChecks() {
    if (!info.value?.is_git) return;
    const root = proj.root;
    const pending = taskBranches.value.filter((b) => !pre.value[b.name]);
    if (!pending.length) return;
    /* 所有待检分支并行预检（原来逐个串行 invoke，分支多时切换要等好几秒） */
    const marked = { ...pre.value };
    for (const b of pending) marked[b.name] = { loading: true };
    pre.value = marked;
    await Promise.all(
      pending.map(async (b) => {
        try {
          const res = await invoke("branch_check", { root, branch: b.name });
          pre.value = {
            ...pre.value,
            [b.name]: { loading: false, clean: res.clean, conflicts: res.conflicts, message: res.message },
          };
        } catch (e) {
          pre.value = { ...pre.value, [b.name]: { loading: false, error: String(e) } };
        }
      })
    );
  }

  async function loadGitData(silent = false) {
    if (!proj.root || !info.value?.is_git) {
      S.gitOverview.value = { extended: false, refs: [], state: null, error: "" };
      return;
    }
    const seq = ++S.flags.gitReqSeq;
    if (!silent) S.gitLoading.value = true;
    try {
      const res = await loadGitOverview(proj.root, info.value);
      if (seq === S.flags.gitReqSeq) S.gitOverview.value = res;
    } catch (e) {
      if (seq === S.flags.gitReqSeq && !silent) showError(gitErrorText(e, "读取 Git 状态失败"));
    } finally {
      if (seq === S.flags.gitReqSeq) S.gitLoading.value = false;
    }
  }

  async function refresh({ manual = false, recheck = false } = {}) {
    if (!proj.root) {
      info.value = null;
      return;
    }
    const cached = entryOf(proj.root);
    if (cached) applySnap(cached);
    if (manual || recheck) {
      pre.value = {};
    }
    if (manual) refreshing.value = true;
    else if (!info.value) loading.value = true;
    S.flags.syncing = true;
    try {
      const root = proj.root;
      /* 非手动刷新优先用 8 秒内的扫描快照，切页时不重复整仓扫描 */
      applySnap(await scanProject(root, { force: manual || recheck }));
      if (proj.root !== root) return;
      loadError.value = "";
      /* 预检与 Git 概览互不依赖，并行发出 */
      await Promise.all([syncChecks(), loadGitData()]);
      S.ensureSelection();
      if (selBranchName.value) {
        refreshResolveState(selBranchName.value);
        if (info.value?.is_git && !pre.value[selBranchName.value]) {
          await precheckOne(selBranchName.value, root);
        }
      }
      if (S.activeTab.value === "graph" && sel.value) await S.loadGraph({ force: true });
    } catch (e) {
      if (!cached) loadError.value = String(e?.message || e || "加载分支失败");
      showError(e);
    } finally {
      S.flags.syncing = false;
      loading.value = false;
      refreshing.value = false;
    }
  }

  return {
    findLocalBranch, blockReason, mergeBlockReason, dirtyBlockOf, otherDirtyOfPlan,
    loadAgents, agentReady, canAgentResolve, canResumeAgent, selResolve, selConflictFiles, resolvedCount,
    refreshResolveState, stopResolvePoll, syncResolvePoll,
    resolveWithAgent, abortResolve, openTempResolve, closeTempResolve,
    precheckOne, applySnap, syncChecks, loadGitData, refresh,
  };
}
