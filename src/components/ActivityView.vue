<script setup>
import { ref, computed, onMounted, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";

defineProps({ embedded: { type: Boolean, default: false } });
const go = inject("go", () => {});

const sessions = ref([]);
const selectedId = ref(null);
const events = ref([]);
const loading = ref(false);
const eventsLoading = ref(false);
const error = ref("");
const kindFilter = ref("all");

const NAMES = { opencode: "OpenCode", workbuddy: "WorkBuddy Code", dsh: "DSH", doubao: "豆包" };

const sel = computed(() => sessions.value.find((s) => s.session_id === selectedId.value) || null);

const visibleEvents = computed(() =>
  kindFilter.value === "all" ? events.value : events.value.filter((e) => e.kind === kindFilter.value)
);

const kindCounts = computed(() => {
  const m = {};
  for (const e of events.value) m[e.kind] = (m[e.kind] || 0) + 1;
  return m;
});

const KINDS = [
  ["all", "全部"],
  ["tool_call", "工具"],
  ["tool_call_update", "更新"],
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
    return `可用命令 ${d.availableCommands?.length ?? 0} 个`;
  }
  if (d.sessionUpdate === "current_mode_update") return `模式 → ${d.currentModeId ?? ""}`;
  if (d.sessionUpdate === "config_option_update") return `配置项 ${d.configOptions?.length ?? 0} 项`;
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
  <div :class="embedded ? 'act-embed' : 'page act-page'">
    <header v-if="!embedded" class="page-head">
      <h1>活动</h1>
      <button class="btn btn-tonal" :disabled="loading" @click="load">
        <span class="msr" aria-hidden="true">refresh</span>
        {{ loading ? "加载中" : "刷新" }}
      </button>
    </header>

    <p v-if="error" class="err">{{ error }}</p>

    <div v-if="!sessions.length && !loading" class="empty-card">
      <p class="empty-title">还没有执行记录</p>
      <p class="empty-sub">派发任务后在这里回放事件与权限裁决</p>
      <div class="empty-actions">
        <button class="btn btn-primary" @click="go('tasks')">
          <span class="msr" aria-hidden="true">checklist</span>去任务
        </button>
      </div>
    </div>

    <div v-else class="split act-split">
      <!-- 会话 -->
      <div class="list act-list">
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
            <span class="mono tiny">{{ s.session_id.slice(0, 8) }}…</span>
            <span class="grow"></span>
            <span class="tiny">{{ fmtDay(s.last_at) }}</span>
          </div>
        </button>
      </div>

      <!-- 详情 -->
      <div v-if="sel" class="act-detail">
        <section class="panel">
          <div class="row">
            <span class="aname big">{{ NAMES[sel.agent] || sel.agent }}</span>
            <span class="grow"></span>
            <span class="pill neutral">{{ sel.event_count }} 事件</span>
            <span class="pill" :class="sel.verdict_count ? 'accent' : 'neutral'">{{ sel.verdict_count }} 裁决</span>
          </div>
          <div class="tiny" style="margin-top: 6px; user-select: text">
            {{ sel.session_id }}
          </div>
          <div class="tiny" style="margin-top: 2px">
            {{ fmt(sel.started_at) }} → {{ fmt(sel.last_at) }} · {{ fmtDay(sel.started_at) }}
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
          <p v-else class="quiet" style="margin-top: 10px">无权限裁决</p>
        </section>

        <section class="panel events">
          <div class="chips" style="margin-bottom: 10px">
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

          <p v-if="eventsLoading" class="quiet">读取事件…</p>
          <p v-else-if="!visibleEvents.length" class="quiet">无事件</p>
          <div v-else class="timeline">
            <div v-for="(e, i) in visibleEvents" :key="i" class="ev">
              <span class="etime mono">{{ fmt(e.ts) }}</span>
              <span class="pill" :class="kindCls(e.kind)">{{ kindLabel(e.kind) }}</span>
              <span class="etext">{{ summarize(e.kind, e.payload) }}</span>
            </div>
          </div>
        </section>
      </div>
    </div>
  </div>
</template>

<style scoped>
.act-page {
  max-width: 1020px;
}

.act-split {
  grid-template-columns: 240px minmax(0, 1fr);
}

.act-list {
  max-height: 620px;
  overflow-y: auto;
  padding-right: 2px;
}

.aname {
  font-size: 13.5px;
  font-weight: 600;
}

.aname.big {
  font-size: 16px;
  line-height: 24px;
}

.verdicts {
  display: flex;
  flex-direction: column;
  gap: 4px;
  margin-top: 12px;
}

.verdict {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 12px;
  border-radius: var(--r-md);
  background: var(--surface-container-lowest);
  font-size: 12.5px;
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
  color: var(--on-surface-variant);
  font-size: 12px;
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

.timeline {
  display: flex;
  flex-direction: column;
  gap: 2px;
  max-height: 460px;
  overflow-y: auto;
  padding-right: 4px;
}

.ev {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 6px 10px;
  border-radius: var(--r-sm);
  font-size: 12.5px;
  min-width: 0;
  transition: background var(--dur-effects) var(--ease-effects);
}

.ev:hover {
  background: var(--surface-container-high);
}

.etime {
  flex: none;
  font-size: 11.5px;
  color: var(--on-surface-variant);
}

.etext {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  user-select: text;
}
</style>
