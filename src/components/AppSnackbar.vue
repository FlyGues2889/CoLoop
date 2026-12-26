<script setup>
import { nextTick, onBeforeUnmount, onMounted, ref } from "vue";

/* 全局 Snackbar：统一底部居中展示，不提供关闭按钮，自动消失。
   左侧按钮插槽 #leading 可放操作按钮；默认由 App.vue 按消息类型展示图标。 */
const props = defineProps({
  kind: { type: String, default: "info" },
  message: { type: String, default: "" },
  duration: { type: Number, default: 5000 },
});

const emit = defineEmits(["close"]);
const host = ref(null);
let timer = 0;

onMounted(async () => {
  await nextTick();
  const el = host.value;
  if (el && typeof el.showPopover === "function") {
    try {
      if (!el.matches(":popover-open")) el.showPopover();
    } catch (_) {}
  }
  timer = setTimeout(() => emit("close"), Math.max(1200, props.duration));
});

onBeforeUnmount(() => {
  clearTimeout(timer);
});
</script>

<template>
  <div
    ref="host"
    popover="manual"
    class="snackbar-host"
    :class="kind"
    :role="kind === 'info' ? 'status' : 'alert'"
    aria-live="polite"
  >
    <div class="snackbar" :class="kind">
      <span v-if="$slots.leading" class="snackbar-leading"><slot name="leading" /></span>
      <span
        v-if="kind === 'warn' || kind === 'error'"
        class="material-symbols-rounded snackbar-icon"
        aria-hidden="true"
      >{{ kind === "warn" ? "warning" : "error" }}</span>
      <span class="snackbar-text"><slot>{{ message }}</slot></span>
    </div>
  </div>
</template>

<style scoped>
.snackbar-host {
  position: fixed;
  inset: auto;
  left: 50%;
  bottom: 24px;
  margin: 0;
  padding: 0;
  border: 0;
  background: transparent;
  box-shadow: none;
  overflow: visible;
  width: max-content;
  max-width: min(560px, calc(100vw - 24px));
  transform: translateX(-50%);
  z-index: 10000;
}

.snackbar {
  display: flex;
  align-items: center;
  gap: 8px;
  min-height: 48px;
  padding: 10px 16px;
  border-radius: var(--r-lg, 16px);
  background: var(--inverse-surface);
  color: var(--inverse-on-surface);
  font-size: 13px;
  line-height: 20px;
  font-weight: 500;
  box-shadow: var(--elevation-2, 0 4px 14px rgba(0, 0, 0, 0.22));
  animation: snackbar-in 0.18s ease-out;
}

.snackbar.error {
  background: var(--error-container);
  color: var(--on-error-container);
}

.snackbar.warn {
  background: var(--warn-container);
  color: var(--on-warn-container);
}

.snackbar-leading {
  flex: none;
  display: inline-flex;
  align-items: center;
}

.snackbar-leading :slotted(m3e-button),
.snackbar-leading :slotted(button),
.snackbar-leading :slotted(m3e-icon-button) {
  --m3e-text-button-label-text-color: inherit;
  --m3e-text-button-hover-label-text-color: inherit;
  --m3e-text-button-focus-label-text-color: inherit;
  --m3e-text-button-pressed-label-text-color: inherit;
  flex: none;
}

.snackbar-icon {
  font-size: 20px;
  line-height: 1;
  flex: none;
}

.snackbar-text {
  min-width: 0;
  overflow-wrap: anywhere;
}

@keyframes snackbar-in {
  from {
    opacity: 0;
    transform: translateY(8px);
  }
  to {
    opacity: 1;
    transform: none;
  }
}

@media (prefers-reduced-motion: reduce) {
  .snackbar {
    animation: none;
  }
}
</style>