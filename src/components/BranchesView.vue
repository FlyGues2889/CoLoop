<script setup>
import { ref, computed, watch, inject, onUnmounted } from "vue";
import { invoke } from "@tauri-apps/api/core";
import AppDialog from "./AppDialog.vue";
import MergeDirtyDialog from "./MergeDirtyDialog.vue";
import PageHeader from "./PageHeader.vue";
import SectionLabel from "./SectionLabel.vue";
import EmptyState from "./EmptyState.vue";
import StatusChip from "./StatusChip.vue";
import LoadingOverlay from "./LoadingOverlay.vue";
import PageFab from "./PageFab.vue";
import MarkdownView from "./MarkdownView.vue";
import { showError, showSnackbar } from "../composables/useSnackbar.js";
import { useNow, ago, fullTime, syncNow } from "../composables/useClock.js";
import { entryOf, scanProject, writeTasks } from "../composables/useProjectScan.js";
import { useProjectMemory } from "../composables/useProjectMemory.js";
import { markdownToPlain } from "../lib/markdown.js";



const proj = inject("project");
const go = inject("go", () => {});
const openTask = inject("openTask", (id) => go("tasks"));

/* 项目记忆：分支页停留在哪个筛选 */
const { memory, save: saveMemory } = useProjectMemory(() => proj.root);

useNow();

const info = ref(null);
const tasks = ref([]);
const pre = ref({});
const logs = ref({});
const merging = ref(null);
const deleting = ref(null);
const agents = ref([]);
const mergeDlg = ref(null);
const resolveStates = ref({});
const resolveBusy = ref(false);
const resolvePending = {};
let resolvePoll = null;
const completing = ref({});
const confirmDel = ref(null);
const loading = ref(false); // 只有第一次加载（没有缓存）才盖全屏遮罩
const refreshing = ref(false); // 手动刷新：按钮转圈
const selectedKey = ref("");
const filter = ref("all");
const search = ref("");

const STATUS = {
  draft: { label: "草稿", cls: "neutral", icon: "draft" },
  awaiting_approval: { label: "待审批", cls: "warn", icon: "pending_actions" },
  running: { label: "执行中", cls: "accent", icon: "progress_activity" },
  review: { label: "待审查", cls: "warn", icon: "rate_review" },
  merged: { label: "已合并", cls: "ok", icon: "merge" },
  completed: { label: "已完成", cls: "ok", icon: "task_alt" },
  terminated: { label: "已终止", cls: "neutral", icon: "block" },
  failed: { label: "失败", cls: "bad", icon: "error" },
};
const DONE_STATUSES = ["merged", "completed"];

/* 草稿还没派发过，没有「完成」可言；执行中 / 已合并 / 已完成也不需要手动兜底 */
function canMarkComplete(status) {
  return !["draft", "merged", "completed", "running"].includes(status);
}
function isCompleting(key) {
  return !!completing.value[key];
}
function setCompleting(key, on) {
  const next = { ...completing.value };
  if (on) next[key] = true;
  else delete next[key];
  completing.value = next;
}

function statusOf(s) {
  return STATUS[s] || { label: s || "未知", cls: "neutral", icon: "help" };
}

const FILTERS = [
  { id: "all", label: "全部", icon: "apps" },
  { id: "task", label: "任务", icon: "call_split" },
  { id: "other", label: "其他", icon: "alt_route" },
  { id: "history", label: "历史", icon: "history" },
];

function pickFilter(id) {
  filter.value = id;
  saveMemory({ branch_filter: id });
}

const taskBranches = computed(() => (info.value?.branches || []).filter((b) => b.name.startsWith("task/")));
const otherBranches = computed(() => (info.value?.branches || []).filter((b) => !b.name.startsWith("task/")));
const historyTasks = computed(() =>
  tasks.value
    .filter((t) => t.branch && ["merged", "completed", "terminated", "failed"].includes(t.status))
    .slice()
    .sort((a, b) => (b.updated_at || 0) - (a.updated_at || 0))
);

function taskFor(branch) {
  return tasks.value.find((t) => t.branch === branch) || null;
}

function branchPill(b) {
  if (b.name === info.value?.branch) return { cls: "ok", text: "当前分支", icon: "check_circle" };
  if (b.name.startsWith("task/")) return { cls: "accent", text: "任务分支", icon: "call_split" };
  return { cls: "neutral", text: "分支", icon: "alt_route" };
}

const sections = computed(() => {
  if (!info.value) return [];
  return [
    {
      id: "task",
      label: "任务分支",
      items: taskBranches.value.map((b) => {
        const t = taskFor(b.name);
        return {
          key: `b:${b.name}`,
          kind: "branch",
          branch: b,
          task: t,
          goal: t ? t.title : b.subject || "无提交",
          pill: branchPill(b),
          time: b.time,
        };
      }),
    },
    {
      id: "other",
      label: "其他分支",
      items: otherBranches.value.map((b) => {
        const t = taskFor(b.name);
        return {
          key: `b:${b.name}`,
          kind: "branch",
          branch: b,
          task: t,
          goal: t ? t.title : b.subject || "无提交",
          pill: branchPill(b),
          time: b.time,
        };
      }),
    },
    {
      id: "history",
      label: "历史记录",
      items: historyTasks.value.map((t) => ({
        key: `h:${t.id}`,
        kind: "history",
        task: t,
        branchName: t.branch,
        goal: markdownToPlain((t.goal || "").trim()) || t.branch || "无说明",
        pill: {
          cls: statusOf(t.status).cls,
          text: statusOf(t.status).label,
          icon: statusOf(t.status).icon,
        },
        time: t.updated_at,
      })),
    },
  ];
});

/* 搜索匹配：分支名、关联任务标题 / 说明、最近提交说明；历史记录再匹配任务说明与分支名 */
function searchTextOf(it) {
  if (it.kind === "branch") {
    return [it.branch.name, it.task?.title || "", it.branch.subject || "", it.task?.goal || ""]
      .join("\n")
      .toLowerCase();
  }
  return [it.task.title || "", it.task.goal || "", it.branchName || ""].join("\n").toLowerCase();
}

const visibleSections = computed(() => {
  const q = search.value.trim().toLowerCase();
  return sections.value
    .filter((sec) => filter.value === "all" || filter.value === sec.id)
    .map((sec) => ({
      ...sec,
      items: q ? sec.items.filter((it) => searchTextOf(it).includes(q)) : sec.items,
    }))
    .filter((sec) => sec.items.length > 0);
});

function filterCount(id) {
  if (id === "all") return sections.value.reduce((n, s) => n + s.items.length, 0);
  return sections.value.find((s) => s.id === id)?.items.length || 0;
}

const sel = computed(() => {
  if (!selectedKey.value) return null;
  const idx = selectedKey.value.indexOf(":");
  const kind = selectedKey.value.slice(0, idx);
  const key = selectedKey.value.slice(idx + 1);
  if (kind === "b") {
    const b = (info.value?.branches || []).find((x) => x.name === key);
    return b ? { kind: "branch", key: selectedKey.value, branch: b, task: taskFor(key) } : null;
  }
  const t = tasks.value.find((x) => x.id === key);
  return t ? { kind: "history", key: selectedKey.value, task: t } : null;
});

const selLog = computed(() => {
  const name = sel.value?.kind === "branch" ? sel.value.branch.name : sel.value?.task?.branch || "";
  return name ? logs.value[name] || null : null;
});

const selBranchName = computed(() =>
  sel.value?.kind === "branch" ? sel.value.branch.name : sel.value?.task?.branch || ""
);

function selectItem(key) {
  selectedKey.value = key;
}

function ensureSelection() {
  const keys = [];
  for (const sec of visibleSections.value) for (const it of sec.items) keys.push(it.key);
  if (!keys.includes(selectedKey.value)) selectedKey.value = keys[0] || "";
}

function gatePre(branch) {
  const p = pre.value[branch];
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

/* ---- 合并门禁：项目级 test_command / lint_command 配置 + 任务的最近一次运行结果 ---- */
const gateCfg = ref({ test_command: "", lint_command: "" });
const gateRunning = ref({});
const gateDlg = ref(false);
const gateForm = ref({ test_command: "", lint_command: "" });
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

/* 分支详情里的三项门禁：冲突预检 / 验收标准 / 测试通过 */
const selGates = computed(() => {
  const s = sel.value;
  if (!s || s.kind !== "branch" || !s.task) return [];
  const b = s.branch.name;
  return [
    { key: "pre", label: "冲突预检", ...gatePre(b) },
    { key: "accept", label: "验收标准", ...gateAcceptance(b) },
    { key: "test", label: "测试通过", ...gateTest(s.task) },
  ];
});

/* 门禁命令输出：lint / test 各自一条 */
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
  gateForm.value = { ...gateCfg.value };
  gateDlg.value = true;
}

function setTaskLocal(updated) {
  if (!updated?.id) return;
  tasks.value = tasks.value.map((x) => (x.id === updated.id ? updated : x));
  if (proj.root) writeTasks(proj.root, tasks.value);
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
  if (gateSaving.value) return;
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

/* 分支详情头部的徽标：当前分支 / 任务分支 / 普通分支 */
const selBranchBadge = computed(() => {
  const s = sel.value;
  if (!s || s.kind !== "branch") return { cls: "neutral", icon: "alt_route", label: "分支" };
  if (s.branch.name === info.value?.branch) return { cls: "ok", icon: "check_circle", label: "当前分支" };
  if (s.branch.name.startsWith("task/")) return { cls: "accent", icon: "call_split", label: "任务分支" };
  return { cls: "neutral", icon: "alt_route", label: "分支" };
});

/* 合并/删除的前置条件；返回空串表示可执行 */
function blockReason(branch) {
  const b = (info.value?.branches || []).find((x) => x.name === branch);
  if (!b) return "分支不存在";
  if (b.name === info.value.branch) return "当前所在分支";
  const t = taskFor(branch);
  if (t && t.status === "running") return "任务执行中，等执行结束";
  return "";
}

function mergeBlockReason(branch) {
  const b = (info.value?.branches || []).find((x) => x.name === branch);
  const base = blockReason(branch);
  if (base) return base;
  if (b.ahead && gateConfigured.value) {
    const t = taskFor(branch);
    if (t && !t.gate_result) return "测试门禁尚未运行：先在下方点「运行测试」";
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
    agents.value = await invoke("list_agents");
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

const selResolve = computed(() => {
  const b = selBranchName.value;
  return b ? resolveStates.value[b] || null : null;
});

const selConflictFiles = computed(() => {
  const st = selResolve.value;
  if (st?.in_progress) return st.conflicts || [];
  const s = sel.value;
  if (!s || s.kind !== "branch") return [];
  const p = pre.value[s.branch.name];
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
        if (resolvePending[branch]) return;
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
  if (resolvePoll) {
    clearInterval(resolvePoll);
    resolvePoll = null;
  }
}

function syncResolvePoll() {
  const b = selBranchName.value;
  const active = !!b && !!resolveStates.value[b]?.in_progress;
  if (!active) {
    stopResolvePoll();
    return;
  }
  if (resolvePoll) return;
  resolvePoll = setInterval(async () => {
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
    if (!st?.in_progress && !resolvePending[name]) {
      stopResolvePoll();
      await refresh({ recheck: true });
    }
  }, 2000);
}

watch(resolveStates, syncResolvePoll, { deep: true });
onUnmounted(stopResolvePoll);

async function resolveWithAgent(s) {
  const t = s?.task;
  const branch = s?.branch?.name;
  if (!t || !branch || resolveBusy.value || merging.value) return;
  if (!canAgentResolve(t)) {
    showError("当前任务状态不能自动解决冲突");
    return;
  }
  resolveBusy.value = true;
  resolvePending[branch] = true;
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
    delete resolvePending[branch];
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

async function loadLog(branch, force = false) {
  if (!branch || !proj.root) return;
  if (!force && logs.value[branch] && !logs.value[branch].error) return;
  logs.value = { ...logs.value, [branch]: { loading: true, commits: [] } };
  try {
    const commits = await invoke("branch_log", { root: proj.root, branch, limit: 50 });
    logs.value = { ...logs.value, [branch]: { loading: false, commits } };
  } catch (e) {
    logs.value = { ...logs.value, [branch]: { loading: false, commits: [], error: String(e) } };
  }
}

/* 扫描结果落到页面：后台静默扫描回来后直接替换 */
function applySnap(snap) {
  if (!snap) return;
  if (snap.info) info.value = snap.info;
  if (snap.tasks) tasks.value = snap.tasks;
  syncNow();
}

/* 冲突预检只补没预检过的任务分支：静默刷新不重复跑已有的预检 */
async function syncChecks() {
  if (!info.value?.is_git) return;
  for (const b of taskBranches.value) {
    if (!pre.value[b.name]) await precheckOne(b.name, proj.root);
  }
}

/* manual = 点刷新按钮；recheck = 合并 / 删除 / 标记完成之后，预检与提交历史要重做 */
let syncing = false;
async function refresh({ manual = false, recheck = false } = {}) {
  if (!proj.root) {
    info.value = null;
    return;
  }
  const cached = entryOf(proj.root);
  if (cached) applySnap(cached); // 以前扫过：先铺页面，再静默重扫
  if (manual || recheck) {
    pre.value = {};
    logs.value = {};
  }
  if (manual) refreshing.value = true;
  else if (!info.value) loading.value = true;
  syncing = true;
  try {
    applySnap(await scanProject(proj.root));
    await syncChecks();
    ensureSelection();
    if (selBranchName.value) {
      loadLog(selBranchName.value);
      refreshResolveState(selBranchName.value);
      if (info.value?.is_git && !pre.value[selBranchName.value]) {
        await precheckOne(selBranchName.value, proj.root);
      }
    }
  } catch (e) {
    showError(e);
  } finally {
    syncing = false;
    loading.value = false;
    refreshing.value = false;
  }
}

/* 合并：先取合并计划（不重叠的本地改动直接放行；重叠则弹窗三选一；冲突则中止） */
async function mergeBranch(branch, opt = null) {
  if (merging.value || deleting.value) return;
  const reason = mergeBlockReason(branch);
  if (reason) {
    showError(reason);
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
        other_dirty: otherDirtyOfPlan(plan),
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
    stopResolvePoll();
    await refresh({ recheck: true });
  } catch (e) {
    const block = dirtyBlockOf(e);
    if (block) {
      mergeDlg.value = {
        branch,
        overlap: block.overlap,
        other_dirty: block.other_dirty || [],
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
  mergeBranch(dlg.branch, payload);
}

/* 手动标记完成：系统未识别到完成时兜底（引用的旧任务由后端一并完成） */
async function markCompleteBranch(branch) {
  if (!branch || isCompleting(branch)) return;
  setCompleting(branch, true);
  try {
    const res = await invoke("branch_mark_complete", { root: proj.root, branch });
    showSnackbar(res.message || `已标记完成：${branch}`);
    await refresh({ recheck: true });
  } catch (e) {
    showError(e);
  } finally {
    setCompleting(branch, false);
  }
}

async function markCompleteTask(t) {
  if (!t || !canMarkComplete(t.status) || isCompleting(t.id)) return;
  setCompleting(t.id, true);
  try {
    const res = await invoke("task_mark_complete", { root: proj.root, id: t.id });
    showSnackbar(`「${res.title || t.title}」已标记完成`);
    await refresh({ recheck: true });
  } catch (e) {
    showError(e);
  } finally {
    setCompleting(t.id, false);
  }
}

function askDelete(branch) {
  confirmDel.value = { branch };
}

async function removeBranch(force) {
  const branch = confirmDel.value?.branch;
  if (!branch || deleting.value) return;
  confirmDel.value = null;
  deleting.value = branch;
  try {
    const res = await invoke("branch_delete_run", { root: proj.root, branch, force });
    showSnackbar(res.message);
    selectedKey.value = "";
    await refresh({ recheck: true });
  } catch (e) {
    showError(e);
  } finally {
    deleting.value = null;
  }
}

watch(
  () => selBranchName.value,
  async (b) => {
    if (!b) return;
    loadLog(b);
    refreshResolveState(b);
    if (info.value?.is_git && !pre.value[b]) await precheckOne(b, proj.root);
  }
);

/* 选中分支的提交变了（后台扫描发现新提交）就重读提交历史 */
watch(
  () => {
    const b = sel.value?.kind === "branch" ? sel.value.branch : null;
    return b ? `${b.name}|${b.ahead}|${b.subject}` : "";
  },
  (sig, prev) => {
    if (!sig || !prev || sig === prev) return;
    const name = sig.split("|")[0];
    if (name === prev.split("|")[0]) loadLog(name, true);
  }
);

/* 切换筛选 / 搜索：选中第一条可见项，没有可见项时清空选中 */
watch([filter, () => search.value.trim()], () => {
  const first = visibleSections.value[0]?.items[0];
  selectedKey.value = first ? first.key : "";
});

/* 项目记忆里的筛选回来后恢复（只认还存在的筛选项） */
watch(
  memory,
  (m) => {
    const f = m?.branch_filter;
    if (f && f !== filter.value && FILTERS.some((x) => x.id === f)) filter.value = f;
  },
  { immediate: true }
);

watch(
  () => proj.root,
  (r) => {
    selectedKey.value = "";
    pre.value = {};
    logs.value = {};
    gateRunning.value = {};
    gateDlg.value = false;
    mergeDlg.value = null;
    resolveStates.value = {};
    stopResolvePoll();
    loadAgents();
    loadGateCfg(r);
    const cached = entryOf(r);
    if (cached) applySnap(cached);
    else {
      info.value = null;
      tasks.value = [];
    }
    refresh();
  },
  { immediate: true }
);

/* 后台静默扫描 / 其他页面写回缓存时，页面跟着更新；只补新分支的预检 */
watch(
  () => entryOf(proj.root),
  async (snap) => {
    if (!snap || syncing) return;
    applySnap(snap);
    await syncChecks();
    ensureSelection();
    refreshResolveState(selBranchName.value);
  }
);

/* 路径按目录切段，折行时只在 / 后断开，不把目录名拆开 */
function pathSegs(p) {
  if (!p) return [];
  return String(p).match(/[^/]+\/?|\//g) || [String(p)];
}

</script>

<template>
  <div class="page br-page" :class="{ 'fixed-layout': !!(info && info.is_git) }">
    <LoadingOverlay :show="loading" label="正在加载分支…" />
    <PageHeader title="分支" />

    <!-- 右下角 FAB：刷新分支 -->
    <PageFab v-if="proj.root">
      <m3e-fab
        variant="secondary-container"
        size="small"
        :disabled="refreshing"
        :aria-label="refreshing ? '刷新中' : '刷新分支'"
        :title="refreshing ? '刷新中' : '刷新分支'"
        @click="refresh({ manual: true })"
      >
        <span
          class="material-symbols-rounded"
          :class="{ spin: refreshing }"
          aria-hidden="true"
        >{{ refreshing ? "progress_activity" : "refresh" }}</span>
      </m3e-fab>
    </PageFab>

    <EmptyState
      v-if="!proj.root"
      icon="folder_open"
      title="还没有项目"
      fill
    >
      <m3e-button variant="filled" @click="go('map')">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">map</span>
        去地图
      </m3e-button>
    </EmptyState>

    <template v-else-if="info">
      <EmptyState
        v-if="!info.is_git"
        icon="call_split"
        :title="`${info.name} 还不是 Git 仓库`"
        sub="在项目目录执行 git init 并首次提交"
        fill
      />

      <template v-else>
        <!-- 搜索 / 筛选：与任务页一致 -->
        <div class="br-tools">
          <div class="list-tools">
            <m3e-search-bar
              class="br-search"
              clearable
              clear-label="清空搜索"
              @input="search = $event.target.value"
              @clear="search = ''"
            >
              <span slot="leading" class="material-symbols-rounded br-search-ic" aria-hidden="true">search</span>
              <input
                slot="input"
                aria-label="搜索分支"
                placeholder="搜索分支"
                autocomplete="off"
                autocorrect="off"
                autocapitalize="off"
                spellcheck="false"
                :value="search"
                @input="search = $event.target.value"
              />
            </m3e-search-bar>
          </div>

          <div class="filter-rows">
            <div class="chip-row">
              <m3e-filter-chip-set
                class="chips"
                aria-label="按类别筛选分支"
                @change="pickFilter($event.target.value || filter)"
              >
                <m3e-filter-chip
                  v-for="f in FILTERS"
                  :key="f.id"
                  :value="f.id"
                  :selected="filter === f.id"
                >
                  <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{ f.icon }}</span>
                  {{ f.label }} · {{ filterCount(f.id) }}
                </m3e-filter-chip>
              </m3e-filter-chip-set>
            </div>
          </div>
        </div>

        <div class="split">
          <!-- 左侧：按分支分类的列表 -->
          <div class="list br-list">
            <template v-if="visibleSections.length">
              <div v-for="sec in visibleSections" :key="sec.id" class="br-section">
                <span class="br-group">{{ sec.label }} · {{ sec.items.length }}</span>
                <m3e-selection-list
                  variant="segmented"
                  hide-selection-indicator
                  class="branch-list"
                  :aria-label="`${sec.label}列表`"
                  @change="selectItem($event.target.value)"
                >
                  <m3e-list-option
                    v-for="it in sec.items"
                    :key="it.key"
                    :value="it.key"
                    :selected="selectedKey === it.key"
                    class="br-item"
                  >
                    <span class="br-item-top">
                      <span class="ttl mono">{{
                        it.kind === "branch" ? it.branch.name : it.branchName
                      }}</span>
                      <span class="trail">
                        <StatusChip
                          plain
                          :tone="it.pill.cls"
                          :icon="it.pill.icon"
                          :title="it.pill.text"
                          :aria-label="it.pill.text"
                        />
                      </span>
                    </span>
                    <span slot="supporting-text" class="tmeta br-meta">
                      <span class="br-goal">{{ it.goal }}</span>
                      <span class="br-sub">
                        <span :title="fullTime(it.time)">{{ ago(it.time) }}</span>
                        <template v-if="it.kind === 'branch' && it.branch.ahead">
                          <span>·</span>
                          <span>领先 {{ it.branch.ahead }} 提交</span>
                        </template>
                      </span>
                    </span>
                  </m3e-list-option>
                </m3e-selection-list>
              </div>
            </template>
            <EmptyState
              v-else
              :icon="search.trim() ? 'search_off' : filter === 'history' ? 'history' : 'call_split'"
              :title="search.trim() ? '没有匹配的分支' : filter === 'history' ? '还没有历史记录' : filter === 'all' ? '还没有分支' : '没有该类分支'"
            />
          </div>

          <!-- 右侧：详情 + 提交历史 -->
          <div class="detail-col">
            <m3e-card v-if="sel && sel.kind === 'branch'" :key="sel.key" class="detail">
              <div class="detail-fixed">
                <div class="detail-head">
                  <div class="grow">
                    <h3 class="mono">{{ sel.branch.name }}</h3>
                  </div>
                  <StatusChip
                    plain
                    :tone="selBranchBadge.cls"
                    :icon="selBranchBadge.icon"
                    :title="selBranchBadge.label"
                    :aria-label="selBranchBadge.label"
                  />
                </div>

                <div class="row ops">
                  <m3e-button
                    variant="filled"
                    :disabled="!!mergeBlockReason(sel.branch.name) || !!merging || !!deleting || !!selResolve?.in_progress"
                    @click="mergeBranch(sel.branch.name)"
                  >
                    <span
                      class="material-symbols-rounded"
                      slot="icon"
                      :class="{ spin: merging === sel.branch.name }"
                      aria-hidden="true"
                    >{{ merging === sel.branch.name ? "progress_activity" : "merge" }}</span>
                    {{ merging === sel.branch.name ? "合并中" : "合并" }}
                  </m3e-button>
                  <m3e-icon-button
                    v-if="sel.task && canMarkComplete(sel.task.status)"
                    variant="tonal"
                    aria-label="标记完成"
                    title="标记完成"
                    :disabled="!!merging || !!deleting || isCompleting(sel.branch.name)"
                    @click="markCompleteBranch(sel.branch.name)"
                  >
                    <span
                      class="material-symbols-rounded"
                      :class="{ spin: isCompleting(sel.branch.name) }"
                      aria-hidden="true"
                    >{{ isCompleting(sel.branch.name) ? "progress_activity" : "task_alt" }}</span>
                  </m3e-icon-button>
                  <m3e-icon-button
                    variant="outlined"
                    aria-label="删除分支"
                    title="删除分支"
                    :disabled="sel.branch.name === info.branch || !!merging || !!deleting"
                    @click="askDelete(sel.branch.name)"
                  >
                    <span
                      class="material-symbols-rounded"
                      :class="{ spin: deleting === sel.branch.name }"
                      aria-hidden="true"
                    >{{ deleting === sel.branch.name ? "progress_activity" : "delete" }}</span>
                  </m3e-icon-button>
                  <span class="grow"></span>
                  <m3e-button
                    v-if="sel.task"
                    variant="text"
                    size="extra-small"
                    @click="openTask(sel.task.id)"
                  >
                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">checklist</span>
                    去任务
                  </m3e-button>
                </div>
                <p v-if="mergeBlockReason(sel.branch.name)" class="tiny op-hint">
                  {{ mergeBlockReason(sel.branch.name) }}
                </p>
                <p v-else-if="!sel.branch.ahead" class="tiny op-hint">
                  没有领先主分支的新提交，合并将直接清理该分支
                </p>
              </div>

              <div class="detail-panel scroll-y">
                <div class="meta-grid">
                  <div v-if="sel.branch.ahead">
                    <span class="mk">领先主分支</span><span class="mv">{{ sel.branch.ahead }} 提交</span>
                  </div>
                  <div v-if="sel.branch.changed">
                    <span class="mk">改动文件</span><span class="mv">{{ sel.branch.changed }}</span>
                  </div>
                  <div>
                    <span class="mk">最近提交</span><span class="mv">{{ sel.branch.subject || "无提交" }}</span>
                  </div>
                  <div>
                    <span class="mk">时间</span>
                    <span class="mv" :title="fullTime(sel.branch.time)">{{ ago(sel.branch.time) }}</span>
                  </div>
                  <div v-if="sel.branch.worktree">
                    <span class="mk">Worktree</span><span class="mv mono path-wrap"><span v-for="(seg, i) in pathSegs(sel.branch.worktree)" :key="i" class="pseg">{{ seg }}</span></span>
                  </div>
                </div>

                <template v-if="sel.task">
                  <div class="task-line">
                    <StatusChip
                      plain
                      :tone="statusOf(sel.task.status).cls"
                      :icon="statusOf(sel.task.status).icon"
                      :title="statusOf(sel.task.status).label"
                      :aria-label="statusOf(sel.task.status).label"
                    />
                    <b>{{ sel.task.title }}</b>
                  </div>
                  <div class="gates">
                    <div v-for="g in selGates" :key="g.key" class="gate">
                      <span class="gk">{{ g.label }}</span>
                      <span class="gate-val">
                        <StatusChip
                          plain
                          :tone="g.cls"
                          :icon="g.icon"
                          :title="g.text"
                          :aria-label="g.text"
                        />
                        <span class="gtext">{{ g.text }}</span>
                      </span>
                    </div>
                  </div>
                  <div class="gate-tools">
                    <m3e-button
                      variant="tonal"
                      size="small"
                      :disabled="selGateRunning || sel.task.status === 'running' || !!merging || !!deleting"
                      :title="sel.task.status === 'running' ? '任务执行中，等它结束再运行测试' : '在任务工作区执行已配置的检查 / 测试命令'"
                      @click="runGates(sel.task)"
                    >
                      <span
                        class="material-symbols-rounded"
                        slot="icon"
                        :class="{ spin: selGateRunning }"
                        aria-hidden="true"
                      >{{ selGateRunning ? "progress_activity" : "play_arrow" }}</span>
                      {{ selGateRunning ? "运行中…" : gateConfigured ? "运行测试" : "配置并运行" }}
                    </m3e-button>
                    <m3e-button variant="outlined" size="small" :disabled="selGateRunning" @click="openGateDlg('')">
                      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">tune</span>
                      配置命令
                    </m3e-button>
                    <span
                      v-if="sel.task.gate_result"
                      class="tiny gate-time"
                      :title="fullTime(sel.task.gate_result.ran_at)"
                    >
                      {{ ago(sel.task.gate_result.ran_at) }}运行
                      <template v-if="sel.task.gate_result.head"> · HEAD {{ sel.task.gate_result.head.slice(0, 8) }}</template>
                    </span>
                  </div>
                  <MarkdownView
                    v-if="sel.task.gate_result && !sel.task.gate_result.passed"
                    class="tiny op-hint"
                    :source="sel.task.gate_result.note"
                  />
                  <div v-if="selGateRuns.length" class="gate-runs">
                    <div v-for="run in selGateRuns" :key="run.key" class="gate-run">
                      <div class="gate-run-head">
                        <span class="gk">{{ run.label }}</span>
                        <StatusChip
                          plain
                          :tone="run.passed ? 'ok' : 'bad'"
                          :icon="run.passed ? 'check_circle' : 'error'"
                        >{{ run.passed ? "通过" : run.timed_out ? "超时" : "失败" }}</StatusChip>
                        <span class="mono gate-cmd grow" :title="run.command">{{ run.command }}</span>
                        <span class="tiny">{{ run.exit_code ?? "—" }} · {{ run.duration_ms }}ms</span>
                      </div>
                      <pre v-if="run.output" class="gate-out scroll-y">{{ run.output }}</pre>
                    </div>
                  </div>
                </template>

                <!-- 合并冲突：让 Agent 在任务 worktree 里解决，或普通分支开临时 worktree 手动解决 -->
                <div v-if="selResolve?.in_progress || selResolve?.path || selConflictFiles.length" class="resolve-box">
                  <div class="resolve-head">
                    <span class="material-symbols-rounded" aria-hidden="true">call_merge</span>
                    <b>合并冲突</b>
                    <StatusChip
                      v-if="selResolve?.in_progress"
                      plain
                      tone="warn"
                      icon="progress_activity"
                      title="解决冲突中"
                      aria-label="解决冲突中"
                    />
                  </div>

                  <template v-if="selResolve?.in_progress">
                    <p class="tiny resolve-line">
                      解决冲突中（已解决 {{ resolvedCount(selResolve) }} / {{ (selResolve.conflicts || []).length }}）<span v-if="selResolve.pending"> · 正在准备</span>
                    </p>
                    <ul class="conflict-list">
                      <li v-for="f in (selResolve.conflicts || [])" :key="f">
                        <span
                          class="material-symbols-rounded"
                          :class="(selResolve.unresolved || []).includes(f) ? 'cf-open' : 'cf-done'"
                          aria-hidden="true"
                        >{{ (selResolve.unresolved || []).includes(f) ? "error" : "check_circle" }}</span>
                        <span class="mono">{{ f }}</span>
                      </li>
                    </ul>
                    <div v-if="sel.task" class="resolve-ops">
                      <m3e-button variant="outlined" size="small" :disabled="resolveBusy" @click="abortResolve(sel.task)">
                        <span class="material-symbols-rounded" slot="icon" :class="{ spin: resolveBusy }" aria-hidden="true">{{
                          resolveBusy ? "progress_activity" : "undo" }}</span>
                        {{ resolveBusy ? "放弃中…" : "放弃解决" }}
                      </m3e-button>
                      <span class="tiny">放弃后任务分支回到合并前状态</span>
                    </div>
                  </template>

                  <template v-else>
                    <ul v-if="selConflictFiles.length" class="conflict-list">
                      <li v-for="f in selConflictFiles" :key="f">
                        <span class="material-symbols-rounded cf-open" aria-hidden="true">error</span>
                        <span class="mono">{{ f }}</span>
                      </li>
                    </ul>

                    <template v-if="sel.task">
                      <div v-if="canAgentResolve(sel.task)" class="resolve-ops">
                        <m3e-button
                          variant="filled"
                          size="small"
                          :disabled="resolveBusy || !!merging || !!deleting || !agentReady(sel.task)"
                          :title="!agentReady(sel.task) ? 'Agent 自检不可用，请先完成自检' : '在任务 worktree 里合并主分支，由原会话 Agent 解决冲突并提交'"
                          @click="resolveWithAgent(sel)"
                        >
                          <span class="material-symbols-rounded" slot="icon" :class="{ spin: resolveBusy }" aria-hidden="true">{{
                            resolveBusy ? "progress_activity" : "auto_fix_high" }}</span>
                          {{ resolveBusy ? "准备中…" : "让 Agent 解决冲突" }}
                        </m3e-button>
                        <span class="tiny">{{ agentReady(sel.task) ? "Agent 会沿用原会话解决并提交，完成后需重新运行测试" : "Agent 自检不可用，请先到设置里完成自检" }}</span>
                      </div>
                      <p v-else class="tiny resolve-line">
                        当前任务状态（{{ statusOf(sel.task.status).label }}）暂时不能让 Agent 解决冲突。
                      </p>
                    </template>

                    <div v-else-if="selConflictFiles.length" class="resolve-ops">
                      <m3e-button
                        variant="filled"
                        size="small"
                        :disabled="resolveBusy || !!merging || !!deleting"
                        @click="openTempResolve(sel.branch.name)"
                      >
                        <span class="material-symbols-rounded" slot="icon" :class="{ spin: resolveBusy }" aria-hidden="true">{{
                          resolveBusy ? "progress_activity" : "folder_open" }}</span>
                        {{ resolveBusy ? "准备中…" : "在临时 worktree 中手动解决" }}
                      </m3e-button>
                      <span class="tiny">不改主工作区，在独立目录里合并主分支并留下冲突</span>
                    </div>

                    <template v-if="selResolve?.path">
                      <p class="tiny resolve-line resolve-path">
                        临时 worktree：<span class="mono path-wrap"><span v-for="(seg, i) in pathSegs(selResolve.path)" :key="i" class="pseg">{{ seg }}</span></span>
                      </p>
                      <p class="tiny resolve-line">
                        未解决：{{ (selResolve.unresolved || []).join("、") || "无（解决并提交后即可合并）" }}
                      </p>
                      <div class="resolve-ops">
                        <m3e-button variant="outlined" size="small" :disabled="resolveBusy" @click="closeTempResolve(sel.branch.name)">
                          关闭临时 worktree
                        </m3e-button>
                      </div>
                    </template>
                  </template>
                </div>

                <SectionLabel title="提交历史" />
                <div v-if="selLog?.loading" class="quiet">读取中…</div>
                <div v-else-if="selLog?.commits?.length" class="commits">
                  <div v-for="c in selLog.commits" :key="c.hash" class="commit-row">
                    <span class="mono chash">{{ c.hash }}</span>
                    <span class="csub grow">{{ c.subject }}</span>
                    <span class="tiny" :title="fullTime(c.time)">{{ c.author }} · {{ ago(c.time) }}</span>
                  </div>
                </div>
                <p v-else class="quiet">暂无提交记录</p>
              </div>
            </m3e-card>

            <m3e-card v-else-if="sel && sel.kind === 'history'" :key="sel.key" class="detail">
              <div class="detail-fixed">
                <div class="detail-head">
                  <div class="grow">
                    <h3>{{ sel.task.title }}</h3>
                    <span class="mono tiny">{{ sel.task.id }}</span>
                  </div>
                  <StatusChip
                    plain
                    :tone="statusOf(sel.task.status).cls"
                    :icon="statusOf(sel.task.status).icon"
                    :title="statusOf(sel.task.status).label"
                    :aria-label="statusOf(sel.task.status).label"
                  />
                </div>
                <div class="row ops">
                  <m3e-button variant="filled" @click="openTask(sel.task.id)">
                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">checklist</span>
                    去任务
                  </m3e-button>
                  <m3e-icon-button
                    v-if="canMarkComplete(sel.task.status)"
                    variant="tonal"
                    aria-label="标记完成"
                    title="标记完成"
                    :disabled="isCompleting(sel.task.id)"
                    @click="markCompleteTask(sel.task)"
                  >
                    <span
                      class="material-symbols-rounded"
                      :class="{ spin: isCompleting(sel.task.id) }"
                      aria-hidden="true"
                    >{{ isCompleting(sel.task.id) ? "progress_activity" : "task_alt" }}</span>
                  </m3e-icon-button>
                </div>
              </div>
              <div class="detail-panel scroll-y">
                <MarkdownView class="goal" :source="sel.task.goal" />
                <div class="meta-grid">
                  <div><span class="mk">分支</span><span class="mv mono">{{ sel.task.branch }}</span></div>
                  <div v-if="sel.task.model"><span class="mk">模型</span><span class="mv mono">{{ sel.task.model }}</span></div>
                  <div v-if="sel.task.worktree"><span class="mk">Worktree</span><span class="mv mono path-wrap"><span v-for="(seg, i) in pathSegs(sel.task.worktree)" :key="i" class="pseg">{{ seg }}</span></span></div>
                  <div v-if="sel.task.note"><span class="mk">备注</span><MarkdownView class="mv" :source="sel.task.note" /></div>
                  <div>
                    <span class="mk">更新时间</span>
                    <span class="mv" :title="fullTime(sel.task.updated_at)">{{ ago(sel.task.updated_at) }}</span>
                  </div>
                </div>
                <SectionLabel title="分支提交历史" />
                <div v-if="selLog?.loading" class="quiet">读取中…</div>
                <div v-else-if="selLog?.commits?.length" class="commits">
                  <div v-for="c in selLog.commits" :key="c.hash" class="commit-row">
                    <span class="mono chash">{{ c.hash }}</span>
                    <span class="csub grow">{{ c.subject }}</span>
                    <span class="tiny" :title="fullTime(c.time)">{{ c.author }} · {{ ago(c.time) }}</span>
                  </div>
                </div>
                <p v-else class="quiet">分支已清理</p>
              </div>
            </m3e-card>

            <EmptyState v-else icon="touch_app" title="选择一个分支" />
          </div>
        </div>
      </template>
    </template>

    <EmptyState v-else title="正在扫描…" icon="manage_search" fill />

    <AppDialog
      :open="!!confirmDel"
      alert
      dismissible
      max-width="480px"
      @close="confirmDel = null"
    >
      <template #header>
        <div class="dlg-title">删除分支</div>
        <div class="dlg-sub">{{ confirmDel ? confirmDel.branch : "" }}</div>
      </template>

      <p v-if="confirmDel" class="del-text">
        <template v-if="taskFor(confirmDel.branch)">
          关联任务「{{ taskFor(confirmDel.branch).title }}」会标记为已终止。
        </template>
        强制删除会丢失未合并的提交。
      </p>

      <template #actions>
        <m3e-button variant="text" @click="confirmDel = null">
          <m3e-dialog-action return-value="cancel">取消</m3e-dialog-action>
        </m3e-button>
        <m3e-button variant="filled" @click="removeBranch(false)">
          <m3e-dialog-action return-value="safe">安全删除</m3e-dialog-action>
        </m3e-button>
        <m3e-button variant="outlined" @click="removeBranch(true)">
          <m3e-dialog-action return-value="force">强制删除</m3e-dialog-action>
        </m3e-button>
      </template>
    </AppDialog>

    <!-- 测试门禁命令配置 -->
    <AppDialog
      :open="gateDlg"
      dismissible
      max-width="560px"
      @close="gateDlg = false"
    >
      <template #header>
        <div class="dlg-title">测试门禁命令</div>
        <div class="dlg-sub">单条命令超时 5 分钟</div>
      </template>

      <div class="gate-form">
        <m3e-text-field
          label="检查命令（lint，可选）"
          variant="filled"
          autocomplete="off"
          spellcheck="false"
          :value="gateForm.lint_command"
          placeholder="例如：npm run lint"
          @input="gateForm.lint_command = $event.target.value"
        ></m3e-text-field>
        <m3e-text-field
          label="测试命令（test，可选）"
          variant="filled"
          autocomplete="off"
          spellcheck="false"
          :value="gateForm.test_command"
          placeholder="例如：cargo test 或 npm test"
          @input="gateForm.test_command = $event.target.value"
        ></m3e-text-field>
        <p class="tiny gate-form-hint">两项都留空即不启用</p>
      </div>

      <template #actions>
        <m3e-button variant="text" @click="gateDlg = false">取消</m3e-button>
        <m3e-button :variant="gateRunAfter ? 'tonal' : 'filled'" :disabled="gateSaving" @click="saveGateCfg(false)">保存</m3e-button>
        <m3e-button v-if="gateRunAfter" variant="filled" :disabled="gateSaving" @click="saveGateCfg(true)">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">play_arrow</span>
          保存并运行
        </m3e-button>
      </template>
    </AppDialog>

    <MergeDirtyDialog
      :open="!!mergeDlg"
      :branch="mergeDlg?.branch || ''"
      :overlap="mergeDlg?.overlap || []"
      :other-dirty="mergeDlg?.other_dirty || []"
      @cancel="mergeDlg = null"
      @confirm="confirmMergeDirty"
    />
  </div>
</template>

<style scoped>

.br-page {
  max-width: 1020px;
}

/* 固定布局：页头、搜索、筛选与左侧列表不动，右侧详情像弹窗一样固定头部与操作，只滚动正文（与任务页一致） */
.br-page.fixed-layout {
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  padding-bottom: 0;
}

.br-page.fixed-layout > * {
  flex: none;
}

.br-page.fixed-layout > .split {
  flex: 1 1 0;
  min-height: 0;
  grid-template-rows: minmax(0, 1fr);
  align-items: stretch;
  overflow: hidden;
}

.br-page.fixed-layout .list {
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  padding-right: 2px;
  padding-bottom: 14px;
}

.br-page.fixed-layout .detail-col {
  min-height: 0;
  height: 100%;
  max-height: 100%;
  overflow: hidden;
  display: flex;
  flex-direction: column;
}

.br-page.fixed-layout .detail {
  flex: 1 1 0;
  min-height: 0;
  height: auto;
  max-height: 100%;
  margin-bottom: 1rem;
}

.br-page.fixed-layout .detail-panel {
  flex: 1 1 0;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
}

@media (max-width: 820px) {
  .br-page.fixed-layout {
    height: auto;
    display: block;
    overflow: visible;
    padding-bottom: 64px;
  }

  .br-page.fixed-layout > .split {
    grid-template-rows: none;
    overflow: visible;
  }

  .br-page.fixed-layout .list,
  .br-page.fixed-layout .detail-col {
    height: auto;
    max-height: none;
    overflow: visible;
    padding-bottom: 0;
  }

  .br-page.fixed-layout .detail {
    flex: none;
    height: auto;
  }

  .br-page.fixed-layout .detail-panel {
    overflow: visible;
  }
}

.ops {
  gap: 8px;
  flex-wrap: wrap;
}

.op-hint {
  margin: 0;
}

/* 列表工具区：搜索行 + 筛选一行（与任务页一致） */
.br-tools {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin-bottom: 12px;
  min-width: 0;
}

.list-tools {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.br-search {
  flex: 1;
  min-width: 0;
  --m3e-search-bar-container-color: var(--surface-container-high);
  --m3e-search-bar-container-height: 48px;
}

.br-search-ic {
  font-size: 22px;
  color: var(--on-surface-variant);
}

.filter-rows {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
}

.chip-row {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}

.chip-row .chips {
  flex: 1;
  min-width: 0;
}

.br-list {
  gap: 12px;
}

.br-section {
  flex: none;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.br-group {
  padding-left: 2px;
  font-size: 12px;
  line-height: 16px;
  font-weight: 600;
  letter-spacing: 0.02em;
  color: var(--on-surface-variant);
}

.ttl {
  font-size: 14px;
  line-height: 20px;
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  min-width: 0;
}

.ttl.mono {
  display: inline-block;
  vertical-align: bottom;
  max-width: 150px;
}

/* 列表项支持文本：任务标题（或提交说明）+ 时间 / 领先提交数，对齐任务页的两行结构 */
.br-meta {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 2px;
  width: 100%;
  min-width: 0;
  margin-top: 4px;
  white-space: normal;
  overflow: visible;
}

.br-goal {
  display: block;
  max-width: 100%;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.br-sub {
  display: flex;
  align-items: center;
  gap: 5px;
  width: 100%;
  min-width: 0;
  white-space: nowrap;
  overflow: hidden;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.detail {
  display: flex;
  flex-direction: column;
  gap: 0;
  overflow: hidden;
  animation: detail-in 260ms var(--ease-spatial) both;
}

@keyframes detail-in {
  from {
    opacity: 0;
    transform: translateX(8px);
  }
  to {
    opacity: 1;
    transform: none;
  }
}

.detail-fixed {
  flex: none;
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 18px 20px 0;
}

.detail-panel {
  display: flex;
  flex-direction: column;
  align-self: stretch;
  gap: 14px;
  padding: 16px 20px 96px;
}

.detail-head {
  display: flex;
  align-items: flex-start;
  gap: 10px;
}

.detail-head h3 {
  margin: 0;
  font-size: 22px;
  line-height: 28px;
  font-weight: 500;
  word-break: break-all;
}

.goal {
  margin: 0;
  font-size: 14px;
  line-height: 20px;
  color: var(--on-surface-variant);
  word-break: break-word;
  user-select: text;
}

.meta-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px 14px;
  padding: 12px 14px;
  border-radius: var(--r-lg);
  background: var(--surface-container-lowest);
}

.meta-grid > div {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}

.mk {
  font-size: 11px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.mv {
  font-size: 12px;
  line-height: 16px;
  overflow-wrap: break-word;
  min-width: 0;
}

.path-wrap {
  display: flex;
  flex-wrap: wrap;
}

.pseg {
  white-space: nowrap;
  max-width: 100%;
  overflow-wrap: anywhere;
}

.pseg + .pseg {
  margin-left: 0;
}

.task-line {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 14px;
  line-height: 20px;
}

.task-line b {
  font-weight: 600;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.gates {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 12px 14px;
  border-radius: var(--r-lg);
  background: var(--surface-container-lowest);
}

.gate {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  font-size: 14px;
  line-height: 20px;
}

.gk {
  width: 72px;
  flex: none;
  color: var(--on-surface-variant);
}

.gate-val {
  display: inline-flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  min-width: 0;
}

.gtext {
  min-width: 0;
  color: var(--on-surface);
  word-break: break-word;
}

.commits {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.commit-row {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 7px 10px;
  border-radius: var(--r-md);
  font-size: 12px;
  line-height: 16px;
  min-width: 0;
}

.commit-row:hover {
  background: var(--surface-container-lowest);
}

.chash {
  flex: none;
  font-size: 12px;
  line-height: 16px;
  color: var(--primary);
  user-select: text;
}

.csub {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  min-width: 0;
}

.del-text {
  margin: 0;
  font-size: 14px;
  line-height: 20px;
  color: var(--on-surface-variant);
  white-space: pre-wrap;
}

/* 测试门禁：运行 / 配置按钮与输出 */
.gate-tools {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  margin: 8px 0 4px;
}

.gate-time {
  margin-left: 4px;
  color: var(--on-surface-variant);
}

.gate-runs {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-top: 6px;
}

.gate-run {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 10px 12px;
  border-radius: var(--r-md);
  background: var(--surface-container-lowest);
  min-width: 0;
}

.gate-run-head {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.gate-run-head .gk {
  width: auto;
}

.gate-cmd {
  font-size: 12px;
  line-height: 16px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  min-width: 0;
}

.gate-out {
  margin: 0;
  padding: 8px 10px;
  max-height: 180px;
  overflow: auto;
  border-radius: var(--r-sm, 8px);
  background: var(--surface-container-high);
  font-family: var(--font-mono, ui-monospace, monospace);
  font-size: 12px;
  line-height: 16px;
  white-space: pre-wrap;
  word-break: break-word;
  user-select: text;
}

.gate-form {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}

.gate-form-hint {
  margin: 0;
  color: var(--on-surface-variant);
}
</style>

<style scoped>
/* m3e 元素接入后的补充样式：分段列表，容器色 / 形状 / 文本色走 m3e 的 list 令牌 */
/* 全局 .quiet 为 13px，这里统一回 M3E 字阶（Body medium 14/20） */
.quiet {
  font-size: 14px;
  line-height: 20px;
}

.branch-list {
  flex: none;
  overflow: visible;
  --m3e-segmented-list-segment-gap: 6px;
  --m3e-segmented-list-item-container-color: var(--surface-container-low);
  --m3e-list-item-selected-container-color: var(--secondary-container);
  --m3e-list-item-selected-label-text-color: var(--on-secondary-container);
  --m3e-list-item-selected-supporting-text-color: var(--on-secondary-container);
  --m3e-list-item-selected-trailing-color: var(--on-secondary-container);
  --m3e-list-item-leading-space: 12px;
  --m3e-list-item-trailing-space: 12px;
  --m3e-list-item-one-line-top-space: 10px;
  --m3e-list-item-one-line-bottom-space: 10px;
  --m3e-list-item-two-line-top-space: 10px;
  --m3e-list-item-two-line-bottom-space: 10px;
  --m3e-list-item-three-line-top-space: 10px;
  --m3e-list-item-three-line-bottom-space: 10px;
  --m3e-list-item-one-line-height: 0px;
  --m3e-list-item-two-line-height: 0px;
  --m3e-list-item-three-line-height: 0px;
  --m3e-list-item-font-size: 14px;
  --m3e-list-item-line-height: 20px;
  --m3e-list-item-font-weight: 400;
  --m3e-list-item-tracking: normal;
  --m3e-list-item-between-space: 10px;
}

.br-item {
  flex: none;
}

.br-item-top {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.br-item .tmeta {
  margin-top: 4px;
}

.trail {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  flex: none;
  margin-left: auto;
}

.spin {
  animation: br-spin 0.9s linear infinite;
}

@keyframes br-spin {
  to {
    transform: rotate(360deg);
  }
}

@media (prefers-reduced-motion: reduce) {
  .spin {
    animation: none;
  }
}
.del-text {
  margin: 0;
  font-size: 14px;
  line-height: 20px;
  color: var(--on-surface-variant);
  white-space: pre-wrap;
}

/* 合并冲突面板 */
.resolve-box {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin: 10px 0 4px;
  padding: 12px;
  border-radius: var(--r-md);
  background: var(--surface-container-lowest);
  min-width: 0;
}

.resolve-head {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.resolve-head .material-symbols-rounded {
  font-size: 18px;
  line-height: 20px;
  color: var(--error);
}

.resolve-head b {
  font-size: 14px;
  line-height: 20px;
  font-weight: 500;
}

.resolve-line {
  margin: 0;
  color: var(--on-surface-variant);
  word-break: break-word;
}

.resolve-path {
  user-select: text;
}

.conflict-list {
  margin: 0;
  padding: 0;
  list-style: none;
  display: flex;
  flex-direction: column;
  gap: 4px;
  max-height: 140px;
  overflow: auto;
  font-size: 12px;
  line-height: 16px;
  user-select: text;
}

.conflict-list li {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  word-break: break-all;
}

.conflict-list .material-symbols-rounded {
  flex: none;
  font-size: 16px;
  line-height: 18px;
}

.conflict-list .cf-open {
  color: var(--error);
}

.conflict-list .cf-done {
  color: var(--primary);
}

.resolve-ops {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
}

.resolve-ops .tiny {
  color: var(--on-surface-variant);
}
</style>
