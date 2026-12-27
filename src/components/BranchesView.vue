<script setup>
import { ref, computed, watch, inject, onUnmounted, onActivated, onDeactivated } from "vue";
import { invoke } from "../lib/tauri.js";
import AppDialog from "./AppDialog.vue";
import MergeDirtyDialog from "./MergeDirtyDialog.vue";
import PageHeader from "./PageHeader.vue";
import SectionLabel from "./SectionLabel.vue";
import EmptyState from "./EmptyState.vue";
import StatusChip from "./StatusChip.vue";
import PageSkeleton from "./PageSkeleton.vue";
import PageFab from "./PageFab.vue";
import BranchCommitGraph from "./BranchCommitGraph.vue";
import BranchChangesPanel from "./BranchChangesPanel.vue";
import MarkdownView from "./MarkdownView.vue";
import DetailNotice from "./DetailNotice.vue";
import { showError, showSnackbar } from "../composables/useSnackbar.js";
import { openContextMenu } from "../composables/useContextMenu.js";
import { useTaskActions } from "../composables/useTaskActions.js";
import { useMergeFlow } from "../composables/useMergeFlow.js";
import { useTaskCommandHub } from "../composables/useTaskCommandHub.js";
import { PROJECT_WORK } from "../composables/useProjectWork.js";
import TaskDispatchDialog from "./TaskDispatchDialog.vue";
import TaskMergeDialogs from "./TaskMergeDialogs.vue";
import { getAiHelperAgent } from "../lib/aiHelper.js";
import { useNow, ago, fullTime, syncNow } from "../composables/useClock.js";
import { entryOf, scanProject, writeTasks } from "../composables/useProjectScan.js";
import { useProjectMemory } from "../composables/useProjectMemory.js";
import { fetchListAgents } from "../composables/useInvokeCache.js";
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
</script>

<template>
  <m3e-content-pane class="page br-page" :class="{ 'fixed-layout': !!(info && info.is_git) }">
    <div class="br-body">
    <PageHeader title="分支">
      <template #actions>
        <div v-if="proj.root && info && info.is_git" class="hdr-actions">
          <m3e-split-button
            variant="tonal"
            size="small"
            class="sync-split"
            :disabled="!isExtended || !hasRemote || !!syncBusy"
            :title="!isExtended ? '基础模式：暂不支持远端同步' : !hasRemote ? '没有配置远端' : '同步远端更新'"
          >
            <m3e-button
              slot="leading-button"
              :disabled="!isExtended || !hasRemote || !!syncBusy"
              :title="!isExtended ? '基础模式：暂不支持 Fetch' : !hasRemote ? '没有配置远端' : '获取远端更新'"
              @click="doFetch"
            >
              <span class="material-symbols-rounded" slot="icon" :class="{ spin: !!syncBusy }" aria-hidden="true">{{
                syncBusy ? "progress_activity" : "sync"
              }}</span>
              同步
            </m3e-button>
            <m3e-icon-button
              slot="trailing-button"
              aria-label="更多同步操作"
              title="拉取 Pull / 推送 Push"
              :disabled="!isExtended || !hasRemote || !!syncBusy"
            >
              <span class="material-symbols-rounded" aria-hidden="true">keyboard_arrow_down</span>
              <m3e-menu-trigger for="sync-menu"></m3e-menu-trigger>
            </m3e-icon-button>
          </m3e-split-button>
          <m3e-button
            variant="tonal"
            size="small"
            :disabled="!isExtended"
            :title="!isExtended ? '基础模式：暂不支持新建分支' : '新建本地分支'"
            @click="openNewBranch()"
          >
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">add</span>
            新建分支
          </m3e-button>
        </div>
      </template>
    </PageHeader>

    <m3e-menu id="sync-menu" class="sync-menu" position-x="before" position-y="below">
      <m3e-menu-item @click="doPull">
        <span slot="icon" class="material-symbols-rounded" :class="{ spin: syncBusy === 'pull' }" aria-hidden="true">{{
          syncBusy === "pull" ? "progress_activity" : "arrow_downward"
        }}</span>
        拉取 Pull<template v-if="syncBehind"> · 落后 {{ syncBehind }}</template>
      </m3e-menu-item>
      <m3e-menu-item @click="doPush">
        <span slot="icon" class="material-symbols-rounded" :class="{ spin: syncBusy === 'push' }" aria-hidden="true">{{
          syncBusy === "push" ? "progress_activity" : "arrow_upward"
        }}</span>
        推送 Push<template v-if="syncAhead"> · 领先 {{ syncAhead }}</template>
      </m3e-menu-item>
    </m3e-menu>

    <PageFab v-if="proj.root">
      <m3e-fab
        variant="secondary-container"
        size="small"
        :disabled="refreshing"
        :aria-label="refreshing ? '刷新中' : '刷新分支'"
        :title="refreshing ? '刷新中' : '刷新分支'"
        @click="refresh({ manual: true })"
      >
        <span class="material-symbols-rounded" :class="{ spin: refreshing }" aria-hidden="true">{{
          refreshing ? "progress_activity" : "refresh"
        }}</span>
      </m3e-fab>
    </PageFab>

    <EmptyState v-if="!proj.root" icon="folder_open" title="暂无项目" brand fill>
      <m3e-button variant="filled" @click="go('map')">
        打开地图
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
        <div class="split br-split">
          <!-- 左侧：VS Code 风格的分支 / 标签 / 历史侧栏 -->
          <aside class="br-side">
            <div class="side-head">
              <div class="side-repo">
                <span class="material-symbols-rounded" aria-hidden="true">account_tree</span>
                <div class="side-repo-text">
                  <b class="side-repo-name">{{ info.name }}</b>
                  <span class="tiny mono side-repo-branch">{{ currentBranchName || "detached HEAD" }}</span>
                </div>
                <span v-if="repoState.dirty_total" class="dirty-pill" :title="`${repoState.dirty_total} 个未提交改动`">
                  {{ repoState.dirty_total }} 改动
                </span>
                <span class="mode-pill" :class="{ ext: isExtended }" :title="isExtended ? '完整 Git 功能' : '部分 Git 功能不可用'">
                  {{ isExtended ? "完整" : "基础" }}
                </span>
              </div>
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
                  aria-label="搜索分支、标签或任务"
                  placeholder="搜索分支、标签或任务"
                  autocomplete="off"
                  autocorrect="off"
                  autocapitalize="off"
                  spellcheck="false"
                  :value="search"
                  @input="search = $event.target.value"
                />
              </m3e-search-bar>
              <div class="side-filter-row" role="toolbar" aria-label="筛选与排序">
                <m3e-button
                  v-for="f in FILTERS"
                  :key="f.id"
                  :variant="filter === f.id ? 'tonal' : 'text'"
                  size="extra-small"
                  toggle
                  :data-filter="f.id"
                  :selected="filter === f.id"
                  :aria-label="`${f.label} · ${filterCount(f.id)}`"
                  :title="`${f.label} · ${filterCount(f.id)}`"
                  @click="pickFilter(f.id)"
                >
                  {{ f.label }}
                  <span class="fcnt">{{ filterCount(f.id) }}</span>
                </m3e-button>
              </div>
            </div>

            <div class="side-groups scroll-y">
              <m3e-accordion v-if="visibleSections.length" multi class="side-accordion">
                <m3e-expansion-panel
                  v-for="sec in visibleSections"
                  :key="sec.id"
                  class="side-panel"
                  :open="!collapsed[sec.id]"
                  @opened="setCollapsed(sec.id, false)"
                  @closed="setCollapsed(sec.id, true)"
                >
                  <span slot="header" class="group-head">
                    <span class="group-label">{{ sec.label }}</span>
                    <span class="group-count">{{ sec.items.length }}</span>
                  </span>
                  <m3e-selection-list
                    :id="`br-sec-${sec.id}`"
                    variant="segmented"
                    hide-selection-indicator
                    class="branch-list"
                    :aria-label="`${sec.label}列表`"
                    @change="selectItem($event.target.value)"
                  >
                    <m3e-list-option
                      v-for="it in sectionItems(sec)"
                      :key="it.key"
                      :value="it.key"
                      :selected="selectedKey === it.key"
                      class="br-item nav-item"
                      @contextmenu="onItemContextMenu($event, it)"
                      @keydown="onItemKeydown($event, it)"
                    >
                    <span class="br-item-icon material-symbols-rounded" slot="leading" aria-hidden="true">{{ it.icon }}</span>
                      <span class="br-item-top">
                        <span class="ttl mono">{{ it.label }}</span>
                        <span class="trail">
                          <StatusChip
                            v-if="it.showPill"
                            plain
                            :tone="it.pill.cls"
                            :icon="it.pill.icon"
                            :title="it.pill.text"
                            :aria-label="it.pill.text"
                          >{{ it.pill.text }}</StatusChip>
                          <m3e-icon-button
                            v-if="it.kind === 'history'"
                            variant="text"
                            size="extra-small"
                            width="narrow"
                            aria-label="更多操作"
                            title="更多操作"
                            @click.stop="openHistoryMenu($event, it.task)"
                            @keydown.stop="onMoreKeydown($event, it.task)"
                          >
                            <span class="material-symbols-rounded" aria-hidden="true">more_vert</span>
                          </m3e-icon-button>
                          <m3e-icon-button
                            v-else
                            variant="text"
                            size="extra-small"
                            width="narrow"
                            aria-label="更多操作"
                            title="更多操作"
                            @click.stop
                            @keydown.stop
                          >
                            <m3e-menu-trigger :for="menuId(it)">
                              <span class="material-symbols-rounded" aria-hidden="true">more_vert</span>
                            </m3e-menu-trigger>
                          </m3e-icon-button>
                        </span>
                      </span>
                      <span slot="supporting-text" class="tmeta br-meta">
                        <span class="br-goal">{{ it.goal }}</span>
                        <span class="br-sub">
                          <span :title="it.time ? fullTime(it.time) : ''">{{ it.time ? ago(it.time) : "—" }}</span>
                          <template v-if="it.kind === 'branch'">
                            <span>·</span>
                            <span>{{ it.ahead ? `领先 ${it.ahead} 提交` : "无新提交" }}</span>
                          </template>
                          <template v-else-if="it.kind === 'remote' && it.ref.ahead">
                            <span>·</span>
                            <span>领先 {{ it.ref.ahead }}</span>
                          </template>
                          <template v-else-if="it.kind === 'tag' && it.ref.hash">
                            <span>·</span>
                            <span>{{ shortHash(it.ref.hash) }}</span>
                          </template>
                        </span>
                      </span>
                    </m3e-list-option>
                  </m3e-selection-list>
                  <div v-if="sectionRemaining(sec) > 0" class="sec-more">
                    <m3e-button variant="outlined" size="small" @click="loadMoreSection(sec)">
                      加载更多（剩余 {{ sectionRemaining(sec) }} 条）
                    </m3e-button>
                  </div>
                </m3e-expansion-panel>
              </m3e-accordion>
              <EmptyState
                v-else
                :icon="search.trim() ? 'search_off' : filter === 'history' ? 'history' : filter === 'tag' ? 'label' : filter === 'remote' ? 'cloud' : 'call_split'"
                :title="search.trim() ? '没有匹配的分支' : filter === 'history' ? '暂无历史记录' : filter === 'tag' ? '暂无标签' : filter === 'remote' ? '没有远端分支' : filter === 'all' ? '暂无分支' : '没有该类分支'"
              />
            </div>
          </aside>

          <!-- 右侧：详情 -->
          <div class="detail-col">
            <m3e-card v-if="sel" :key="sel.key" class="detail">
              <div class="detail-fixed">
                <div class="detail-head">
                  <span class="detail-kind material-symbols-rounded" aria-hidden="true">{{ selTitleIcon }}</span>
                  <div class="grow detail-title-box">
                    <h3 :class="{ mono: sel.kind !== 'history' }">{{ sel.kind === "history" ? taskTitle(sel.task) : sel.ref.name }}</h3>
                    <span v-if="selSubline" class="tiny detail-sub" :title="selSubline">{{ selSubline }}</span>
                  </div>
                  <StatusChip
                    plain
                    :tone="selBadge.cls"
                    :icon="selBadge.icon"
                    :title="selBadge.label"
                    :aria-label="selBadge.label"
                  >{{ selBadge.label }}</StatusChip>
                </div>

                <DetailNotice
                  v-if="sel.task && (sel.task.last_error || ['failed', 'terminated'].includes(sel.task.status))"
                  :tone="sel.task.last_error || sel.task.status === 'failed' ? 'bad' : 'warn'"
                  :icon="sel.task.last_error || sel.task.status === 'failed' ? 'error' : 'warning'"
                  :title="sel.task.last_error ? (sel.task.status === 'failed' ? '任务执行失败' : '最近一次错误') : '任务执行已中断'"
                  :detail="sel.task.last_error || ''"
                />

                <div class="row ops">
                  <template v-if="sel.kind === 'branch'">
                    <m3e-button
                      v-if="!(sel.ref.current || sel.ref.name === currentBranchName)"
                      variant="tonal"
                      :disabled="!isExtended || !!switchBusy || !!merging || !!deleting || !!selResolve?.in_progress"
                      :title="!isExtended ? '基础模式：暂不支持切换分支' : '切换到该分支'"
                      @click="switchToBranch(sel.ref.name)"
                    >
                      <span
                        class="material-symbols-rounded"
                        slot="icon"
                        :class="{ spin: switchBusy === sel.ref.name }"
                        aria-hidden="true"
                      >{{ switchBusy === sel.ref.name ? "progress_activity" : "swap_horiz" }}</span>
                      {{ switchBusy === sel.ref.name ? "切换中" : "切换" }}
                    </m3e-button>
                    <m3e-button
                      variant="filled"
                      :disabled="!!mergeBlockReason(sel.ref.name) || !!merging || !!deleting || !!selResolve?.in_progress"
                      @click="mergeBranch(sel.ref.name)"
                    >
                      <span
                        class="material-symbols-rounded"
                        slot="icon"
                        :class="{ spin: merging === sel.ref.name }"
                        aria-hidden="true"
                      >{{ merging === sel.ref.name ? "progress_activity" : "merge" }}</span>
                      {{ merging === sel.ref.name ? "合并中" : `合并到 ${mainBranchName}` }}
                    </m3e-button>
                    <m3e-icon-button
                      variant="outlined"
                      aria-label="重命名分支"
                      title="重命名分支"
                      :disabled="!isExtended || renameBusy || !!merging || !!deleting"
                      @click="openRenameDlg(sel.ref.name)"
                    >
                      <span class="material-symbols-rounded" aria-hidden="true">edit</span>
                    </m3e-icon-button>
                    <m3e-icon-button
                      v-if="sel.task && canMarkComplete(sel.task.status)"
                      variant="tonal"
                      aria-label="标记完成"
                      title="标记完成"
                      :disabled="!!merging || !!deleting || isCompleting(sel.ref.name)"
                      @click="markCompleteBranch(sel.ref.name)"
                    >
                      <span
                        class="material-symbols-rounded"
                        :class="{ spin: isCompleting(sel.ref.name) }"
                        aria-hidden="true"
                      >{{ isCompleting(sel.ref.name) ? "progress_activity" : "task_alt" }}</span>
                    </m3e-icon-button>
                    <m3e-icon-button
                      variant="outlined"
                      aria-label="删除分支"
                      title="删除分支"
                      :disabled="sel.ref.current || sel.ref.name === currentBranchName || !!merging || !!deleting"
                      @click="askDelete(sel.ref.name)"
                    >
                      <span
                        class="material-symbols-rounded"
                        :class="{ spin: deleting === sel.ref.name }"
                        aria-hidden="true"
                      >{{ deleting === sel.ref.name ? "progress_activity" : "delete" }}</span>
                    </m3e-icon-button>
                    <span class="grow"></span>
                    <m3e-button
                      v-if="sel.task"
                      variant="text"
                      size="extra-small"
                      @click="openTask(sel.task.id)"
                    >
                      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">checklist</span>
                      打开任务
                    </m3e-button>
                    <m3e-button
                      variant="text"
                      size="extra-small"
                      :disabled="!isExtended"
                      :title="!isExtended ? '基础模式：暂不支持新建标签' : '在当前分支新建标签'"
                      @click="openTagDlg(sel.ref.name)"
                    >
                      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">new_label</span>
                      新建标签
                    </m3e-button>
                  </template>

                  <template v-else-if="sel.kind === 'remote'">
                    <m3e-button
                      variant="filled"
                      :disabled="!isExtended || !!remoteBusy || !!merging || !!deleting"
                      :title="!isExtended ? '基础模式：暂不支持新建分支' : `检出为本地分支并切换`"
                      @click="checkoutRemote(sel.ref)"
                    >
                      <span
                        class="material-symbols-rounded"
                        slot="icon"
                        :class="{ spin: !!remoteBusy }"
                        aria-hidden="true"
                      >{{ remoteBusy ? "progress_activity" : "download" }}</span>
                      {{ remoteBusy ? "检出中" : "检出为本地分支" }}
                    </m3e-button>
                    <m3e-icon-button
                      variant="outlined"
                      aria-label="复制远端分支名"
                      title="复制完整引用名"
                      @click="copyText(sel.ref.fullName || sel.ref.name, '远端引用名')"
                    >
                      <span class="material-symbols-rounded" aria-hidden="true">content_copy</span>
                    </m3e-icon-button>
                  </template>

                  <template v-else-if="sel.kind === 'tag'">
                    <m3e-button
                      variant="filled"
                      :disabled="!isExtended"
                      :title="!isExtended ? '基础模式：暂不支持新建分支' : '从此标签创建并切换新分支'"
                      @click="openNewBranch(sel.ref.fullName || sel.ref.name)"
                    >
                      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">add</span>
                      从此标签新建分支
                    </m3e-button>
                    <m3e-icon-button
                      variant="outlined"
                      aria-label="删除标签"
                      title="删除标签"
                      :disabled="!isExtended || tagDelBusy"
                      @click="askDeleteTag(sel.ref.name)"
                    >
                      <span class="material-symbols-rounded" aria-hidden="true">delete</span>
                    </m3e-icon-button>
                    <m3e-icon-button
                      variant="outlined"
                      aria-label="复制标签名"
                      title="复制标签名"
                      @click="copyText(sel.ref.name, '标签名')"
                    >
                      <span class="material-symbols-rounded" aria-hidden="true">content_copy</span>
                    </m3e-icon-button>
                  </template>

                  <template v-else-if="sel.kind === 'history'">
                    <m3e-button variant="filled" @click="openTask(sel.task.id)">
                      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">checklist</span>
                      打开任务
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
                  </template>
                </div>

                <template v-if="sel.kind === 'branch'">
                  <p v-if="mergeBlockReason(sel.ref.name)" class="tiny op-hint">
                    {{ mergeBlockReason(sel.ref.name) }}
                  </p>
                  <p v-else-if="!sel.ref.ahead" class="tiny op-hint">
                    没有领先 {{ mainBranchName }} 的新提交，合并将直接清理该分支
                  </p>
                  <p v-if="!isExtended" class="tiny op-hint">
                    基础模式：写操作已禁用
                  </p>
                </template>
                <p v-else-if="sel.kind === 'remote' && !isExtended" class="tiny op-hint">
                  基础模式：远端引用只读
                </p>
                <p v-else-if="sel.kind === 'tag' && !isExtended" class="tiny op-hint">
                  基础模式：标签只读
                </p>
              </div>

              <m3e-tabs
                class="detail-tabs"
                variant="primary"
                aria-label="分支详情分区"
                @change="onTabsChange"
              >
                <m3e-tab
                  v-for="t in selTabs"
                  :key="t.id"
                  :for="`br-tab-${t.id}`"
                  :selected="activeTab === t.id"
                  @click="setTab(t.id)"
                >
                  {{ t.label }}
                </m3e-tab>

                <!-- 概览 -->
                <m3e-tab-panel v-if="tabHas('overview')" id="br-tab-overview" class="detail-panel scroll-y">
                  <m3e-callout v-if="gitOverview.error" variant="error">
                    <span slot="label">读取 Git 扩展状态失败</span>
                    {{ gitOverview.error }}
                  </m3e-callout>
                  <m3e-callout v-if="!isExtended" variant="secondary">
                    <span slot="label">基础模式</span>
                    {{ modeNoteText }}
                  </m3e-callout>
                  <m3e-callout v-if="sel.kind === 'branch' && (repoState.merging || repoState.rebasing || repoState.cherry_picking)" variant="tertiary">
                    <span slot="label">仓库正在处理中</span>
                    {{ repoState.merging ? "合并" : repoState.rebasing ? "变基" : "Cherry-pick" }}尚未完成，请先处理或中止当前操作。
                  </m3e-callout>

                  <!-- 本地分支概览 -->
                  <template v-if="sel.kind === 'branch'">
                    <m3e-list variant="segmented">
                      <m3e-list-item>
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">info</span>
                        当前状态
                        <span slot="supporting-text">{{ sel.ref.current || sel.ref.name === currentBranchName ? "当前所在分支" : "本地分支" }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.ref.ahead">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">trending_up</span>
                        领先 {{ sel.ref.aheadBase || mainBranchName }}
                        <span slot="supporting-text">{{ sel.ref.ahead }} 提交</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.ref.behind">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">trending_down</span>
                        落后上游
                        <span slot="supporting-text">{{ sel.ref.behind }} 提交</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.ref.upstream">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">cloud</span>
                        上游
                        <span slot="supporting-text" class="mono">{{ sel.ref.upstream }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.ref.changed">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">difference</span>
                        改动文件
                        <span slot="supporting-text">{{ sel.ref.changed }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.ref.hash">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">commit</span>
                        HEAD
                        <span slot="supporting-text" class="mono">{{ shortHash(sel.ref.hash) }}</span>
                      </m3e-list-item>
                      <m3e-list-item>
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">notes</span>
                        最近提交
                        <span slot="supporting-text">{{ sel.ref.subject || "无提交" }}</span>
                      </m3e-list-item>
                      <m3e-list-item :title="sel.ref.time ? fullTime(sel.ref.time) : ''">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">schedule</span>
                        时间
                        <span slot="supporting-text">{{ sel.ref.time ? ago(sel.ref.time) : "—" }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.ref.worktree">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">folder_open</span>
                        Worktree
                        <div slot="supporting-text" class="tab-block">
                          <span class="mono path-wrap"><span v-for="(seg, i) in pathSegs(sel.ref.worktree)" :key="i" class="pseg">{{ seg }}</span></span>
                        </div>
                      </m3e-list-item>
                    </m3e-list>

                    <m3e-list v-if="sel.task" variant="segmented">
                      <m3e-list-item>
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">assignment</span>
                        关联任务
                        <div slot="supporting-text" class="tab-block">
                          <div class="task-line">
                            <StatusChip
                              plain
                              :tone="statusOf(sel.task.status).cls"
                              :icon="statusOf(sel.task.status).icon"
                              :title="statusOf(sel.task.status).label"
                              :aria-label="statusOf(sel.task.status).label"
                            />
                            <b>{{ taskTitle(sel.task) }}</b>
                          </div>
                        </div>
                      </m3e-list-item>
                      <m3e-list-item v-for="g in selGates" :key="g.key">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">fact_check</span>
                        {{ g.label }}
                        <div slot="supporting-text" class="tab-block">
                          <div class="gate-val">
                            <StatusChip
                              plain
                              :tone="g.cls"
                              :icon="g.icon"
                              :title="g.text"
                              :aria-label="g.text"
                            />
                            <span class="gtext">{{ g.text }}</span>
                          </div>
                        </div>
                      </m3e-list-item>
                      <m3e-list-item>
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">science</span>
                        测试门禁
                        <div slot="supporting-text" class="tab-block">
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
                        </div>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.task.gate_result && !sel.task.gate_result.passed">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">error</span>
                        失败输出
                        <div slot="supporting-text" class="tab-block">
                          <MarkdownView class="tiny op-hint" :source="sel.task.gate_result.note" />
                        </div>
                      </m3e-list-item>
                      <m3e-list-item v-if="selGateRuns.length">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">history</span>
                        运行记录
                        <span slot="trailing" class="tiny">{{ selGateRuns.length }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-for="run in selGateRuns" :key="run.key">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">terminal</span>
                        <div class="gate-run">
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
                      </m3e-list-item>
                    </m3e-list>

                    <!-- 关联任务的引用关系 -->
                    <m3e-list
                      v-if="sel.task && (refsOf(sel.task).length || referencedByOf(sel.task).length)"
                      variant="segmented"
                    >
                      <m3e-list-item v-if="refsOf(sel.task).length">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">link</span>
                        引用任务（本任务完成后一并完成）
                        <span slot="trailing" class="tiny">{{ refsOf(sel.task).length }}</span>
                      </m3e-list-item>
                      <m3e-list-item
                        v-for="r in refsOf(sel.task)"
                        :key="`ref-${r.id}`"
                        class="ref-item nav-item"
                        @click="openTask(r.id)"
                      >
                        <StatusChip
                          slot="leading"
                          plain
                          class="status-pill"
                          :tone="statusOf(r.status).cls"
                          :icon="statusOf(r.status).icon"
                          :title="statusOf(r.status).label"
                          :aria-label="statusOf(r.status).label"
                        />
                        <span class="ref-title" :title="taskTitle(r)">{{ taskTitle(r) }}</span>
                        <span slot="supporting-text" class="ref-meta">
                          <span class="mono" :title="`#${r.id}`">#{{ r.id }}</span>
                          <span v-if="refGoal(r)" class="ref-goal" :title="refGoal(r)">{{ refGoal(r) }}</span>
                        </span>
                      </m3e-list-item>
                      <m3e-list-item v-if="referencedByOf(sel.task).length">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">hub</span>
                        被其他任务引用
                        <span slot="trailing" class="tiny">{{ referencedByOf(sel.task).length }}</span>
                      </m3e-list-item>
                      <m3e-list-item
                        v-for="r in referencedByOf(sel.task)"
                        :key="`refby-${r.id}`"
                        class="ref-item nav-item"
                        @click="openTask(r.id)"
                      >
                        <StatusChip
                          slot="leading"
                          plain
                          class="status-pill"
                          :tone="statusOf(r.status).cls"
                          :icon="statusOf(r.status).icon"
                          :title="statusOf(r.status).label"
                          :aria-label="statusOf(r.status).label"
                        />
                        <span class="ref-title" :title="taskTitle(r)">{{ taskTitle(r) }}</span>
                        <span slot="supporting-text" class="ref-meta">
                          <span class="mono" :title="`#${r.id}`">#{{ r.id }}</span>
                          <span v-if="refGoal(r)" class="ref-goal" :title="refGoal(r)">{{ refGoal(r) }}</span>
                        </span>
                      </m3e-list-item>
                    </m3e-list>

                    <m3e-list v-if="selResolve?.in_progress || selResolve?.path || selConflictFiles.length" variant="segmented">
                      <m3e-list-item>
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">call_merge</span>
                        合并冲突
                        <StatusChip
                          v-if="selResolve?.in_progress"
                          slot="trailing"
                          plain
                          tone="warn"
                          icon="hourglass_top"
                          title="解决冲突中"
                          aria-label="解决冲突中"
                        />
                        <div slot="supporting-text" class="tab-block">
                          <div class="resolve-box">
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
                                <span class="tiny">{{ agentReady(sel.task) ? "沿用原会话解决并提交，完成后需重新运行测试" : "请先到 Agent 页完成自检" }}</span>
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
                                @click="openTempResolve(sel.ref.name)"
                              >
                                <span class="material-symbols-rounded" slot="icon" :class="{ spin: resolveBusy }" aria-hidden="true">{{
                                  resolveBusy ? "progress_activity" : "folder_open" }}</span>
                                {{ resolveBusy ? "准备中…" : "在临时 worktree 中手动解决" }}
                              </m3e-button>
                                <span class="tiny">不改主工作区，在独立目录中合并主分支并保留冲突</span>
                            </div>

                            <template v-if="selResolve?.path">
                              <p class="tiny resolve-line resolve-path">
                                临时 worktree：<span class="mono path-wrap"><span v-for="(seg, i) in pathSegs(selResolve.path)" :key="i" class="pseg">{{ seg }}</span></span>
                              </p>
                              <p class="tiny resolve-line">
                                未解决：{{ (selResolve.unresolved || []).join("、") || "无（解决并提交后可合并）" }}
                              </p>
                              <div class="resolve-ops">
                                <m3e-button variant="outlined" size="small" :disabled="resolveBusy" @click="closeTempResolve(sel.ref.name)">
                                  关闭临时 worktree
                                </m3e-button>
                              </div>
                            </template>
                          </template>
                          </div>
                        </div>
                      </m3e-list-item>
                    </m3e-list>

                    </template>

                  <!-- 远端分支概览 -->
                  <template v-else-if="sel.kind === 'remote'">
                    <m3e-list variant="segmented">
                      <m3e-list-item>
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">link</span>
                        完整引用
                        <span slot="supporting-text" class="mono">{{ sel.ref.fullName || sel.ref.name }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.ref.hash">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">commit</span>
                        提交
                        <span slot="supporting-text" class="mono">{{ shortHash(sel.ref.hash) }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.ref.ahead != null || sel.ref.behind != null">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">swap_vert</span>
                        领先 / 落后上游
                        <span slot="supporting-text">{{ sel.ref.ahead ?? 0 }} / {{ sel.ref.behind ?? 0 }} 提交</span>
                      </m3e-list-item>
                      <m3e-list-item>
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">notes</span>
                        最近提交
                        <span slot="supporting-text">{{ sel.ref.subject || "—" }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.ref.time" :title="fullTime(sel.ref.time)">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">schedule</span>
                        时间
                        <span slot="supporting-text">{{ ago(sel.ref.time) }}</span>
                      </m3e-list-item>
                    </m3e-list>
                    </template>

                  <!-- 标签概览 -->
                  <template v-else-if="sel.kind === 'tag'">
                    <m3e-list variant="segmented">
                      <m3e-list-item>
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">link</span>
                        完整引用
                        <span slot="supporting-text" class="mono">{{ sel.ref.fullName || sel.ref.name }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.ref.hash">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">commit</span>
                        指向提交
                        <span slot="supporting-text" class="mono">{{ shortHash(sel.ref.hash) }}</span>
                      </m3e-list-item>
                      <m3e-list-item>
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">notes</span>
                        提交说明
                        <span slot="supporting-text">{{ sel.ref.subject || "—" }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.ref.time" :title="fullTime(sel.ref.time)">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">schedule</span>
                        时间
                        <span slot="supporting-text">{{ ago(sel.ref.time) }}</span>
                      </m3e-list-item>
                    </m3e-list>
                    </template>

                  <!-- 历史任务概览 -->
                  <template v-else-if="sel.kind === 'history'">
                    <m3e-list variant="segmented">
                      <m3e-list-item>
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">subject</span>
                        任务说明
                        <div slot="supporting-text" class="tab-block">
                          <MarkdownView class="goal" :source="sel.task.goal || '无任务说明'" />
                        </div>
                      </m3e-list-item>
                      <m3e-list-item>
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">call_split</span>
                        分支
                        <span slot="supporting-text" class="mono">{{ sel.task.branch || "—" }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.task.model">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">smart_toy</span>
                        模型
                        <span slot="supporting-text">{{ sel.task.model }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.task.worktree">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">folder_open</span>
                        Worktree
                        <div slot="supporting-text" class="tab-block">
                          <span class="mono path-wrap"><span v-for="(seg, i) in pathSegs(sel.task.worktree)" :key="i" class="pseg">{{ seg }}</span></span>
                        </div>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.task.note">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">sticky_note_2</span>
                        备注
                        <div slot="supporting-text" class="tab-block">
                          <MarkdownView :source="sel.task.note" />
                        </div>
                      </m3e-list-item>
                      <m3e-list-item :title="fullTime(sel.task.updated_at)">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">schedule</span>
                        更新时间
                        <span slot="supporting-text">{{ ago(sel.task.updated_at) }}</span>
                      </m3e-list-item>
                    </m3e-list>

                    <m3e-list
                      v-if="refsOf(sel.task).length || referencedByOf(sel.task).length"
                      variant="segmented"
                    >
                      <m3e-list-item v-if="refsOf(sel.task).length">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">link</span>
                        引用任务（本任务完成后一并完成）
                        <span slot="trailing" class="tiny">{{ refsOf(sel.task).length }}</span>
                      </m3e-list-item>
                      <m3e-list-item
                        v-for="r in refsOf(sel.task)"
                        :key="`href-${r.id}`"
                        class="ref-item nav-item"
                        @click="openTask(r.id)"
                      >
                        <StatusChip
                          slot="leading"
                          plain
                          class="status-pill"
                          :tone="statusOf(r.status).cls"
                          :icon="statusOf(r.status).icon"
                          :title="statusOf(r.status).label"
                          :aria-label="statusOf(r.status).label"
                        />
                        <span class="ref-title" :title="taskTitle(r)">{{ taskTitle(r) }}</span>
                        <span slot="supporting-text" class="ref-meta">
                          <span class="mono" :title="`#${r.id}`">#{{ r.id }}</span>
                          <span v-if="refGoal(r)" class="ref-goal" :title="refGoal(r)">{{ refGoal(r) }}</span>
                        </span>
                      </m3e-list-item>
                      <m3e-list-item v-if="referencedByOf(sel.task).length">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">hub</span>
                        被其他任务引用
                        <span slot="trailing" class="tiny">{{ referencedByOf(sel.task).length }}</span>
                      </m3e-list-item>
                      <m3e-list-item
                        v-for="r in referencedByOf(sel.task)"
                        :key="`hrefby-${r.id}`"
                        class="ref-item nav-item"
                        @click="openTask(r.id)"
                      >
                        <StatusChip
                          slot="leading"
                          plain
                          class="status-pill"
                          :tone="statusOf(r.status).cls"
                          :icon="statusOf(r.status).icon"
                          :title="statusOf(r.status).label"
                          :aria-label="statusOf(r.status).label"
                        />
                        <span class="ref-title" :title="taskTitle(r)">{{ taskTitle(r) }}</span>
                        <span slot="supporting-text" class="ref-meta">
                          <span class="mono" :title="`#${r.id}`">#{{ r.id }}</span>
                          <span v-if="refGoal(r)" class="ref-goal" :title="refGoal(r)">{{ refGoal(r) }}</span>
                        </span>
                      </m3e-list-item>
                    </m3e-list>
                    <p v-if="sel.task.branch && !findLocalBranch(sel.task.branch)" class="tiny overview-tip">
                      关联分支已清理，仅显示保留的提交历史。
                    </p>
                  </template>
                </m3e-tab-panel>

                <!-- 提交图 -->
                <m3e-tab-panel v-if="tabHas('graph')" id="br-tab-graph" class="detail-panel graph-panel">
                  <BranchCommitGraph
                    :commits="graphState.commits"
                    :loading="graphState.loading"
                    :error="graphError"
                    :selected-hash="selectedCommit"
                    :detail="commitDetail"
                    :current-branch="currentBranchName"
                    :main-branch="mainBranchName"
                    :scope="graphScope"
                    :scopes="graphScopeOptions"
                    :can-write="isExtended"
                    :fallback-note="commitFallbackNote"
                    @select="selectCommit"
                    @pick-file="pickCommitFile"
                    @scope-change="onGraphScopeChange"
                    @refresh="loadGraph({ force: true })"
                    @copy="copyText"
                    @action="handleGraphAction"
                  />
                </m3e-tab-panel>

                <!-- 更改 -->
                <m3e-tab-panel v-if="tabHas('changes')" id="br-tab-changes" class="detail-panel scroll-y">
                  <BranchChangesPanel
                    v-if="changesBranch"
                    :branch="changesBranch"
                    :ref-info="changesRefInfo"
                    :state="repoState"
                    :extended="isExtended"
                    :loading="gitLoading"
                    :busy="wsBusy"
                    :commit-message="commitMessage"
                    :stash-note="stashNote"
                    :branch-files="branchFilesFallback"
                    :selected-change="selectedChange"
                    :main-branch="mainBranchName"
                    @commit-message="commitMessage = $event"
                    @stash-note="stashNote = $event"
                    @stage="stagePaths"
                    @unstage="unstagePaths"
                    @discard="askDiscard"
                    @stage-all="stageAll"
                    @unstage-all="unstageAll"
                    @commit="doCommit"
                    @refresh="refresh()"
                    @file-click="onChangesFileClick"
                    @close-diff="closeWorkspaceDiff"
                    @stash-push="pushStash"
                    @stash-pop="popStash"
                    @stash-drop="askDropStash"
                  />
                </m3e-tab-panel>
              </m3e-tabs>
            </m3e-card>

            <EmptyState v-else icon="call_split" title="选择一个分支" />
          </div>
        </div>
      </template>
    </template>

    <EmptyState v-else-if="loadError" icon="error" :title="loadError" fill />

    <PageSkeleton v-else class="br-skeleton" variant="branches" />

    <!-- 侧栏每项的更多操作菜单 -->
    <m3e-menu
      v-for="it in sideMenuItems"
      :id="menuId(it)"
      :key="`m-${it.key}`"
      position-x="after"
      position-y="below"
    >
      <template v-if="it.kind === 'branch'">
        <m3e-menu-item
          @click="selectItem(it.key)"
        >
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">visibility</span>
          查看详情
        </m3e-menu-item>
        <m3e-menu-item
          :disabled="!isExtended || !!switchBusy || it.ref.current || it.ref.name === currentBranchName || !!merging || !!deleting"
          @click="switchToBranch(it.ref.name)"
        >
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">swap_horiz</span>
          切换到此分支
        </m3e-menu-item>
        <m3e-menu-item
          :disabled="!isExtended || renameBusy || !!merging || !!deleting"
          @click="openRenameDlg(it.ref.name)"
        >
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">edit</span>
          重命名…
        </m3e-menu-item>
        <m3e-menu-item
          :disabled="!!mergeBlockReason(it.ref.name) || !!merging || !!deleting"
          @click="mergeBranch(it.ref.name)"
        >
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">merge</span>
          合并到 {{ mainBranchName }}
        </m3e-menu-item>
        <m3e-menu-item
          :disabled="!isExtended"
          @click="openTagDlg(it.ref.name)"
        >
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">new_label</span>
          新建标签…
        </m3e-menu-item>
        <m3e-menu-item @click="copyText(it.ref.name, '分支名')">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">content_copy</span>
          复制分支名
        </m3e-menu-item>
        <m3e-menu-gap></m3e-menu-gap>
        <m3e-menu-item
          :disabled="it.ref.current || it.ref.name === currentBranchName || !!merging || !!deleting"
          @click="askDelete(it.ref.name)"
        >
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">delete</span>
          删除分支…
        </m3e-menu-item>
      </template>

      <template v-else-if="it.kind === 'remote'">
        <m3e-menu-item @click="selectItem(it.key)">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">visibility</span>
          查看详情
        </m3e-menu-item>
        <m3e-menu-item
          :disabled="!isExtended || !!remoteBusy"
          @click="checkoutRemote(it.ref)"
        >
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">download</span>
          检出为本地分支
        </m3e-menu-item>
        <m3e-menu-item @click="copyText(it.ref.fullName || it.ref.name, '远端引用名')">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">content_copy</span>
          复制完整引用名
        </m3e-menu-item>
      </template>

      <template v-else-if="it.kind === 'tag'">
        <m3e-menu-item @click="selectItem(it.key)">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">visibility</span>
          查看详情
        </m3e-menu-item>
        <m3e-menu-item
          :disabled="!isExtended"
          @click="openNewBranch(it.ref.fullName || it.ref.name)"
        >
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">add</span>
          从此标签新建分支…
        </m3e-menu-item>
        <m3e-menu-item @click="copyText(it.ref.name, '标签名')">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">content_copy</span>
          复制标签名
        </m3e-menu-item>
        <m3e-menu-gap></m3e-menu-gap>
        <m3e-menu-item
          :disabled="!isExtended || tagDelBusy"
          @click="askDeleteTag(it.ref.name)"
        >
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">delete</span>
          删除标签…
        </m3e-menu-item>
      </template>
    </m3e-menu>

    <!-- 删除分支 -->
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
          关联任务「{{ taskTitle(taskFor(confirmDel.branch)) }}」会标记为已终止。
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
        <div class="gate-mode">
          <span class="tiny">命令生成方式</span>
          <div class="row">
            <m3e-button
              :variant="gateForm.mode === 'ai' ? 'filled' : 'outlined'"
              size="small"
              :disabled="gateForm.busy || gateSaving"
              @click="setGateMode('ai')"
            >
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">auto_awesome</span>
              AI 补全
            </m3e-button>
            <m3e-button
              :variant="gateForm.mode === 'manual' ? 'filled' : 'outlined'"
              size="small"
              :disabled="gateForm.busy || gateSaving"
              @click="setGateMode('manual')"
            >
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">edit</span>
              手工填写
            </m3e-button>
          </div>
          <span v-if="gateForm.mode === 'ai'" class="tiny">按项目语言与脚本生成，可修改。</span>
        </div>
        <m3e-text-field
          label="检查命令（lint，可选）"
          variant="filled"
          autocomplete="off"
          spellcheck="false"
          :value="gateForm.lint_command"
          :disabled="gateForm.busy"
          placeholder="例如：npm run lint"
          @input="gateForm.lint_command = $event.target.value"
        ></m3e-text-field>
        <m3e-text-field
          label="测试命令（test，可选）"
          variant="filled"
          autocomplete="off"
          spellcheck="false"
          :value="gateForm.test_command"
          :disabled="gateForm.busy"
          placeholder="例如：cargo test 或 npm test"
          @input="gateForm.test_command = $event.target.value"
        ></m3e-text-field>
        <p class="tiny gate-form-hint">两项都留空即不启用</p>
      </div>

      <template #actions>
        <div v-if="gateForm.mode === 'ai'" class="dlg-foot-ai">
          <m3e-button
            variant="outlined"
            size="small"
            :disabled="gateForm.busy || gateSaving"
            @click="generateGateCfg(false)"
          >
            <span
              class="material-symbols-rounded"
              slot="icon"
              :class="{ spin: gateForm.busy }"
              aria-hidden="true"
            >{{ gateForm.busy ? "progress_activity" : "auto_awesome" }}</span>
            {{ gateForm.busy ? "补全中…" : "AI补全" }}
          </m3e-button>
          <p v-if="gateForm.error" class="inline-error" role="alert">
            <span class="material-symbols-rounded" aria-hidden="true">error</span>
            <span>{{ gateForm.error }}</span>
          </p>
        </div>
        <span class="grow"></span>
        <m3e-button variant="text" :disabled="gateSaving" @click="gateDlg = false">取消</m3e-button>
        <m3e-button :variant="gateRunAfter ? 'tonal' : 'filled'" :disabled="gateSaving || gateForm.busy" @click="saveGateCfg(false)">
          {{ gateSaving ? "保存中…" : "保存" }}
        </m3e-button>
        <m3e-button v-if="gateRunAfter" variant="filled" :disabled="gateSaving || gateForm.busy" @click="saveGateCfg(true)">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">play_arrow</span>
          保存并运行
        </m3e-button>
      </template>
    </AppDialog>

    <!-- 新建分支 -->
    <AppDialog
      :open="!!branchDlg"
      dismissible
      max-width="480px"
      @close="branchDlg = null"
    >
      <template #header>
        <div class="dlg-title">新建分支</div>
      </template>
      <div v-if="branchDlg" class="dlg-form">
        <m3e-text-field
          label="分支名"
          variant="filled"
          autocomplete="off"
          spellcheck="false"
          :value="branchDlg.name"
          :disabled="branchDlg.busy"
          placeholder="例如 feature/login"
          @input="branchDlg.name = $event.target.value"
          @keydown.enter.prevent="submitNewBranch"
        ></m3e-text-field>
        <m3e-form-field>
          <label slot="label" for="br-new-start">起点</label>
          <m3e-select
            id="br-new-start"
            :value="branchDlg.start"
            :disabled="branchDlg.busy"
            @change="branchDlg.start = $event.target.value"
          >
            <m3e-option
              v-for="o in startOptions"
              :key="o.value"
              :value="o.value"
              :selected="branchDlg.start === o.value"
            >{{ o.label }}</m3e-option>
          </m3e-select>
        </m3e-form-field>
        <label class="switch-line">
          <m3e-switch
            :checked="branchDlg.checkout"
            :disabled="branchDlg.busy"
            @change="branchDlg.checkout = $event.target.checked"
          ></m3e-switch>
          <span>创建后立即切换</span>
        </label>
      </div>
      <template #actions>
        <m3e-button variant="text" :disabled="branchDlg?.busy" @click="branchDlg = null">取消</m3e-button>
        <m3e-button
          variant="filled"
          :disabled="!branchDlg || branchDlg.busy || !branchDlg.name.trim() || !isExtended"
          @click="submitNewBranch"
        >{{ branchDlg?.busy ? "创建中…" : "创建" }}</m3e-button>
      </template>
    </AppDialog>

    <!-- 重命名分支 -->
    <AppDialog
      :open="!!renameDlg"
      dismissible
      max-width="480px"
      @close="renameDlg = null"
    >
      <template #header>
        <div class="dlg-title">重命名分支</div>
        <div class="dlg-sub">{{ renameDlg ? renameDlg.oldName : "" }}</div>
      </template>
      <div v-if="renameDlg" class="dlg-form">
        <m3e-text-field
          label="新分支名"
          variant="filled"
          autocomplete="off"
          spellcheck="false"
          :value="renameDlg.name"
          :disabled="renameDlg.busy"
          @input="renameDlg.name = $event.target.value"
          @keydown.enter.prevent="submitRename"
        ></m3e-text-field>
        <p class="tiny dlg-hint">重命名只改本地分支引用，不会改变上游跟踪设置。</p>
      </div>
      <template #actions>
        <m3e-button variant="text" :disabled="renameDlg?.busy" @click="renameDlg = null">取消</m3e-button>
        <m3e-button
          variant="filled"
          :disabled="!renameDlg || renameDlg.busy || !renameDlg.name.trim() || renameDlg.name.trim() === renameDlg.oldName"
          @click="submitRename"
        >{{ renameDlg?.busy ? "保存中…" : "重命名" }}</m3e-button>
      </template>
    </AppDialog>

    <!-- 新建标签 -->
    <AppDialog
      :open="!!tagDlg"
      dismissible
      max-width="480px"
      @close="tagDlg = null"
    >
      <template #header>
        <div class="dlg-title">新建标签</div>
        <div class="dlg-sub">目标：{{ tagDlg ? tagTargetLabel(tagDlg.target) : "" }}</div>
      </template>
      <div v-if="tagDlg" class="dlg-form">
        <m3e-text-field
          label="标签名"
          variant="filled"
          autocomplete="off"
          spellcheck="false"
          :value="tagDlg.name"
          :disabled="tagDlg.busy"
          placeholder="例如 v0.2.0"
          @input="tagDlg.name = $event.target.value"
          @keydown.enter.prevent="submitTag"
        ></m3e-text-field>
      </div>
      <template #actions>
        <m3e-button variant="text" :disabled="tagDlg?.busy" @click="tagDlg = null">取消</m3e-button>
        <m3e-button
          variant="filled"
          :disabled="!tagDlg || tagDlg.busy || !tagDlg.name.trim() || !isExtended"
          @click="submitTag"
        >{{ tagDlg?.busy ? "创建中…" : "创建标签" }}</m3e-button>
      </template>
    </AppDialog>

    <!-- 删除标签确认 -->
    <AppDialog
      :open="!!tagDelDlg"
      alert
      dismissible
      max-width="440px"
      @close="tagDelDlg = null"
    >
      <template #header>
        <div class="dlg-title">删除标签</div>
        <div class="dlg-sub">{{ tagDelDlg ? tagDelDlg.name : "" }}</div>
      </template>
      <p class="del-text">只删除本地标签引用，不会影响任何提交。</p>
      <template #actions>
        <m3e-button variant="text" :disabled="tagDelBusy" @click="tagDelDlg = null">取消</m3e-button>
        <m3e-button variant="filled" :disabled="tagDelBusy" @click="confirmDeleteTag">{{
          tagDelBusy ? "删除中…" : "删除标签"
        }}</m3e-button>
      </template>
    </AppDialog>

    <!-- 丢弃改动确认 -->
    <AppDialog
      :open="!!discardTarget"
      alert
      dismissible
      max-width="480px"
      @close="discardTarget = null"
    >
      <template #header>
        <div class="dlg-title">丢弃更改</div>
        <div class="dlg-sub">丢弃后无法恢复</div>
      </template>
      <div v-if="discardTarget" class="discard-box">
        <p class="del-text">将丢弃以下 {{ discardTarget.items.length }} 个文件的未提交改动：</p>
        <ul class="discard-list scroll-y">
          <li v-for="c in discardTarget.items" :key="c.path" class="mono">{{ c.path }}</li>
        </ul>
      </div>
      <template #actions>
        <m3e-button variant="text" :disabled="discardBusy" @click="discardTarget = null">取消</m3e-button>
        <m3e-button variant="filled" :disabled="discardBusy" @click="confirmDiscard">{{
          discardBusy ? "丢弃中…" : "丢弃更改"
        }}</m3e-button>
      </template>
    </AppDialog>

    <!-- 删除 Stash 确认 -->
    <AppDialog
      :open="!!stashDropDlg"
      alert
      dismissible
      max-width="440px"
      @close="stashDropDlg = null"
    >
      <template #header>
        <div class="dlg-title">删除 Stash</div>
        <div class="dlg-sub">{{ stashDropDlg ? stashDropDlg.ref : "" }}</div>
      </template>
      <p v-if="stashDropDlg" class="del-text">
        {{ stashDropDlg.message || "（无说明）" }}
        <br />删除后将无法恢复这条 Stash。
      </p>
      <template #actions>
        <m3e-button variant="text" @click="stashDropDlg = null">取消</m3e-button>
        <m3e-button variant="filled" @click="confirmDropStash">删除</m3e-button>
      </template>
    </AppDialog>

    <!-- Cherry-pick / Revert 确认 -->
    <AppDialog
      :open="!!confirmGit"
      dismissible
      max-width="480px"
      @close="confirmGit = null"
    >
      <template #header>
        <div class="dlg-title">{{ confirmGit ? confirmGit.title : "" }}</div>
        <div class="dlg-sub mono">{{ confirmGit ? confirmGit.hash : "" }}</div>
      </template>
      <p v-if="confirmGit" class="del-text">{{ confirmGit.text }}</p>
      <template #actions>
        <m3e-button variant="text" :disabled="historyBusy" @click="confirmGit = null">取消</m3e-button>
        <m3e-button variant="filled" :disabled="historyBusy" @click="runConfirmGit">{{
          historyBusy ? "执行中…" : confirmGit?.confirmLabel || "执行"
        }}</m3e-button>
      </template>
    </AppDialog>

    <!-- Reset 模式选择 -->
    <AppDialog
      :open="!!resetDlg"
      dismissible
      max-width="480px"
      @close="resetDlg = null"
    >
      <template #header>
        <div class="dlg-title">Reset 当前分支</div>
        <div class="dlg-sub mono">{{ resetDlg ? resetDlg.hash : "" }}</div>
      </template>
      <div v-if="resetDlg" class="dlg-form">
        <m3e-form-field>
          <label slot="label" for="br-reset-mode">重置模式</label>
          <m3e-select
            id="br-reset-mode"
            :value="resetDlg.mode"
            :disabled="resetDlg.busy"
            @change="resetDlg.mode = $event.target.value"
          >
            <m3e-option value="soft" :selected="resetDlg.mode === 'soft'">Soft · 只移动 HEAD，改动保留在暂存区</m3e-option>
            <m3e-option value="mixed" :selected="resetDlg.mode === 'mixed'">Mixed · 移动 HEAD，改动保留在工作区</m3e-option>
            <m3e-option value="hard" :selected="resetDlg.mode === 'hard'">Hard · 移动 HEAD 并丢弃暂存区与工作区改动</m3e-option>
          </m3e-select>
        </m3e-form-field>
        <m3e-callout v-if="resetDlg.mode === 'hard'" variant="error">
          <span slot="label">危险操作</span>
          Hard 重置会永久丢弃未提交的改动，请确认工作区已清理或已 Stash。
        </m3e-callout>
        <p class="tiny dlg-hint">将当前分支重置到 {{ shortHash(resetDlg.hash) }}。</p>
      </div>
      <template #actions>
        <m3e-button variant="text" :disabled="resetDlg?.busy" @click="resetDlg = null">取消</m3e-button>
        <m3e-button variant="filled" :disabled="!resetDlg || resetDlg.busy || !isExtended" @click="submitReset">{{
          resetDlg?.busy ? "重置中…" : "Reset"
        }}</m3e-button>
      </template>
    </AppDialog>

    <!-- 未配置测试门禁：警告确认后仍可合并 -->
    <AppDialog
      :open="!!gateWarn"
      alert
      dismissible
      max-width="480px"
      @close="gateWarn = null"
    >
      <template #header>
        <div class="dlg-title">未配置测试门禁</div>
        <div class="dlg-sub">{{ gateWarn?.branch || "" }}</div>
      </template>
      <p class="del-text">
        当前项目尚未配置检查 / 测试命令，合并前不会自动运行验证。仍要合并到
        {{ mainBranchName }} 吗？
      </p>
      <template #actions>
        <m3e-button variant="text" @click="gateWarn = null">
          <m3e-dialog-action return-value="cancel">取消</m3e-dialog-action>
        </m3e-button>
        <m3e-button variant="filled" @click="confirmGateWarn">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">merge</span>
          <m3e-dialog-action return-value="merge">仍然合并</m3e-dialog-action>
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

    <!-- hub 派发确认弹窗（历史任务条目主派发动作） -->
    <TaskDispatchDialog
      :task="dispatchFor"
      :title="dispatchFor ? taskTitle(dispatchFor) : ''"
      :agents="agents"
      :info="info"
      :contracts="[]"
      :busy="dispatchFor ? taskActions.taskBusy(dispatchFor.id) : false"
      @close="dispatchFor = null"
      @confirm="confirmDispatchFromDialog"
      @repropose="reproposeFromDialog"
    />

    <!-- hub 合并流程弹窗（未配置门禁警告 + 主工作区脏改动三选一） -->
    <TaskMergeDialogs
      :gate-warn="mfGateWarn"
      :gate-title="mfGateWarnTitle"
      :merge-dlg="mfMergeDlg"
      @cancel-gate="mergeFlow.cancelGateWarn"
      @confirm-gate="mergeFlow.confirmGateWarn"
      @cancel-dirty="mergeFlow.cancelMergeDirty"
      @confirm-dirty="mergeFlow.confirmMergeDirty"
    />
    </div>
  </m3e-content-pane>
</template>

<style scoped>
.br-page.fixed-layout {
  height: 100%;
  min-height: 0;
  padding-bottom: 0;
}

/* 固定布局的 flex 列放在内容面板内部：m3e-content-pane 的滚动容器是普通块级流 */
.br-page.fixed-layout > .br-body {
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

.br-page.fixed-layout > .br-body > * {
  flex: none;
}

.br-skeleton {
  min-height: 480px;
  display: flex;
  flex-direction: column;
}

.br-page.fixed-layout > .br-body > .br-split {
  flex: 1 1 0;
  min-height: 0;
  height: auto;
  align-items: stretch;
  overflow: hidden;
}

.hdr-actions {
  display: flex;
  align-items: center;
  gap: 6px;
}

.hdr-actions .sync-split {
  --m3e-split-button-inner-corner-size: var(--r-full);
}

.hdr-sep {
  width: 1px;
  height: 22px;
  margin: 0 4px;
  background: var(--outline-variant);
}

.br-split {
  display: grid;
  grid-template-columns: 310px minmax(0, 1fr);
  gap: 14px;
  align-items: stretch;
}

/* ---------- 侧栏 ---------- */
.br-side {
  display: flex;
  flex-direction: column;
  min-height: 0;
  min-width: 0;
  margin-bottom: 1rem;
  border-radius: var(--r-lg);
  background: var(--surface-container-low);
  overflow: hidden;
}

.side-head {
  flex: none;
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 14px 12px 10px;
  min-width: 0;
}

.side-repo {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.side-repo > .material-symbols-rounded {
  flex: none;
  font-size: 20px;
  color: var(--primary);
}

.side-repo-text {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
}

.side-repo-name {
  font-size: 14px;
  line-height: 19px;
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.side-repo-branch {
  color: var(--on-surface-variant);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.dirty-pill {
  flex: none;
  padding: 2px 7px;
  border-radius: var(--r-full);
  background: var(--warn-container);
  color: var(--on-warn-container);
  font-size: 12px;
  line-height: 15px;
  font-weight: 600;
  white-space: nowrap;
}

.mode-pill {
  flex: none;
  padding: 2px 7px;
  border-radius: var(--r-full);
  background: var(--surface-container-highest);
  color: var(--on-surface-variant);
  font-size: 12px;
  line-height: 15px;
  font-weight: 600;
  white-space: nowrap;
}

.mode-pill.ext {
  background: var(--primary-container);
  color: var(--on-primary-container);
}

.br-search {
  width: 100%;
  min-width: 0;
  --m3e-search-bar-container-height: 40px;
}

.br-search-ic {
  font-size: 20px;
  color: var(--on-surface-variant);
}

.side-filter-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 6px;
  min-width: 0;
  overflow: visible;
}

.side-filter-row .fcnt {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 16px;
  height: 16px;
  margin-left: 4px;
  padding: 0 4px;
  border-radius: var(--r-full);
  background: color-mix(in srgb, currentColor 14%, transparent);
  font-size: 11px;
  font-weight: 600;
  line-height: 1;
}

.side-filter-row m3e-button {
  flex: none;
  --m3e-button-height: 30px;
  --m3e-button-padding-inline-start: 8px;
  --m3e-button-padding-inline-end: 8px;
  --m3e-button-label-text-font-size: 12px;
  --m3e-button-label-text-line-height: 16px;
  --m3e-button-hero-icon-size: 18px;
}


.side-groups {
  --empty-surface: color-mix(in srgb, var(--on-surface) 6%, transparent);
  flex: 1 1 0;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  padding: 0 8px 14px;
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.side-accordion {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.side-panel {
  --m3e-expansion-panel-container-color: transparent;
  --m3e-expansion-panel-text-color: var(--on-surface-variant);
  --m3e-expansion-panel-elevation: 0;
  --m3e-expansion-panel-open-elevation: 0;
  --m3e-expansion-panel-open-shape: 0;
  --m3e-expansion-panel-content-padding: 0;
  --m3e-expansion-header-collapsed-height: 2rem;
  --m3e-expansion-header-expanded-height: 3rem;
  --m3e-expansion-header-spacing: 4px;
  --m3e-expansion-header-font-size: 12px;
  --m3e-expansion-header-font-weight: 600;
  --m3e-expansion-header-line-height: 16px;
  --m3e-expansion-header-toggle-icon-size: 18px;
}

.group-head {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  max-width: 100%;
  overflow: hidden;
}

.group-label {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.group-count {
  flex: none;
  padding: 0 5px;
  border-radius: var(--r-full);
  background: var(--surface-container-highest);
  font-size: 11px;
  line-height: 15px;
  font-weight: 600;
}

.sec-more {
  display: flex;
  justify-content: center;
  padding: 6px 0 2px;
}


.br-item {
  flex: none;
}

.br-item:hover {
  --m3e-segmented-list-item-container-color: color-mix(in srgb, var(--on-surface) 6%, transparent);
}

.br-item-top {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  width: 100%;
  margin-top: -4px;
}

.br-item-icon {
  flex: none;
  line-height: 1;
  color: var(--on-surface-variant);
}

.ttl {
  flex: 1 1 auto;
  min-width: 0;
  font-size: 0.9rem;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.trail {
  flex: none;
  display: inline-flex;
  align-items: center;
  gap: 8px;
  margin-left: auto;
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
  gap: 4px;
  width: 100%;
  min-width: 0;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
  opacity: 0.86;
}

.br-sub > span {
  flex: none;
  min-width: 0;
}

.br-sub > span:first-child {
  flex: 0 1 auto;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* ---------- 详情 ---------- */
.detail-col {
  --empty-surface: var(--surface-container);
  min-height: 0;
  min-width: 0;
  height: auto;
  max-height: none;
  margin-bottom: 1rem;
  overflow: hidden;
  display: flex;
  flex-direction: column;
}

/* 未选分支时的空指示器占满详情列，与已选分支的详情卡底边距一致（由 .detail-col 承担） */
.detail-col > .empty.is-sole-child {
  flex: 1 1 0;
  height: auto;
  min-height: 0;
}

.detail {
  flex: 1 1 0;
  min-height: 0;
  height: auto;
  max-height: 100%;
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
  gap: 6px;
  padding: 16px 18px 0;
}

.detail-head {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  min-width: 0;
}

.detail-kind {
  flex: none;
  margin-top: 3px;
  font-size: 22px;
  color: var(--primary);
}

.detail-title-box {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.detail-head h3 {
  margin: 0;
  line-height: 28px;
  font-weight: 500;
  word-break: break-all;
}

.detail-sub {
  color: var(--on-surface-variant);
  overflow: hidden;
  text-overflow: ellipsis;
  display: -webkit-box;
  -webkit-line-clamp: 1;
  -webkit-box-orient: vertical;
}

.ops {
  gap: 6px;
  flex-wrap: wrap;
  align-items: center;
  padding-top: 2px;
}

.op-hint {
  margin: 0;
}

.overview-tip {
  margin: 0;
  color: var(--on-surface-variant);
}

.detail-tabs {
  flex: 1 1 0;
  min-height: 0;
}

.detail-tabs > m3e-tab {
  --md-sys-density-scale: -3;
}

.detail-panel {
  display: flex;
  flex-direction: column;
  align-self: stretch;
  gap: 14px;
  padding: 14px 18px;
  min-height: 0;
  overscroll-behavior: contain;
}

.detail-panel > m3e-list {
  flex: none;
  overflow: visible;
}

.graph-panel {
  overflow: hidden;
  padding: 12px 14px 14px;
}

.graph-panel :deep(.cg-wrap) {
  flex: 1 1 0;
  min-height: 0;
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

.goal {
  margin: 0;
  font-size: 14px;
  line-height: 20px;
  color: var(--on-surface-variant);
  word-break: break-word;
  user-select: text;
}

.task-line {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 14px;
  line-height: 20px;
  min-width: 0;
}

.task-line b {
  font-weight: 600;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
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

.gate-tools {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  min-width: 0;
}

.gate-time {
  margin-left: 4px;
  color: var(--on-surface-variant);
}

.gate-run {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
  width: 100%;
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
  border-radius: var(--r-sm);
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

.gate-mode {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
}

.gate-mode > .tiny {
  color: var(--on-surface-variant);
}

.dlg-foot-ai {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 4px;
  min-width: 0;
  max-width: min(360px, 100%);
}


.tab-block {
  display: flex;
  flex-direction: column;
  gap: 8px;
  width: 100%;
  min-width: 0;
}

.ref-item {
  cursor: pointer;
  min-width: 0;
}

.ref-title {
  display: block;
  width: 100%;
  max-width: 100%;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 14px;
  line-height: 20px;
}

.ref-meta {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  max-width: 100%;
  overflow: hidden;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.ref-meta .mono {
  flex: 0 1 auto;
  min-width: 0;
  max-width: 45%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.ref-meta .mono:only-child {
  max-width: 100%;
}

.ref-goal {
  flex: 1 1 0;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* 合并冲突面板 */
.resolve-box {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  width: 100%;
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

/* ---------- 弹窗表单 ---------- */
.del-text {
  margin: 0;
  font-size: 14px;
  line-height: 20px;
  color: var(--on-surface-variant);
  white-space: pre-wrap;
  word-break: break-word;
}

.dlg-form {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-width: 0;
}

.dlg-hint {
  margin: 0;
  color: var(--on-surface-variant);
}

.switch-line {
  display: inline-flex;
  align-items: center;
  gap: 10px;
  font-size: 14px;
  line-height: 20px;
  cursor: pointer;
}

.discard-box {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
}

.discard-list {
  margin: 0;
  padding: 8px 10px;
  list-style: none;
  max-height: 180px;
  overflow-y: auto;
  border-radius: var(--r-md);
  background: var(--well);
  font-size: 12px;
  line-height: 18px;
  color: var(--on-surface-variant);
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.discard-list li {
  word-break: break-all;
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

@container stage (max-width: 780px) {
  .br-split {
    grid-template-columns: 260px minmax(0, 1fr);
  }
}

@container stage (max-width: 620px) {
  .br-page.fixed-layout {
    height: auto;
    padding-bottom: 64px;
  }

  .br-page.fixed-layout > .br-body {
    height: auto;
    display: block;
    overflow: visible;
  }

  .br-page.fixed-layout > .br-body > .br-split {
    display: flex;
    flex-direction: column;
    overflow: visible;
    height: auto;
  }

  .br-side {
    max-height: 420px;
    margin-bottom: 0;
  }

  .detail-col {
    height: auto;
    max-height: none;
    overflow: visible;
    padding-bottom: 0;
  }

  .detail {
    flex: none;
    height: auto;
    max-height: none;
  }

  /* 窄屏下详情卡片高度随内容撑开：若不取消 flex-basis:0，tabs 会被压成 0 高、内容被 overflow:hidden 裁掉 */
  .detail-tabs {
    flex: none;
  }

  .detail-panel {
    overflow: visible;
  }

  .graph-panel {
    min-height: 640px;
    overflow: visible;
  }
}
</style>