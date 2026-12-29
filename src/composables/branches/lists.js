import { ref, computed, watch } from "vue";
import { markdownToPlain } from "../../lib/markdown.js";
import { shortHash } from "../../gitGraph.js";
import { ago } from "../useClock.js";

/* 分支视图：任务 / 分支条目构造、分组可见性、增量渲染与选中项 */
export function useBranchesLists(ctx) {
  const {
    info, tasks, localBranches, remoteBranches, tagRefs, currentBranchName,
    statusOf, taskTitle, search, filter, collapsed, selectedKey,
  } = ctx;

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

  return {
    taskBranches, historyTasks, taskFor, refsOf, referencedByOf, refGoal,
    branchPill, branchItem, remoteItem, tagItem, sections, searchTextOf,
    visibleSections, menuItems, sideMenuItems,
    SECTION_BATCH, secLimits, sectionLimit, sectionItems, sectionRemaining,
    loadMoreSection, resetSectionLimits, filterCount, menuId, setCollapsed,
    sel, selBranchName, selBadge, selTitleIcon, selSubline, selectItem, ensureSelection,
  };
}
