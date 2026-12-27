<script setup>
import { ref, computed, onMounted, onUnmounted, inject, watch } from "vue";
import { listen } from "../lib/events.js";
import { KINDS, kindLabel, kindCls, fmtTime, fmtDay, summarize } from "../eventFormat.js";
import PageHeader from "./PageHeader.vue";
import EmptyState from "./EmptyState.vue";
import StatusChip from "./StatusChip.vue";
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
watch(selectedId, () => {
  detailTab.value = "events";
  resetBatch();
});
watch(kindFilter, () => {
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

/* 最新事件始终在最上方：从新到旧展示 */
const visibleEvents = computed(() => {
  const list = kindFilter.value === "all" ? events.value : events.value.filter((e) => e.kind === kindFilter.value);
  return [...list].reverse();
});

/* 分批渲染：先展示前 BATCH_SIZE 条，滚动到底 / 点按钮续载 */
const batchEvents = computed(() => visibleEvents.value.slice(0, shownCount.value));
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

onMounted(async () => {
  stopped = false;
  observer = new IntersectionObserver(
    (entries) => {
      if (entries.some((x) => x.isIntersecting)) loadMore();
    },
    { rootMargin: "240px 0px" }
  );
  watch(sentinelRef, (el) => {
    if (el) observer?.observe(el);
    else observer?.disconnect();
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

            <m3e-tab-panel id="act-tab-events" class="act-panel detail-panel scroll-y">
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
              <TransitionGroup v-else name="list" tag="div" class="timeline">
                <div v-for="(e, i) in batchEvents" :key="`${e.ts}-${i}`" class="ev">
                  <span class="etime">{{ fmtTime(e.ts) }}</span>
                  <StatusChip :tone="kindCls(e.kind)">{{ kindLabel(e.kind) }}</StatusChip>
                  <span class="etext" :title="summarize(e.kind, e.payload)">{{ summarize(e.kind, e.payload) }}</span>
                </div>
              </TransitionGroup>
              <div v-if="hasMore" class="ev-more">
                <m3e-button variant="outlined" size="small" @click="loadMore">
                  加载更多（剩余 {{ visibleEvents.length - shownCount }} 条）
                </m3e-button>
              </div>
              <div ref="sentinelRef" class="ev-sentinel" aria-hidden="true"></div>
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

<style scoped>
/* 全局 .quiet 为 13px，这里统一回 M3E 字阶（Body medium 14/20） */
.quiet {
  font-size: 14px;
  line-height: 20px;
}

.act-trail {
  display: inline-flex;
  align-items: center;
  gap: 8px;
}

.act-page {
  padding-bottom: 96px;
}

.act-embed {
  --empty-surface: transparent;
  position: relative;
  /* 加载中内部还没有内容，给遮罩留出高度 */
  min-height: 360px;
}

.act-side {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  min-height: 0;
}

/* 嵌入任务页固定布局：双栏撑满剩余高度，左侧会话列表与右侧详情各自内部滚动 */
.act-embed:has(> .empty) {
  display: flex;
  flex-direction: column;
}

.act-embed > .act-split {
  flex: 1 1 0;
  min-height: 0;
  grid-template-rows: minmax(0, 1fr);
  align-items: stretch;
  overflow: hidden;
}

.act-embed > .act-split > .act-side,
.act-embed > .act-split > .act-detail {
  min-height: 0;
  height: 100%;
}

.act-embed > .act-split > .act-side > .act-list {
  flex: 1 1 0;
  min-height: 0;
  max-height: none;
  overflow-y: auto;
  overscroll-behavior: contain;
}

.act-embed > .act-split > .act-detail {
  overflow: hidden;
}

.act-sector-chip {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  align-self: flex-start;
  max-width: 100%;
  padding: 4px 10px;
  border-radius: var(--r-full);
  background: var(--primary-container);
  color: var(--on-primary-container);
  font-size: 12px;
  line-height: 16px;
  font-weight: 600;
  overflow-wrap: anywhere;
}

.act-sector-chip .material-symbols-rounded {
  font-size: 14px;
}

.act-sector-empty {
  margin: 0;
  font-size: 13px;
  line-height: 18px;
  color: var(--on-surface-variant);
}

.act-detail {
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  animation: act-detail-in var(--spring-spatial) both;
}

.act-embed .act-detail {
  flex: 1 1 0;
  min-height: 0;
}

.act-card {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
}

.act-embed .act-card {
  flex: 1 1 0;
}

.act-fixed {
  flex: none;
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 18px 20px 0;
}

.act-tabs {
  flex: 1 1 0;
  min-height: 0;
}

.act-tabs > m3e-tab {
  --md-sys-density-scale: -3;
}

.act-panel {
  display: flex;
  flex-direction: column;
  align-self: stretch;
  gap: 14px;
  min-height: 0;
  padding: 16px 20px 96px;
  overscroll-behavior: contain;
}

.act-page .act-tabs {
  flex: none;
}

.act-page .act-panel {
  max-height: 560px;
  overflow-y: auto;
}

.act-embed .act-panel {
  flex: 1 1 0;
  overflow-y: auto;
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
  grid-template-columns: 260px minmax(0, 1fr);
}

/* 窄屏会话列表与详情上下堆叠：.act-split 的列定义优先级高于全局 .split，需同级覆盖 */
@media (max-width: 820px) {
  .act-split {
    grid-template-columns: minmax(0, 1fr);
  }
}

.act-list {
  --m3e-list-item-selected-container-color: var(--secondary-container);
  --m3e-list-item-selected-label-text-color: var(--on-secondary-container);
  --m3e-list-item-selected-supporting-text-color: var(--on-secondary-container);
  --m3e-list-item-selected-trailing-color: var(--on-secondary-container);
  --m3e-list-item-container-shape: var(--r-md);
  --m3e-list-item-selected-container-shape: var(--r-lg);
  max-height: 620px;
  overflow-y: auto;
  padding-right: 2px;
}

.panel {
  display: block;
  padding: 18px 20px;
}

.aname {
  font-size: 14px;
  line-height: 20px;
  font-weight: 600;
}

.aname.big {
  font-size: 16px;
  line-height: 24px;
}

.sid {
  margin-top: 6px;
  overflow-wrap: anywhere;
  user-select: text;
}

.verdicts {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.verdict {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
  padding: 8px 12px;
  border-radius: var(--r-md);
  background: var(--well);
  font-size: 12px;
  line-height: 16px;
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
  flex: 0 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.kind-filter {
  margin-bottom: 0;
}

.timeline {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding-right: 4px;
}

.ev-more {
  display: flex;
  justify-content: center;
  padding: 8px 0 4px;
}

.ev-sentinel {
  height: 1px;
  width: 100%;
}

.ev-skeleton {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.ev-sk-row {
  height: 28px;
  border-radius: var(--r-sm);
}

.ev {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 6px 10px;
  border-radius: var(--r-sm);
  font-size: 12px;
  line-height: 16px;
  min-width: 0;
  transition: background var(--spring-effects);
}

.ev:hover {
  background: var(--surface-container-high);
}

.etime {
  flex: none;
  font-size: 11px;
  line-height: 16px;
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

.spin {
  animation: act-spin 0.9s linear infinite;
}

@keyframes act-spin {
  to {
    transform: rotate(360deg);
  }
}

@media (max-width: 820px) {
  .act-embed > .act-split {
    flex: none;
    grid-template-rows: none;
    overflow: visible;
  }

  .act-embed > .act-split > .act-side,
  .act-embed > .act-split > .act-detail {
    height: auto;
    overflow: visible;
  }

  .act-embed > .act-split > .act-side > .act-list {
    flex: none;
    max-height: 620px;
  }

  .act-embed .act-card {
    flex: none;
  }

  .act-embed .act-tabs {
    flex: none;
    min-height: auto;
  }

  .act-embed .act-panel {
    flex: none;
    overflow: visible;
  }
}

@media (prefers-reduced-motion: reduce) {
  .spin {
    animation: none;
  }
}
</style>
