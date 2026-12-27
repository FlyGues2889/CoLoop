import { ref, computed, watch, onMounted, onUnmounted } from "vue";
import { listen } from "../lib/events.js";
import { markdownToPlain } from "../lib/markdown.js";
import { summarize, textOf, toolCallId, parsePayload } from "../eventFormat.js";

/* 派发过程中的实时状态：监听 task-event / task-changed，按任务 id 累积实时回复、思考与过程事件 */

/* 实时面板条目上限：按访问时间 LRU 淘汰；当前选中任务与 running 任务受保护不淘汰 */
const LIVE_LIVES_MAX = 14;
/* 回复分段上限：超出丢最旧的一轮（单段长度仍由 LIVE_REPLY_MAX 兜底） */
const LIVE_REPLY_SEGS_MAX = 8;
/* 插话记录上限 */
const LIVE_INTERJECTS_MAX = 24;

export function useTaskLive({ tasks, sel, selectedId, elicit, perm, resultOf, markDispatchEnded }) {
  const lives = ref({});
  const now = ref(Date.now());
  let unlisten = null;
  let unlistenChanged = null;
  let timer = null;
  /* 卸载竞态保护：listen Promise 还没 resolve 就已卸载时，拿到 unlisten 后立即解除订阅 */
  let stopped = false;
  /* 任务级访问顺序（最新在前），配合 LRU 淘汰 */
  let liveOrder = [];

  /* 实时预览的累积文本必须有上限：整段 diff / 超长回复无限拼接会让 Markdown 区块持续膨胀，
     既拖慢流式重渲染，也容易在详情面板里撑爆布局 */
  const LIVE_THOUGHT_MAX = 1600;
  const LIVE_REPLY_MAX = 12000;
function tailCapped(prev, add, max) {
  const s = (prev || "") + (add || "");
  if (s.length <= max) return s;
  const cut = s.slice(-max);
  const nl = cut.indexOf("\n");
  return nl >= 0 ? cut.slice(nl + 1) : cut;
}

function baseLive(taskId) {
  return { taskId, startedAt: Date.now(), events: [], replySegs: [], thought: "", interjects: [], last: "", asking: null };
}

/* 标记任务最近被访问，置于 LRU 队首 */
function touchLive(id) {
  liveOrder = [id, ...liveOrder.filter((x) => x !== id)];
}

function isProtected(id) {
  if (selectedId?.value && selectedId.value === id) return true;
  return tasks.value.some((t) => t.id === id && t.status === "running");
}

/* 淘汰已结束且非选中的旧实时条目；超上限时按 LRU 从最旧的开始丢 */
function pruneLive() {
  const ids = Object.keys(lives.value);
  if (ids.length <= LIVE_LIVES_MAX) return;
  for (const id of [...liveOrder].reverse()) {
    if (Object.keys(lives.value).length <= LIVE_LIVES_MAX) break;
    if (!lives.value[id]) continue;
    if (isProtected(id)) continue;
    delete lives.value[id];
    liveOrder = liveOrder.filter((x) => x !== id);
  }
  /* 极端情况：受保护条目占满上限时，再按 LRU 丢非选中条目（running 条目优先保留） */
  if (Object.keys(lives.value).length > LIVE_LIVES_MAX) {
    for (const id of [...liveOrder].reverse()) {
      if (Object.keys(lives.value).length <= LIVE_LIVES_MAX) break;
      if (selectedId?.value === id) continue;
      delete lives.value[id];
    }
  }
}

function resetLive(taskId) {
  if (!taskId) return;
  touchLive(taskId);
  lives.value = {
    ...lives.value,
    [taskId]: baseLive(taskId),
  };
  pruneLive();
}

function pushLive(ev) {
  if (!ev || !ev.taskId) return;
  let l = lives.value[ev.taskId];
  if (!l) {
    /* 页面重新挂载 / 切页回来：任务仍在执行时重新接上实时面板 */
    const running = tasks.value.some((t) => t.id === ev.taskId && t.status === "running");
    if (!running) return;
    l = baseLive(ev.taskId);
  }
  touchLive(ev.taskId);
  if (ev.kind === "elicitation_request") {
    const d = parsePayload(ev.payload) || {};
    if (d.phase === "pending") {
      const item = { kind: "elicitation_request", text: summarize(ev.kind, ev.payload), ts: ev.ts, elicitId: d.id || "" };
      lives.value = {
        ...lives.value,
        [ev.taskId]: {
          ...l,
          events: [...(l.events || []), item].slice(-40),
          asking: d.message || "（无说明）",
          last: "elicitation_request",
        },
      };
    } else {
      const list = (l.events || []).map((x) =>
        x.kind === "elicitation_request" && x.elicitId && x.elicitId === d.id
          ? { ...x, text: summarize(ev.kind, ev.payload), ts: ev.ts }
          : x
      );
      lives.value = {
        ...lives.value,
        [ev.taskId]: { ...l, events: list, asking: null },
      };
    }
    pruneLive();
    return;
  }
  if (ev.kind === "elicitation_complete") return;
  if (ev.kind === "user_interject") {
    const item = { text: textOf(ev.payload), ts: ev.ts };
    lives.value = {
      ...lives.value,
      [ev.taskId]: {
        ...l,
        interjects: [...(l.interjects || []), item].slice(-LIVE_INTERJECTS_MAX),
      },
    };
    pruneLive();
    return;
  }
  if (ev.kind === "agent_message") {
    /* 同一轮回复（连续的 agent_message 分片）合并到一段；中间插入了工具调用 / 思考等事件
       则视为新一轮回答，另起一段，展示时用 divider 分割 */
    const segs = [...(l.replySegs || [])];
    const text = textOf(ev.payload);
    if (l.last === "agent_message" && segs.length) {
      segs[segs.length - 1] = tailCapped(segs[segs.length - 1], text, LIVE_REPLY_MAX);
    } else {
      segs.push(tailCapped("", text, LIVE_REPLY_MAX));
    }
    /* 段数超限时丢最旧的一轮回复，避免长会话里分段数组无限增长 */
    const cappedSegs = segs.length > LIVE_REPLY_SEGS_MAX ? segs.slice(-LIVE_REPLY_SEGS_MAX) : segs;
    lives.value = {
      ...lives.value,
      [ev.taskId]: {
        ...l,
        replySegs: cappedSegs,
        last: "agent_message",
      },
    };
    pruneLive();
    return;
  }
  if (ev.kind === "agent_thought") {
    lives.value = {
      ...lives.value,
      [ev.taskId]: {
        ...l,
        thought: tailCapped(l.thought, textOf(ev.payload), LIVE_THOUGHT_MAX),
        last: "agent_thought",
      },
    };
    pruneLive();
    return;
  }
  const item = {
    kind: ev.kind,
    text: summarize(ev.kind, ev.payload),
    ts: ev.ts,
    id: toolCallId(ev.payload),
  };
  /* 工具阶段短文案用工具类型（read / edit / execute…），没有类型时退回截短的工具标题 */
  if (ev.kind === "tool_call" || ev.kind === "tool_call_update") {
    const d = parsePayload(ev.payload) || {};
    const kind = String(d.kind || "").trim();
    const title = String(d.title || "").trim();
    const tool = kind || (title ? (title.length > 14 ? `${title.slice(0, 14)}…` : title) : "");
    if (tool) item.tool = tool;
  }
  const list = [...l.events];
  const merge =
    (ev.kind === "tool_call" || ev.kind === "tool_call_update") && item.id
      ? list.findIndex((x) => x.id === item.id)
      : ev.kind === "usage"
        ? list.findIndex((x) => x.kind === "usage")
        : -1;
  if (merge >= 0) list[merge] = { ...list[merge], ...item };
  else list.push(item);
  lives.value = { ...lives.value, [ev.taskId]: { ...l, events: list.slice(-40), last: ev.kind } };
  pruneLive();
}

function liveToolName(l) {
  const list = l?.events || [];
  for (let i = list.length - 1; i >= 0; i--) {
    const e = list[i];
    if (e.kind !== "tool_call" && e.kind !== "tool_call_update") continue;
    if (e.tool) return e.tool;
  }
  return "";
}

function liveStatusText(taskId, l) {
  if (l?.asking) return "等待回答";
  if (elicit?.value && elicit.value.taskId && elicit.value.taskId === taskId) {
    return "等待回答";
  }
  if (perm?.value && perm.value.taskId && perm.value.taskId === taskId) {
    return "等待权限确认";
  }
  if (!l) return "等待响应";
  switch (l.last) {
    case "tool_call":
    case "tool_call_update": {
      const name = liveToolName(l);
      return name ? `工具 · ${name}` : "工具 · 调用";
    }
    case "agent_message":
      return "正在回复";
    case "agent_thought":
      return "思考中";
    case "permission_request":
      return "权限已裁决";
    case "usage":
      return "运行中";
    default:
      return "等待响应";
  }
}

function liveElapsedOf(l) {
  if (!l?.startedAt) return "00:00";
  const s = Math.max(0, Math.floor((now.value - l.startedAt) / 1000));
  return `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
}

/* 实时面板折叠状态：切任务时重置为默认收起 */
const liveReplyOpen = ref(false);
const liveEventsOpen = ref(false);
const liveThoughtOpen = ref(false);
const LIVE_EVENTS_PREVIEW = 5;
const LIVE_EVENTS_LIMIT = 40;

const selLive = computed(() => (sel.value ? lives.value[sel.value.id] || null : null));
const selLiveActive = computed(() => !!sel.value && sel.value.status === "running");
const selLiveStatus = computed(() => (sel.value ? liveStatusText(sel.value.id, selLive.value) : ""));
const selLiveElapsed = computed(() => liveElapsedOf(selLive.value));
const selLiveReplySegsDesc = computed(() => [...(selLive.value?.replySegs || [])].reverse());
const selLiveEarlierReplies = computed(() => selLiveReplySegsDesc.value.slice(1));
/* 过程事件：工具 / 权限 / 提问等事件与插话按时间倒序合成一条时间线，最多保留 40 条 */
const selLiveTimeline = computed(() => {
  const l = selLive.value;
  if (!l) return [];
  const rows = [];
  for (const e of l.events || []) {
    rows.push({ key: `ev-${e.id || ""}-${e.ts}-${rows.length}`, ts: e.ts, kind: e.kind, text: e.text || "" });
  }
  for (const x of l.interjects || []) {
    rows.push({
      key: `ij-${x.ts}-${rows.length}`,
      ts: x.ts,
      kind: "user_interject",
      text: markdownToPlain(x.text || "").replace(/\s+/g, " ").trim(),
    });
  }
  rows.sort((a, b) => (Number(b.ts) || 0) - (Number(a.ts) || 0));
  return rows.slice(0, LIVE_EVENTS_LIMIT);
});
const selLiveTimelineTotal = computed(() => selLiveTimeline.value.length);
const selLiveTimelineShown = computed(() =>
  liveEventsOpen.value ? selLiveTimeline.value : selLiveTimeline.value.slice(0, LIVE_EVENTS_PREVIEW)
);
/* 思考过程：默认只显示最近约 2 行纯文本预览，展开后显示完整 Markdown */
const selThoughtPlain = computed(() => markdownToPlain(selLive.value?.thought || ""));
const selThoughtExpandable = computed(() => {
  const raw = String(selLive.value?.thought || "");
  const lines = raw.split(/\r?\n/).filter((s) => s.trim());
  return lines.length > 2 || selThoughtPlain.value.length > 64;
});
const selThoughtPreview = computed(() => {
  const raw = String(selLive.value?.thought || "");
  const lines = raw.split(/\r?\n/).map((s) => s.trim()).filter(Boolean);
  return markdownToPlain(lines.slice(-2).join("\n")) || selThoughtPlain.value;
});
const selResult = computed(() => (sel.value ? resultOf(sel.value.id) : null));

  watch(selectedId, () => {
    liveReplyOpen.value = false;
    liveEventsOpen.value = false;
    liveThoughtOpen.value = false;
    pruneLive();
  });

  /* 服务桥重连成功：重连期间可能漏掉事件，重置运行中任务的实时面板，等新事件重新累积 */
  const onReconnected = () => {
    for (const t of tasks.value) {
      if (t.status === "running") resetLive(t.id);
    }
  };

  onMounted(async () => {
    stopped = false;
    timer = setInterval(() => (now.value = Date.now()), 1000);
    try {
      unlisten = await listen("task-event", (e) => pushLive(e.payload));
      if (stopped) {
        try { unlisten(); } catch (_) {}
        unlisten = null;
      }
    } catch (_) {}
    if (stopped) return;
    /* 后端推送「执行结束」：解除对本地乐观执行中状态的保护，下一次同步会把最终状态落下来 */
    try {
      unlistenChanged = await listen("task-changed", (e) => {
        const p = e?.payload || {};
        if (p.taskId && String(p.reason || "") === "task_finished") {
          markDispatchEnded(p.taskId);
          pruneLive();
        }
      });
      if (stopped) {
        try { unlistenChanged(); } catch (_) {}
        unlistenChanged = null;
      }
    } catch (_) {}
    if (stopped) return;
    window.addEventListener("coloop:reconnected", onReconnected);
  });

  onUnmounted(() => {
    stopped = true;
    if (unlisten) {
      try { unlisten(); } catch (_) {}
      unlisten = null;
    }
    if (unlistenChanged) {
      try { unlistenChanged(); } catch (_) {}
      unlistenChanged = null;
    }
    if (timer) {
      clearInterval(timer);
      timer = null;
    }
    window.removeEventListener("coloop:reconnected", onReconnected);
  });

  return {
    lives,
    now,
    resetLive,
    pushLive,
    liveToolName,
    liveStatusText,
    liveElapsedOf,
    liveReplyOpen,
    liveEventsOpen,
    liveThoughtOpen,
    LIVE_EVENTS_PREVIEW,
    LIVE_EVENTS_LIMIT,
    selLive,
    selLiveActive,
    selLiveStatus,
    selLiveElapsed,
    selLiveReplySegsDesc,
    selLiveEarlierReplies,
    selLiveTimeline,
    selLiveTimelineTotal,
    selLiveTimelineShown,
    selThoughtPlain,
    selThoughtExpandable,
    selThoughtPreview,
    selResult,
  };
}
