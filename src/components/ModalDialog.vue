<script setup>
/* 统一弹窗骨架：头部与底部操作固定，仅中间内容滚动；
   内容溢出时在头/底分界处出现 1px 细分界线。 */
import { ref, onMounted, onUnmounted, nextTick } from "vue";

const props = defineProps({
  title: { type: String, default: "" },
  subtitle: { type: String, default: "" },
  width: { type: Number, default: 640 },
  closable: { type: Boolean, default: true },
  ariaLabel: { type: String, default: "" },
});
const emit = defineEmits(["close"]);

const bodyEl = ref(null);
const atTop = ref(true);
const atEnd = ref(true);
let ro = null;

function measure() {
  const el = bodyEl.value;
  if (!el) return;
  atTop.value = el.scrollTop <= 1;
  atEnd.value = el.scrollTop + el.clientHeight >= el.scrollHeight - 1;
}

function onKey(e) {
  if (e.key === "Escape" && props.closable) emit("close");
}

onMounted(async () => {
  window.addEventListener("keydown", onKey);
  await nextTick();
  measure();
  if (typeof ResizeObserver !== "undefined" && bodyEl.value) {
    ro = new ResizeObserver(() => measure());
    ro.observe(bodyEl.value);
    if (bodyEl.value.firstElementChild) ro.observe(bodyEl.value.firstElementChild);
  }
});

onUnmounted(() => {
  window.removeEventListener("keydown", onKey);
  if (ro) ro.disconnect();
});
</script>

<template>
  <div class="md-overlay" @click.self="closable && emit('close')">
    <section
      class="md"
      :style="{ width: width + 'px' }"
      role="dialog"
      aria-modal="true"
      :aria-label="ariaLabel || title"
    >
      <header class="md-head" :class="{ 'has-edge': !atTop }">
        <div class="md-head-text">
          <h2 class="md-title">{{ title }}</h2>
          <p v-if="subtitle" class="md-sub">{{ subtitle }}</p>
          <slot name="head" />
        </div>
        <slot name="head-actions" />
        <button v-if="closable" class="md-x" aria-label="关闭" @click="emit('close')">
          <span class="msr" aria-hidden="true">close</span>
        </button>
      </header>

      <div ref="bodyEl" class="md-body" @scroll.passive="measure">
        <slot />
      </div>

      <footer v-if="$slots.foot" class="md-foot" :class="{ 'has-edge': !atEnd }">
        <slot name="foot" />
      </footer>
    </section>
  </div>
</template>

<style scoped>
.md-overlay {
  position: fixed;
  inset: 0;
  z-index: 50;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 24px;
  background: var(--scrim-color);
}

.md {
  position: relative;
  max-width: 100%;
  max-height: calc(100vh - 72px);
  display: flex;
  flex-direction: column;
  min-height: 0;
  background: var(--surface-container-high);
  border-radius: var(--r-2xl);
  box-shadow: var(--elevation-3);
  animation: md-in var(--dur-spatial-fast) var(--ease-spatial-fast) both;
  overflow: hidden;
}

@keyframes md-in {
  from {
    opacity: 0;
    transform: scale(0.94);
  }
  to {
    opacity: 1;
    transform: none;
  }
}

/* 头尾固定，分界线只在内容溢出对应侧时出现 */
.md-head {
  flex: none;
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 22px 24px 14px;
  box-shadow: inset 0 -1px 0 transparent;
  transition: box-shadow var(--dur-effects) var(--ease-effects);
}

.md-head.has-edge {
  box-shadow: inset 0 -1px 0 var(--outline-variant);
}

.md-head-text {
  flex: 1;
  min-width: 0;
}

.md-title {
  margin: 0;
  font-size: 22px;
  line-height: 28px;
  font-weight: 500;
  letter-spacing: 0;
}

.md-sub {
  margin: 4px 0 0;
  font-size: 13px;
  line-height: 18px;
  color: var(--on-surface-variant);
}

.md-x {
  flex: none;
  width: 36px;
  height: 36px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: none;
  border-radius: 50%;
  background: transparent;
  color: var(--on-surface-variant);
  transition: background var(--dur-effects) var(--ease-effects),
    color var(--dur-effects) var(--ease-effects);
}

.md-x:hover {
  background: var(--surface-container-highest);
  color: var(--on-surface);
}

.md-body {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  padding: 4px 24px 20px;
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.md-foot {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
  padding: 14px 24px 18px;
  box-shadow: inset 0 1px 0 transparent;
  transition: box-shadow var(--dur-effects) var(--ease-effects);
}

.md-foot.has-edge {
  box-shadow: inset 0 1px 0 var(--outline-variant);
}
</style>