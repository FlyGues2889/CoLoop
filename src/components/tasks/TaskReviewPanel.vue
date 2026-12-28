<script setup>
import { inject, ref, computed, watch } from "vue";
import DiffViewer from "../DiffViewer.vue";
import EmptyState from "../EmptyState.vue";
import TaskReviewFiles from "./TaskReviewFiles.vue";
import TaskTerminalDrawer from "./TaskTerminalDrawer.vue";
import TaskPrDialog from "./TaskPrDialog.vue";
import { TASK_PAGE } from "./taskContext.js";

const ctx = inject(TASK_PAGE);
const {
  sel,
  scope,
  turn,
  files,
  diff,
  loading,
  error,
  selectedPath,
  leftMode,
  treeEntries,
  treePath,
  treeTruncated,
  treeLoading,
  treeFile,
  terminalAlive,
  loadReview,
  selectFile,
  loadTree,
  openTreeEntry,
  openTerminal,
  openPr,
  turnsOf,
  loadTurns,
} = ctx;

const terminalOpen = ref(false);

const turnList = computed(() => {
  const state = sel.value ? turnsOf(sel.value.id) : null;
  return (state?.turns || []).slice().sort((a, b) => a.turn - b.turn);
});

/* 进入面板时拉取回合检查点列表，供「本回合」范围选择 */
watch(
  () => sel.value?.id,
  (id) => {
    if (id) loadTurns(id);
  },
  { immediate: true }
);

function onTurnChange(e) {
  const v = e.target.value;
  turn.value = v === "" ? null : Number(v);
  loadReview();
}

const SCOPES = [
  { value: "turn", label: "本回合" },
  { value: "all", label: "全部改动" },
  { value: "worktree", label: "工作区" },
];

function setScope(v) {
  scope.value = v;
}

function onMode(mode) {
  leftMode.value = mode;
  if (mode === "tree" && !treeEntries.value.length) loadTree();
}

function onTreeEntry(entry) {
  if (entry.up) {
    const parent = treePath.value.includes("/")
      ? treePath.value.slice(0, treePath.value.lastIndexOf("/"))
      : "";
    loadTree(parent);
    return;
  }
  openTreeEntry(entry);
}

function openTerminalDrawer() {
  terminalOpen.value = true;
  if (!ctx.terminalId.value) openTerminal();
}

const showingPlainFile = computed(() => !!treeFile.value);

/* 无改动、无差异且不在预览单个文件时，整体展示空态，避免两栏只剩弱对比占位文字 */
const emptyReview = computed(
  () =>
    !loading.value &&
    !error.value &&
    !showingPlainFile.value &&
    !files.value.length &&
    !String(diff.value || "").trim()
);

/* 后端错误带 "Error: " 前缀。合并后的任务分支已清理、没有回合检查点都属于正常的空数据状态，
   用空态说明去向；其余错误保留原文，只去掉前缀。 */
const errText = computed(() => String(error.value || "").replace(/^Error:\s*/i, ""));
const errEmpty = computed(() => {
  const s = errText.value;
  if (!s) return { icon: "difference", title: "", sub: "" };
  if (/还没有回合检查点/.test(s)) {
    return {
      icon: "difference",
      title: "还没有审查记录",
      sub: "本回合没有检查点，切到「全部改动」或「工作区」查看。",
    };
  }
  if (/分支不存在/.test(s)) {
    return {
      icon: "difference",
      title: "还没有审查记录",
      sub: "任务分支已被合并或清理，切到「工作区」查看当前改动。",
    };
  }
  return { icon: "error", title: "审查记录加载失败", sub: s };
});
</script>

<template>
  <div class="review-panel">
    <div class="review-toolbar">
      <div class="scope-toggle" role="tablist" aria-label="评审范围">
        <button
          v-for="s in SCOPES"
          :key="s.value"
          class="scope-btn"
          :class="{ active: scope === s.value }"
          @click="setScope(s.value)"
        >
          {{ s.label }}
        </button>
      </div>
      <select
        v-if="scope === 'turn'"
        class="turn-select"
        :value="turn ?? ''"
        @change="onTurnChange"
        aria-label="选择回合"
      >
        <option value="">最新回合</option>
        <option v-for="t in turnList" :key="t.turn" :value="t.turn">
          第 {{ t.turn }} 回合{{ t.label ? ` · ${t.label}` : "" }}
        </option>
      </select>
      <span class="grow"></span>
      <m3e-button variant="tonal" size="small" @click="openTerminalDrawer">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">terminal</span>
        终端
      </m3e-button>
      <m3e-button variant="tonal" size="small" @click="openPr">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">pull_request</span>
        创建 PR
      </m3e-button>
    </div>

    <EmptyState v-if="error" :icon="errEmpty.icon" :title="errEmpty.title" :sub="errEmpty.sub" />

    <EmptyState v-else-if="emptyReview" icon="difference" title="还没有审查记录" />

    <div v-else class="review-body">
      <TaskReviewFiles
        :mode="leftMode"
        :files="files"
        :tree-entries="treeEntries"
        :tree-path="treePath"
        :tree-truncated="treeTruncated"
        :loading="loading"
        :tree-loading="treeLoading"
        :selected-path="selectedPath"
        @select="selectFile"
        @mode="onMode"
        @tree-entry="onTreeEntry"
      />

      <div class="review-right">
        <template v-if="showingPlainFile">
          <div class="plain-file">
            <div class="plain-head">
              <span class="material-symbols-rounded" aria-hidden="true">description</span>
              <span class="mono plain-path">{{ treeFile.path }}</span>
              <span class="tiny">{{ treeFile.size }} 字节</span>
            </div>
            <div v-if="treeFile.binary" class="plain-empty tiny">二进制文件，不预览内容</div>
            <pre v-else class="plain-body scroll-y mono">{{ treeFile.content }}</pre>
          </div>
        </template>
        <DiffViewer
          v-else
          :diff="diff"
          :file="selectedPath"
          :loading="loading"
          empty-text="没有可显示的 diff"
        />
      </div>
    </div>

    <TaskTerminalDrawer :open="terminalOpen" @close="terminalOpen = false" />
    <TaskPrDialog />
  </div>
</template>

<style scoped>
.review-panel {
  display: flex;
  flex-direction: column;
  min-height: 0;
  min-width: 0;
  gap: 10px;
  height: 100%;
}

.review-toolbar {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.grow { flex: 1 1 auto; }

.scope-toggle {
  display: inline-flex;
  gap: 4px;
  padding: 2px;
  border-radius: 999px;
  background: var(--surface-container-high);
}

.scope-btn {
  border: 0;
  background: transparent;
  padding: 4px 12px;
  border-radius: 999px;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
  cursor: pointer;
}

.scope-btn.active {
  background: var(--primary-container);
  color: var(--on-primary-container);
}

.turn-select {
  border: 1px solid var(--outline-variant);
  background: var(--surface-container-high);
  color: var(--on-surface);
  border-radius: 8px;
  padding: 4px 8px;
  font-size: 12px;
  line-height: 16px;
  cursor: pointer;
}

.review-body {
  display: flex;
  flex: 1 1 auto;
  min-height: 0;
  gap: 10px;
}

.review-right {
  flex: 1 1 auto;
  min-width: 0;
  min-height: 0;
  border-radius: var(--r-md);
  background: var(--surface-container-lowest);
  overflow: hidden;
  display: flex;
  flex-direction: column;
}

.plain-file {
  display: flex;
  flex-direction: column;
  min-height: 0;
  flex: 1 1 auto;
}

.plain-head {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 8px 12px;
  font-size: 12px;
  color: var(--on-surface-variant);
  border-bottom: 1px solid var(--outline-variant);
}

.plain-path {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.plain-body {
  flex: 1 1 auto;
  margin: 0;
  padding: 10px 12px;
  overflow: auto;
  font-size: 12px;
  line-height: 18px;
  white-space: pre;
  user-select: text;
}

.plain-empty {
  padding: 16px 12px;
  color: var(--on-surface-variant);
}

/* 窄屏：左右两栏堆叠 */
@container stage (max-width: 980px) {
  .review-body {
    flex-direction: column;
  }

  .review-right {
    min-height: 240px;
  }
}
</style>
