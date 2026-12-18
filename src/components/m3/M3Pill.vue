<script setup>
import { computed } from "vue";

const props = defineProps({
  tone: { type: String, default: "neutral" },
  mono: { type: Boolean, default: false },
});

const safeTone = computed(() => {
  const t = props.tone || "neutral";
  if (t === "wait") return "neutral";
  return ["neutral", "ok", "bad", "warn", "accent", "tertiary"].includes(t) ? t : "neutral";
});
</script>

<template>
  <span class="m3-pill" :class="[`m3-pill--${safeTone}`, { 'm3-pill--mono': mono }]">
    <slot />
  </span>
</template>

<style scoped>
/* 状态标签：Label medium（12sp / 16sp / 0.5sp, Medium），tonal 容器对。 */
.m3-pill {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 24px;
  padding: 0 10px;
  border-radius: var(--r-md);
  background: var(--surface-container-highest);
  color: var(--on-surface-variant);
  font-size: 12px;
  line-height: 16px;
  font-weight: 500;
  letter-spacing: 0.02em;
  white-space: nowrap;
}

.m3-pill--ok {
  background: var(--ok-container);
  color: var(--on-ok-container);
}

.m3-pill--bad {
  background: var(--error-container);
  color: var(--on-error-container);
}

.m3-pill--warn {
  background: var(--warn-container);
  color: var(--on-warn-container);
}

.m3-pill--accent {
  background: var(--primary-container);
  color: var(--on-primary-container);
}

.m3-pill--neutral {
  background: var(--surface-container-highest);
  color: var(--on-surface-variant);
}

.m3-pill--tertiary {
  background: var(--tertiary-container);
  color: var(--on-tertiary-container);
}

.m3-pill--mono {
  font-family: var(--mono);
}
</style>