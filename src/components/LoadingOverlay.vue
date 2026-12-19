<script setup>
defineProps({
  show: { type: Boolean, default: false },
  label: { type: String, default: "加载中…" },
  /* 覆盖父容器而非整块内容区时为 true（父容器需自行设置 position: relative） */
  local: { type: Boolean, default: false },
});
</script>

<template>
  <Transition name="lo-fade">
    <div
      v-if="show"
      class="loading-overlay"
      :class="{ 'is-local': local }"
      role="status"
      aria-live="polite"
      :aria-label="label"
    >
      <m3e-loading-indicator></m3e-loading-indicator>
      <p v-if="label" class="loading-status">{{ label }}</p>
    </div>
  </Transition>
</template>

<style scoped>
/* 加载遮罩参考 pystudio 的 loadingModal：不透明 surface 铺满内容区，
   中间一个 contained 指示器，状态文字在下方；不用半透明遮罩 + 悬浮卡片。 */
.loading-overlay {
  position: fixed;
  top: var(--titlebar-h, 40px);
  left: var(--rail-w, 236px);
  right: 0;
  bottom: 0;
  z-index: 30;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 20px;
  background: var(--surface);
}

.loading-overlay.is-local {
  position: absolute;
  inset: 0;
  border-radius: inherit;
}

.loading-status {
  margin: 0;
  font-size: 13px;
  line-height: 18px;
  letter-spacing: 0.02em;
  color: var(--on-surface-variant);
  user-select: none;
}

.lo-fade-enter-active,
.lo-fade-leave-active {
  transition: opacity var(--spring-effects);
}

.lo-fade-enter-from,
.lo-fade-leave-to {
  opacity: 0;
}
</style>
