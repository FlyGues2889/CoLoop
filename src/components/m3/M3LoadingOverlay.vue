<script setup>
defineProps({
  show: { type: Boolean, default: false },
  label: { type: String, default: "加载中…" },
  /* 覆盖父容器而非整页时传 true（父容器需自行设置 position: relative） */
  local: { type: Boolean, default: false },
});
</script>

<template>
  <Transition name="lo-fade">
    <div
      v-if="show"
      class="m3-loading-overlay"
      :class="{ 'is-local': local }"
      role="status"
      aria-live="polite"
      :aria-label="label"
    >
      <div class="m3-loading-box">
        <span class="m3-loading-spin msr" aria-hidden="true">progress_activity</span>
        <span class="m3-loading-label">{{ label }}</span>
      </div>
    </div>
  </Transition>
</template>

<style scoped>
/* 分页面加载遮罩：半透明 surface 覆盖内容区 + 居中进度指示 */
.m3-loading-overlay {
  position: absolute;
  inset: 0;
  z-index: 30;
  display: flex;
  align-items: center;
  justify-content: center;
  background: color-mix(in srgb, var(--surface) 72%, transparent);
  border-radius: inherit;
}

.m3-loading-box {
  display: inline-flex;
  align-items: center;
  gap: 10px;
  padding: 12px 18px;
  border-radius: var(--r-lg);
  background: var(--surface-container-high);
  color: var(--on-surface-variant);
  box-shadow: var(--elevation-1);
  font-size: 13px;
  line-height: 18px;
  font-weight: 500;
}

.m3-loading-spin {
  font-size: 20px;
  line-height: 1;
  color: var(--primary);
  animation: m3-loading-rotate 0.9s linear infinite;
}

@keyframes m3-loading-rotate {
  to {
    transform: rotate(360deg);
  }
}

.lo-fade-enter-active,
.lo-fade-leave-active {
  transition: opacity 140ms var(--ease-effects);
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