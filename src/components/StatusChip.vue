<script setup>
import { computed } from "vue";

/* 状态标签：M3 没有专门的 status chip，用非交互的 m3e-chip（elevated）承载，
   颜色走容器角色对（container / on-container），保持 M3 的 tonal 语义。 */
const props = defineProps({
  tone: { type: String, default: "neutral" },
  mono: { type: Boolean, default: false },
  /* 可选的图标名：只放图标的圆形状态标签用 */
  icon: { type: String, default: "" },
});

const TONES = {
  neutral: ["var(--surface-container-highest)", "var(--on-surface-variant)"],
  ok: ["var(--ok-container)", "var(--on-ok-container)"],
  bad: ["var(--error-container)", "var(--on-error-container)"],
  warn: ["var(--warn-container)", "var(--on-warn-container)"],
  accent: ["var(--primary-container)", "var(--on-primary-container)"],
  tertiary: ["var(--tertiary-container)", "var(--on-tertiary-container)"],
};

const vars = computed(() => {
  const [container, label] = TONES[props.tone] || TONES.neutral;
  return {
    "--m3e-elevated-chip-container-color": container,
    "--m3e-chip-label-text-color": label,
    "--m3e-chip-icon-color": label,
  };
});
</script>

<template>
  <m3e-chip class="status-chip" :class="{ mono }" variant="elevated" :style="vars">
    <span v-if="icon" class="material-symbols-rounded" slot="icon" aria-hidden="true">{{ icon }}</span>
    <slot />
  </m3e-chip>
</template>

<style scoped>
.status-chip {
  --m3e-chip-container-height: 24px;
  --m3e-chip-label-text-font-size: 12px;
  --m3e-chip-label-text-line-height: 16px;
  --m3e-chip-label-text-font-weight: 500;
  --m3e-chip-label-text-tracking: 0.02em;
  --m3e-chip-padding-start: 10px;
  --m3e-chip-padding-end: 10px;
  --m3e-elevated-chip-elevation: none;
  --m3e-elevated-chip-hover-elevation: none;
  max-width: 100%;
}

.status-chip.mono {
  --m3e-chip-label-text-font-size: 11.5px;
  font-family: var(--mono);
}
</style>
