<script setup>
/* 页面右下角 FAB 组：按钮 Teleport 到 App 级唯一浮层容器 .stage-fabs（定位、叠放与安全区由 App.css 统一定义）。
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
  <Teleport v-if="active" to=".stage-fabs" defer>
    <div class="page-fab-items">
      <slot />
    </div>
  </Teleport>
</template>

<style scoped>
/* 包装层 display: contents（见 App.css .stage-fabs > *），按钮直接按 .stage-fabs 的纵向布局排布 */
.page-fab-items {
  display: contents;
}

.page-fab-items :deep(m3e-fab) {
  pointer-events: auto;
}

@media (prefers-reduced-motion: reduce) {
  .page-fab-items :deep(m3e-fab) {
    transition: none;
  }
}
</style>