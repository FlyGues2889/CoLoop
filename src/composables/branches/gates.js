import { ref, computed } from "vue";
import { invoke } from "../../lib/tauri.js";
import { showError, showSnackbar } from "../useSnackbar.js";
import { openContextMenu } from "../useContextMenu.js";
import { useTaskActions } from "../useTaskActions.js";
import { useMergeFlow } from "../useMergeFlow.js";
import { useTaskCommandHub } from "../useTaskCommandHub.js";
import { getAiHelperAgent } from "../../lib/aiHelper.js";
import { fullTime } from "../useClock.js";
import { writeTasks } from "../useProjectScan.js";

/* 分支视图：门禁配置 / 运行、任务动作中枢、合并流与历史条目菜单 */
export function useBranchesGates(S) {
  const {
    proj, tasks, agents, memory, work, statusOf, taskTitle, sel, taskFor, menuItems, selectItem,
  } = S;

  /* ---------- 门禁 / 合并前置条件 ---------- */
  function gatePre(branch) {
    const p = S.pre.value[branch];
    if (!p || p.loading) return { cls: "wait", text: "预检中", icon: "hourglass_top" };
    if (p.error) return { cls: "bad", text: p.error, icon: "error" };
    if (p.clean) return { cls: "ok", text: "无冲突", icon: "check_circle" };
    return { cls: "bad", text: `冲突：${(p.conflicts || []).join("、") || p.message}`, icon: "error" };
  }

  function gateAcceptance(branch) {
    const t = taskFor(branch);
    if (!t) return { cls: "neutral", text: "未关联任务", icon: "link_off" };
    if (!t.acceptance.length) return { cls: "ok", text: "无验收标准", icon: "check_circle" };
    const done = t.acceptance.filter((a) => a.done).length;
    if (done === t.acceptance.length) {
      return { cls: "ok", text: `${done}/${t.acceptance.length} 全部勾选`, icon: "check_circle" };
    }
    return { cls: "wait", text: `${done}/${t.acceptance.length} 未完成`, icon: "pending_actions" };
  }

  const gateCfg = ref({ test_command: "", lint_command: "" });
  const gateRunning = ref({});
  const gateDlg = ref(false);
  const gateForm = ref({ mode: "ai", test_command: "", lint_command: "", busy: false, error: "" });
  const gateSaving = ref(false);
  const gateRunAfter = ref("");

  async function loadGateCfg(root) {
    if (!root) {
      gateCfg.value = { test_command: "", lint_command: "" };
      return;
    }
    try {
      const c = await invoke("gate_config_get", { root });
      gateCfg.value = {
        test_command: c?.test_command || "",
        lint_command: c?.lint_command || "",
      };
    } catch (_) {
      gateCfg.value = { test_command: "", lint_command: "" };
    }
  }

  const gateConfigured = computed(
    () => !!(gateCfg.value.test_command.trim() || gateCfg.value.lint_command.trim())
  );

  function gateTest(t) {
    if (!t) return { cls: "neutral", text: "未关联任务", icon: "link_off" };
    if (!gateConfigured.value) {
      return { cls: "neutral", text: "未配置", icon: "radio_button_unchecked" };
    }
    const r = t.gate_result;
    if (!r) return { cls: "wait", text: "尚未运行", icon: "pending_actions" };
    if (!r.passed) {
      const failed = [r.lint, r.test].find((x) => x && !x.passed);
      const why = failed?.timed_out
        ? "超时"
        : failed
        ? `退出码 ${failed.exit_code ?? "?"}`
        : "未通过";
      return { cls: "bad", text: `${r.note || "未通过"}（${why}）`, icon: "error", title: r.note || "" };
    }
    return { cls: "ok", text: r.note || "已通过", icon: "check_circle", title: fullTime(r.ran_at) };
  }

  const selGates = computed(() => {
    const s = sel.value;
    if (!s || s.kind !== "branch" || !s.task) return [];
    const b = s.ref.name;
    return [
      { key: "pre", label: "冲突预检", ...gatePre(b) },
      { key: "accept", label: "验收标准", ...gateAcceptance(b) },
      { key: "test", label: "测试通过", ...gateTest(s.task) },
    ];
  });

  const selGateRuns = computed(() => {
    const r = sel.value?.task?.gate_result;
    if (!r) return [];
    const rows = [];
    if (r.lint) rows.push({ key: "lint", label: "检查", ...r.lint });
    if (r.test) rows.push({ key: "test", label: "测试", ...r.test });
    return rows;
  });

  const selGateRunning = computed(() => {
    const t = sel.value?.task;
    return !!(t && gateRunning.value[t.id]);
  });

  function openGateDlg(runFor = "") {
    gateRunAfter.value = runFor || "";
    const hasCfg = !!(gateCfg.value.test_command.trim() || gateCfg.value.lint_command.trim());
    gateForm.value = {
      mode: "ai",
      ...gateCfg.value,
      busy: false,
      error: "",
    };
    gateDlg.value = true;
    /* 默认 AI 生成：尚未配置命令时打开即自动生成一次 */
    if (!hasCfg) generateGateCfg(true);
  }

  function setGateMode(mode) {
    if (gateForm.value.mode === mode || gateForm.value.busy) return;
    gateForm.value.mode = mode;
    gateForm.value.error = "";
    if (mode === "ai" && !gateForm.value.lint_command.trim() && !gateForm.value.test_command.trim()) {
      generateGateCfg(true);
    }
  }

  function gateHelperAgent() {
    const configured = getAiHelperAgent();
    if (configured) return configured;
    const targetId = gateRunAfter.value || sel.value?.task?.id || "";
    const targetTask = targetId ? tasks.value.find((t) => t.id === targetId) : null;
    const ready = agents.value.find((a) => a.exists && a.ok);
    return targetTask?.agent || ready?.id || agents.value[0]?.id || "";
  }

  async function generateGateCfg(silent = false) {
    if (!proj.root || gateForm.value.busy) return;
    gateForm.value.busy = true;
    gateForm.value.error = "";
    try {
      const res = await invoke("gate_config_generate", {
        root: proj.root,
        agent: gateHelperAgent(),
        taskId: gateRunAfter.value || sel.value?.task?.id || "",
      });
      const lint = String(res?.lint_command || "").trim();
      const test = String(res?.test_command || "").trim();
      gateForm.value.lint_command = lint;
      gateForm.value.test_command = test;
      if (!lint && !test) {
        gateForm.value.error = "未识别到可用的检查 / 测试命令，请手工填写或留空不启用";
      } else if (!silent) {
        showSnackbar("已生成检查 / 测试命令");
      }
    } catch (e) {
      const msg = typeof e === "string" ? e : e?.message || String(e);
      gateForm.value.error = `AI 补全失败：${msg}`;
    } finally {
      gateForm.value.busy = false;
    }
  }

  function setTaskLocal(updated) {
    if (!updated?.id) return;
    tasks.value = tasks.value.map((x) => (x.id === updated.id ? updated : x));
    if (proj.root) writeTasks(proj.root, tasks.value);
  }

  /* ---------- 任务命令中枢（历史任务条目右键 / more_vert 共用同一份定义） ---------- */
  const taskActions = useTaskActions({
    root: () => proj.root,
    tasks: () => tasks.value,
    agents: () => agents.value,
    contracts: () => [],
    askTimeout: () => memory.value?.ask_timeout_secs || null,
    sync: async () => {
      await S.refresh({ recheck: true });
      return tasks.value;
    },
    rescan: async () => {
      await S.refresh({ recheck: true });
    },
    titleOf: (t) => taskTitle(t),
  });

  const mergeFlow = useMergeFlow({
    tasks: () => tasks.value,
    titleOf: (t) => taskTitle(t),
    merge: taskActions.merge,
  });
  /* 与本页原有分支合并弹窗状态区分开，避免两套合并弹窗互相覆盖 */
  const mfGateWarn = mergeFlow.gateWarn;
  const mfGateWarnTitle = mergeFlow.gateWarnTitle;
  const mfMergeDlg = mergeFlow.mergeDlg;

  const dispatchFor = ref(null);

  function confirmDispatchFromDialog() {
    const t = dispatchFor.value;
    dispatchFor.value = null;
    if (!t) return;
    taskActions.confirmDispatch(t);
  }
  function reproposeFromDialog() {
    const t = dispatchFor.value;
    dispatchFor.value = null;
    if (!t) return;
    taskActions.repropose(t);
  }

  const taskHub = useTaskCommandHub({
    variant: "task",
    root: () => proj.root,
    tasks: () => tasks.value,
    agents: () => agents.value,
    contracts: () => [],
    titleOf: (t) => taskTitle(t),
    statusOf: (t) => statusOf(t.status),
    actions: taskActions,
    mergeFlow,
    isBusy: (id) => taskActions.taskBusy(id),
    applyTaskList: (list) => {
      if (Array.isArray(list)) {
        tasks.value = list;
        if (proj.root) writeTasks(proj.root, list);
      }
    },
    applyTaskPatch: (id, updated) => setTaskLocal(updated),
    setPreset: work ? work.setTaskPermissionPreset : null,
    openTask: (t) => S.openTask(t.id),
    openActivity: (t) => {
      if (t?.session_id) S.openActivity({ sessionId: t.session_id });
      else S.openTask(t.id);
    },
    askDispatch: (t) => {
      dispatchFor.value = t;
    },
    copyText: (text, label) => S.copyText(text, label),
  });

  /* 历史条目菜单：顶部保留本页「查看详情」（在右侧详情面板展开），其余项全部走 hub 精简菜单 */
  function historyMenuItems(t) {
    const detail = {
      key: "detail",
      icon: "visibility",
      label: "查看详情",
      onSelect: () => {
        const it = menuItems.value.find((x) => x.task?.id === t.id);
        if (it) selectItem(it.key);
      },
    };
    return [detail, ...taskHub.compactItems("branch", t)];
  }
  function openHistoryMenu(anchor, t) {
    openContextMenu(anchor, historyMenuItems(t));
  }
  function onItemContextMenu(ev, it) {
    if (it.kind !== "history") return;
    ev.preventDefault();
    openHistoryMenu(ev, it.task);
  }
  function onItemKeydown(ev, it) {
    if (it.kind !== "history") return;
    if (ev.key === "ContextMenu" || (ev.key === "F10" && ev.shiftKey)) {
      ev.preventDefault();
      ev.stopPropagation();
      openHistoryMenu(ev.currentTarget, it.task);
    }
  }
  function onMoreKeydown(ev, t) {
    if (ev.key === "ContextMenu" || (ev.key === "F10" && ev.shiftKey)) {
      ev.preventDefault();
      ev.stopPropagation();
      openHistoryMenu(ev.currentTarget, t);
    }
  }

  async function runGates(t) {
    if (!t || gateRunning.value[t.id] || t.status === "running") return;
    if (!gateConfigured.value) {
      openGateDlg(t.id);
      return;
    }
    gateRunning.value = { ...gateRunning.value, [t.id]: true };
    try {
      const updated = await invoke("task_run_gates", { root: proj.root, id: t.id });
      setTaskLocal(updated);
      const r = updated.gate_result;
      if (r?.passed) showSnackbar(r.note || "测试门禁已通过");
      else showError(`测试门禁未通过：${r?.note || "请查看输出"}`);
    } catch (e) {
      showError(e);
    } finally {
      const next = { ...gateRunning.value };
      delete next[t.id];
      gateRunning.value = next;
    }
  }

  async function saveGateCfg(runAfter = false) {
    if (gateSaving.value || gateForm.value.busy) return;
    gateSaving.value = true;
    try {
      const cfg = {
        test_command: gateForm.value.test_command.trim(),
        lint_command: gateForm.value.lint_command.trim(),
      };
      const saved = await invoke("gate_config_save", { root: proj.root, config: cfg });
      gateCfg.value = {
        test_command: saved?.test_command || "",
        lint_command: saved?.lint_command || "",
      };
      const targetId = runAfter ? gateRunAfter.value : "";
      gateDlg.value = false;
      showSnackbar(gateConfigured.value ? "门禁命令已保存" : "已清空门禁命令");
      if (targetId) {
        const t = tasks.value.find((x) => x.id === targetId);
        if (t) await runGates(t);
      }
    } catch (e) {
      showError(e);
    } finally {
      gateSaving.value = false;
    }
  }

  return {
    gatePre, gateAcceptance, gateCfg, gateRunning, gateDlg, gateForm, gateSaving, gateRunAfter,
    loadGateCfg, gateConfigured, gateTest, selGates, selGateRuns, selGateRunning,
    openGateDlg, setGateMode, gateHelperAgent, generateGateCfg, setTaskLocal,
    taskActions, mergeFlow, mfGateWarn, mfGateWarnTitle, mfMergeDlg, dispatchFor,
    confirmDispatchFromDialog, reproposeFromDialog, taskHub,
    historyMenuItems, openHistoryMenu, onItemContextMenu, onItemKeydown, onMoreKeydown,
    runGates, saveGateCfg,
  };
}
