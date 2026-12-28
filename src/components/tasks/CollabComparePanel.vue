<script setup>
import { computed, inject, ref } from "vue";
import AppDialog from "../AppDialog.vue";
import EmptyState from "../EmptyState.vue";
import StatusChip from "../StatusChip.vue";
import SettlementChip from "./SettlementChip.vue";
import { useCollabPanel } from "../../composables/useCollabPanel.js";
import {
  batchStatusOf,
  batchStatusLabel,
  batchStatusTone,
  compareRoleLabel,
  isPrimaryTask,
} from "../../lib/collabModes.js";
import { showError, showSnackbar } from "../../composables/useSnackbar.js";
import { TASK_PAGE } from "./taskContext.js";

const ctx = inject(TASK_PAGE);

const panel = useCollabPanel({
  root: () => ctx.proj?.root,
  tasks: ctx.tasks,
  showError,
  showSnackbar,
  refreshTasks: (r) => ctx.work?.refreshTasks?.(r),
});

const confirmPromote = ref(null);
const confirmCancel = ref(null);

const cancelIdx = computed(() =>
  panel.batches.value.findIndex((b) => b.batchId === confirmCancel.value?.batchId)
);

const FINAL = ["promoted", "terminated"];

function candidatesOf(batch) {
  const list = Array.isArray(batch.tasks) ? batch.tasks : [];
  return [...list].sort(
    (a, b) => (Number(a.candidate_index) || 0) - (Number(b.candidate_index) || 0)
  );
}

function batchFinal(batch) {
  return FINAL.includes(batchStatusOf(batch));
}

/* 批次没有标题时的前端兜底：带上序号与候选数，避免多批都显示「未命名批次」无法区分 */
function batchFallback(batch, idx) {
  const n = Array.isArray(batch?.tasks) ? batch.tasks.length : 0;
  return idx != null ? `批次 ${idx + 1} · ${n} 个候选` : `批次 · ${n} 个候选`;
}

function batchDisplayName(batch, idx) {
  return batch?.title?.trim() || batchFallback(batch, idx);
}

function agentOf(task) {
  return ctx.agentName?.(task.agent) || task.agent || "";
}

function statusOf(task) {
  return ctx.statusOf?.(task.status) || { cls: "neutral", icon: "help", label: task.status || "" };
}

const candidateCount = computed(() =>
  panel.batches.value.reduce((n, b) => n + candidatesOf(b).length, 0)
);

function askPromote(task) {
  confirmPromote.value = task;
}
function askCancel(batch) {
  confirmCancel.value = batch;
}

async function doPromote() {
  const task = confirmPromote.value;
  if (!task) return;
  confirmPromote.value = null;
  await panel.promote(task.id);
}

async function doCancel() {
  const batch = confirmCancel.value;
  if (!batch) return;
  confirmCancel.value = null;
  await panel.cancelBatch(batch.batchId);
}
</script>

<template>
  <div class="compare-panel">
    <div v-if="panel.loading && !panel.hasBatches" class="compare-loading">
      <span class="material-symbols-rounded spin" aria-hidden="true">progress_activity</span>
      正在加载候选批次…
    </div>

    <EmptyState
      v-else-if="!panel.hasBatches"
      icon="groups"
      title="还没有对比批次"
      sub="新建任务时选择「对比」执行方式，多个 Agent 会并行产出候选，事后在这里择优采用。"
    />

    <m3e-list v-for="(batch, i) in panel.batches" :key="batch.batchId" variant="segmented"
      class="batch-list" aria-label="候选批次">
      <m3e-list-item>
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">groups</span>
        <h3 class="fl-title">{{ batchDisplayName(batch, i) }}</h3>
        <div slot="supporting-text" class="fl-body batch-meta">
          <StatusChip :tone="batchStatusTone(batchStatusOf(batch))" :icon="'groups'">
            {{ batchStatusLabel(batchStatusOf(batch)) }}
          </StatusChip>
          <span class="tiny quiet">{{ ctx.fmtTime?.(batch.createdAt) || "" }}</span>
        </div>
        <div slot="trailing" class="batch-actions">
          <m3e-icon-button variant="standard" size="extra-small" title="刷新" aria-label="刷新批次"
            @click="panel.load()">
            <span class="material-symbols-rounded" aria-hidden="true">refresh</span>
          </m3e-icon-button>
          <m3e-button variant="text" size="extra-small" tone="bad" :disabled="batchFinal(batch) || panel.isBusy('cancel', batch.batchId)"
            @click="askCancel(batch)">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">stop_circle</span>
            整批终止
          </m3e-button>
        </div>
      </m3e-list-item>

      <m3e-list-item v-for="task in candidatesOf(batch)" :key="task.id" class="candidate-item">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">smart_toy</span>
        <h3 class="fl-title candidate-name">
          <StatusChip plain :tone="statusOf(task).cls" :icon="statusOf(task).icon"
            :title="statusOf(task).label" :aria-label="statusOf(task).label">
            {{ statusOf(task).label }}
          </StatusChip>
          <span class="candidate-title">{{ ctx.taskTitle?.(task) || task.title || task.id }}</span>
          <StatusChip v-if="compareRoleLabel(task)" plain tone="accent">{{ compareRoleLabel(task) }}</StatusChip>
        </h3>
        <div slot="supporting-text" class="fl-body candidate-meta">
          <span v-if="agentOf(task)" class="quiet">{{ agentOf(task) }}</span>
          <span v-if="task.model" class="quiet">{{ task.model }}</span>
          <span v-if="task.branch" class="mono quiet">{{ task.branch }}</span>
          <SettlementChip :task="task" />
        </div>
        <div slot="trailing" class="candidate-actions">
          <m3e-button variant="text" size="extra-small" @click="ctx.openTask(task.id)">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">open_in_new</span>
            详情
          </m3e-button>
          <m3e-button
            v-if="!isPrimaryTask(task) && !batchFinal(batch)"
            variant="filled" size="extra-small"
            :disabled="panel.isBusy('promote', task.id)"
            @click="askPromote(task)"
          >
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">check_circle</span>
            采用
          </m3e-button>
        </div>
      </m3e-list-item>
    </m3e-list>

    <AppDialog :open="!!confirmPromote" alert @close="confirmPromote = null">
      <template #header>
        <h3 class="dlg-title">采用该候选为主任务？</h3>
        <p class="dlg-sub">
          将「{{ ctx.taskTitle?.(confirmPromote) || confirmPromote?.title || "" }}」晋升为主任务，
          其余候选将被终止并清理各自 worktree。
        </p>
      </template>
      <template #actions>
        <m3e-button variant="text" @click="confirmPromote = null">取消</m3e-button>
        <m3e-button variant="filled" tone="primary" @click="doPromote">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">check_circle</span>
          采用
        </m3e-button>
      </template>
    </AppDialog>

    <AppDialog :open="!!confirmCancel" alert @close="confirmCancel = null">
      <template #header>
        <h3 class="dlg-title">终止整批候选？</h3>
        <p class="dlg-sub">
          批次「{{ batchDisplayName(confirmCancel, cancelIdx >= 0 ? cancelIdx : undefined) }}」内未结束的候选将被终止，
          各自 worktree 一并清理，操作不可恢复。
        </p>
      </template>
      <template #actions>
        <m3e-button variant="text" @click="confirmCancel = null">取消</m3e-button>
        <m3e-button variant="filled" tone="bad" @click="doCancel">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">stop_circle</span>
          终止
        </m3e-button>
      </template>
    </AppDialog>
  </div>
</template>

<style scoped>
.compare-panel {
  display: flex;
  flex-direction: column;
  gap: 12px;
  flex: 1 1 0;
  min-height: 0;
  overflow-y: auto;
  padding: 2px 2px 12px;
}

.compare-loading {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  padding: 40px 12px;
  color: var(--on-surface-variant);
  font-size: 13px;
}

.batch-list {
  flex: none;
  margin: 0;
}

.batch-meta {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.batch-actions,
.candidate-actions {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}

.candidate-item {
  --m3e-list-item-leading-padding: 12px;
}

.candidate-name {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.candidate-title {
  min-width: 0;
  overflow-wrap: anywhere;
}

.candidate-meta {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
</style>
