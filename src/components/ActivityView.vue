<script setup>
import { ref, computed, onMounted, onUnmounted, inject, watch } from "vue";
import { listen } from "../lib/events.js";
import { KINDS, kindLabel, kindCls, fmtTime, fmtDay, summarize } from "../eventFormat.js";
import { useVirtualList } from "../composables/useVirtualList.js";
import PageHeader from "./PageHeader.vue";
import EmptyState from "./EmptyState.vue";
import StatusChip from "./StatusChip.vue";
import SettlementChip from "./tasks/SettlementChip.vue";
import PageSkeleton from "./PageSkeleton.vue";
import PageFab from "./PageFab.vue";
import { showError } from "../composables/useSnackbar.js";
import { entryOf } from "../composables/useProjectScan.js";
import {
  CACHE_TTL,
  cacheKey,
  peekCached,
  writeCached,
  fetchAuditSessions,
  fetchAuditEvents,
} from "../composables/useInvokeCache.js";
import { taskSectorIds, fileInSector } from "../sectorInsights.js";

const props = defineProps({
  embedded: { type: Boolean, default: false },
  focusSession: { type: String, default: "" },
  sectorId: { type: String, default: "" },
});
const go = inject("go", () => {});
const proj = inject("project", null);

const sessions = ref([]);
const selectedId = ref(null);
const events = ref([]);
const loading = ref(false);
const eventsLoading = ref(false);
const kindFilter = ref("all");
const autoFollow = ref(true);
const detailTab = ref("events");
let unlisten = null;

/* 事件列表上限：超出从最旧丢弃；实时事件先入缓冲，定时批量 flush 一次写回，避免每条事件整页重算重渲染 */
const EVENTS_MAX = 1200;
/* 缓冲 flush 间隔（毫秒） */
const FLUSH_MS = 100;
/* 分批渲染：首屏 / 每批条数，滚动到底自动续载 */
const BATCH_SIZE = 80;

/* 待 flush 的实时事件（仅当前选中会话）；切会话 / 清空 / 卸载时整体丢弃，避免串会话 */
let buffered = [];
let flushTimer = null;
let observer = null;
let stopped = false;
/* 已渲染条数（分批渲染） */
const shownCount = ref(BATCH_SIZE);
const sentinelRef = ref(null);

const DETAIL_TABS = [
  { value: "events", label: "事件" },
  { value: "verdicts", label: "裁决" },
];

const NAMES = { opencode: "OpenCode", workbuddy: "WorkBuddy Code", dsh: "DSH", doubao: "豆包" };

const sel = computed(() => sessions.value.find((s) => s.session_id === selectedId.value) || null);
/* 会话 → 任务：审计记录不带 settlement，按 session_id 回填缓存任务 */
const taskBySession = computed(() => new Map((entryOf(proj?.root)?.tasks || []).filter((t) => t.session_id).map((t) => [t.session_id, t])));
const selTask = computed(() => (sel.value ? taskBySession.value.get(sel.value.session_id) : null));
watch([selectedId, kindFilter], () => {
  detailTab.value = "events";
  resetBatch();
});

/* 按板块过滤：会话 → 任务 → 显式板块 / 改动文件 / 任务分支命中的板块 */
const sectorName = computed(() => {
  if (!props.sectorId) return "";
  const sec = entryOf(proj?.root)?.info?.sectors?.find((s) => s.id === props.sectorId);
  return sec ? sec.name : props.sectorId;
});
const filteredSessions = computed(() => {
  if (!props.sectorId) return sessions.value;
  const snap = entryOf(proj?.root);
  const sec = snap?.info?.sectors?.find((s) => s.id === props.sectorId);
  if (!sec) return sessions.value;
  const ids = new Set();
  for (const t of snap?.tasks || []) {
    if (!t.session_id) continue;
    const hit =
      taskSectorIds(t).includes(sec.id) ||
      (t.changed_files || []).some((f) => fileInSector(f, sec)) ||
      (t.branch && (sec.tasks || []).some((x) => x.branch === t.branch));
    if (hit) ids.add(t.session_id);
  }
  return sessions.value.filter((s) => ids.has(s.session_id));
});

watch(filteredSessions, (list) => {
  if (!props.sectorId) return;
  if (!list.length) {
    discardBuffer();
    selectedId.value = "";
    events.value = [];
    return;
  }
  if (!list.some((s) => s.session_id === selectedId.value)) {
    pick(list[0].session_id, true);
  }
});

/* 最新事件始终在最上方：从新到旧展示；附带稳定 id 供虚拟列表行定位 */
const visibleEvents = computed(() => {
  const list = kindFilter.value === "all" ? events.value : events.value.filter((e) => e.kind === kindFilter.value);
  return [...list].reverse().map((e, i) => ({ id: `${e.ts}-${i}`, ...e }));
});

/* 分批渲染：先展示前 BATCH_SIZE 条，滚动到底 / 点按钮续载 */
const batchEvents = computed(() => visibleEvents.value.slice(0, shownCount.value));

/* 虚拟列表：源为分批后的 batchEvents，按实测行高裁剪渲染窗口；加载更多 / 哨兵续载仍走批次 */
const {
  containerEl: eventPanelEl,
  visibleItems: visibleRows,
  topPad: evTopPad,
  bottomPad: evBottomPad,
  onScroll: onEventScroll,
  bindRow: bindEventRow,
} = useVirtualList({ source: batchEvents, estimate: 28, overscan: 12 });
const hasMore = computed(() => visibleEvents.value.length > shownCount.value);

function loadMore() {
  shownCount.value = Math.min(visibleEvents.value.length, shownCount.value + BATCH_SIZE);
}

function resetBatch() {
  shownCount.value = BATCH_SIZE;
}

const kindCounts = computed(() => {
  const m = {};
  for (const e of events.value) m[e.kind] = (m[e.kind] || 0) + 1;
  return m;
});

/* 丢弃待 flush 的实时事件与定时器；切会话 / 清空 / 卸载时调用，避免旧会话事件串进新会话 */
function discardBuffer() {
  buffered = [];
  if (flushTimer) {
    clearTimeout(flushTimer);
    flushTimer = null;
  }
}

function flushEvents() {
  flushTimer = null;
  if (stopped || !buffered.length) return;
  const add = buffered.splice(0, buffered.length);
  const next = [...events.value, ...add];
  if (next.length > EVENTS_MAX) next.splice(0, next.length - EVENTS_MAX);
  events.value = next;
  writeCached(cacheKey.auditEvents(selectedId.value, 600), next);
}

function scheduleFlush() {
  if (stopped) return;
  if (flushTimer) return;
  flushTimer = setTimeout(flushEvents, FLUSH_MS);
}

async function pick(id, manual = true, { force = false } = {}) {
  if (manual) autoFollow.value = false;
  discardBuffer();
  selectedId.value = id;
  kindFilter.value = "all";
  resetBatch();
  if (!id) {
    events.value = [];
    eventsLoading.value = false;
    return;
  }
  const hit = !force ? peekCached(cacheKey.auditEvents(id, 600), CACHE_TTL.auditEvents) : undefined;
  if (hit !== undefined) {
    events.value = hit.slice();
    eventsLoading.value = false;
    return;
  }
  events.value = [];
  eventsLoading.value = true;
  try {
    events.value = await fetchAuditEvents(id, 600, { force: true });
  } catch (e) {
    showError(e);
  } finally {
    eventsLoading.value = false;
  }
}

async function load({ force = false } = {}) {
  const forced = force === true;
  loading.value = true;
  try {
    const hit = !forced ? peekCached(cacheKey.auditSessions(40), CACHE_TTL.auditSessions) : undefined;
    sessions.value = hit !== undefined ? hit : await fetchAuditSessions(40, { force: forced });
    if (sessions.value.length) {
      const focus = props.focusSession;
      if (focus && sessions.value.some((s) => s.session_id === focus)) {
        await pick(focus, true, { force: forced });
      } else {
        const has = sessions.value.some((s) => s.session_id === selectedId.value);
        const keep = autoFollow.value || !has ? sessions.value[0].session_id : selectedId.value;
        await pick(keep, false, { force: forced });
      }
    } else {
      discardBuffer();
      selectedId.value = null;
      events.value = [];
    }
  } catch (e) {
    showError(e);
  } finally {
    loading.value = false;
  }
}

/* 派发过程中事件实时到达：自动跟随新会话并增量追加（先入缓冲，批量 flush 写回） */
function onLive(ev) {
  if (!ev || !ev.sessionId) return;
  if (!sessions.value.some((s) => s.session_id === ev.sessionId)) {
    load({ force: true });
    return;
  }
  if (ev.sessionId !== selectedId.value) {
    if (!autoFollow.value) return;
    pick(ev.sessionId, false);
  }
  buffered.push({ ts: ev.ts, kind: ev.kind, payload: ev.payload });
  scheduleFlush();
  sessions.value = sessions.value.map((s) =>
    s.session_id === ev.sessionId
      ? { ...s, event_count: (s.event_count || 0) + 1, last_at: ev.ts }
      : s
  );
  writeCached(cacheKey.auditSessions(40), sessions.value);
}

/* 哨兵进入面板可视区自动续载一批；面板随会话切换重建，每次挂载都以当前面板为根重建观察者 */
function observeSentinel() {
  if (!sentinelRef.value) return;
  if (observer) {
    observer.disconnect();
    observer = null;
  }
  observer = new IntersectionObserver(
    (entries) => {
      if (entries.some((x) => x.isIntersecting)) loadMore();
    },
    { root: eventPanelEl.value, rootMargin: "240px 0px" }
  );
  observer.observe(sentinelRef.value);
}

onMounted(async () => {
  stopped = false;
  watch(sentinelRef, (el) => {
    if (el) observeSentinel();
    else {
      observer?.disconnect();
      observer = null;
    }
  });
  await load();
  if (stopped) return;
  try {
    unlisten = await listen("task-event", (e) => onLive(e.payload));
    if (stopped) {
      try { unlisten(); } catch (_) {}
      unlisten = null;
    }
  } catch (_) {}
});

onUnmounted(() => {
  stopped = true;
  discardBuffer();
  if (unlisten) {
    try { unlisten(); } catch (_) {}
    unlisten = null;
  }
  if (observer) {
    observer.disconnect();
    observer = null;
  }
});
</script>

<template>
  <component :is="embedded ? 'div' : 'm3e-content-pane'" :class="embedded ? 'act-embed' : 'page act-page'">
    <PageHeader v-if="!embedded" title="活动" />

    <PageFab v-if="!embedded">
      <m3e-fab
        variant="secondary-container"
        size="small"
        :disabled="loading"
        :aria-label="loading ? '加载中' : '刷新活动'"
        :title="loading ? '加载中' : '刷新活动'"
        @click="load({ force: true })"
      >
        <span
          class="material-symbols-rounded"
          :class="{ spin: loading }"
          aria-hidden="true"
        >{{ loading ? "progress_activity" : "refresh" }}</span>
      </m3e-fab>
    </PageFab>

    <PageSkeleton v-if="loading && !sessions.length" variant="activity" />

    <EmptyState
      v-else-if="!sessions.length"
      icon="history"
      title="暂无执行记录"
      fill
    >
      <m3e-button variant="filled" @click="go('tasks')">
        打开任务
      </m3e-button>
    </EmptyState>

    <div v-else class="split act-split">
      <!-- 会话 -->
      <div class="act-side">
        <div v-if="sectorId" class="act-sector-chip">
          板块：{{ sectorName }} · {{ filteredSessions.length }} 个会话
        </div>
        <p v-if="sectorId && !filteredSessions.length" class="act-sector-empty">此板块暂无执行记录</p>
      <m3e-selection-list
        class="act-list"
        hide-selection-indicator
        aria-label="执行会话"
        @change="pick($event.target.value)"
      >
        <m3e-list-option
          v-for="s in filteredSessions"
          :key="s.session_id"
          :value="s.session_id"
          :selected="selectedId === s.session_id"
          class="nav-item"
        >
          <span class="aname">{{ NAMES[s.agent] || s.agent }}</span>
          <span slot="supporting-text" class="mono">{{ s.session_id.slice(0, 8) }}…</span>
          <span slot="trailing" class="act-trail">
            <StatusChip :tone="s.verdict_count ? 'accent' : 'neutral'">
              {{ s.verdict_count }} 裁决
            </StatusChip>
          </span>
        </m3e-list-option>
      </m3e-selection-list>
      </div>

      <!-- 详情 -->
      <div v-if="sel" :key="sel.session_id" class="act-detail">
        <m3e-card class="act-card detail">
          <div class="act-fixed detail-fixed">
            <div class="row act-head">
              <span class="aname big">{{ NAMES[sel.agent] || sel.agent }}</span>
              <span class="grow"></span>
              <StatusChip tone="neutral">{{ sel.event_count }} 事件</StatusChip>
              <StatusChip :tone="sel.verdict_count ? 'accent' : 'neutral'">
                {{ sel.verdict_count }} 裁决
              </StatusChip>
              <SettlementChip v-if="selTask" :task="selTask" />
            </div>
            <div class="tiny sid">{{ sel.session_id }}</div>
            <div class="tiny">
              {{ fmtTime(sel.started_at) }} → {{ fmtTime(sel.last_at) }} · {{ fmtDay(sel.started_at) }}
            </div>
          </div>

          <m3e-tabs class="act-tabs detail-tabs" variant="primary" aria-label="活动详情分区">
            <m3e-tab
              v-for="t in DETAIL_TABS"
              :key="t.value"
              :for="`act-tab-${t.value}`"
              :selected="detailTab === t.value"
              @click="detailTab = t.value"
            >
              {{ t.label }}
            </m3e-tab>

            <m3e-tab-panel id="act-tab-events" class="act-panel detail-panel scroll-y"
              :ref="eventPanelEl" @scroll="onEventScroll">
              <m3e-filter-chip-set
                class="kind-filter"
                aria-label="按事件类型筛选"
                @change="kindFilter = $event.target.value"
              >
                <m3e-filter-chip
                  v-for="k in KINDS"
                  :key="k[0]"
                  :value="k[0]"
                  :selected="kindFilter === k[0]"
                  :disabled="k[0] !== 'all' && !kindCounts[k[0]]"
                >
                  {{ k[1] }}<template v-if="k[0] !== 'all'"> · {{ kindCounts[k[0]] || 0 }}</template>
                </m3e-filter-chip>
              </m3e-filter-chip-set>

              <m3e-skeleton v-if="eventsLoading" class="ev-skeleton" animation="wave">
                <div v-for="n in 6" :key="`ev-sk-${n}`" class="ev-sk-row"></div>
              </m3e-skeleton>
              <p v-else-if="!visibleEvents.length" class="quiet">暂无事件</p>
              <template v-else>
                <div v-if="evTopPad > 0" class="virt-spacer" :style="{ height: evTopPad + 'px' }" aria-hidden="true"></div>
                <div class="timeline task-list">
                  <div v-for="e in visibleRows" :key="e.id" class="ev" :ref="(el) => bindEventRow(el, e.id)">
                    <span class="etime">{{ fmtTime(e.ts) }}</span>
                    <StatusChip :tone="kindCls(e.kind)">{{ kindLabel(e.kind) }}</StatusChip>
                    <span class="etext" :title="summarize(e.kind, e.payload)">{{ summarize(e.kind, e.payload) }}</span>
                  </div>
                </div>
                <div v-if="evBottomPad > 0" class="virt-spacer" :style="{ height: evBottomPad + 'px' }" aria-hidden="true"></div>
                <div v-if="hasMore" class="ev-more">
                  <m3e-button variant="outlined" size="small" @click="loadMore">
                    加载更多（剩余 {{ visibleEvents.length - shownCount }} 条）
                  </m3e-button>
                </div>
                <div ref="sentinelRef" class="ev-sentinel" aria-hidden="true"></div>
              </template>
            </m3e-tab-panel>

            <m3e-tab-panel id="act-tab-verdicts" class="act-panel detail-panel scroll-y">
              <div v-if="sel.verdicts.length" class="verdicts">
                <div v-for="(v, i) in sel.verdicts" :key="i" class="verdict">
                  <StatusChip :tone="v.decision === 'allow' ? 'ok' : 'bad'">
                    {{ v.decision === "allow" ? "允许" : "拒绝" }}
                  </StatusChip>
                  <span class="vmain">
                    <span class="vtool">{{ v.tool || v.kind }}</span>
                    <span class="mono vtarget">{{ v.target }}</span>
                  </span>
                  <span class="tiny vreason" :title="v.reason">{{ v.reason }}</span>
                </div>
              </div>
              <p v-else class="quiet">暂无权限裁决</p>
            </m3e-tab-panel>
          </m3e-tabs>
        </m3e-card>
      </div>
    </div>
  </component>
</template>
<style scoped src="./ActivityView.css"></style>
