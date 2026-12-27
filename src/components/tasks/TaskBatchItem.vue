<script setup>
import { computed } from "vue";
import TaskSelectionControls from "./TaskSelectionControls.vue";
import TaskBatchStatusStrip from "./TaskBatchStatusStrip.vue";

/* 小区域 list 的批量操作区：
   - 操作按钮组 item：只放按钮（多选 / 已选 N 项 / 全选 / 批量操作 ▾ / 退出）
   - 状态 item：执行中 / 完成后追加在下方、占满整行，承载进度 / 结果 / 每条明细，不与按钮并排 */
const props = defineProps({
  selection: { type: Object, required: true },
  hub: { type: Object, required: true },
});
const runner = computed(() => props.hub.runner);
const statusActive = computed(() => runner.value.running || !!runner.value.result);
</script>

<template>
  <m3e-list-item class="task-ops-item">
    <div class="task-ops-row">
      <TaskSelectionControls :selection="selection" :hub="hub" compact />
    </div>
  </m3e-list-item>
  <m3e-list-item v-if="statusActive" class="task-ops-status-item">
    <div class="task-ops-status">
      <TaskBatchStatusStrip :hub="hub" flush />
    </div>
  </m3e-list-item>
</template>