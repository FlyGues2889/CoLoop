import { ref, computed, watch } from "vue";
import { markdownToPlain } from "../lib/markdown.js";
import {
  LEGACY_CATEGORY_TITLES,
  taskCategory,
  taskRefs,
  taskSectors,
  agentDisplayName,
  canDispatchTask as canDispatchTaskRule,
  dispatchBlockReason as dispatchBlockReasonRule,
} from "../lib/taskRules.js";
import { sectorDisplayName } from "../sectorLayout.js";
import { relInDir } from "../sectorInsights.js";
import { showError, showSnackbar } from "./useSnackbar.js";
import { TASK_PREP_TIMEOUT_MS, invokeSafe } from "./useTaskActions.js";
import { presetHighlighted, presetLabel } from "../lib/presets.js";

/* 任务页「显示协作组任务」开关：任务列表与侧边栏任务角标共用同一状态 */
export const showContractTasks = ref(false);

/* 任务页数据层：状态 / 分类 / 标题等展示规则、列表筛选搜索排序、归档、无人值守筛选、选中项与验收勾选 */
export function useTasksData({
  proj,
  tasks,
  info,
  agents,
  contracts,
  unattendedIds,
  clearUnattended,
  taskBusy,
  setTasks,
  setResult,
}) {
  const contractFilter = ref("");
  const filter = ref("all");
  const selectedId = ref(null);
  const sectorFilter = ref("");
  const confirmDelete = ref(null);

const sectorFilterSector = computed(() => (info.value?.sectors || []).find((s) => s.id === sectorFilter.value) || null);
function taskInSectorFilter(t) {
  const sec = sectorFilterSector.value;
  if (!sec) return true;
  if (taskSectors(t).includes(sec.id)) return true;
  const dirs = Array.isArray(sec.dirs) && sec.dirs.length ? sec.dirs : [sec.dir];
  if ((t.changed_files || []).some((f) => dirs.some((d) => relInDir(f, d)))) return true;
  if (t.branch && (sec.tasks || []).some((x) => x.branch === t.branch)) return true;
  return false;
}
const search = ref("");
const sortBy = ref("updated");
const archiveBusy = ref(false);
const confirmPurge = ref(false);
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
/* 工具栏常驻 4 个主状态，其余 6 个收进「状态」下拉，避免一排 10 个小图标认不出 */
const PRIMARY_FILTERS = ["all", "awaiting_approval", "running", "review"];
const MORE_FILTERS = ["draft", "merged", "completed", "terminated", "failed", "archived"];
const FINISHED_STATUSES = ["merged", "completed", "terminated", "failed"];
const CATEGORY_ICONS = {
  修复: "build",
  新增: "add",
  删除: "delete",
  优化: "speed",
  重构: "autorenew",
  文档: "description",
  询问: "question_answer",
};
const SORT_OPTIONS = [
  { value: "updated", label: "最近更新", icon: "update" },
  { value: "created", label: "最新创建", icon: "new_releases" },
  { value: "duration", label: "耗时最长", icon: "timer" },
  { value: "files", label: "改动最多", icon: "description" },
  { value: "category", label: "按分类", icon: "category" },
];
function filterLabel(f) {
  if (f === "all") return "全部";
  if (f === "archived") return "已归档";
  return statusOf(f).label;
}

/* ---- 任务可辨识性：分类与标题分开存（兼容旧数据 title 即分类），列表展示 goal 摘要 / 文件数 / 耗时 ---- */
function goalSummary(goal, max = 64) {
  const s = markdownToPlain(goal).replace(/\s+/g, " ").trim();
  if (!s) return "";
  const chars = Array.from(s);
  return chars.length > max ? chars.slice(0, max).join("") + "…" : s;
}
function rawTaskTitle(t) {
  const title = String(t?.title || "").trim();
  if (!title || title === "未命名任务" || LEGACY_CATEGORY_TITLES.includes(title)) return "";
  return title;
}
function taskTitle(t) {
  const title = rawTaskTitle(t);
  if (title) return title;
  const id = String(t?.id || "").trim();
  if (id) return `${taskCategory(t) || "任务"}#${id}`;
  return goalSummary(t?.goal, 30) || taskCategory(t) || "未命名任务";
}
function showGoalLine(t) {
  const g = goalSummary(t?.goal, 64);
  if (!g) return false;
  const title = taskTitle(t).replace(/…$/, "");
  return !(title && g.startsWith(title));
}
function taskDuration(t) {
  const s = Number(t?.started_at) || 0;
  const e = Number(t?.ended_at) || 0;
  if (!s || !e || e < s) return null;
  return e - s;
}
function fmtDuration(secs) {
  if (secs == null) return "";
  if (secs < 60) return `${secs} 秒`;
  if (secs < 3600) return `${Math.floor(secs / 60)} 分${secs % 60 ? ` ${secs % 60} 秒` : ""}`;
  return `${Math.floor(secs / 3600)} 时 ${Math.floor((secs % 3600) / 60)} 分`;
}
function taskHaystack(t) {
  return [
    taskCategory(t),
    taskTitle(t),
    t.goal || "",
    agentName(t.agent),
    t.id || "",
    t.branch || "",
    taskSectors(t).map(sectorName).join(" "),
    t.note || "",
    t.last_error || "",
  ]
    .join("\n")
    .toLowerCase();
}
const SORTERS = {
  updated: (a, b) => (b.updated_at || 0) - (a.updated_at || 0),
  created: (a, b) => (b.created_at || 0) - (a.created_at || 0),
  duration: (a, b) => (taskDuration(b) ?? -1) - (taskDuration(a) ?? -1),
  files: (a, b) => (b.changed_files?.length || 0) - (a.changed_files?.length || 0),
  category: (a, b) =>
    (taskCategory(a) || "～").localeCompare(taskCategory(b) || "～", "zh") ||
    (b.updated_at || 0) - (a.updated_at || 0),
};
function statusOf(s) {
  return STATUS[s] || { label: s || "未知", cls: "neutral", icon: "help" };
}

function agentName(id) {
  return agentDisplayName(agents.value, id);
}

function sectorName(id) {
  return sectorDisplayName(info.value?.sectors, id) || id;
}

function normalizeTask(t) {
  if (!t || typeof t !== "object") return t;
  const refs = taskRefs(t);
  const cur = Array.isArray(t.refs) ? t.refs : [];
  if (cur.length === refs.length && cur.every((x, i) => x === refs[i])) return t;
  return { ...t, refs };
}
const scopedTasks = computed(() =>
  showContractTasks.value ? tasks.value : tasks.value.filter((t) => !t.contract_id)
);
const activeTasks = computed(() => scopedTasks.value.filter((t) => !t.archived));
const archivedTasks = computed(() => scopedTasks.value.filter((t) => t.archived));
const finishedCount = computed(
  () => activeTasks.value.filter((t) => FINISHED_STATUSES.includes(t.status)).length
);
function countOf(f) {
  if (f === "all") return activeTasks.value.length;
  if (f === "archived") return archivedTasks.value.length;
  return activeTasks.value.filter((t) => t.status === f).length;
}

const visible = computed(() => {
  const q = search.value.trim().toLowerCase();
  const base =
    filter.value === "archived"
      ? archivedTasks.value
      : activeTasks.value.filter((t) => filter.value === "all" || t.status === filter.value);
  const matched = (q ? base.filter((t) => taskHaystack(t).includes(q)) : base)
    .filter(taskInSectorFilter)
    .filter((t) => !contractFilter.value || t.contract_id === contractFilter.value);
  const sorted = matched.slice();
  sorted.sort(SORTERS[sortBy.value] || SORTERS.updated);
  return sorted;
});

/* ---- 列表增量渲染：首屏只渲染前一批，滚动哨兵 / 兜底按钮按需追加；
   visible 仍保持全量，计数、选中、筛选与搜索逻辑不受影响 ---- */
const LIST_BATCH = 40;
const listLimit = ref(LIST_BATCH);

/* 选中项始终渲染：深链 / 跳转选中的任务落在窗口之外时，自动把窗口扩到包含它 */
const shownTasks = computed(() => {
  const list = visible.value;
  if (!list.length) return list;
  let limit = listLimit.value;
  if (selectedId.value) {
    const selIdx = list.findIndex((t) => t.id === selectedId.value);
    if (selIdx >= limit) limit = Math.min(list.length, selIdx + LIST_BATCH);
  }
  return list.slice(0, limit);
});
/* 剩余数按实际已渲染条数算：选中项导致窗口自动扩大时，提示与列表保持一致 */
const remainingVisible = computed(() => Math.max(0, visible.value.length - shownTasks.value.length));
const hasMoreVisible = computed(() => remainingVisible.value > 0);

function loadMoreTasks() {
  listLimit.value = Math.min(visible.value.length, shownTasks.value.length + LIST_BATCH);
}

/* 筛选 / 搜索 / 排序 / 板块 / 契约 / 协作组开关等变化后重置窗口 */
function resetListWindow() {
  listLimit.value = LIST_BATCH;
}
watch([filter, search, sectorFilter, contractFilter, showContractTasks, sortBy], resetListWindow);

function ensureSelectedVisible() {
  if (selectedId.value && visible.value.some((t) => t.id === selectedId.value)) return;
  selectedId.value = visible.value.length ? visible.value[0].id : null;
}
function setFilter(f) {
  filter.value = f;
  ensureSelectedVisible();
}
function setShowContractTasks(v) {
  showContractTasks.value = !!v;
  ensureSelectedVisible();
}
function setSearch(v) {
  search.value = v;
  ensureSelectedVisible();
}
function setSort(v) {
  sortBy.value = v;
}
const moreFilterValue = computed(() =>
  MORE_FILTERS.includes(filter.value) ? filter.value : "__more__"
);
const moreFilterLabel = computed(() =>
  MORE_FILTERS.includes(filter.value)
    ? `${filterLabel(filter.value)} · ${countOf(filter.value)}`
    : "状态"
);
function onMoreFilterChange(ev) {
  const v = String(ev?.target?.value || "");
  if (MORE_FILTERS.includes(v)) setFilter(v);
}
function taskAcceptanceDone(t) {
  return (t.acceptance || []).filter((a) => a && a.done).length;
}
/* 列表第三行只留验收进度和改动数；无人值守、耗时、引用收进 title 与详情 */
function taskListHiddenTitle(t) {
  const parts = [];
  if (presetHighlighted(t.permission_preset)) parts.push(presetLabel(t.permission_preset));
  if (taskDuration(t) != null) parts.push(`耗时 ${fmtDuration(taskDuration(t))}`);
  const refs = taskRefs(t);
  if (refs.length) parts.push(`引用 ${refs.length} 个任务`);
  if (t.acceptance?.length) parts.push(`验收 ${taskAcceptanceDone(t)}/${t.acceptance.length}`);
  if (t.changed_files?.length) parts.push(`改动 ${t.changed_files.length} 个文件`);
  return parts.join(" · ");
}

const sel = computed(() => tasks.value.find((t) => t.id === selectedId.value) || null);
function canEditTask(t) {
  if (!t || t.status === "running" || taskBusy(t.id)) return false;
  return !["merged", "completed"].includes(t.status);
}
function canDispatchTask(t) {
  return canDispatchTaskRule(t, { agents: agents.value, busy: !!t && taskBusy(t.id) });
}
function dispatchBlockReason(t) {
  return dispatchBlockReasonRule(t, {
    agents: agents.value,
    contracts: contracts.value,
    busy: !!t && taskBusy(t.id),
  });
}
function showPrimaryDispatch(t) {
  return !!t && t.status !== "running" && !["draft", "merged", "completed"].includes(t.status);
}
function isUnattended(id) {
  return !!id && unattendedIds.value.includes(id);
}
async function archiveTasks(ids, archived) {
  const list = (Array.isArray(ids) ? ids : [ids]).filter(Boolean);
  if (!list.length || archiveBusy.value) return false;
  archiveBusy.value = true;
  try {
    setTasks(await invokeSafe("task_archive", { root: proj.root, ids: list, archived }, TASK_PREP_TIMEOUT_MS, "归档请求超时，请重试"));
    ensureSelectedVisible();
    showSnackbar(archived ? `已归档 ${list.length} 个任务` : `已取消归档 ${list.length} 个任务`);
    return true;
  } catch (e) {
    showError(e);
    return false;
  } finally {
    archiveBusy.value = false;
  }
}

async function archiveFinished() {
  if (archiveBusy.value) return;
  archiveBusy.value = true;
  try {
    setTasks(await invokeSafe("task_archive_finished", { root: proj.root }, TASK_PREP_TIMEOUT_MS, "归档请求超时，请重试"));
    ensureSelectedVisible();
    showSnackbar("已归档全部已结束任务");
  } catch (e) {
    showError(e);
  } finally {
    archiveBusy.value = false;
  }
}

async function purgeArchived() {
  confirmPurge.value = false;
  if (archiveBusy.value) return;
  const ids = archivedTasks.value.map((t) => t.id);
  if (!ids.length) return;
  archiveBusy.value = true;
  try {
    setTasks(await invokeSafe("task_delete_many", { root: proj.root, ids }, TASK_PREP_TIMEOUT_MS, "清理请求超时，请重试"));
    ensureSelectedVisible();
    showSnackbar(`已清理 ${ids.length} 个已归档任务`);
  } catch (e) {
    showError(e);
  } finally {
    archiveBusy.value = false;
  }
}
async function saveTask(t) {
  try {
    setTasks(await invokeSafe("task_upsert", { root: proj.root, task: t }, TASK_PREP_TIMEOUT_MS, "保存任务超时，请重试"));
  } catch (e) {
    showError(e);
  }
}

function toggleAcceptance(t, idx) {
  const acceptance = t.acceptance.map((a, i) =>
    i === idx ? { ...a, done: !a.done } : a
  );
  saveTask({ ...t, acceptance });
}

function removeTask(t) {
  if (!t || taskBusy(t.id)) return;
  confirmDelete.value = { id: t.id, title: taskTitle(t) };
}
async function confirmRemoveTask() {
  const target = confirmDelete.value;
  confirmDelete.value = null;
  if (!target) return;
  try {
    setTasks(await invokeSafe("task_delete", { root: proj.root, id: target.id }, TASK_PREP_TIMEOUT_MS, "删除请求超时，请重试"));
    if (typeof clearUnattended === "function") clearUnattended(target.id);
    if (selectedId.value === target.id) {
      selectedId.value = tasks.value.length ? tasks.value[0].id : null;
    }
    setResult(target.id, null);
    showSnackbar(`已删除任务「${taskTitle(target)}」`);
  } catch (e) {
    showError(e);
  }
}
/* 无确认弹窗的批量删除：已归档走 task_delete_many，未归档逐条 task_delete。
   返回失败清单 [{ task, reason }]，由调用方（批量执行结果）统一展示。 */
async function deleteTasksRaw(targets) {
  const list = (Array.isArray(targets) ? targets : [targets]).filter(Boolean);
  if (!list.length) return [];
  const failures = [];
  const archivedList = list.filter((t) => t.archived);
  const activeList = list.filter((t) => !t.archived);
  if (archivedList.length) {
    try {
      setTasks(await invokeSafe("task_delete_many", { root: proj.root, ids: archivedList.map((t) => t.id) }, TASK_PREP_TIMEOUT_MS, "删除请求超时，请重试"));
      archivedList.forEach((t) => {
        if (typeof clearUnattended === "function") clearUnattended(t.id);
        setResult(t.id, null);
      });
    } catch (e) {
      archivedList.forEach((t) => failures.push({ task: t, reason: String(e?.message || e || "删除失败") }));
    }
  }
  for (const t of activeList) {
    try {
      setTasks(await invokeSafe("task_delete", { root: proj.root, id: t.id }, TASK_PREP_TIMEOUT_MS, "删除请求超时，请重试"));
      if (typeof clearUnattended === "function") clearUnattended(t.id);
      setResult(t.id, null);
    } catch (e) {
      failures.push({ task: t, reason: String(e?.message || e || "删除失败") });
    }
  }
  const failIds = new Set(failures.map((f) => f.task.id));
  const removedCount = list.filter((t) => !failIds.has(t.id)).length;
  if (selectedId.value && list.some((t) => t.id === selectedId.value && !failIds.has(t.id))) {
    selectedId.value = tasks.value.length ? tasks.value[0].id : null;
  }
  if (removedCount) showSnackbar(`已删除 ${removedCount} 个任务`);
  return failures;
}

function quickPatchTask(id, patch) {
  setTasks(tasks.value.map((t) => (t.id === id ? { ...t, ...patch } : t)));
}
function sectorApprovalMeta(t) {
  if (t.sector_approved) return { cls: "ok", icon: "check_circle", label: "已审批" };
  if (t.proposal) return { cls: "warn", icon: "pending_actions", label: "待审批" };
  return { cls: "neutral", icon: "radio_button_unchecked", label: "未评估" };
}

  return {
    contractFilter,
    showContractTasks,
    setShowContractTasks,
    filter,
    selectedId,
    sectorFilter,
    confirmDelete,
    search,
    sortBy,
    archiveBusy,
    confirmPurge,
    sectorFilterSector,
    taskInSectorFilter,
    STATUS,
    PRIMARY_FILTERS,
    MORE_FILTERS,
    FINISHED_STATUSES,
    CATEGORY_ICONS,
    SORT_OPTIONS,
    filterLabel,
    goalSummary,
    rawTaskTitle,
    taskTitle,
    showGoalLine,
    taskDuration,
    fmtDuration,
    taskHaystack,
    SORTERS,
    statusOf,
    agentName,
    sectorName,
    normalizeTask,
    activeTasks,
    archivedTasks,
    finishedCount,
    countOf,
    visible,
    shownTasks,
    hasMoreVisible,
    remainingVisible,
    loadMoreTasks,
    ensureSelectedVisible,
    setFilter,
    setSearch,
    setSort,
    moreFilterValue,
    moreFilterLabel,
    onMoreFilterChange,
    taskAcceptanceDone,
    taskListHiddenTitle,
    sel,
    canEditTask,
    canDispatchTask,
    dispatchBlockReason,
    showPrimaryDispatch,
    isUnattended,
    archiveTasks,
    archiveFinished,
    purgeArchived,
    saveTask,
    toggleAcceptance,
    removeTask,
    confirmRemoveTask,
    deleteTasksRaw,
    quickPatchTask,
    sectorApprovalMeta,
  };
}
