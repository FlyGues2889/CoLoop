<script setup>
import { inject, computed } from "vue";
import StatusChip from "../StatusChip.vue";
import { CONTRACT_CTX } from "./contractContext.js";

const props = defineProps({
  task: { type: Object, required: true },
});
const task = computed(() => props.task);
const ctx = inject(CONTRACT_CTX);
const {
  agentName,
  canEditTask,
  onRowAction,
  openTask,
  rowActionOf,
  rowBusy,
  startEditTask,
  statusOf,
  taskTitle,
} = ctx;
</script>

<template>
<m3e-list-action
  class="ref-item nav-item"
  @click="openTask(task.id)"
>
  <span class="ref-title">{{ taskTitle(task) }}</span>
  <span slot="supporting-text" class="ref-meta">
    <StatusChip
      plain
      :tone="statusOf(task.status).cls"
      :icon="statusOf(task.status).icon"
    >{{ statusOf(task.status).label }}</StatusChip>
    <span class="mono tiny">{{ task.contract_clause || "—" }}</span>
    <span v-if="task.parent_id" class="mono tiny delegated-from"
      :title="`由 #${task.parent_id} 委派${task.delegate_reason ? '：' + task.delegate_reason : ''}`">
      由 #{{ task.parent_id }} 委派
    </span>
    <span class="ref-agent" :title="agentName(task.agent)">{{ agentName(task.agent) }}</span>
  </span>
  <span slot="trailing" class="ref-actions" @click.stop @keydown.stop>
    <m3e-icon-button
      v-if="canEditTask(task)"
      variant="text"
      size="extra-small"
      aria-label="编辑子任务"
      title="编辑子任务"
      :disabled="rowBusy(task)"
      @click="startEditTask(task)"
    >
      <span class="material-symbols-rounded" aria-hidden="true">edit</span>
    </m3e-icon-button>
    <m3e-button
      v-if="rowActionOf(task)"
      variant="tonal"
      size="extra-small"
      :disabled="rowBusy(task)"
      @click="onRowAction(task)"
    >
      <span
        class="material-symbols-rounded"
        slot="icon"
        aria-hidden="true"
        :class="{ spin: rowBusy(task) }"
      >{{ rowBusy(task) ? "progress_activity" : rowActionOf(task).icon }}</span>
      {{ rowBusy(task) ? rowActionOf(task).busy : rowActionOf(task).label }}
    </m3e-button>
  </span>
</m3e-list-action>
</template>
