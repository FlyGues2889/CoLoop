<script setup>
/* 全局加载器：应用首次启动、窗口元素尚未渲染完成时铺满整个应用区。
   由 contained 加载指示器（m3e-loading-indicator）与写明应用名称的加载文字组成，
   初始化完成（proj.ready）后由父级自动隐藏。 */
defineProps({
  show: { type: Boolean, default: true },
});
</script>

<template>
  <Transition name="gl-fade">
    <div
      v-if="show"
      class="global-loader"
      role="status"
      aria-live="polite"
      aria-busy="true"
      aria-label="CoLoop 正在启动，正在加载项目与工作区界面"
    >
      <img class="gl-logo" src="/appIcon.svg" alt="" aria-hidden="true" />
      <m3e-loading-indicator class="gl-indicator" variant="contained"></m3e-loading-indicator>
      <p class="gl-title">CoLoop 正在启动</p>
      <p class="gl-desc">正在加载项目与工作区界面，请稍候…</p>
    </div>
  </Transition>
</template>

<style scoped>
.global-loader {
  position: absolute;
  inset: 0;
  z-index: 60;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 14px;
  /* 与首帧加载器 / 内容区中心对齐：左侧让出导航轨宽度 */
  padding-left: var(--rail-w, 236px);
  background: var(--surface);
  color: var(--on-surface);
  user-select: none;
}

.gl-logo {
  width: 64px;
  height: 64px;
  flex: none;
  object-fit: contain;
  margin-bottom: 4px;
}

.gl-indicator {
  flex: none;
}

.gl-title {
  margin: 4px 0 0;
  font-size: 17px;
  line-height: 24px;
  font-weight: 600;
  letter-spacing: 0.01em;
  color: var(--on-surface);
}

.gl-desc {
  margin: 0;
  font-size: 13px;
  line-height: 20px;
  letter-spacing: 0.02em;
  color: var(--on-surface-variant);
}

.gl-fade-enter-active,
.gl-fade-leave-active {
  transition: opacity 180ms cubic-bezier(0.2, 0, 0, 1);
}

.gl-fade-enter-from,
.gl-fade-leave-to {
  opacity: 0;
}

.gl-fade-leave-active {
  pointer-events: none;
}
</style>