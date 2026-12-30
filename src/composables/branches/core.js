import { ref, computed, inject } from "vue";
import { PROJECT_WORK } from "../useProjectWork.js";
import { useProjectMemory } from "../useProjectMemory.js";
import { useNow, syncNow } from "../useClock.js";
import { fallbackRefs, fallbackState } from "../../gitRepo.js";

/* 分支视图：共享注入、基础状态、Git 引用计算、状态标签与筛选常量 */
export function useBranchesCore() {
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
  const completing = ref({});
  const confirmDel = ref(null);
  const loading = ref(false);
  const refreshing = ref(false);
  const loadError = ref("");
  const selectedKey = ref("");
  const filter = ref("all");
  const search = ref("");
  const collapsed = ref({});
  const selectedChange = ref(null);

  /* 跨模块共享的普通可变标志（原文件中的 let 绑定，集中到一个可变对象上） */
  const flags = {
    resolvePoll: null,
    pageActive: true,
    activatedOnce: false,
    gitReqSeq: 0,
    graphSeq: 0,
    detailSeq: 0,
    wsSeq: 0,
    wsReq: 0,
    lastGitSig: "",
    syncing: false,
  };

  /* ---------- Git 扩展数据（后端缺失命令时降级到项目扫描缓存） ---------- */
  const gitOverview = ref({ extended: false, refs: [], state: null, error: "" });
  const gitLoading = ref(false);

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
    draft: { label: "草稿", cls: "neutral", icon: "edit_document" },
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

  return {
    proj, go, openTask, openActivity, work,
    memory, saveMemory, syncNow,
    info, tasks, pre, merging, deleting, agents, mergeDlg, gateWarn,
    resolveStates, resolveBusy, resolvePending, completing, confirmDel,
    loading, refreshing, loadError, selectedKey, filter, search, collapsed, selectedChange,
    flags,
    gitOverview, gitLoading,
    commitFallbackNote, modeNoteText,
    isExtended, refs, repoState, localBranches, remoteBranches, tagRefs,
    currentBranchName, mainBranchName, hasRemote, currentRef, syncAhead, syncBehind,
    STATUS, canMarkComplete, isCompleting, setCompleting, statusOf,
    LEGACY_TASK_TITLES, taskTitle,
    FILTERS, normFilter, pickFilter,
  };
}
