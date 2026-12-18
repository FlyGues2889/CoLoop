<script setup>
import { ref, computed, onMounted, onUnmounted, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { KINDS, kindLabel, kindCls, fmtTime, fmtDay, summarize } from "../eventFormat.js";

defineProps({ embedded: { type: Boolean, default: false } });
const go = inject("go", () => {});

const sessions = ref([]);
const selectedId = ref(null);
const events = ref([]);
const loading = ref(false);
const eventsLoading = ref(false);
const error = ref("");
const kindFilter = ref("all");
const autoFollow = ref(true);
let unlisten = null;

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

async function pick(id, manual = true) {
  if (manual) autoFollow.value = false;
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
      const has = sessions.value.some((s) => s.session_id === selectedId.value);
      const keep = autoFollow.value || !has ? sessions.value[0].session_id : selectedId.value;
      await pick(keep, false);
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

/* 派发过程中事件实时到达：自动跟随新会话并增量追加 */
function onLive(ev) {
  if (!ev || !ev.sessionId) return;
  if (!sessions.value.some((s) => s.session_id === ev.sessionId)) {
    load();
    return;
  }
  if (ev.sessionId !== selectedId.value) {
    if (!autoFollow.value) return;
    pick(ev.sessionId, false);
  }
  events.value = [...events.value, { ts: ev.ts, kind: ev.kind, payload: ev.payload }];
  sessions.value = sessions.value.map((s) =>
    s.session_id === ev.sessionId
      ? { ...s, event_count: (s.event_count || 0) + 1, last_at: ev.ts }
      : s
  );
}

onMounted(async () => {
  await load();
  unlisten = await listen("task-event", (e) => onLive(e.payload));
});

onUnmounted(() => {
  if (unlisten) unlisten();
});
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
            {{ fmtTime(sel.started_at) }} → {{ fmtTime(sel.last_at) }} · {{ fmtDay(sel.started_at) }}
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
              <span class="etime mono">{{ fmtTime(e.ts) }}</span>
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
