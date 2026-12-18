<script setup>
import { ref, computed, onMounted, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";

const go = inject("go", () => {});

const sessions = ref([]);
const selectedId = ref(null);
const events = ref([]);
const loading = ref(false);
const eventsLoading = ref(false);
const error = ref("");
const kindFilter = ref("all");

const NAMES = { opencode: "OpenCode", workbuddy: "WorkBuddy Code", dsh: "DSH" };

const sel = computed(
  () => sessions.value.find((s) => s.session_id === selectedId.value) || null
);

const visibleEvents = computed(() =>
  kindFilter.value === "all"
    ? events.value
    : events.value.filter((e) => e.kind === kindFilter.value)
);

const kindCounts = computed(() => {
  const m = {};
  for (const e of events.value) m[e.kind] = (m[e.kind] || 0) + 1;
  return m;
});

const KINDS = [
  ["all", "全部"],
  ["tool_call", "工具调用"],
  ["tool_call_update", "工具更新"],
  ["agent_message", "回复"],
  ["agent_thought", "思考"],
  ["permission_request", "权限"],
  ["usage", "用量"],
  ["update", "其它"],
];

function kindLabel(k) {
  const f = KINDS.find((x) => x[0] === k);
  return f ? f[1] : k;
}

function kindCls(k) {
  if (k === "permission_request") return "warn";
  if (k === "tool_call") return "accent";
  if (k === "agent_message") return "ok";
  if (k === "tool_call_update" || k === "usage") return "neutral";
  return "neutral";
}

function fmt(ts) {
  if (!ts) return "";
  const d = new Date(ts);
  if (isNaN(d)) return String(ts).slice(11, 19);
  return d.toLocaleTimeString("zh-CN", { hour12: false });
}

function fmtDay(ts) {
  if (!ts) return "";
  const d = new Date(ts);
  if (isNaN(d)) return String(ts);
  return d.toLocaleString("zh-CN", { month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit" });
}

function summarize(kind, raw) {
  let d = null;
  try {
    d = JSON.parse(raw);
  } catch (_) {
    return String(raw || "").slice(0, 160);
  }
  if (!d || typeof d !== "object") return String(d);
  if (kind === "permission_request") {
    const dec = d.decision === "allow" ? "放行" : "拒绝";
    const target = d.command || (d.paths && d.paths.length ? d.paths.join(", ") : d.title || "");
    return `${d.tool || d.kind || "工具"} · ${dec} · ${target}${d.reason ? `（${d.reason}）` : ""}`;
  }
  if (kind === "agent_message" || kind === "agent_thought") {
    const t = d.content?.text ?? d.text ?? "";
    return t.replace(/\s+/g, " ").slice(0, 200) || "（空）";
  }
  if (d.sessionUpdate === "available_commands_update") {
    const n = d.availableCommands?.length ?? 0;
    return `可用命令更新（${n} 个）`;
  }
  if (d.sessionUpdate === "current_mode_update") {
    return `模式切换 → ${d.currentModeId ?? ""}`;
  }
  if (d.sessionUpdate === "config_option_update") {
    const n = d.configOptions?.length ?? 0;
    return `配置项更新（${n} 项）`;
  }
  if (d.sessionUpdate === "usage_update" || kind === "usage") {
    const used = d.used ?? d.tokensUsed ?? "";
    const size = d.size ?? d.contextSize ?? "";
    if (used !== "" || size !== "") return `上下文 ${used}/${size}${d.cost ? ` · $${d.cost}` : ""}`;
  }
  if (kind === "tool_call" || kind === "tool_call_update") {
    const parts = [d.title, d.kind, d.status && d.status !== "pending" ? d.status : ""].filter(Boolean);
    if (parts.length) return parts.join(" · ");
  }
  if (d.title) return String(d.title);
  return JSON.stringify(d).slice(0, 160);
}

async function pick(id) {
  selectedId.value = id;
  kindFilter.value = "all";
  events.value = [];
  if (!id) return;
  eventsLoading.value = true;
  try {
    events.value = await invoke("audit_events", { sessionId: id, limit: 600 });
  } catch (e) {
    error.value = String(e);
  } finally {
    eventsLoading.value = false;
  }
}

async function load() {
  loading.value = true;
  error.value = "";
  try {
    sessions.value = await invoke("audit_sessions", { limit: 40 });
    if (sessions.value.length) {
      const keep = sessions.value.some((s) => s.session_id === selectedId.value)
        ? selectedId.value
        : sessions.value[0].session_id;
      await pick(keep);
    } else {
      selectedId.value = null;
      events.value = [];
    }
  } catch (e) {
    error.value = String(e);
  } finally {
    loading.value = false;
  }
}

onMounted(load);
</script>

<template>
  <div class="page activity-page">
    <header class="page-head">
      <div>
        <h1>活动</h1>
        <p class="sub">每次执行的事件流与权限裁决，全部留在本机 SQLite，可按 Session 回放</p>
      </div>
      <button class="btn btn-tonal" :disabled="loading" @click="load">
        {{ loading ? "加载中…" : "刷新" }}
      </button>
    </header>

    <p v-if="error" class="err">{{ error }}</p>

    <div v-if="!sessions.length && !loading" class="empty-card">
      <p class="empty-title">还没有执行记录</p>
      <p class="empty-sub">到「任务」页派发一个任务，事件流（工具调用、权限请求、回复）会出现在这里。</p>
      <button class="btn btn-primary" style="margin-top: 14px" @click="go('tasks')">去任务页</button>
    </div>

    <div v-else class="split act-split">
      <!-- 会话列表 -->
      <div class="list">
        <button
          v-for="s in sessions"
          :key="s.session_id"
          class="item-btn"
          :class="{ on: selectedId === s.session_id }"
          @click="pick(s.session_id)"
        >
          <div class="row">
            <span class="aname">{{ NAMES[s.agent] || s.agent }}</span>
            <span class="grow"></span>
            <span class="pill" :class="s.verdict_count ? 'accent' : 'neutral'">{{ s.verdict_count }} 裁决</span>
          </div>
          <div class="row">
            <span class="mono sid">{{ s.session_id.slice(0, 8) }}…</span>
            <span class="grow"></span>
            <span class="tiny">{{ fmtDay(s.last_at) }}</span>
          </div>
        </button>
      </div>

      <!-- 会话详情 -->
      <div v-if="sel">
        <section class="panel head-panel">
          <div class="row">
            <span class="aname big">{{ NAMES[sel.agent] || sel.agent }}</span>
            <span class="mono sid">{{ sel.session_id }}</span>
            <span class="grow"></span>
            <span class="pill neutral">{{ sel.event_count }} 事件</span>
            <span class="pill" :class="sel.verdict_count ? 'accent' : 'neutral'">{{ sel.verdict_count }} 裁决</span>
          </div>
          <div class="tiny" style="margin-top: 6px">
            {{ fmt(sel.started_at) }} → {{ fmt(sel.last_at) }} · 开始于 {{ fmtDay(sel.started_at) }}
          </div>

          <div v-if="sel.verdicts.length" class="verdicts">
            <div v-for="(v, i) in sel.verdicts" :key="i" class="verdict">
              <span class="pill" :class="v.decision === 'allow' ? 'ok' : 'bad'">
                {{ v.decision === "allow" ? "允许" : "拒绝" }}
              </span>
              <span class="vmain">
                <span class="vtool">{{ v.tool || v.kind }}</span>
                <span class="mono vtarget">{{ v.target }}</span>
              </span>
              <span class="tiny vreason">{{ v.reason }}</span>
            </div>
          </div>
          <p v-else class="tiny" style="margin: 10px 0 0">这次会话没有权限裁决记录。</p>
        </section>

        <section class="panel events">
          <div class="row" style="margin-bottom: 8px">
            <h3 class="panel-title" style="margin: 0">事件流</h3>
            <span class="grow"></span>
            <div class="chips">
              <button
                v-for="k in KINDS"
                :key="k[0]"
                class="chip-btn sm"
                :class="{ on: kindFilter === k[0] }"
                :disabled="k[0] !== 'all' && !kindCounts[k[0]]"
                @click="kindFilter = k[0]"
              >
                {{ k[1] }}<span v-if="k[0] !== 'all'" class="cnt">{{ kindCounts[k[0]] || 0 }}</span>
              </button>
            </div>
          </div>

          <p v-if="eventsLoading" class="tiny">正在读取事件…</p>
          <p v-else-if="!visibleEvents.length" class="tiny">没有符合条件的事件。</p>
          <div v-else class="timeline">
            <div v-for="(e, i) in visibleEvents" :key="i" class="ev">
              <span class="etime mono">{{ fmt(e.ts) }}</span>
              <span class="pill" :class="kindCls(e.kind)">{{ kindLabel(e.kind) }}</span>
              <span class="etext" :class="{ mono: e.kind !== 'agent_message' }">{{ summarize(e.kind, e.payload) }}</span>
            </div>
          </div>
        </section>
      </div>
    </div>
  </div>
</template>

<style scoped>
.activity-page {
  max-width: 1020px;
}

.act-split {
  grid-template-columns: 250px minmax(0, 1fr);
}

.aname {
  font-size: 13px;
  font-weight: 600;
}

.aname.big {
  font-size: 15px;
}

.sid {
  font-size: 11.5px;
  color: var(--text-2);
  user-select: text;
}

.head-panel {
  display: flex;
  flex-direction: column;
}

.verdicts {
  display: flex;
  flex-direction: column;
  gap: 5px;
  margin-top: 12px;
}

.verdict {
  display: flex;
  align-items: center;
  gap: 9px;
  padding: 7px 10px;
  border-radius: 9px;
  background: var(--bg);
  font-size: 12px;
}

.vmain {
  display: flex;
  align-items: baseline;
  gap: 8px;
  flex: 1;
  min-width: 0;
  overflow: hidden;
}

.vtool {
  font-weight: 600;
  flex: none;
}

.vtarget {
  color: var(--text-2);
  font-size: 11.5px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  user-select: text;
}

.vreason {
  flex: none;
}

.events {
  margin-top: 12px;
}

.chip-btn.sm {
  height: 24px;
  padding: 0 9px;
  font-size: 11.5px;
  border-radius: 7px;
}

.timeline {
  display: flex;
  flex-direction: column;
  gap: 2px;
  max-height: 480px;
  overflow-y: auto;
  padding-right: 4px;
}

.ev {
  display: flex;
  align-items: center;
  gap: 9px;
  padding: 5px 8px;
  border-radius: 8px;
  font-size: 12px;
  min-width: 0;
}

.ev:hover {
  background: var(--surface-2);
}

.etime {
  flex: none;
  font-size: 11px;
  color: var(--text-3);
}

.etext {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--text);
  user-select: text;
}
</style>
