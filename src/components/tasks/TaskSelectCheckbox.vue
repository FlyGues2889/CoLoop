<script setup>
/* 任务行左侧复选框（仅展示，不抢焦点）：点击事件交给宿主列表项统一处理选择语义 */
defineProps({
  checked: { type: Boolean, default: false },
  /* 多行任务行与标题行对齐；单行子任务垂直居中 */
  alignTop: { type: Boolean, default: false },
});
</script>

<template>
  <span class="task-sel-check" :class="{ 'align-top': alignTop, checked }" aria-hidden="true">
    <m3e-checkbox :checked="checked" tabindex="-1" />
  </span>
</template>