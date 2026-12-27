import { ref, computed, watch } from "vue";
import { markdownToPlain } from "../lib/markdown.js";
import { taskRefs } from "../lib/taskRules.js";
import { presetLabel } from "../lib/presets.js";
import { showError, showSnackbar } from "./useSnackbar.js";
import { TASK_PREP_TIMEOUT_MS, invokeSafe } from "./useTaskActions.js";
import {
  fetchTaskDetail,
  seedTaskDetail,
  getCachedDetail,
  DETAIL_FIELDS,
} from "./useTaskDetailCache.js";

/* 任务详情：回复 / 概览 / 工作 / 回合四分区所需的状态、只读信息行、回复历史与知识候选 */
export function useTaskDetail({
  proj,
  tasks,
  setTasks,
  selectedId,
  taskById,
  contractOf,
  sel,
  selResult,
  isUnattended,
  taskDuration,
  fmtDuration,
  taskCategory,
  taskTitle,
  agentName,
  modelSelectOptions,
  thoughtSelectOptions,
  thoughtInfo,
  DEFAULT_OPT,
  ago,
  fullTime,
  hasTurns,
  hasReview,
}) {
  const detailTab = ref("overview");
  const replyHistoryOpen = ref(false);
  const replyHistoryTab = ref(0);
  const selDetailLoading = ref(false);
  /* 详情请求序号：快速切换任务 / 项目时，旧响应不覆盖新选中 */
  let detailReqSeq = 0;
  /* 正在拉详情的任务 id：列表轮询反复换对象时不重复发请求、不顶掉在途响应 */
  let detailReqId = "";

  function hasDetailFields(t) {
    return !!(t && (t.replies || t.last_reply || t.knowledge_candidate));
  }

  function mergeDetailToSelected(id, detail) {
    if (!detail || !id) return;
    // 只贴详情专用字段：不用后端返回里的旧 goal / note 等覆盖新列表项
    const picked = {};
    for (const f of DETAIL_FIELDS) {
      if (Object.prototype.hasOwnProperty.call(detail, f)) picked[f] = detail[f];
    }
    setTasks(tasks.value.map((x) => (x.id === id ? { ...x, ...picked } : x)));
  }

  async function ensureTaskDetail(id) {
    if (!id) return;
    if (selDetailLoading.value && detailReqId === id) return;
    const root = proj.root;
    const seq = ++detailReqSeq;
    detailReqId = id;
    selDetailLoading.value = true;
    try {
      const detail = await fetchTaskDetail(root, id);
      // 过期响应：序号已变 / 项目已切 / 选中已换，不回写列表
      if (seq !== detailReqSeq || proj.root !== root || selectedId.value !== id) return;
      if (detail) mergeDetailToSelected(id, detail);
    } catch (_) {
      /* 详情拉取失败不阻断界面：摘要字段照常展示，下次选中再试 */
    } finally {
      if (seq === detailReqSeq) {
        selDetailLoading.value = false;
        detailReqId = "";
      }
    }
  }

  /* 选中任务变化、切项目，或列表轮询刷新替换了选中项对象时都会触发：
     列表接口是摘要（不含回复历史 / 最近回复 / 知识候选），详情字段缺失时
     先贴本地详情缓存，缓存没有（或已被 LRU 淘汰）再按需重拉，保证回复页签不会在轮询后消失 */
  watch(
    () => [selectedId.value, proj.root, sel.value],
    () => {
      const t = sel.value;
      if (!t || !t.id) {
        detailReqSeq += 1;
        detailReqId = "";
        selDetailLoading.value = false;
        return;
      }
      if (hasDetailFields(t)) {
        seedTaskDetail(proj.root, t);
        if (detailReqId === t.id) {
          detailReqSeq += 1;
          detailReqId = "";
          selDetailLoading.value = false;
        }
        return;
      }
      const cached = getCachedDetail(proj.root, t.id);
      if (cached) {
        mergeDetailToSelected(t.id, cached);
        return;
      }
      void ensureTaskDetail(t.id);
    },
    { immediate: true }
  );
const hasReply = computed(() => selReplyEntries.value.length > 0);
const detailTabs = computed(() => {
  const tabs = [
    { value: "overview", label: "概览" },
    { value: "work", label: "工作" },
  ];
  if (hasReview?.value) tabs.push({ value: "review", label: "审查" });
  if (hasTurns?.value) tabs.push({ value: "turns", label: "回合" });
  return hasReply.value ? [{ value: "reply", label: "回复" }, ...tabs] : tabs;
});
const selContractClause = computed(() => {
  const c = contractOf(sel.value?.contract_id);
  return (c?.clauses || []).find((x) => x.id === sel.value?.contract_clause) || null;
});
const selOutcomeReply = computed(() => String(selResult.value?.outcome?.assistant_text || "").trim());
const selReplyEntries = computed(() => {
  const t = sel.value;
  if (!t) return [];
  const raw = Array.isArray(t.replies) ? t.replies : [];
  const entries = raw
    .map((r) => ({
      text: String(r?.text || ""),
      ts: Number(r?.ts) || 0,
      status: String(r?.status || ""),
    }))
    .filter((r) => r.text.trim());
  const live = selOutcomeReply.value;
  const newest = entries[entries.length - 1];
  if (live && (!newest || newest.text.trim() !== live)) {
    entries.push({
      text: live,
      ts: Number(t.updated_at) || 0,
      status: String(t.status || ""),
      live: true,
    });
  }
  if (!entries.length) {
    const legacy = String(t.last_reply || "").trim();
    if (legacy) {
      entries.push({ text: legacy, ts: Number(t.updated_at) || 0, status: String(t.status || "") });
    }
  }
  return entries.reverse();
});
const selLatestReply = computed(() => selReplyEntries.value[0]?.text || "");
/* 回复卡片只展示最新一轮回答：本轮结果优先，没有本轮结果时取最后一条历史回复 */
const selFinalReply = computed(() => selOutcomeReply.value || selLatestReply.value);
const selOutcomeError = computed(() => String(selResult.value?.outcome?.error || ""));
const replyHistoryEntry = computed(
  () => selReplyEntries.value[replyHistoryTab.value] || selReplyEntries.value[0] || null
);
function openReplyHistory() {
  replyHistoryTab.value = 0;
  replyHistoryOpen.value = true;
}
function copyReplyText(text) {
  const txt = String(text || "");
  if (!txt) return;
  navigator.clipboard?.writeText(txt).catch(() => { });
}
const selModelLabel = computed(() => {
  const t = sel.value;
  if (!t) return "";
  return modelSelectOptions(t.agent).find((o) => o.value === (t.model || DEFAULT_OPT))?.label || "平台默认";
});

const selThoughtLabel = computed(() => {
  const t = sel.value;
  if (!t) return "";
  return thoughtSelectOptions(t.agent).find((o) => o.value === (t.thought_level || DEFAULT_OPT))?.label || "平台默认";
});

const selAgentRows = computed(() => {
  const t = sel.value;
  if (!t) return [];
  const rows = [];
  const tName = thoughtInfo(t.agent)?.name;
  rows.push({ k: "模型", v: selModelLabel.value });
  rows.push({ k: tName ? `思考强度 · ${tName}` : "思考强度", v: selThoughtLabel.value });
  if (taskCategory(t)) rows.push({ k: "分类", v: taskCategory(t) });
  rows.push({ k: "Agent", v: agentName(t.agent) });
  if (t.session_id) rows.push({ k: "Session", v: t.session_id, mono: true });
  if (t.permission_preset && t.permission_preset !== "supervised") {
    rows.push({ k: "权限", v: presetLabel(t.permission_preset) });
  }
  if (taskDuration(t) != null) rows.push({ k: "耗时", v: fmtDuration(taskDuration(t)) });
  if (t.archived) rows.push({ k: "归档", v: t.archived_at ? ago(t.archived_at) : "已归档", title: t.archived_at ? fullTime(t.archived_at) : "" });
  if (t.note) rows.push({ k: "备注", v: t.note, md: true });
  rows.push({ k: "更新时间", v: ago(t.updated_at), title: fullTime(t.updated_at) });
  return rows;
});

const selWorkRows = computed(() => {
  const t = sel.value;
  if (!t) return [];
  const rows = [];
  if (t.changed_files?.length) rows.push({ k: "改动", v: `${t.changed_files.length} 个文件` });
  if (t.gate_result) {
    rows.push({
      k: "测试门禁",
      v: `${t.gate_result.passed ? "通过" : "未通过"} · ${t.gate_result.note}`,
      title: t.gate_result.head ? `HEAD ${t.gate_result.head.slice(0, 10)}` : "",
    });
  }
  rows.push({ k: "更新时间", v: ago(t.updated_at), title: fullTime(t.updated_at) });
  return rows;
});
function resolverOf(id) {
  return id ? taskById(id) : null;
}
function resolverLine(t) {
  const r = resolverOf(t?.resolved_by);
  return `已由任务 ${r ? refContent(r) : `#${t?.resolved_by}`} 一并完成`;
}
const selRefs = computed(() =>
  taskRefs(sel.value).map((id) => taskById(id) || { id, title: "已删除任务", status: "" })
);
const selReferencedBy = computed(() =>
  sel.value ? tasks.value.filter((t) => taskRefs(t).includes(sel.value.id)) : []
);

/* 引用任务展示正文内容：优先显示任务说明，没有说明时回退到任务标题 */
function refContent(t) {
  if (t?.title === "已删除任务") return "已删除任务";
  const raw = markdownToPlain(t?.goal || "").replace(/\s+/g, " ").trim();
  return raw || taskTitle(t);
}
function refLabel(t) {
  const raw = refContent(t);
  const chars = Array.from(raw);
  return chars.length > 18 ? chars.slice(0, 18).join("") + "…" : raw;
}
  function baseName(p) {
    const s = String(p || "");
    const i = Math.max(s.lastIndexOf("/"), s.lastIndexOf("\\"));
    return i >= 0 ? s.slice(i + 1) : s;
  }
  const confirmingKb = ref({});
async function confirmCandidate(t, kind) {
  if (!t || confirmingKb.value[t.id]) return;
  confirmingKb.value = { ...confirmingKb.value, [t.id]: true };
  try {
    const updated = await invokeSafe("task_knowledge_confirm", { root: proj.root, id: t.id, kind }, TASK_PREP_TIMEOUT_MS, "确认知识库改动超时，请重试");
    seedTaskDetail(proj.root, updated);
    setTasks(tasks.value.map((x) => (x.id === updated.id ? updated : x)));
    showSnackbar(`已写入知识库（${kind === "consensus" ? "共识" : "规范"}）`);
  } catch (e) {
    showError(e);
  } finally {
    const next = { ...confirmingKb.value };
    delete next[t.id];
    confirmingKb.value = next;
  }
}
async function dismissCandidate(t) {
  if (!t) return;
  try {
    const updated = await invokeSafe("task_knowledge_dismiss", { root: proj.root, id: t.id }, TASK_PREP_TIMEOUT_MS, "忽略知识库改动超时，请重试");
    seedTaskDetail(proj.root, updated);
    setTasks(tasks.value.map((x) => (x.id === updated.id ? updated : x)));
  } catch (e) {
    showError(e);
  }
}

  watch(selectedId, () => {
    detailTab.value = "overview";
    replyHistoryOpen.value = false;
    replyHistoryTab.value = 0;
  });
watch(hasReply, (ready) => {
  if (!ready) {
    if (detailTab.value === "reply") detailTab.value = "overview";
    replyHistoryOpen.value = false;
  }
});
watch(hasTurns, (ready) => {
  if (!ready && detailTab.value === "turns") detailTab.value = "overview";
});
watch(hasReview, (ready) => {
  if (!ready && detailTab.value === "review") detailTab.value = "overview";
});
watch(
  () => selReplyEntries.value.length,
  (n) => {
    if (replyHistoryTab.value >= n) replyHistoryTab.value = 0;
  }
);

  return {
    detailTab,
    replyHistoryOpen,
    replyHistoryTab,
    selDetailLoading,
    hasReply,
    detailTabs,
    selContractClause,
    selOutcomeReply,
    selReplyEntries,
    selLatestReply,
    selFinalReply,
    selOutcomeError,
    replyHistoryEntry,
    openReplyHistory,
    copyReplyText,
    selModelLabel,
    selThoughtLabel,
    selAgentRows,
    selWorkRows,
    resolverOf,
    resolverLine,
    selRefs,
    selReferencedBy,
    refContent,
    refLabel,
    baseName,
    confirmingKb,
    confirmCandidate,
    dismissCandidate,
  };
}
