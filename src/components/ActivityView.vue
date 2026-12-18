<script setup>
import { ref, computed, onMounted, onUnmounted, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { KINDS, kindLabel, kindCls, fmtTime, fmtDay, summarize } from "../eventFormat.js";
import M3PageHeader from "./m3/M3PageHeader.vue";
import M3Button from "./m3/M3Button.vue";
import M3Card from "./m3/M3Card.vue";
import M3EmptyState from "./m3/M3EmptyState.vue";
import M3Pill from "./m3/M3Pill.vue";
import M3Chip from "./m3/M3Chip.vue";
import M3ListItem from "./m3/M3ListItem.vue";
import M3LoadingOverlay from "./m3/M3LoadingOverlay.vue";
import { showError } from "../composables/useSnackbar.js";

defineProps({ embedded: { type: Boolean, default: false } });
const go = inject("go", () => {});

const sessions = ref([]);
const selectedId = ref(null);
const events = ref([]);
const loading = ref(false);
const eventsLoading = ref(false);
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
    showError(e);
  } finally {
    eventsLoading.value = false;
  }
}

async function load() {
  loading.value = true;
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
    showError(e);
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
    <M3LoadingOverlay :show="loading || eventsLoading" :label="eventsLoading ? '正在加载事件…' : '正在加载活动…'" />
    <M3PageHeader v-if="!embedded" title="活动">
      <template #actions>
        <M3Button variant="tonal" icon="refresh" :loading="loading" @click="load">
          {{ loading ? "加载中" : "刷新" }}
        </M3Button>
      </template>
    </M3PageHeader>

    <M3EmptyState v-if="!sessions.length && !loading" icon="history" title="还没有执行记录" sub="任务派发并开始执行后，这里会出现会话与事件记录" fill>
      <M3Button variant="filled" icon="checklist" @click="go('tasks')">去任务</M3Button>
    </M3EmptyState>

    <div v-else class="split act-split">
      <!-- 会话 -->
      <TransitionGroup name="list" tag="div" class="list act-list">
        <M3ListItem
          v-for="s in sessions"
          :key="s.session_id"
          :selected="selectedId === s.session_id"
          @click="pick(s.session_id)"
        >
          <template #title>
            <span class="aname">{{ NAMES[s.agent] || s.agent }}</span>
          </template>
          <template #trailing>
            <M3Pill :tone="s.verdict_count ? 'accent' : 'neutral'">{{ s.verdict_count }} 裁决</M3Pill>
          </template>
          <template #meta>
            <span class="mono">{{ s.session_id.slice(0, 8) }}…</span>
            <span class="grow"></span>
            <span>{{ fmtDay(s.last_at) }}</span>
          </template>
        </M3ListItem>
      </TransitionGroup>

      <!-- 详情 -->
      <div v-if="sel" :key="sel.session_id" class="act-detail">
        <M3Card as="section" pad="18px 20px">
          <div class="row">
            <span class="aname big">{{ NAMES[sel.agent] || sel.agent }}</span>
            <span class="grow"></span>
            <M3Pill tone="neutral">{{ sel.event_count }} 事件</M3Pill>
            <M3Pill :tone="sel.verdict_count ? 'accent' : 'neutral'">{{ sel.verdict_count }} 裁决</M3Pill>
          </div>
          <div class="tiny" style="margin-top: 6px; user-select: text">
            {{ sel.session_id }}
          </div>
          <div class="tiny" style="margin-top: 2px">
            {{ fmtTime(sel.started_at) }} → {{ fmtTime(sel.last_at) }} · {{ fmtDay(sel.started_at) }}
          </div>

          <div v-if="sel.verdicts.length" class="verdicts">
            <div v-for="(v, i) in sel.verdicts" :key="i" class="verdict">
              <M3Pill :tone="v.decision === 'allow' ? 'ok' : 'bad'">
                {{ v.decision === "allow" ? "允许" : "拒绝" }}
              </M3Pill>
              <span class="vmain">
                <span class="vtool">{{ v.tool || v.kind }}</span>
                <span class="mono vtarget">{{ v.target }}</span>
              </span>
              <span class="tiny vreason">{{ v.reason }}</span>
            </div>
          </div>
          <p v-else class="quiet" style="margin-top: 10px">无权限裁决</p>
        </M3Card>

        <M3Card as="section" class="events" pad="18px 20px">
          <div class="chips" style="margin-bottom: 10px">
            <M3Chip
              v-for="k in KINDS"
              :key="k[0]"
              :selected="kindFilter === k[0]"
              :icon="k[2]"
              :disabled="k[0] !== 'all' && !kindCounts[k[0]]"
              :count="k[0] !== 'all' ? kindCounts[k[0]] || 0 : null"
              @click="kindFilter = k[0]"
            >
              {{ k[1] }}
            </M3Chip>
          </div>

          <p v-if="eventsLoading" class="quiet">读取事件…</p>
          <p v-else-if="!visibleEvents.length" class="quiet">无事件</p>
          <TransitionGroup v-else name="list" tag="div" class="timeline">
            <div v-for="(e, i) in visibleEvents" :key="`${e.ts}-${i}`" class="ev">
              <span class="etime mono">{{ fmtTime(e.ts) }}</span>
              <M3Pill :tone="kindCls(e.kind)">{{ kindLabel(e.kind) }}</M3Pill>
              <span class="etext">{{ summarize(e.kind, e.payload) }}</span>
            </div>
          </TransitionGroup>
        </M3Card>
      </div>
    </div>
  </div>
</template>

<style scoped>
.act-page {
  max-width: 1020px;
}

.act-embed {
  position: relative;
}

.act-detail {
  min-width: 0;
  animation: act-detail-in 260ms var(--ease-spatial) both;
}

@keyframes act-detail-in {
  from {
    opacity: 0;
    transform: translateX(8px);
  }
  to {
    opacity: 1;
    transform: none;
  }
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
