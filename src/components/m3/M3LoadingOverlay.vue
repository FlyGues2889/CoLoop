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
        <div class="m3-loading-box">
          <span class="m3-loading-spin msr" aria-hidden="true">progress_activity</span>
          <span class="m3-loading-label">{{ label }}</span>
        </div>
      </div>
    </Transition>
  </Teleport>
</template>

<style scoped>
/* 加载遮罩：默认铺满右侧内容区（父级页面容器），不局限于某一页当前内容高度；
   local 时改为覆盖最近的定位父容器（卡片等局部区域）。 */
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
  background: color-mix(in srgb, var(--surface) 72%, transparent);
}

.m3-loading-overlay.is-local {
  position: absolute;
  inset: 0;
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