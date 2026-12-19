<script setup>
defineProps({
  show: { type: Boolean, default: false },
  label: { type: String, default: "加载中…" },
  /* 覆盖父容器而非整个内容区时传 true（父容器需自行设置 position: relative） */
  local: { type: Boolean, default: false },
});
</script>

<template>
  <Teleport to="body" :disabled="local">
    <Transition name="lo-fade">
      <div
        v-if="show"
        class="m3-loading-overlay"
        :class="{ 'is-local': local }"
        role="status"
        aria-live="polite"
        :aria-label="label"
      >
        <div class="m3-loading-content">
          <span class="m3-loading-indicator" aria-hidden="true">
            <span class="msr m3-loading-spin">progress_activity</span>
          </span>
          <p v-if="label" class="m3-loading-status">{{ label }}</p>
        </div>
      </div>
    </Transition>
  </Teleport>
</template>

<style scoped>
/* 加载遮罩参考 pystudio 的 loadingModal：不透明 surface 铺满内容区，
   中间一个 contained 指示器，状态文字在下方；不用半透明遮罩 + 悬浮卡片。 */
.m3-loading-overlay {
  position: fixed;
  top: var(--titlebar-h, 40px);
  left: var(--rail-w, 236px);
  right: 0;
  bottom: 0;
  z-index: 30;
  display: flex;
  align-items: center;
  justify-content: center;
  background: var(--surface);
}

.m3-loading-overlay.is-local {
  position: absolute;
  inset: 0;
  border-radius: inherit;
}

.m3-loading-content {
  display: flex;
  flex-direction: column;
  align-items: center;
}

.m3-loading-indicator {
  width: 48px;
  height: 48px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: var(--r-full);
  background: var(--primary-container);
  color: var(--on-primary-container);
}

.m3-loading-spin {
  font-size: 24px;
  line-height: 1;
  animation: m3-loading-rotate 1s linear infinite;
}

.m3-loading-status {
  margin: 20px 0 0;
  font-size: 13px;
  line-height: 18px;
  letter-spacing: 0.02em;
  color: var(--on-surface-variant);
  user-select: none;
}

@keyframes m3-loading-rotate {
  to {
    transform: rotate(360deg);
  }
}

.lo-fade-enter-active,
.lo-fade-leave-active {
  transition: opacity var(--dur-expressive-default-effects) var(--ease-expressive-default-effects);
}

.lo-fade-enter-from,
.lo-fade-leave-to {
  opacity: 0;
}

@media (prefers-reduced-motion: reduce) {
  .m3-loading-spin {
    animation: none;
  }
}
</style>
