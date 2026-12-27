<script setup>
import { ref, computed, watch, nextTick, onUnmounted } from "vue";
import DiffViewer from "./DiffViewer.vue";
import { buildGraph, shortHash, laneClass, GRAPH_ROW_H } from "../gitGraph.js";
import { useNow, ago, fullTime } from "../composables/useClock.js";

useNow();

const props = defineProps({
  commits: { type: Array, default: () => [] },
  loading: { type: Boolean, default: false },
  error: { type: String, default: "" },
  selectedHash: { type: String, default: "" },
  detail: { type: Object, default: null },
  currentBranch: { type: String, default: "" },
  mainBranch: { type: String, default: "" },
  scope: { type: String, default: "branch" },
  scopes: { type: Array, default: () => [] },
  canWrite: { type: Boolean, default: false },
  fallbackNote: { type: String, default: "" },
});

const emit = defineEmits(["select", "pick-file", "scope-change", "refresh", "copy", "action"]);

/* 提交图分批渲染：首屏只画前一批；buildGraph 对缺失父节点安全（未列出的父提交直接忽略），
   选中提交始终保留在窗口内；commits 集合切换（切分支 / 切范围 / 刷新）后重置窗口 */
const COMMIT_BATCH = 30;
const limit = ref(COMMIT_BATCH);

const shownCommits = computed(() => {
  const list = props.commits;
  let cap = limit.value;
  if (props.selectedHash) {
    const idx = list.findIndex((c) => c.hash === props.selectedHash);
    if (idx >= cap) cap = Math.min(list.length, idx + COMMIT_BATCH);
  }
  return list.slice(0, cap);
});
const remainingCommits = computed(() => Math.max(0, props.commits.length - limit.value));
const hasMoreCommits = computed(() => remainingCommits.value > 0);

function loadMoreCommits() {
  limit.value = Math.min(props.commits.length, limit.value + COMMIT_BATCH);
}

watch(
  () => props.commits,
  () => { limit.value = COMMIT_BATCH; }
);

const graph = computed(() => buildGraph(shownCommits.value));
const knownHashes = computed(() => new Set(props.commits.map((c) => c.hash)));

/* 底部哨兵进入可视区自动加载下一批，兜底按钮防止容器不触发交叉观察 */
const paneEl = ref(null);
const sentinelEl = ref(null);
let observer = null;

function disconnectObserver() {
  if (observer) { observer.disconnect(); observer = null; }
}
function observeSentinel() {
  if (observer || !sentinelEl.value) return;
  observer = new IntersectionObserver(
    (entries) => {
      if (entries.some((e) => e.isIntersecting)) loadMoreCommits();
    },
    { root: paneEl.value, rootMargin: "160px" }
  );
  observer.observe(sentinelEl.value);
}

watch(hasMoreCommits, (more) => {
  if (!more) { disconnectObserver(); return; }
  void nextTick(observeSentinel);
}, { immediate: true });

onUnmounted(disconnectObserver);

const detail = computed(() => props.detail || null);
const detailLoading = computed(() => !!detail.value?.loading);

function isKnown(hash) {
  return knownHashes.value.has(hash);
}

function refClass(name) {
  const n = String(name || "");
  return {
    head: n === props.currentBranch,
    main: n === props.mainBranch && n !== props.currentBranch,
  };
}

function statusKey(status) {
  const s = String(status || "").toUpperCase();
  if (s.startsWith("A") || s === "?") return "add";
  if (s.startsWith("D")) return "del";
  if (s.startsWith("R") || s.startsWith("C")) return "ren";
  if (s.startsWith("U")) return "untracked";
  return "mod";
}

function statusLetter(status) {
  const s = String(status || "").toUpperCase();
  if (!s) return "·";
  if (s === "??" || s === "?") return "U";
  return s.slice(0, 1);
}

function shortRefName(hash) {
  return shortHash(hash);
}

function onScopeChange(e) {
  const v = e.target?.dataset?.scope;
  if (!v || v === props.scope) return;
  const first = props.scopes[0]?.id || "branch";
  emit("scope-change", v || first);
}

function pickFile(f) {
  emit("pick-file", f.path);
}

function emptyDiffText() {
  if (!detail.value) return "没有可显示的差异";
  if (!detail.value.extended) return "基础模式不显示文件 diff";
  if (!detail.value.file) return "选择一个文件查看 diff";
  return "该文件没有可显示的差异";
}
</script>

<template>
  <div class="cg-wrap">
    <div class="cg-toolbar">
      <m3e-button-group
        v-if="scopes.length > 1"
        class="cg-scope"
        variant="connected"
        aria-label="提交图范围"
        @change="onScopeChange"
      >
        <m3e-button
          v-for="s in scopes"
          :key="s.id"
          :variant="scope === s.id ? 'tonal' : 'text'"
          toggle
          :data-scope="s.id"
          :selected="scope === s.id"
        >
          {{ s.label }}
        </m3e-button>
      </m3e-button-group>
      <span v-else class="tiny cg-scope-label">{{ scopes[0]?.label || "提交历史" }}</span>
      <span class="grow"></span>
      <span v-if="commits.length" class="tiny cg-count">{{ commits.length }} 个提交</span>
      <m3e-icon-button
        variant="text"
        size="small"
        aria-label="刷新提交图"
        title="刷新提交图"
        :disabled="loading"
        @click="$emit('refresh')"
      >
        <span class="material-symbols-rounded" :class="{ spin: loading }" aria-hidden="true">refresh</span>
      </m3e-icon-button>
    </div>

    <div class="cg-body">
      <div class="cg-list-pane" ref="paneEl">
        <div v-if="loading && !commits.length" class="cg-center">
          <span class="material-symbols-rounded spin cg-big-spin" aria-hidden="true">progress_activity</span>
          <span class="tiny">读取提交图…</span>
        </div>
        <div v-else-if="error" class="cg-center">
          <span class="material-symbols-rounded cg-err-ic" aria-hidden="true">error</span>
          <span class="tiny">{{ error }}</span>
        </div>
        <div v-else-if="!commits.length" class="cg-center">
          <span class="material-symbols-rounded cg-empty-ic" aria-hidden="true">account_tree</span>
          <span class="tiny">暂无提交记录</span>
        </div>
        <div
          v-else
          class="cg-list"
          :style="{ minHeight: graph.height + 'px', '--cg-row-h': GRAPH_ROW_H + 'px' }"
        >
          <svg class="cg-svg" :width="graph.width" :height="graph.height" aria-hidden="true">
            <path
              v-for="(e, i) in graph.edges"
              :key="'e' + i"
              :d="e.d"
              :class="['cg-edge', laneClass(e.lane)]"
            />
            <circle
              v-for="n in graph.nodes"
              :key="'n' + n.hash"
              :cx="n.x"
              :cy="n.y"
              :r="n.merge ? 5 : 4"
              :class="['cg-node', laneClass(n.lane), { merge: n.merge }]"
            />
          </svg>
          <div
            v-for="c in shownCommits"
            :key="c.hash"
            class="cg-row nav-item"
            :class="{ selected: c.hash === selectedHash }"
            :style="{ paddingLeft: graph.width + 8 + 'px', height: GRAPH_ROW_H + 'px' }"
            role="button"
            tabindex="0"
            :aria-label="`提交 ${shortHash(c.hash)} ${c.subject || ''}`"
            :aria-pressed="c.hash === selectedHash"
            @click="$emit('select', c.hash)"
            @keydown.enter.prevent="$emit('select', c.hash)"
            @keydown.space.prevent="$emit('select', c.hash)"
          >
            <div class="cg-row-main">
              <span class="cg-subj">{{ c.subject || "（无提交说明）" }}</span>
              <span v-if="c.refs && c.refs.length" class="cg-refs">
                <span
                  v-for="r in c.refs.slice(0, 3)"
                  :key="r"
                  class="cg-ref mono"
                  :class="refClass(r)"
                >{{ r }}</span>
                <span v-if="c.refs.length > 3" class="cg-ref more">+{{ c.refs.length - 3 }}</span>
              </span>
            </div>
            <div class="cg-row-meta">
              <span class="mono cg-hash">{{ shortHash(c.hash) }}</span>
              <span class="cg-dot">·</span>
              <span class="cg-author">{{ c.author || "未知作者" }}</span>
              <span class="cg-dot">·</span>
              <span :title="fullTime(c.time)">{{ ago(c.time) }}</span>
              <span v-if="c.parents && c.parents.length > 1" class="cg-merge-flag">
                <span class="material-symbols-rounded" aria-hidden="true">merge</span>合并
              </span>
            </div>
          </div>
          <div v-if="hasMoreCommits" class="cg-more">
            <m3e-button variant="outlined" size="small" @click="loadMoreCommits">
              加载更多提交（剩余 {{ remainingCommits }} 条）
            </m3e-button>
          </div>
          <div ref="sentinelEl" class="cg-sentinel" aria-hidden="true"></div>
        </div>
      </div>

      <aside class="cg-detail-pane" :class="{ 'has-detail': !!selectedHash }">
        <template v-if="!selectedHash">
          <div class="cg-center cg-detail-hint">
            <span class="material-symbols-rounded cg-empty-ic" aria-hidden="true">touch_app</span>
            <span class="tiny">选择提交查看详情</span>
          </div>
        </template>
        <template v-else-if="detailLoading">
          <div class="cg-center">
            <span class="material-symbols-rounded spin cg-big-spin" aria-hidden="true">progress_activity</span>
            <span class="tiny">读取提交详情…</span>
          </div>
        </template>
        <template v-else-if="detail">
          <div v-if="detail.error" class="cg-detail-inner">
            <m3e-callout variant="error">
              <span slot="label">读取提交详情失败</span>
              {{ detail.error }}
            </m3e-callout>
          </div>
          <div v-else class="cg-detail-inner">
            <div class="cg-detail-head">
              <div class="cg-detail-title">
                <span class="cg-hash-chip mono" :title="detail.hash">{{ shortHash(detail.hash) }}</span>
                <h4>{{ detail.subject || "（无提交说明）" }}</h4>
              </div>
              <m3e-icon-button
                variant="text"
                size="small"
                aria-label="复制提交哈希"
                title="复制完整哈希"
                @click="$emit('copy', detail.hash, '提交哈希')"
              >
                <span class="material-symbols-rounded" aria-hidden="true">content_copy</span>
              </m3e-icon-button>
              <m3e-icon-button
                v-if="canWrite"
                variant="text"
                size="small"
                aria-label="在此提交新建标签"
                title="在此提交新建标签"
                @click="$emit('action', 'tag', detail.hash)"
              >
                <span class="material-symbols-rounded" aria-hidden="true">new_label</span>
              </m3e-icon-button>
            </div>

            <pre v-if="detail.message && detail.message !== detail.subject" class="cg-message">{{ detail.message }}</pre>

            <div class="cg-meta-grid">
              <div>
                <span class="cg-mk">作者</span>
                <span class="cg-mv">{{ detail.author || "未知作者" }}</span>
              </div>
              <div>
                <span class="cg-mk">时间</span>
                <span class="cg-mv" :title="fullTime(detail.time)">{{ detail.time ? fullTime(detail.time) : "—" }}</span>
              </div>
              <div v-if="detail.parents && detail.parents.length">
                <span class="cg-mk">父提交</span>
                <span class="cg-mv cg-parents">
                  <m3e-button
                    v-for="p in detail.parents"
                    :key="p"
                    variant="text"
                    size="extra-small"
                    class="cg-parent mono"
                    :class="{ clickable: isKnown(p) }"
                    :title="p"
                    :disabled="!isKnown(p)"
                    @click="$emit('select', p)"
                  >{{ shortRefName(p) }}</m3e-button>
                </span>
              </div>
            </div>

            <div v-if="!detail.extended" class="cg-fallback-note">
              <m3e-callout variant="secondary">
                <span slot="label">基础模式</span>
                {{ fallbackNote || "当前版本仅显示提交的基础信息与文件列表。" }}
              </m3e-callout>
            </div>

            <div class="cg-files-head">
              <span class="material-symbols-rounded" aria-hidden="true">folder_open</span>
              <b>文件变更</b>
              <span class="tiny cg-files-count">{{ detail.files?.length || 0 }}</span>
              <span class="grow"></span>
              <span v-if="detail.stats" class="cg-stats mono">
                <span class="add">+{{ detail.stats.additions }}</span>
                <span class="del">-{{ detail.stats.deletions }}</span>
              </span>
            </div>

            <m3e-list v-if="detail.files && detail.files.length" variant="segmented" class="cg-files">
              <m3e-list-item
                v-for="f in detail.files"
                :key="f.path"
                class="cg-file-row nav-item"
                :selected="detail.file === f.path"
                :title="f.path"
                @click="pickFile(f)"
              >
                <span slot="leading" class="material-symbols-rounded" aria-hidden="true">description</span>
                <span class="cg-file-line">
                  <span class="cg-status mono" :class="'st-' + statusKey(f.status)">{{ statusLetter(f.status) }}</span>
                  <span class="mono cg-file-path">{{ f.path }}</span>
                  <span v-if="f.sector" class="cg-sector">{{ f.sector }}</span>
                  <span v-if="f.additions != null || f.deletions != null" class="cg-file-stat mono">
                    <span v-if="f.additions != null" class="add">+{{ f.additions }}</span>
                    <span v-if="f.deletions != null" class="del">-{{ f.deletions }}</span>
                  </span>
                </span>
              </m3e-list-item>
            </m3e-list>
            <p v-else class="cg-quiet tiny">
              {{ detail.noFilesNote || (detail.extended ? "该提交没有文件变更" : "暂无文件列表") }}
            </p>

            <div v-if="detail.file || (detail.extended && detail.files && detail.files.length)" class="cg-diff-box">
              <DiffViewer
                v-if="detail.file"
                :diff="detail.diff"
                :file="detail.file"
                :loading="!!detail.fileLoading"
                :empty-text="emptyDiffText()"
              />
              <p class="cg-quiet tiny">选择文件查看 diff</p>
            </div>

            <div v-if="canWrite" class="cg-actions">
              <m3e-button variant="tonal" size="extra-small" @click="$emit('action', 'cherry-pick', detail.hash)">
                <span class="material-symbols-rounded" slot="icon" aria-hidden="true">content_paste_go</span>
                Cherry-pick
              </m3e-button>
              <m3e-button variant="outlined" size="extra-small" @click="$emit('action', 'revert', detail.hash)">
                <span class="material-symbols-rounded" slot="icon" aria-hidden="true">undo</span>
                Revert
              </m3e-button>
              <m3e-button variant="outlined" size="extra-small" @click="$emit('action', 'reset', detail.hash)">
                <span class="material-symbols-rounded" slot="icon" aria-hidden="true">restart_alt</span>
                Reset…
              </m3e-button>
            </div>
          </div>
        </template>
      </aside>
    </div>
  </div>
</template>

<style scoped>
.cg-wrap {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  min-width: 0;
  gap: 10px;
}

.cg-toolbar {
  flex: none;
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.cg-scope {
  --m3e-button-container-height: 36px;
  --m3e-button-padding-inline-start: 14px;
  --m3e-button-padding-inline-end: 14px;
  --m3e-button-label-text-font-size: 13px;
}

.cg-scope-label {
  color: var(--on-surface-variant);
}

.cg-count {
  color: var(--on-surface-variant);
  white-space: nowrap;
}

.cg-body {
  flex: 1 1 0;
  min-height: 0;
  display: grid;
  grid-template-columns: minmax(0, 1.25fr) minmax(280px, 0.9fr);
  gap: 12px;
}

.cg-list-pane,
.cg-detail-pane {
  min-height: 0;
  min-width: 0;
  border-radius: var(--r-lg);
  background: var(--surface-container-lowest);
  overflow: hidden;
}

.cg-list-pane {
  overflow-y: auto;
  overscroll-behavior: contain;
  padding: 6px 4px 12px;
}

.cg-detail-pane {
  overflow-y: auto;
  overscroll-behavior: contain;
  border: 1px solid var(--outline-variant);
}

.cg-center {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  min-height: 160px;
  padding: 24px 16px;
  text-align: center;
  color: var(--on-surface-variant);
}

.cg-detail-hint {
  height: 100%;
}

.cg-big-spin {
  font-size: 28px;
  color: var(--primary);
}

.cg-err-ic {
  font-size: 28px;
  color: var(--error);
}

.cg-empty-ic {
  font-size: 28px;
  opacity: 0.72;
}

.cg-list {
  position: relative;
  min-width: 0;
}

.cg-more {
  display: flex;
  justify-content: center;
  padding: 8px 0 4px;
}

.cg-sentinel {
  height: 1px;
  width: 100%;
}

.cg-svg {
  position: absolute;
  left: 0;
  top: 0;
  pointer-events: none;
  overflow: visible;

  z-index:2;
}

.cg-edge {
  fill: none;
  stroke: var(--lane, var(--primary));
  stroke-width: 2;
  stroke-linecap: round;
  opacity: 0.9;
}

.cg-node {
  fill: var(--lane, var(--primary));
  stroke: var(--surface-container-lowest);
  stroke-width: 2;
}

.cg-node.merge {
  stroke-width: 2.5;
}

.lane-0 { --lane: var(--lang-1); }
.lane-1 { --lane: var(--lang-2); }
.lane-2 { --lane: var(--lang-3); }
.lane-3 { --lane: var(--lang-4); }
.lane-4 { --lane: var(--lang-5); }
.lane-5 { --lane: var(--grp-6); }
.lane-6 { --lane: var(--grp-7); }

.cg-row {
  position: relative;
  z-index: 1;
  display: flex;
  flex-direction: column;
  justify-content: center;
  gap: 2px;
  padding-right: 8px;
  border-radius: var(--r-md);
  cursor: pointer;
  box-sizing: border-box;
  min-width: 0;
  outline: none;
  transition: background-color 120ms ease;
}


.cg-row:hover {
  background: color-mix(in srgb, var(--on-surface) 6%, transparent);
}

.cg-row:focus-visible {
  box-shadow: inset 0 0 0 2px var(--primary);
}

.cg-row.selected {
  background: var(--secondary-container);
  color: var(--on-secondary-container);
}

.cg-row-main {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.cg-subj {
  font-size: 13px;
  line-height: 18px;
  font-weight: 500;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  min-width: 0;
}

.cg-refs {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  flex: none;
  max-width: 46%;
  overflow: hidden;
}

.cg-ref {
  display: inline-block;
  max-width: 150px;
  padding: 1px 6px;
  border-radius: var(--r-full);
  font-size: 11px;
  line-height: 15px;
  background: var(--surface-container-high);
  color: var(--on-surface-variant);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  flex: none;
}

.cg-ref.head {
  background: var(--primary);
  color: var(--on-primary);
}

.cg-ref.main {
  background: var(--tertiary-container);
  color: var(--on-tertiary-container);
}

.cg-ref.more {
  background: transparent;
  color: var(--on-surface-variant);
}

.cg-row-meta {
  display: flex;
  align-items: center;
  gap: 5px;
  min-width: 0;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.cg-row-meta > span {
  flex: none;
}

.cg-row-meta > span:last-child {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.cg-row.selected .cg-row-meta {
  color: var(--on-secondary-container);
  opacity: 0.86;
}

.cg-hash {
  color: var(--primary);
}

.cg-row.selected .cg-hash {
  color: inherit;
}

.cg-dot {
  opacity: 0.6;
}

.cg-author {
  overflow: hidden;
  text-overflow: ellipsis;
}

.cg-merge-flag {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  margin-left: 2px;
  padding: 0 5px;
  border-radius: var(--r-full);
  background: var(--surface-container-high);
  font-size: 12px;
  line-height: 15px;
}

.cg-merge-flag .material-symbols-rounded {
  font-size: 11px;
}

.cg-detail-inner {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 14px;
  min-width: 0;
}

.cg-detail-head {
  display: flex;
  align-items: flex-start;
  gap: 4px;
  min-width: 0;
}

.cg-detail-title {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.cg-hash-chip {
  align-self: flex-start;
  padding: 2px 7px;
  border-radius: var(--r-sm);
  background: var(--surface-container-high);
  color: var(--primary);
  font-size: 11px;
  line-height: 16px;
  user-select: text;
}

.cg-detail-title h4 {
  margin: 0;
  font-size: 15px;
  line-height: 21px;
  font-weight: 600;
  word-break: break-word;
  user-select: text;
}

.cg-message {
  margin: 0;
  padding: 8px 10px;
  border-radius: var(--r-md);
  background: var(--surface-container-low);
  font-family: inherit;
  font-size: 12px;
  line-height: 18px;
  white-space: pre-wrap;
  word-break: break-word;
  color: var(--on-surface-variant);
  user-select: text;
}

.cg-meta-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px 12px;
}

.cg-meta-grid > div {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}

.cg-mk {
  font-size: 12px;
  line-height: 15px;
  color: var(--on-surface-variant);
}

.cg-mv {
  font-size: 12px;
  line-height: 17px;
  word-break: break-word;
}

.cg-parents {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
}

.cg-parent {
  --m3e-button-height: 20px;
  --m3e-button-padding-inline-start: 5px;
  --m3e-button-padding-inline-end: 5px;
  --m3e-button-label-text-size: 11px;
  --m3e-button-label-text-line-height: 17px;
  --m3e-button-container-color: var(--surface-container-high);
  --m3e-button-label-text-color: inherit;
}

.cg-parent.clickable {
  cursor: pointer;
  --m3e-button-label-text-color: var(--primary);
}

.cg-files-head {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  font-size: 13px;
  line-height: 18px;
}

.cg-files-head .material-symbols-rounded {
  font-size: 17px;
  color: var(--on-surface-variant);
}

.cg-files-count {
  color: var(--on-surface-variant);
}

.cg-stats {
  display: inline-flex;
  gap: 6px;
  font-size: 11px;
}

.cg-stats .add,
.cg-file-stat .add {
  color: var(--ok);
}

.cg-stats .del,
.cg-file-stat .del {
  color: var(--error);
}

.cg-files {
  display: flex;
  flex-direction: column;
  max-height: 200px;
  overflow-y: auto;
  overscroll-behavior: contain;
  --m3e-segmented-list-item-container-color: transparent;
  --m3e-list-item-selected-container-color: var(--secondary-container);
  --m3e-list-item-selected-label-text-color: var(--on-secondary-container);
}

.cg-file-row {
  min-width: 0;
  cursor: pointer;
}

.cg-file-line {
  display: flex;
  align-items: center;
  gap: 7px;
  width: 100%;
  min-width: 0;
}

.cg-status {
  flex: none;
  width: 16px;
  text-align: center;
  font-size: 11px;
  font-weight: 700;
  line-height: 16px;
}

.cg-status.st-add { color: var(--ok); }
.cg-status.st-mod { color: var(--warn); }
.cg-status.st-del { color: var(--error); }
.cg-status.st-ren { color: var(--primary); }
.cg-status.st-untracked { color: var(--tertiary); }

.cg-file-path {
  flex: 1 1 auto;
  min-width: 0;
  font-size: 12px;
  line-height: 17px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.cg-sector {
  flex: none;
  max-width: 80px;
  padding: 0 5px;
  border-radius: var(--r-full);
  background: var(--surface-container-high);
  color: var(--on-surface-variant);
  font-size: 12px;
  line-height: 15px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.cg-file-stat {
  flex: none;
  display: inline-flex;
  gap: 4px;
  font-size: 11px;
}

.cg-quiet {
  margin: 0;
  color: var(--on-surface-variant);
}

.cg-diff-box {
  min-width: 0;
}

.cg-diff-box :deep(.diff-body) {
  max-height: 260px;
}

.cg-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  padding-top: 2px;
}

.spin {
  animation: cg-spin 0.9s linear infinite;
}

@keyframes cg-spin {
  to { transform: rotate(360deg); }
}

@media (prefers-reduced-motion: reduce) {
  .spin { animation: none; }
}

@media (max-width: 900px) {
  .cg-body {
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: minmax(180px, 1fr) minmax(220px, 1.2fr);
  }
}
</style>