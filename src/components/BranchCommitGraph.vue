<script setup>
import { ref, computed, watch, nextTick, onUnmounted } from "vue";
import BranchCommitDetail from "./branches/BranchCommitDetail.vue";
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

function refClass(name) {
  const n = String(name || "");
  return {
    head: n === props.currentBranch,
    main: n === props.mainBranch && n !== props.currentBranch,
  };
}

function onScopeChange(e) {
  const v = e.target?.dataset?.scope;
  if (!v || v === props.scope) return;
  const first = props.scopes[0]?.id || "branch";
  emit("scope-change", v || first);
}
</script>

<template>
  <div class="cg-wrap">
    <div class="cg-toolbar">
      <m3e-button-group
        v-if="scopes.length > 1"
        class="cg-scope"
        variant="connected"
        size="extra-small"
        aria-label="提交图范围"
        @change="onScopeChange"
      >
        <m3e-button
          v-for="s in scopes"
          :key="s.id"
          :variant="scope === s.id ? 'tonal' : 'text'"
          size="extra-small"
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
        <BranchCommitDetail
          :selected-hash="selectedHash"
          :detail="detail"
          :detail-loading="detailLoading"
          :can-write="canWrite"
          :fallback-note="fallbackNote"
          :known-hashes="knownHashes"
          @copy="(hash, label) => emit('copy', hash, label)"
          @action="(kind, hash) => emit('action', kind, hash)"
          @select="(p) => emit('select', p)"
          @pick-file="(p) => emit('pick-file', p)"
        />
      </aside>
    </div>
  </div>
</template>

<style scoped src="./BranchCommitGraph.css"></style>