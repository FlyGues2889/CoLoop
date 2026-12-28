import { ref, computed, watch, inject, onUnmounted, onActivated, onDeactivated } from "vue";
import { invoke } from "../lib/tauri.js";
import { showError, showSnackbar } from "./useSnackbar.js";
import { openContextMenu } from "./useContextMenu.js";
import { useTaskActions } from "./useTaskActions.js";
import { useMergeFlow } from "./useMergeFlow.js";
import { useTaskCommandHub } from "./useTaskCommandHub.js";
import { PROJECT_WORK } from "./useProjectWork.js";
import { getAiHelperAgent } from "../lib/aiHelper.js";
import { useNow, ago, fullTime, syncNow } from "./useClock.js";
import { entryOf, scanProject, writeTasks } from "./useProjectScan.js";
import { useProjectMemory } from "./useProjectMemory.js";
import { fetchListAgents } from "./useInvokeCache.js";
import { shortHash } from "../gitGraph.js";
import { markdownToPlain } from "../lib/markdown.js";
import {
  GitUnavailableError,
  gitErrorText,
  gitCommandMissing,
  fallbackRefs,
  fallbackState,
  loadGitOverview,
  loadCommitGraph,
  loadCommitDetail,
  loadFileDiff,
  gitBranchCreate,
  gitBranchSwitch,
  gitBranchRename,
  gitFetch,
  gitPull,
  gitPush,
  gitStagePaths,
  gitUnstagePaths,
  gitDiscardPaths,
  gitCommitStaged,
  gitStashPush,
  gitStashPop,
  gitStashDrop,
  gitTagCreate,
  gitTagDelete,
  gitCherryPick,
  gitRevert,
  gitReset,
  gitMessage,
} from "../gitRepo.js";

export function useBranchesView() {

const proj = inject("project");
const go = inject("go", () => {});
const openTask = inject("openTask", (id) => go("tasks"));
const openActivity = inject("openActivity", () => {});
const work = inject(PROJECT_WORK, null);

const { memory, save: saveMemory } = useProjectMemory(() => proj.root);

useNow();

const info = ref(null);
const tasks = ref([]);
const pre = ref({});
const merging = ref(null);
const deleting = ref(null);
const agents = ref([]);
const mergeDlg = ref(null);
/* 未配置测试门禁时合并前的警告确认 */
const gateWarn = ref(null);
const resolveStates = ref({});
const resolveBusy = ref(false);
const resolvePending = {};
let resolvePoll = null;
const completing = ref({});
const confirmDel = ref(null);
const loading = ref(false);
const refreshing = ref(false);
const loadError = ref("");
let pageActive = true;
let activatedOnce = false;
const selectedKey = ref("");
const filter = ref("all");
const search = ref("");
const collapsed = ref({});

/* ---------- Git 扩展数据（后端缺失命令时降级到项目扫描缓存） ---------- */
const gitOverview = ref({ extended: false, refs: [], state: null, error: "" });
const gitLoading = ref(false);
let gitReqSeq = 0;

const commitFallbackNote = "基础模式仅显示提交的基础信息与文件列表，文件 diff 不可用。";
const modeNoteText = "基础模式仅提供只读视图：写操作、Stash、远端同步、标签与历史改写不可用。";

const isExtended = computed(() => !!gitOverview.value.extended);
const refs = computed(() => {
  const list = gitOverview.value.refs || [];
  return list.length ? list : fallbackRefs(info.value);
});
const repoState = computed(() =>
  isExtended.value && gitOverview.value.state ? gitOverview.value.state : fallbackState(info.value)
);
const localBranches = computed(() => refs.value.filter((r) => r.kind === "branch"));
const remoteBranches = computed(() => refs.value.filter((r) => r.kind === "remote"));
const tagRefs = computed(() => refs.value.filter((r) => r.kind === "tag"));
const currentBranchName = computed(() => repoState.value?.current || info.value?.branch || "");
const mainBranchName = computed(() => info.value?.main_branch || "main");
const hasRemote = computed(() => !!info.value?.remote || remoteBranches.value.length > 0);
const currentRef = computed(
  () => localBranches.value.find((b) => b.current || b.name === currentBranchName.value) || null
);
const syncAhead = computed(() => currentRef.value?.ahead || 0);
const syncBehind = computed(() => currentRef.value?.behind || 0);

/* ---------- 任务状态与门禁（保留原有逻辑） ---------- */
const STATUS = {
  draft: { label: "草稿", cls: "neutral", icon: "draft" },
  awaiting_approval: { label: "待审批", cls: "warn", icon: "pending_actions" },
  running: { label: "执行中", cls: "accent", icon: "hourglass_top" },
  review: { label: "待审查", cls: "warn", icon: "rate_review" },
  merged: { label: "已合并", cls: "ok", icon: "merge" },
  completed: { label: "已完成", cls: "ok", icon: "task_alt" },
  terminated: { label: "已终止", cls: "neutral", icon: "block" },
  failed: { label: "失败", cls: "bad", icon: "error" },
};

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

const LEGACY_TASK_TITLES = ["修复", "新增", "增加功能", "删除", "优化", "重构", "文档", "询问", "未命名任务"];

function taskTitle(t) {
  const title = String(t?.title || "").trim();
  if (title && !LEGACY_TASK_TITLES.includes(title)) return title;
  if (t?.display_title) return t.display_title;
  const category = String(t?.category || "").trim() || (LEGACY_TASK_TITLES.includes(title) && title !== "未命名任务" ? title : "");
  return `${category || "任务"}#${t?.id ?? ""}`;
}

/* ---------- 搜索 / 筛选 / 分组 ---------- */
const FILTERS = [
  { id: "all", label: "全部" },
  { id: "local", label: "本地" },
  { id: "task", label: "任务" },
  { id: "remote", label: "远端" },
  { id: "tag", label: "标签" },
  { id: "history", label: "历史" },
];

function normFilter(id) {
  if (id === "other") return "local";
  return FILTERS.some((f) => f.id === id) ? id : "all";
}

function pickFilter(id) {
  const next = normFilter(id);
  filter.value = next;
  saveMemory({ branch_filter: next });
}

const taskBranches = computed(() => localBranches.value.filter((b) => b.isTask));
const historyTasks = computed(() =>
  tasks.value
    .filter((t) => t.branch && ["merged", "completed", "terminated", "failed"].includes(t.status))
    .slice()
    .sort((a, b) => (b.updated_at || 0) - (a.updated_at || 0))
);

function taskFor(branch) {
  return tasks.value.find((t) => t.branch === branch) || null;
}

function refsOf(t) {
  const ids = Array.isArray(t?.refs) ? t.refs : [];
  return ids.map((id) => tasks.value.find((x) => x.id === id) || {
    id,
    title: "已删除任务",
    status: "",
    goal: "",
    category: "",
  });
}

function referencedByOf(t) {
  if (!t?.id) return [];
  return tasks.value.filter((x) => x && x.id !== t.id && Array.isArray(x.refs) && x.refs.includes(t.id));
}

/* 引用任务条目里的单行说明（与任务详情保持一致，纯文本 + 合并空白） */
function refGoal(t) {
  if (!t || t.title === "已删除任务") return "";
  return markdownToPlain(t.goal || "").replace(/\s+/g, " ").trim();
}

function branchPill(b) {
  const t = taskFor(b.name);
  if (t) {
    const st = statusOf(t.status);
    return { cls: st.cls, text: st.label, icon: st.icon };
  }
  if (b.current || b.name === currentBranchName.value) return { cls: "ok", text: "当前分支", icon: "check_circle" };
  if (b.isTask || b.name.startsWith("task/")) return { cls: "accent", text: "任务分支", icon: "call_split" };
  return { cls: "neutral", text: "分支", icon: "alt_route" };
}

function branchItem(b) {
  const t = taskFor(b.name);
  const goal = t ? taskTitle(t) : b.subject || (b.hash ? shortHash(b.hash) : "无提交");
  return {
    key: `b:${b.name}`,
    kind: "branch",
    ref: b,
    branch: b,
    branchName: b.name,
    task: t,
    label: b.name,
    goal,
    pill: branchPill(b),
    showPill: !!(b.current || b.isTask || t),
    icon: b.current ? "done_all" : b.isTask ? "call_split" : "alt_route",
    time: b.time || t?.updated_at || 0,
    ahead: b.ahead || 0,
  };
}

function remoteItem(b) {
  return {
    key: `r:${b.fullName || b.name}`,
    kind: "remote",
    ref: b,
    branch: null,
    task: null,
    branchName: "",
    label: b.name,
    goal: b.subject || (b.hash ? shortHash(b.hash) : "远端分支"),
    pill: { cls: "neutral", text: "远端分支", icon: "cloud" },
    showPill: false,
    icon: "cloud",
    time: b.time || 0,
    ahead: 0,
  };
}

function tagItem(b) {
  return {
    key: `t:${b.name}`,
    kind: "tag",
    ref: b,
    branch: null,
    task: null,
    branchName: "",
    label: b.name,
    goal: b.subject || (b.hash ? shortHash(b.hash) : "标签"),
    pill: { cls: "accent", text: "标签", icon: "label" },
    showPill: false,
    icon: "label",
    time: b.time || 0,
    ahead: 0,
  };
}

const sections = computed(() => {
  if (!info.value) return [];
  const local = localBranches.value;
  const cur = local.filter((b) => b.current || b.name === currentBranchName.value);
  const taskList = local.filter((b) => !(b.current || b.name === currentBranchName.value) && (b.isTask || b.name.startsWith("task/")));
  const otherList = local.filter((b) => !(b.current || b.name === currentBranchName.value) && !(b.isTask || b.name.startsWith("task/")));
  const out = [
    { id: "current", label: "当前分支", filterId: "local", items: cur.map(branchItem) },
    { id: "task", label: "任务分支", filterId: "task", items: taskList.map(branchItem) },
    { id: "local", label: "本地分支", filterId: "local", items: otherList.map(branchItem) },
    { id: "remote", label: "远端分支", filterId: "remote", items: remoteBranches.value.map(remoteItem) },
    { id: "tag", label: "标签", filterId: "tag", items: tagRefs.value.map(tagItem) },
  ];
  out.push({
    id: "history",
    label: "历史记录",
    filterId: "history",
    items: historyTasks.value.map((t) => ({
      key: `h:${t.id}`,
      kind: "history",
      ref: null,
      branch: null,
      branchName: t.branch,
      task: t,
      label: t.branch || t.id,
      goal: markdownToPlain((t.goal || "").trim()) || taskTitle(t) || t.branch || "无说明",
      pill: {
        cls: statusOf(t.status).cls,
        text: statusOf(t.status).label,
        icon: statusOf(t.status).icon,
      },
      showPill: true,
      icon: statusOf(t.status).icon,
      time: t.updated_at || 0,
      ahead: 0,
    })),
  });
  return out;
});

function searchTextOf(it) {
  if (it.kind === "branch") {
    return [it.ref.name, it.task?.title || "", it.ref.subject || "", it.task?.goal || "", it.ref.hash || ""]
      .join("\n")
      .toLowerCase();
  }
  if (it.kind === "remote" || it.kind === "tag") {
    return [it.ref.name, it.ref.fullName || "", it.ref.subject || "", it.ref.hash || ""].join("\n").toLowerCase();
  }
  return [it.task.title || "", it.task.goal || "", it.branchName || "", it.task.id || ""].join("\n").toLowerCase();
}

const visibleSections = computed(() => {
  const q = search.value.trim().toLowerCase();
  const sorted = (items) => items.slice().sort((a, b) => (b.time || 0) - (a.time || 0));
  return sections.value
    .filter((sec) => filter.value === "all" || sec.filterId === filter.value)
    .map((sec) => ({
      ...sec,
      items: sorted(q ? sec.items.filter((it) => searchTextOf(it).includes(q)) : sec.items),
    }))
    .filter((sec) => sec.items.length > 0);
});

const menuItems = computed(() => visibleSections.value.flatMap((sec) => sec.items));
/* 历史任务的 more_vert 已走 taskHub 菜单，这里不再为其渲染空的 m3e-menu */
const sideMenuItems = computed(() => menuItems.value.filter((it) => it.kind !== "history"));

/* ---------- 侧栏分组增量渲染 ---------- */
/* 每组默认只渲染前 SECTION_BATCH 条；visibleSections / menuItems 仍用全量，
   搜索、选中与菜单逻辑不受影响；选中项落在截断之外时自动扩到包含它 */
const SECTION_BATCH = 30;
const secLimits = ref({});

function sectionLimit(sec) {
  return secLimits.value[sec.id] || SECTION_BATCH;
}
function sectionItems(sec) {
  return sec.items.slice(0, sectionLimit(sec));
}
function sectionRemaining(sec) {
  return Math.max(0, sec.items.length - sectionLimit(sec));
}
function loadMoreSection(sec) {
  secLimits.value = { ...secLimits.value, [sec.id]: sectionLimit(sec) + SECTION_BATCH };
}
function resetSectionLimits() {
  secLimits.value = {};
}

watch(
  [selectedKey, visibleSections],
  () => {
    if (!selectedKey.value) return;
    for (const sec of visibleSections.value) {
      const idx = sec.items.findIndex((it) => it.key === selectedKey.value);
      if (idx >= 0 && idx >= sectionLimit(sec)) {
        secLimits.value = { ...secLimits.value, [sec.id]: idx + SECTION_BATCH };
      }
    }
  },
  { immediate: true }
);

function filterCount(id) {
  if (id === "all") return sections.value.reduce((n, s) => n + s.items.length, 0);
  return sections.value.filter((s) => s.filterId === id).reduce((n, s) => n + s.items.length, 0);
}

function menuId(it) {
  return `br-menu-${String(it.key).replace(/[^a-zA-Z0-9_-]/g, (c) => `_${c.charCodeAt(0)}_`)}`;
}

function setCollapsed(id, value) {
  if (!!collapsed.value[id] === value) return;
  collapsed.value = { ...collapsed.value, [id]: value };
}

/* ---------- 选中项 ---------- */
const sel = computed(() => {
  if (!selectedKey.value) return null;
  const idx = selectedKey.value.indexOf(":");
  const kind = selectedKey.value.slice(0, idx);
  const key = selectedKey.value.slice(idx + 1);
  if (kind === "b") {
    const b = localBranches.value.find((x) => x.name === key);
    return b ? { kind: "branch", key: selectedKey.value, ref: b, branch: b, task: taskFor(key), branchName: key } : null;
  }
  if (kind === "r") {
    const b = remoteBranches.value.find((x) => (x.fullName || x.name) === key || x.name === key);
    return b ? { kind: "remote", key: selectedKey.value, ref: b, branch: b, task: null, branchName: "" } : null;
  }
  if (kind === "t") {
    const b = tagRefs.value.find((x) => x.name === key);
    return b ? { kind: "tag", key: selectedKey.value, ref: b, branch: b, task: null, branchName: "" } : null;
  }
  const t = tasks.value.find((x) => x.id === key);
  return t ? { kind: "history", key: selectedKey.value, ref: null, branch: null, task: t, branchName: t.branch || "" } : null;
});

const selBranchName = computed(() => {
  const s = sel.value;
  if (!s) return "";
  if (s.kind === "branch") return s.ref.name;
  if (s.kind === "history") return s.task?.branch || "";
  return "";
});

const selBadge = computed(() => {
  const s = sel.value;
  if (!s) return { cls: "neutral", icon: "alt_route", label: "分支" };
  if (s.kind === "branch") {
    if (s.task) {
      const st = statusOf(s.task.status);
      return { cls: st.cls, icon: st.icon, label: st.label };
    }
    if (s.ref.current || s.ref.name === currentBranchName.value) return { cls: "ok", icon: "check_circle", label: "当前分支" };
    if (s.ref.isTask || s.ref.name.startsWith("task/")) return { cls: "accent", icon: "call_split", label: "任务分支" };
    return { cls: "neutral", icon: "alt_route", label: "分支" };
  }
  if (s.kind === "remote") return { cls: "neutral", icon: "cloud", label: "远端分支" };
  if (s.kind === "tag") return { cls: "accent", icon: "label", label: "标签" };
  const st = statusOf(s.task.status);
  return { cls: st.cls, icon: st.icon, label: st.label };
});

const selTitleIcon = computed(() => {
  const s = sel.value;
  if (!s) return "alt_route";
  if (s.kind === "branch") {
    if (s.task) return statusOf(s.task.status).icon;
    return s.ref.current ? "done_all" : s.ref.isTask ? "call_split" : "alt_route";
  }
  if (s.kind === "remote") return "cloud";
  if (s.kind === "tag") return "label";
  return statusOf(s.task.status).icon;
});

const selSubline = computed(() => {
  const s = sel.value;
  if (!s) return "";
  if (s.kind === "branch" || s.kind === "remote" || s.kind === "tag") {
    const r = s.ref;
    const parts = [];
    if (r.subject) parts.push(r.subject);
    if (r.hash) parts.push(shortHash(r.hash));
    if (r.time) parts.push(ago(r.time));
    return parts.join(" · ");
  }
  return [s.task.id, s.task.branch || ""].filter(Boolean).join(" · ");
});

function selectItem(key) {
  if (!key) return;
  selectedKey.value = key;
}

function ensureSelection() {
  const keys = [];
  for (const sec of visibleSections.value) for (const it of sec.items) keys.push(it.key);
  if (!keys.includes(selectedKey.value)) selectedKey.value = keys[0] || "";
}

/* ---------- 门禁 / 合并前置条件 ---------- */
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
    await refresh({ recheck: true });
    return tasks.value;
  },
  rescan: async () => {
    await refresh({ recheck: true });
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
  openTask: (t) => openTask(t.id),
  openActivity: (t) => {
    if (t?.session_id) openActivity({ sessionId: t.session_id });
    else openTask(t.id);
  },
  askDispatch: (t) => {
    dispatchFor.value = t;
  },
  copyText: (text, label) => copyText(text, label),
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
      return `关联任务当前为「${statusOf(t.status).label}」，仅待审查的任务分支可以合并`;
    }
  }
  if (b?.ahead && gateConfigured.value) {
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
  const branch = s?.kind === "branch" ? s.ref?.name : s?.task?.branch;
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
  syncNow();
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
    gitOverview.value = { extended: false, refs: [], state: null, error: "" };
    return;
  }
  const seq = ++gitReqSeq;
  if (!silent) gitLoading.value = true;
  try {
    const res = await loadGitOverview(proj.root, info.value);
    if (seq === gitReqSeq) gitOverview.value = res;
  } catch (e) {
    if (seq === gitReqSeq && !silent) showError(gitErrorText(e, "读取 Git 状态失败"));
  } finally {
    if (seq === gitReqSeq) gitLoading.value = false;
  }
}

let syncing = false;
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
  syncing = true;
  try {
    const root = proj.root;
    /* 非手动刷新优先用 8 秒内的扫描快照，切页时不重复整仓扫描 */
    applySnap(await scanProject(root, { force: manual || recheck }));
    if (proj.root !== root) return;
    loadError.value = "";
    /* 预检与 Git 概览互不依赖，并行发出 */
    await Promise.all([syncChecks(), loadGitData()]);
    ensureSelection();
    if (selBranchName.value) {
      refreshResolveState(selBranchName.value);
      if (info.value?.is_git && !pre.value[selBranchName.value]) {
        await precheckOne(selBranchName.value, root);
      }
    }
    if (activeTab.value === "graph" && sel.value) await loadGraph({ force: true });
  } catch (e) {
    if (!cached) loadError.value = String(e?.message || e || "加载分支失败");
    showError(e);
  } finally {
    syncing = false;
    loading.value = false;
    refreshing.value = false;
  }
}

/* ---------- 合并 / 删除 / 标记完成（原有后端命令） ---------- */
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
  const reason = mergeBlockReason(branch);
  if (reason) {
    showError(reason);
    return;
  }
  // 任务分支未配置验证命令：先弹警告确认，用户确认后带 allow_unconfigured_gate 继续
  if (!opt?.allow_unconfigured_gate && taskFor(branch) && !(await gateConfiguredNow())) {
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
        other_dirty: otherDirtyOfPlan(plan),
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
    stopResolvePoll();
    await refresh({ recheck: true });
  } catch (e) {
    const block = dirtyBlockOf(e);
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
    showSnackbar(`「${res.title || taskTitle(t)}」已标记完成`);
    await refresh({ recheck: true });
  } catch (e) {
    showError(e);
  } finally {
    setCompleting(t.id, false);
  }
}

function askDelete(branch) {
  if (!branch) return;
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

/* ---------- 提交图与提交详情 ---------- */
const activeTab = ref("overview");
const graphScope = ref("branch");
const graphState = ref({ loading: false, error: "", commits: [], extended: false, key: "" });
const selectedCommit = ref("");
const commitDetail = ref(null);
let graphSeq = 0;
let detailSeq = 0;

const selTabs = computed(() => {
  const s = sel.value;
  if (!s) return [];
  const tabs = [
    { id: "overview", label: "概览" },
    { id: "graph", label: "提交图" },
  ];
  if (s.kind === "branch" || s.kind === "history") {
    tabs.push({ id: "changes", label: "更改" });
  }
  return tabs;
});

function tabHas(id) {
  return selTabs.value.some((t) => t.id === id);
}

const graphScopeOptions = computed(() => {
  const s = sel.value;
  if (!s) return [];
  let first = "当前分支";
  if (s.kind === "branch") first = s.ref.current || s.ref.name === currentBranchName.value ? "当前分支" : "此分支";
  else if (s.kind === "history") first = "此分支";
  else first = "此引用";
  return [
    { id: "branch", label: first },
    { id: "all", label: "全部分支" },
  ];
});

const graphRev = computed(() => {
  const s = sel.value;
  if (!s) return "";
  if (graphScope.value === "all") return "--all";
  if (s.kind === "branch") return s.ref.name;
  if (s.kind === "history") return s.task.branch || "";
  if (s.kind === "remote" || s.kind === "tag") return s.ref.fullName || s.ref.name;
  return "HEAD";
});

const graphFallbackBranches = computed(() => {
  const s = sel.value;
  if (!s) return [];
  if (graphScope.value === "all") return localBranches.value.map((b) => b.name);
  if (s.kind === "branch") return [s.ref.name];
  if (s.kind === "history" && s.task.branch) return [s.task.branch];
  return [];
});

const graphKey = computed(() => (sel.value ? `${sel.value.key}|${graphScope.value}` : ""));

const graphError = computed(() => {
  if (graphState.value.error) return graphState.value.error;
  const s = sel.value;
  if (!isExtended.value && s && (s.kind === "remote" || s.kind === "tag")) {
    return "基础模式不支持远端分支与标签的提交图";
  }
  return "";
});

function fallbackFilesForCommit(hash) {
  const out = [];
  const seen = new Set();
  const h = String(hash || "");
  if (!h) return out;
  for (const sec of info.value?.sectors || []) {
    for (const c of sec.commits || []) {
      const ch = String(c?.hash || "");
      if (!ch || !(ch === h || ch.startsWith(h) || h.startsWith(ch))) continue;
      for (const f of c.files || []) {
        const path = typeof f === "string" ? f : String(f?.path || f?.file || f?.name || "");
        if (!path || seen.has(path)) continue;
        seen.add(path);
        out.push({
          path,
          oldPath: typeof f === "object" ? String(f?.old_path || f?.oldPath || "") : "",
          status: typeof f === "object" ? String(f?.status || f?.code || "") : "",
          additions: typeof f === "object" ? f?.additions ?? null : null,
          deletions: typeof f === "object" ? f?.deletions ?? null : null,
          sector: sec.name || sec.id || "",
          diff: "",
        });
      }
    }
  }
  return out;
}

function detailBase(hash) {
  const commits = graphState.value.commits || [];
  const c = commits.find((x) => x.hash === hash) || commits.find((x) => x.hash.startsWith(hash) || hash.startsWith(x.hash)) || null;
  if (c) {
    return {
      hash: c.hash,
      subject: c.subject || "",
      message: c.message || c.subject || "",
      author: c.author || "",
      time: c.time || 0,
      parents: c.parents || [],
      refs: c.refs || [],
    };
  }
  return { hash, subject: "", message: "", author: "", time: 0, parents: [], refs: [] };
}

function fallbackDetail(hash, base) {
  const files = fallbackFilesForCommit(hash);
  return {
    ...base,
    files,
    file: "",
    diff: "",
    stats: null,
    loading: false,
    fileLoading: false,
    extended: false,
    error: "",
    noFilesNote: files.length ? "" : "暂无文件列表",
  };
}

async function loadDetail(hash, file = "") {
  if (!hash) {
    detailSeq++;
    commitDetail.value = null;
    return;
  }
  const seq = ++detailSeq;
  const base = detailBase(hash);
  const prev = commitDetail.value;
  const sameHash = !!(prev && prev.hash === hash && !prev.loading);
  const canExtended = isExtended.value && !gitCommandMissing("commit_detail");
  if (canExtended) {
    commitDetail.value = file && sameHash
      ? { ...prev, file, fileLoading: true }
      : { ...base, loading: true, extended: true, files: [], file: file || "", diff: "", stats: null };
    try {
      const d = await loadCommitDetail(proj.root, hash, file);
      if (seq !== detailSeq) return;
      const prevFiles = sameHash && prev?.files?.length ? prev.files : [];
      commitDetail.value = {
        ...base,
        ...d,
        files: d.files && d.files.length ? d.files : prevFiles,
        file: file || d.file || "",
        diff: d.diff || "",
        stats: d.stats || null,
        loading: false,
        fileLoading: false,
        extended: true,
        error: "",
      };
    } catch (e) {
      if (seq !== detailSeq) return;
      if (e instanceof GitUnavailableError) {
        commitDetail.value = fallbackDetail(hash, base);
        return;
      }
      commitDetail.value = {
        ...base,
        loading: false,
        fileLoading: false,
        extended: true,
        files: [],
        file: "",
        diff: "",
        stats: null,
        error: gitErrorText(e, "读取提交详情失败"),
      };
    }
    return;
  }
  commitDetail.value = fallbackDetail(hash, base);
}

async function loadGraph({ force = false } = {}) {
  const s = sel.value;
  const seq = ++graphSeq;
  if (!s || !proj.root) {
    graphState.value = { loading: false, error: "", commits: [], extended: false, key: "" };
    selectedCommit.value = "";
    detailSeq++;
    commitDetail.value = null;
    return;
  }
  const key = graphKey.value;
  const keep = graphState.value.key === key && !force;
  graphState.value = {
    loading: true,
    error: "",
    commits: keep ? graphState.value.commits : [],
    extended: keep ? graphState.value.extended : false,
    key,
  };
  let res;
  try {
    res = await loadCommitGraph(proj.root, graphRev.value, {
      limit: 80,
      fallbackBranches: graphFallbackBranches.value,
      tryExtended: isExtended.value,
    });
  } catch (e) {
    res = { extended: false, commits: [], error: gitErrorText(e, "读取提交图失败") };
  }
  if (seq !== graphSeq) return;
  const commits = res.commits || [];
  graphState.value = { loading: false, error: res.error || "", commits, extended: !!res.extended, key };
  if (!commits.length) {
    selectedCommit.value = "";
    detailSeq++;
    commitDetail.value = null;
    return;
  }
  let want = commits.some((c) => c.hash === selectedCommit.value) ? selectedCommit.value : "";
  if (!want) {
    const target = s.kind === "branch" ? s.ref.name : s.kind === "history" ? s.task.branch : "";
    const hit = target ? commits.find((c) => (c.refs || []).includes(target)) : null;
    want = hit?.hash || commits[0].hash;
  }
  selectedCommit.value = want;
  await loadDetail(want);
}

function selectCommit(hash) {
  if (!hash) return;
  if (hash === selectedCommit.value && commitDetail.value && !commitDetail.value.error && !commitDetail.value.loading) return;
  selectedCommit.value = hash;
  loadDetail(hash);
}

function pickCommitFile(path) {
  const d = commitDetail.value;
  if (!d || !path || !d.extended) return;
  if (d.file === path && !d.fileLoading) return;
  loadDetail(d.hash, path);
}

function onGraphScopeChange(val) {
  const next = val === "all" ? "all" : "branch";
  if (next === graphScope.value) return;
  graphScope.value = next;
  selectedCommit.value = "";
  detailSeq++;
  commitDetail.value = null;
  loadGraph();
}

function setTab(id) {
  if (!id || activeTab.value === id) return;
  activeTab.value = id;
  selectedChange.value = null;
  if (id === "graph" && sel.value) {
    if (graphState.value.key !== graphKey.value) loadGraph();
    else if (!graphState.value.loading && graphState.value.error) loadGraph({ force: true });
  }
}

function onTabsChange(e) {
  const t = e?.target?.selectedTab;
  const f = t?.getAttribute?.("for") || "";
  const prefix = "br-tab-";
  if (f.startsWith(prefix)) setTab(f.slice(prefix.length));
}

/* ---------- 工作区更改 / 提交 / Stash ---------- */
const commitMessage = ref("");
const stashNote = ref("");
const wsBusy = ref({});
const selectedChange = ref(null);
let wsSeq = 0;
let wsReq = 0;

const changesBranch = computed(() => {
  const s = sel.value;
  if (!s) return null;
  if (s.kind === "branch") return s.ref;
  if (s.kind === "history") {
    const name = s.task?.branch || "";
    const found = localBranches.value.find((r) => r.name === name);
    if (found) return found;
    return {
      kind: "branch",
      name,
      fullName: `refs/heads/${name}`,
      current: !!name && name === currentBranchName.value,
      aheadBase: mainBranchName.value,
      isTask: name.startsWith("task/"),
      files: [],
    };
  }
  return null;
});

const changesRefInfo = computed(() => {
  const name = changesBranch.value?.name;
  if (!name) return null;
  return localBranches.value.find((r) => r.name === name) || changesBranch.value;
});

const branchFilesFallback = computed(() => {
  const name = changesBranch.value?.name;
  if (!name) return [];
  const out = [];
  const seen = new Set();
  for (const sec of info.value?.sectors || []) {
    for (const t of sec.tasks || []) {
      if (t.branch !== name) continue;
      for (const f of t.files || []) {
        const path = typeof f === "string" ? f : String(f?.path || f?.file || "");
        if (!path || seen.has(path)) continue;
        seen.add(path);
        out.push({
          path,
          status: typeof f === "object" ? String(f?.status || "") : "",
          sector: sec.name || sec.id || "",
        });
      }
    }
  }
  const task = sel.value?.kind === "history" ? sel.value.task : taskFor(name);
  if (task && !out.length) {
    for (const f of task.files || []) {
      const path = typeof f === "string" ? f : String(f?.path || f?.file || "");
      if (path && !seen.has(path)) {
        seen.add(path);
        out.push({ path, status: "", sector: "" });
      }
    }
  }
  return out;
});

function setPathsBusy(paths, staged, on) {
  const next = { ...(wsBusy.value.paths || {}) };
  for (const p of paths) {
    const k = `${staged ? 1 : 0}|${p}`;
    if (on) next[k] = true;
    else delete next[k];
  }
  wsBusy.value = { ...wsBusy.value, paths: next };
}

function setStashBusy(ref, on) {
  const next = { ...(wsBusy.value.stashes || {}) };
  if (on) next[ref] = true;
  else delete next[ref];
  wsBusy.value = { ...wsBusy.value, stashes: next };
}

function closeWorkspaceDiff() {
  wsSeq++;
  selectedChange.value = null;
}

function onChangesFileClick(c) {
  if (!isExtended.value || !c?.path) return;
  if (selectedChange.value && selectedChange.value.path === c.path && selectedChange.value.staged === !!c.staged) {
    closeWorkspaceDiff();
    return;
  }
  const seq = ++wsSeq;
  selectedChange.value = { path: c.path, staged: !!c.staged, loading: true, diff: "", error: "" };
  loadFileDiff(proj.root, c.path, !!c.staged)
    .then((diff) => {
      if (seq !== wsSeq) return;
      selectedChange.value = { ...selectedChange.value, loading: false, diff: diff || "", error: "" };
    })
    .catch((e) => {
      if (seq !== wsSeq) return;
      selectedChange.value = { ...selectedChange.value, loading: false, diff: "", error: gitErrorText(e, "读取差异失败") };
    });
}

async function stagePaths(paths) {
  const list = (Array.isArray(paths) ? paths : [paths]).filter(Boolean);
  if (!list.length) return;
  if (!isExtended.value) {
    showError("当前版本不支持暂存");
    return;
  }
  if (wsBusy.value.stageAll || wsBusy.value.unstageAll || wsBusy.value.commit) return;
  setPathsBusy(list, false, true);
  try {
    await gitStagePaths(proj.root, list);
    if (selectedChange.value && list.includes(selectedChange.value.path)) closeWorkspaceDiff();
    await refresh();
  } catch (e) {
    showError(gitErrorText(e, "暂存失败"));
  } finally {
    setPathsBusy(list, false, false);
  }
}

async function unstagePaths(paths) {
  const list = (Array.isArray(paths) ? paths : [paths]).filter(Boolean);
  if (!list.length) return;
  if (!isExtended.value) {
    showError("当前版本不支持取消暂存");
    return;
  }
  if (wsBusy.value.stageAll || wsBusy.value.unstageAll || wsBusy.value.commit) return;
  setPathsBusy(list, true, true);
  try {
    await gitUnstagePaths(proj.root, list);
    if (selectedChange.value && list.includes(selectedChange.value.path)) closeWorkspaceDiff();
    await refresh();
  } catch (e) {
    showError(gitErrorText(e, "取消暂存失败"));
  } finally {
    setPathsBusy(list, true, false);
  }
}

async function stageAll(items) {
  if (!isExtended.value) {
    showError("当前版本不支持暂存");
    return;
  }
  if (wsBusy.value.stageAll || wsBusy.value.unstageAll || wsBusy.value.commit) return;
  const changes = repoState.value.changes || [];
  const list = Array.isArray(items) && items.length
    ? items.map((c) => c.path).filter(Boolean)
    : changes.filter((c) => c.staged !== true).map((c) => c.path).filter(Boolean);
  if (!list.length) return;
  const nextPaths = { ...(wsBusy.value.paths || {}) };
  for (const p of list) nextPaths[`0|${p}`] = true;
  wsBusy.value = { ...wsBusy.value, stageAll: true, paths: nextPaths };
  try {
    await gitStagePaths(proj.root, list);
    closeWorkspaceDiff();
    await refresh();
  } catch (e) {
    showError(gitErrorText(e, "暂存失败"));
  } finally {
    wsBusy.value = { ...wsBusy.value, stageAll: false, paths: {} };
  }
}

async function unstageAll() {
  if (!isExtended.value) {
    showError("当前版本不支持取消暂存");
    return;
  }
  if (wsBusy.value.stageAll || wsBusy.value.unstageAll || wsBusy.value.commit) return;
  const list = (repoState.value.changes || []).filter((c) => c.staged === true).map((c) => c.path).filter(Boolean);
  if (!list.length) return;
  const nextPaths = { ...(wsBusy.value.paths || {}) };
  for (const p of list) nextPaths[`1|${p}`] = true;
  wsBusy.value = { ...wsBusy.value, unstageAll: true, paths: nextPaths };
  try {
    await gitUnstagePaths(proj.root, list);
    closeWorkspaceDiff();
    await refresh();
  } catch (e) {
    showError(gitErrorText(e, "取消暂存失败"));
  } finally {
    wsBusy.value = { ...wsBusy.value, unstageAll: false, paths: {} };
  }
}

const discardTarget = ref(null);
const discardBusy = ref(false);

function askDiscard(changes) {
  const items = Array.isArray(changes) ? changes : changes ? [changes] : [];
  if (!items.length) return;
  if (!isExtended.value) {
    showError("当前版本不支持丢弃更改");
    return;
  }
  discardTarget.value = { items };
}

async function confirmDiscard() {
  const d = discardTarget.value;
  if (!d || discardBusy.value) return;
  if (!isExtended.value) {
    showError("当前版本不支持丢弃更改");
    return;
  }
  discardBusy.value = true;
  const list = d.items.map((c) => c.path).filter(Boolean);
  try {
    await gitDiscardPaths(proj.root, list);
    discardTarget.value = null;
    closeWorkspaceDiff();
    showSnackbar(`已丢弃 ${list.length} 个文件的改动`);
    await refresh({ recheck: true });
  } catch (e) {
    showError(gitErrorText(e, "丢弃更改失败"));
  } finally {
    discardBusy.value = false;
  }
}

async function doCommit() {
  if (!isExtended.value) {
    showError("当前版本不支持提交");
    return;
  }
  if (wsBusy.value.commit) return;
  const msg = commitMessage.value.trim();
  if (!msg) {
    showError("请填写提交信息");
    return;
  }
  wsBusy.value = { ...wsBusy.value, commit: true };
  try {
    const res = await gitCommitStaged(proj.root, msg);
    commitMessage.value = "";
    closeWorkspaceDiff();
    showSnackbar(gitMessage(res, "已提交"));
    await refresh({ recheck: true });
  } catch (e) {
    showError(gitErrorText(e, "提交失败"));
  } finally {
    wsBusy.value = { ...wsBusy.value, commit: false };
  }
}

async function pushStash() {
  if (!isExtended.value) {
    showError("当前版本不支持 Stash");
    return;
  }
  if (wsBusy.value.stashPush) return;
  wsBusy.value = { ...wsBusy.value, stashPush: true };
  try {
    const res = await gitStashPush(proj.root, stashNote.value.trim());
    stashNote.value = "";
    showSnackbar(gitMessage(res, "已暂存到 Stash"));
    closeWorkspaceDiff();
    await refresh({ recheck: true });
  } catch (e) {
    showError(gitErrorText(e, "Stash 失败"));
  } finally {
    wsBusy.value = { ...wsBusy.value, stashPush: false };
  }
}

async function popStash(s) {
  if (!isExtended.value) {
    showError("当前版本不支持恢复 Stash");
    return;
  }
  const key = s?.ref || "stash@{0}";
  if (wsBusy.value.stashes?.[key]) return;
  setStashBusy(key, true);
  try {
    const res = await gitStashPop(proj.root, s?.ref || null);
    showSnackbar(gitMessage(res, `已恢复 ${key}`));
    closeWorkspaceDiff();
    await refresh({ recheck: true });
  } catch (e) {
    showError(gitErrorText(e, "恢复 Stash 失败"));
  } finally {
    setStashBusy(key, false);
  }
}

const stashDropDlg = ref(null);

function askDropStash(s) {
  if (!s) return;
  if (!isExtended.value) {
    showError("当前版本不支持删除 Stash");
    return;
  }
  stashDropDlg.value = s;
}

async function confirmDropStash() {
  const s = stashDropDlg.value;
  if (!s) return;
  const key = s.ref || "stash@{0}";
  if (wsBusy.value.stashes?.[key]) return;
  setStashBusy(key, true);
  try {
    const res = await gitStashDrop(proj.root, s.ref || null);
    stashDropDlg.value = null;
    showSnackbar(gitMessage(res, `已删除 ${key}`));
    await refresh({ recheck: true });
  } catch (e) {
    showError(gitErrorText(e, "删除 Stash 失败"));
  } finally {
    setStashBusy(key, false);
  }
}

/* ---------- 分支 / 标签写操作 ---------- */
const switchBusy = ref("");
const remoteBusy = ref("");
const renameBusy = ref(false);
const tagDelBusy = ref(false);
const syncBusy = ref("");
const historyBusy = ref(false);

const branchDlg = ref(null);
const renameDlg = ref(null);
const tagDlg = ref(null);
const tagDelDlg = ref(null);
const confirmGit = ref(null);
const resetDlg = ref(null);

const startOptions = computed(() => {
  const out = [];
  const seen = new Set();
  const push = (value, label) => {
    if (!value || seen.has(value)) return;
    seen.add(value);
    out.push({ value, label });
  };
  for (const r of localBranches.value) push(r.name, `${r.name}${r.current || r.name === currentBranchName.value ? "（当前）" : ""}`);
  for (const r of remoteBranches.value) push(r.fullName || r.name, `远端 · ${r.name}`);
  for (const r of tagRefs.value) push(r.fullName || r.name, `标签 · ${r.name}`);
  if (currentBranchName.value) push(currentBranchName.value, `${currentBranchName.value}（当前）`);
  push("HEAD", "HEAD（当前提交）");
  return out;
});

function openNewBranch(start = "") {
  if (!isExtended.value) {
    showError("当前版本不支持新建分支");
    return;
  }
  const fallback = currentBranchName.value || mainBranchName.value || "HEAD";
  branchDlg.value = { name: "", start: start || fallback, checkout: true, busy: false };
}

function validBranchName(name) {
  if (!name) return "请输入分支名";
  if (/\s/.test(name)) return "分支名不能包含空格";
  if (name.startsWith("-") || name.startsWith("/") || name.endsWith("/") || name.includes("..")) return "分支名格式不正确";
  return "";
}

async function submitNewBranch() {
  const d = branchDlg.value;
  if (!d || d.busy) return;
  if (!isExtended.value) {
    showError("当前版本不支持新建分支");
    return;
  }
  const name = d.name.trim();
  const invalid = validBranchName(name);
  if (invalid) {
    showError(invalid);
    return;
  }
  if (localBranches.value.some((b) => b.name === name)) {
    showError("同名本地分支已存在");
    return;
  }
  d.busy = true;
  try {
    const res = await gitBranchCreate(proj.root, name, d.start || null, d.checkout);
    branchDlg.value = null;
    showSnackbar(gitMessage(res, d.checkout ? `已创建并切换到 ${name}` : `已创建分支 ${name}`));
    await refresh({ recheck: true });
    selectedKey.value = `b:${name}`;
  } catch (e) {
    showError(gitErrorText(e, "创建分支失败"));
    if (branchDlg.value) branchDlg.value.busy = false;
  }
}

async function switchToBranch(name) {
  if (!name) return;
  if (!isExtended.value) {
    showError("当前版本不支持切换分支");
    return;
  }
  if (switchBusy.value || merging.value || deleting.value) return;
  switchBusy.value = name;
  try {
    const res = await gitBranchSwitch(proj.root, name);
    showSnackbar(gitMessage(res, `已切换到 ${name}`));
    await refresh({ recheck: true });
    selectedKey.value = `b:${name}`;
  } catch (e) {
    showError(gitErrorText(e, "切换分支失败"));
  } finally {
    switchBusy.value = "";
  }
}

async function checkoutRemote(r) {
  if (!r) return;
  if (!isExtended.value) {
    showError("当前版本不支持检出远端分支");
    return;
  }
  if (remoteBusy.value) return;
  const full = String(r.name || "");
  const local = full.includes("/") ? full.split("/").slice(1).join("/") : full;
  if (!local) {
    showError("无法从远端引用推导本地分支名");
    return;
  }
  if (localBranches.value.some((b) => b.name === local)) {
    await switchToBranch(local);
    return;
  }
  remoteBusy.value = r.fullName || r.name;
  try {
    const res = await gitBranchCreate(proj.root, local, r.fullName || r.name, true);
    showSnackbar(gitMessage(res, `已检出为本地分支 ${local}`));
    await refresh({ recheck: true });
    selectedKey.value = `b:${local}`;
  } catch (e) {
    showError(gitErrorText(e, "检出远端分支失败"));
  } finally {
    remoteBusy.value = "";
  }
}

function openRenameDlg(name) {
  if (!name) return;
  if (!isExtended.value) {
    showError("当前版本不支持重命名分支");
    return;
  }
  renameDlg.value = { oldName: name, name, busy: false };
}

async function submitRename() {
  const d = renameDlg.value;
  if (!d || d.busy) return;
  if (!isExtended.value) {
    showError("当前版本不支持重命名分支");
    return;
  }
  const next = d.name.trim();
  const invalid = validBranchName(next);
  if (invalid) {
    showError(invalid);
    return;
  }
  if (next === d.oldName) {
    renameDlg.value = null;
    return;
  }
  if (localBranches.value.some((b) => b.name === next)) {
    showError("同名本地分支已存在");
    return;
  }
  d.busy = true;
  try {
    const res = await gitBranchRename(proj.root, d.oldName, next);
    const old = d.oldName;
    renameDlg.value = null;
    showSnackbar(gitMessage(res, `已重命名：${old} → ${next}`));
    await refresh({ recheck: true });
    selectedKey.value = `b:${next}`;
  } catch (e) {
    showError(gitErrorText(e, "重命名失败"));
    if (renameDlg.value) renameDlg.value.busy = false;
  }
}

function openTagDlg(target = "HEAD") {
  if (!isExtended.value) {
    showError("当前版本不支持新建标签");
    return;
  }
  tagDlg.value = { name: "", target: target || "HEAD", busy: false };
}

async function submitTag() {
  const d = tagDlg.value;
  if (!d || d.busy) return;
  if (!isExtended.value) {
    showError("当前版本不支持新建标签");
    return;
  }
  const name = d.name.trim();
  if (!name) {
    showError("请输入标签名");
    return;
  }
  if (/\s/.test(name)) {
    showError("标签名不能包含空格");
    return;
  }
  if (tagRefs.value.some((t) => t.name === name)) {
    showError("同名标签已存在");
    return;
  }
  d.busy = true;
  try {
    const res = await gitTagCreate(proj.root, name, d.target || "HEAD");
    tagDlg.value = null;
    showSnackbar(gitMessage(res, `已创建标签 ${name}`));
    await refresh({ recheck: true });
  } catch (e) {
    showError(gitErrorText(e, "创建标签失败"));
    if (tagDlg.value) tagDlg.value.busy = false;
  }
}

function askDeleteTag(name) {
  if (!name) return;
  if (!isExtended.value) {
    showError("当前版本不支持删除标签");
    return;
  }
  tagDelDlg.value = { name };
}

async function confirmDeleteTag() {
  const d = tagDelDlg.value;
  if (!d || tagDelBusy.value) return;
  if (!isExtended.value) {
    showError("当前版本不支持删除标签");
    return;
  }
  tagDelBusy.value = true;
  try {
    const res = await gitTagDelete(proj.root, d.name);
    tagDelDlg.value = null;
    showSnackbar(gitMessage(res, `已删除标签 ${d.name}`));
    await refresh({ recheck: true });
  } catch (e) {
    showError(gitErrorText(e, "删除标签失败"));
  } finally {
    tagDelBusy.value = false;
  }
}

function tagTargetLabel(target) {
  const t = String(target || "HEAD");
  if (/^[0-9a-f]{7,40}$/i.test(t)) return shortHash(t);
  return t;
}

/* ---------- 远端同步 / 历史改写 ---------- */
async function doFetch() {
  if (!isExtended.value) {
    showError("当前版本不支持 Fetch");
    return;
  }
  if (syncBusy.value) return;
  syncBusy.value = "fetch";
  try {
    const res = await gitFetch(proj.root, null);
    showSnackbar(gitMessage(res, "已获取远端更新"));
    await refresh({ recheck: true });
  } catch (e) {
    showError(gitErrorText(e, "获取远端更新失败"));
  } finally {
    syncBusy.value = "";
  }
}

async function doPull() {
  if (!isExtended.value) {
    showError("当前版本不支持拉取");
    return;
  }
  if (syncBusy.value) return;
  syncBusy.value = "pull";
  try {
    const res = await gitPull(proj.root);
    showSnackbar(gitMessage(res, "已拉取远端更新"));
    await refresh({ recheck: true });
  } catch (e) {
    showError(gitErrorText(e, "拉取失败"));
  } finally {
    syncBusy.value = "";
  }
}

async function doPush() {
  if (!isExtended.value) {
    showError("当前版本不支持推送");
    return;
  }
  if (syncBusy.value) return;
  const s = sel.value;
  const b = s?.kind === "branch" ? s.ref : localBranches.value.find((r) => r.current || r.name === currentBranchName.value) || null;
  const name = b?.name || currentBranchName.value;
  if (!name) {
    showError("没有可推送的本地分支");
    return;
  }
  const setUpstream = !b?.upstream;
  syncBusy.value = "push";
  try {
    const res = await gitPush(proj.root, name, setUpstream);
    showSnackbar(gitMessage(res, setUpstream ? "已推送并设置上游" : "已推送"));
    await refresh({ recheck: true });
  } catch (e) {
    showError(gitErrorText(e, "推送失败"));
  } finally {
    syncBusy.value = "";
  }
}

function handleGraphAction(action, hash) {
  if (!hash) return;
  if (action === "tag") {
    openTagDlg(hash);
    return;
  }
  if (!isExtended.value) {
    showError("当前版本不支持该操作");
    return;
  }
  if (action === "cherry-pick") {
    confirmGit.value = {
      type: "cherry-pick",
      hash,
      title: "Cherry-pick 提交",
      text: `将提交 ${shortHash(hash)} 应用到当前分支 ${currentBranchName.value || ""}。`,
      confirmLabel: "Cherry-pick",
    };
  } else if (action === "revert") {
    confirmGit.value = {
      type: "revert",
      hash,
      title: "Revert 提交",
      text: `在当前分支创建一个反向提交，撤销 ${shortHash(hash)} 的改动。`,
      confirmLabel: "Revert",
    };
  } else if (action === "reset") {
    resetDlg.value = { hash, mode: "soft", busy: false };
  }
}

async function runConfirmGit() {
  const d = confirmGit.value;
  if (!d || historyBusy.value) return;
  if (!isExtended.value) {
    showError("当前版本不支持该操作");
    return;
  }
  historyBusy.value = true;
  try {
    const res = d.type === "cherry-pick" ? await gitCherryPick(proj.root, d.hash) : await gitRevert(proj.root, d.hash);
    confirmGit.value = null;
    showSnackbar(gitMessage(res, d.type === "cherry-pick" ? "已 cherry-pick" : "已 revert"));
    await refresh({ recheck: true });
  } catch (e) {
    confirmGit.value = null;
    showError(gitErrorText(e, d.type === "cherry-pick" ? "Cherry-pick 失败" : "Revert 失败"));
  } finally {
    historyBusy.value = false;
  }
}

async function submitReset() {
  const d = resetDlg.value;
  if (!d || d.busy) return;
  if (!isExtended.value) {
    showError("当前版本不支持 Reset");
    return;
  }
  d.busy = true;
  try {
    const res = await gitReset(proj.root, d.hash, d.mode);
    const mode = d.mode;
    resetDlg.value = null;
    showSnackbar(gitMessage(res, `已 ${mode} 重置到 ${shortHash(d.hash)}`));
    await refresh({ recheck: true });
  } catch (e) {
    showError(gitErrorText(e, "Reset 失败"));
    if (resetDlg.value) resetDlg.value.busy = false;
  }
}

async function copyText(text, label = "内容") {
  const val = String(text || "");
  if (!val) return;
  try {
    if (navigator.clipboard?.writeText) await navigator.clipboard.writeText(val);
    else throw new Error("clipboard unavailable");
    showSnackbar(`${label}已复制`);
  } catch (_) {
    showError("复制失败");
  }
}

function pathSegs(p) {
  if (!p) return [];
  return String(p).match(/[^/]+\/?|\//g) || [String(p)];
}

/* ---------- 监听与初始化 ---------- */
watch(
  () => selBranchName.value,
  async (b) => {
    if (!b) return;
    refreshResolveState(b);
    if (info.value?.is_git && !pre.value[b]) await precheckOne(b, proj.root);
  }
);

watch(
  () => sel.value?.key,
  (k) => {
    graphSeq++;
    detailSeq++;
    wsSeq++;
    selectedCommit.value = "";
    commitDetail.value = null;
    graphState.value = { loading: false, error: "", commits: [], extended: false, key: "" };
    graphScope.value = "branch";
    selectedChange.value = null;
    commitMessage.value = "";
    stashNote.value = "";
    wsBusy.value = {};
    if (!k) return;
    if (!selTabs.value.some((t) => t.id === activeTab.value)) activeTab.value = "overview";
    if (activeTab.value === "graph") loadGraph();
  }
);

watch(
  () => {
    const b = sel.value?.kind === "branch" ? sel.value.ref : null;
    return b ? `${b.name}|${b.ahead}|${b.subject}|${b.hash}` : "";
  },
  (sig, prev) => {
    if (!sig || !prev || sig === prev) return;
    const name = sig.split("|")[0];
    if (name === prev.split("|")[0] && activeTab.value === "graph") loadGraph({ force: true });
  }
);

watch([filter, () => search.value.trim()], () => {
  resetSectionLimits();
  const first = visibleSections.value[0]?.items[0];
  selectedKey.value = first ? first.key : "";
});

watch(
  memory,
  (m) => {
    const f = normFilter(m?.branch_filter);
    if (f && f !== filter.value) filter.value = f;
  },
  { immediate: true }
);

watch(
  () => proj.root,
  (r) => {
    selectedKey.value = "";
    resetSectionLimits();
    pre.value = {};
    gateRunning.value = {};
    gateDlg.value = false;
    mergeDlg.value = null;
    resolveStates.value = {};
    stopResolvePoll();
    gitReqSeq++;
    gitOverview.value = { extended: false, refs: [], state: null, error: "" };
    gitLoading.value = false;
    graphSeq++;
    detailSeq++;
    wsSeq++;
    graphState.value = { loading: false, error: "", commits: [], extended: false, key: "" };
    selectedCommit.value = "";
    commitDetail.value = null;
    graphScope.value = "branch";
    activeTab.value = "overview";
    selectedChange.value = null;
    commitMessage.value = "";
    stashNote.value = "";
    wsBusy.value = {};
    branchDlg.value = null;
    renameDlg.value = null;
    tagDlg.value = null;
    tagDelDlg.value = null;
    discardTarget.value = null;
    stashDropDlg.value = null;
    confirmGit.value = null;
    resetDlg.value = null;
    dispatchFor.value = null;
    taskActions.reset();
    taskHub.invalidate();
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

let lastGitSig = "";

watch(
  () => entryOf(proj.root),
  async (snap) => {
    if (!snap || syncing || !pageActive) return;
    const sig = JSON.stringify(snap.info || null);
    const changed = sig !== lastGitSig;
    lastGitSig = sig;
    applySnap(snap);
    await syncChecks();
    ensureSelection();
    refreshResolveState(selBranchName.value);
    /* 只有仓库信息真的变了（提交/切分支/文件变动）才重新拉 git 概览，普通任务轮询不再重复请求 */
    if (changed) loadGitData(true);
  }
);

/* 被 KeepAlive 缓存：离开页面时停掉后台轮询刷新，回来时按需补一次 */
onActivated(() => {
  if (!activatedOnce) {
    activatedOnce = true;
    return;
  }
  pageActive = true;
  const snap = proj.root ? entryOf(proj.root) : null;
  if (snap?.info) applySnap(snap);
  if (proj.root && (!info.value || Date.now() - (snap?.at || 0) > 8000)) refresh();
});

onDeactivated(() => {
  pageActive = false;
  stopResolvePoll();
});

  /* ---- 模板写回 setter（避免解构 ref 后模板直接赋值） ---- */
  const setSearch = (v) => { search.value = v; };
  const setCommitMessage = (v) => { commitMessage.value = v; };
  const setStashNote = (v) => { stashNote.value = v; };
  const setConfirmDel = (v) => { confirmDel.value = v; };
  const setGateDlg = (v) => { gateDlg.value = v; };
  const setBranchDlg = (v) => { branchDlg.value = v; };
  const setRenameDlg = (v) => { renameDlg.value = v; };
  const setTagDlg = (v) => { tagDlg.value = v; };
  const setTagDelDlg = (v) => { tagDelDlg.value = v; };
  const setDiscardTarget = (v) => { discardTarget.value = v; };
  const setStashDropDlg = (v) => { stashDropDlg.value = v; };
  const setConfirmGit = (v) => { confirmGit.value = v; };
  const setResetDlg = (v) => { resetDlg.value = v; };
  const setGateWarn = (v) => { gateWarn.value = v; };
  const setMergeDlg = (v) => { mergeDlg.value = v; };
  const setDispatchFor = (v) => { dispatchFor.value = v; };
  const setGateFormField = (key, v) => { if (gateForm.value) gateForm.value[key] = v; };
  const setBranchDlgField = (key, v) => { if (branchDlg.value) branchDlg.value[key] = v; };
  const setRenameDlgField = (key, v) => { if (renameDlg.value) renameDlg.value[key] = v; };
  const setTagDlgField = (key, v) => { if (tagDlg.value) tagDlg.value[key] = v; };
  const setResetDlgField = (key, v) => { if (resetDlg.value) resetDlg.value[key] = v; };


  return {
    proj,
    go,
    openTask,
    openActivity,
    work,
    info,
    tasks,
    pre,
    merging,
    deleting,
    agents,
    mergeDlg,
    gateWarn,
    resolveStates,
    resolveBusy,
    resolvePending,
    resolvePoll,
    completing,
    confirmDel,
    loading,
    refreshing,
    loadError,
    pageActive,
    activatedOnce,
    selectedKey,
    filter,
    search,
    collapsed,
    gitOverview,
    gitLoading,
    gitReqSeq,
    commitFallbackNote,
    modeNoteText,
    isExtended,
    refs,
    repoState,
    localBranches,
    remoteBranches,
    tagRefs,
    currentBranchName,
    mainBranchName,
    hasRemote,
    currentRef,
    syncAhead,
    syncBehind,
    STATUS,
    canMarkComplete,
    isCompleting,
    setCompleting,
    statusOf,
    LEGACY_TASK_TITLES,
    taskTitle,
    FILTERS,
    normFilter,
    pickFilter,
    taskBranches,
    historyTasks,
    taskFor,
    refsOf,
    referencedByOf,
    refGoal,
    branchPill,
    branchItem,
    remoteItem,
    tagItem,
    sections,
    searchTextOf,
    visibleSections,
    menuItems,
    sideMenuItems,
    SECTION_BATCH,
    secLimits,
    sectionLimit,
    sectionItems,
    sectionRemaining,
    loadMoreSection,
    resetSectionLimits,
    filterCount,
    menuId,
    setCollapsed,
    sel,
    selBranchName,
    selBadge,
    selTitleIcon,
    selSubline,
    selectItem,
    ensureSelection,
    gatePre,
    gateAcceptance,
    gateCfg,
    gateRunning,
    gateDlg,
    gateForm,
    gateSaving,
    gateRunAfter,
    loadGateCfg,
    gateConfigured,
    gateTest,
    selGates,
    selGateRuns,
    selGateRunning,
    openGateDlg,
    setGateMode,
    gateHelperAgent,
    generateGateCfg,
    setTaskLocal,
    taskActions,
    mergeFlow,
    mfGateWarn,
    mfGateWarnTitle,
    mfMergeDlg,
    dispatchFor,
    confirmDispatchFromDialog,
    reproposeFromDialog,
    taskHub,
    historyMenuItems,
    openHistoryMenu,
    onItemContextMenu,
    onItemKeydown,
    onMoreKeydown,
    runGates,
    saveGateCfg,
    findLocalBranch,
    blockReason,
    mergeBlockReason,
    dirtyBlockOf,
    otherDirtyOfPlan,
    loadAgents,
    agentReady,
    canAgentResolve,
    selResolve,
    selConflictFiles,
    resolvedCount,
    refreshResolveState,
    stopResolvePoll,
    syncResolvePoll,
    resolveWithAgent,
    abortResolve,
    openTempResolve,
    closeTempResolve,
    precheckOne,
    applySnap,
    syncChecks,
    loadGitData,
    syncing,
    refresh,
    gateConfiguredNow,
    mergeBranch,
    confirmMergeDirty,
    confirmGateWarn,
    markCompleteBranch,
    markCompleteTask,
    askDelete,
    removeBranch,
    activeTab,
    graphScope,
    graphState,
    selectedCommit,
    commitDetail,
    graphSeq,
    detailSeq,
    selTabs,
    tabHas,
    graphScopeOptions,
    graphRev,
    graphFallbackBranches,
    graphKey,
    graphError,
    fallbackFilesForCommit,
    detailBase,
    fallbackDetail,
    loadDetail,
    loadGraph,
    selectCommit,
    pickCommitFile,
    onGraphScopeChange,
    setTab,
    onTabsChange,
    commitMessage,
    stashNote,
    wsBusy,
    selectedChange,
    wsSeq,
    wsReq,
    changesBranch,
    changesRefInfo,
    branchFilesFallback,
    setPathsBusy,
    setStashBusy,
    closeWorkspaceDiff,
    onChangesFileClick,
    stagePaths,
    unstagePaths,
    stageAll,
    unstageAll,
    discardTarget,
    discardBusy,
    askDiscard,
    confirmDiscard,
    doCommit,
    pushStash,
    popStash,
    stashDropDlg,
    askDropStash,
    confirmDropStash,
    switchBusy,
    remoteBusy,
    renameBusy,
    tagDelBusy,
    syncBusy,
    historyBusy,
    branchDlg,
    renameDlg,
    tagDlg,
    tagDelDlg,
    confirmGit,
    resetDlg,
    startOptions,
    openNewBranch,
    validBranchName,
    submitNewBranch,
    switchToBranch,
    checkoutRemote,
    openRenameDlg,
    submitRename,
    openTagDlg,
    submitTag,
    askDeleteTag,
    confirmDeleteTag,
    tagTargetLabel,
    doFetch,
    doPull,
    doPush,
    handleGraphAction,
    runConfirmGit,
    submitReset,
    copyText,
    pathSegs,
    lastGitSig,
    memory,
    saveMemory,
    ago,
    fullTime,
    shortHash,
    setSearch,
    setCommitMessage,
    setStashNote,
    setConfirmDel,
    setGateDlg,
    setBranchDlg,
    setRenameDlg,
    setTagDlg,
    setTagDelDlg,
    setDiscardTarget,
    setStashDropDlg,
    setConfirmGit,
    setResetDlg,
    setGateWarn,
    setMergeDlg,
    setDispatchFor,
    setGateFormField,
    setBranchDlgField,
    setRenameDlgField,
    setTagDlgField,
    setResetDlgField,
  };
}
