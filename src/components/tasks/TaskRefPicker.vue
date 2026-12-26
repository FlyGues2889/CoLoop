<script setup>
import { inject } from "vue";
import StatusChip from "../StatusChip.vue";
import { TASK_PAGE } from "./taskContext.js";

const ctx = inject(TASK_PAGE);
const {
  refCandidates,
  selectedRefTasks,
  statusOf,
  taskTitle,
  toggleRef,
} = ctx;
</script>

<template>
<m3e-list-item class="form-item ref-card">
  <span slot="leading" class="material-symbols-rounded" aria-hidden="true">link</span>
  <h3 id="task-ref-label" class="fl-title">引用之前的任务</h3>
  <div slot="supporting-text" class="fl-body">
    <div v-if="refCandidates.length" class="ref-picker">
      <m3e-button variant="tonal" size="small" class="ref-trigger">
        <m3e-menu-trigger for="task-ref-menu">
          {{ selectedRefTasks.length ? `已选 ${selectedRefTasks.length} 个任务` : "选择引用任务" }}
          <span class="material-symbols-rounded ref-caret" aria-hidden="true">expand_more</span>
        </m3e-menu-trigger>
      </m3e-button>
    </div>
    <p v-else class="quiet">暂无可引用的任务</p>
    <div v-if="selectedRefTasks.length" class="ref-selected">
      <span v-for="r in selectedRefTasks" :key="r.id" class="ref-chip"
        :title="`${taskTitle(r)}（${statusOf(r.status).label}）`">
        <StatusChip plain class="status-pill" :tone="statusOf(r.status).cls"
          :icon="statusOf(r.status).icon" :title="statusOf(r.status).label"
          :aria-label="statusOf(r.status).label" />
        <span class="ref-chip-text">{{ taskTitle(r) }}</span>
        <button type="button" class="ref-chip-x" aria-label="移除引用" title="移除引用"
          @click="toggleRef(r.id)">
          <span class="material-symbols-rounded" aria-hidden="true">close</span>
        </button>
      </span>
    </div>
  </div>
</m3e-list-item>
</template>

<style scoped>
/* 弹窗内引用任务：按钮弹出多选菜单 */
.ref-picker {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 8px;
  min-width: 0;
}

.ref-trigger {
  max-width: 100%;
}

.ref-trigger m3e-menu-trigger {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}

.ref-caret {
  font-size: 18px;
  margin-inline-end: -2px;
}

.ref-selected {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
  max-width: 100%;
}

.ref-chip {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  max-width: 100%;
  box-sizing: border-box;
  padding: 6px 8px;
  border-radius: 8px;
  background: var(--surface-container-high, rgba(0, 0, 0, 0.04));
}

.ref-chip-text {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 13px;
  line-height: 18px;
}

.ref-chip-x {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 26px;
  height: 26px;
  padding: 0;
  border: 0;
  border-radius: 50%;
  background: transparent;
  color: var(--on-surface-variant);
  cursor: pointer;
}

.ref-chip-x:hover {
  background: var(--surface-container-highest, rgba(0, 0, 0, 0.08));
}
</style>
