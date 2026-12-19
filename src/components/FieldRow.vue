<script setup>
/* 表单行：m3e 的 form-field 面向单个控件；这里给「标签 + 一组内容（芯片组 / 板块图）」用 */
defineProps({
  label: { type: String, default: "" },
});
</script>

<template>
  <div class="field-row">
    <span class="field-label">{{ label }}</span>
    <div class="field-body">
      <slot />
    </div>
  </div>
</template>

<style scoped>
.field-row {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}

.field-label {
  font-size: 12px;
  line-height: 16px;
  font-weight: 500;
  letter-spacing: 0.03em;
  color: var(--on-surface-variant);
}

.field-body {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
}
</style>
