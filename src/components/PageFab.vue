<script setup>
/* 页面右下角 FAB 组：传送到 .stage，固定在视口右下角，不随页面滚动。
   KeepAlive 缓存的页面失活时不会自动移除 Teleport 内容，因此随页面激活状态挂载/卸载，
   避免切页后上一个页面的 FAB 残留在舞台上；脱离 KeepAlive 时组件卸载即自动移除。 */
import { ref, onMounted, onActivated, onDeactivated } from "vue";

const active = ref(true);
onMounted(() => {
  active.value = true;
});
onActivated(() => {
  active.value = true;
});
onDeactivated(() => {
  active.value = false;
});
</script>

<template>
  <Teleport v-if="active" to=".stage" defer>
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