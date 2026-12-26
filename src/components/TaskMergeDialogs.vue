<script setup>
import AppDialog from "./AppDialog.vue";
import MergeDirtyDialog from "./MergeDirtyDialog.vue";

/* 合并流程共用的两个确认弹窗：未配置测试门禁警告确认 + 主工作区脏改动重叠三选一。
   任务页与协作组都通过 useMergeFlow() 驱动这里的显隐与确认，文案与原任务页一致。 */
defineProps({
  gateWarn: { type: Object, default: null },
  gateTitle: { type: String, default: "" },
  mergeDlg: { type: Object, default: null },
});
defineEmits(["cancel-gate", "confirm-gate", "cancel-dirty", "confirm-dirty"]);
</script>

<template>
  <!-- 未配置测试门禁：警告确认后仍可合并 -->
  <AppDialog :open="!!gateWarn" alert dismissible max-width="460px" @close="$emit('cancel-gate')">
    <template #header>
      <div class="dlg-title">未配置测试门禁</div>
      <div class="dlg-sub">{{ gateTitle }}</div>
    </template>
    <p class="dlg-text">
      当前项目尚未配置检查 / 测试命令，合并前不会自动运行验证。仍要合并到主分支吗？
    </p>
    <template #actions>
      <m3e-button variant="text" @click="$emit('cancel-gate')">
        <m3e-dialog-action return-value="cancel">取消</m3e-dialog-action>
      </m3e-button>
      <m3e-button variant="filled" @click="$emit('confirm-gate')">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">merge</span>
        <m3e-dialog-action return-value="merge">仍然合并</m3e-dialog-action>
      </m3e-button>
    </template>
  </AppDialog>

  <MergeDirtyDialog
    :open="!!mergeDlg"
    :branch="mergeDlg?.branch || ''"
    :overlap="mergeDlg?.overlap || []"
    :other-dirty="mergeDlg?.other_dirty || []"
    @cancel="$emit('cancel-dirty')"
    @confirm="$emit('confirm-dirty', $event)"
  />
</template>

<style scoped>
.dlg-text {
  margin: 0;
  font-size: 14px;
  line-height: 20px;
  color: var(--on-surface-variant);
}
</style>