<script setup>
defineProps({
  show: { type: Boolean, default: false },
  label: { type: String, default: "加载中…" },
  /* 覆盖所在容器而非整块内容区时为 true（父容器需自行设置 position: relative） */
  local: { type: Boolean, default: false },
});
</script>

<template>
  <!-- 视图根节点带 page-in / view 过渡的 transform，fixed 会被它当成包含块而错位；
       所以非局部遮罩统一 Teleport 到内容区的舞台层（.stage），绝对定位铺满它。 -->
  <Teleport to=".stage" :disabled="local" defer>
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
  </Teleport>
</template>

<style scoped>
/* 加载遮罩参考 pystudio 的 loadingModal：不透明 surface 铺满内容区，
   中间一个 contained 指示器，状态文字在下方；不用半透明遮罩 + 悬浮卡片。 */
.loading-overlay {
  position: absolute;
  inset: 0;
  z-index: 30;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 20px;
  background: var(--surface);
}

.loading-overlay.is-local {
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