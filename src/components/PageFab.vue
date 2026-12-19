<script setup>
/* 页面右下角 FAB 组：传送到 .stage，固定在视口右下角，不随页面滚动。
   插槽按操作次序排列：第一项是主动作（尺寸更大、贴近右下角），后续为辅助动作。 */
</script>

<template>
  <Teleport to=".stage" defer>
    <div class="page-fabs">
      <slot />
    </div>
  </Teleport>
</template>

<style scoped>
.page-fabs {
  position: absolute;
  right: 24px;
  bottom: 24px;
  z-index: 20;
  display: flex;
  flex-direction: column-reverse;
  align-items: flex-end;
  gap: 12px;
  pointer-events: none;
}

.page-fabs :deep(m3e-fab) {
  pointer-events: auto;
}

@media (prefers-reduced-motion: reduce) {
  .page-fabs :deep(m3e-fab) {
    transition: none;
  }
}
</style>