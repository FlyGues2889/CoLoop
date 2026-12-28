<script setup>
import { computed } from "vue";

/* 状态标签：M3 没有专门的 status chip，用非交互的 m3e-chip（elevated）承载，
   颜色走容器角色对（container / on-container），保持 M3 的 tonal 语义。
   plain 模式用于任务 / 分支界面的状态徽标：去掉底色，只留按语义着色的图标（可带文字）。 */
const props = defineProps({
  tone: { type: String, default: "neutral" },
  mono: { type: Boolean, default: false },
  /* 可选的图标名（Material Symbols） */
  icon: { type: String, default: "" },
  /* 无底色：不渲染 chip 背景，只显示着色图标 */
  plain: { type: Boolean, default: false },
  /* 紧凑徽标（配 plain 用）：按语义色给底色的小圆角标签，用在列表 meta 行等次要信息位 */
  badge: { type: Boolean, default: false },
});

const TONES = {
  neutral: ["var(--surface-container-highest)", "var(--on-surface-variant)"],
  ok: ["var(--ok-container)", "var(--on-ok-container)"],
  bad: ["var(--error-container)", "var(--on-error-container)"],
  warn: ["var(--warn-container)", "var(--on-warn-container)"],
  wait: ["var(--warn-container)", "var(--on-warn-container)"],
  accent: ["var(--primary-container)", "var(--on-primary-container)"],
  tertiary: ["var(--tertiary-container)", "var(--on-tertiary-container)"],
};

/* 无底色时直接落在 surface 上：取各语义色在亮 / 暗主题下都有足够对比度的那一级 */
const ICON_COLORS = {
  neutral: "var(--on-surface-variant)",
  ok: "var(--ok)",
  bad: "var(--error)",
  warn: "var(--warn)",
  wait: "var(--warn)",
  accent: "var(--primary)",
  tertiary: "var(--tertiary)",
};

const vars = computed(() => {
  const [container, label] = TONES[props.tone] || TONES.neutral;
  return {
    "--m3e-elevated-chip-container-color": container,
    "--m3e-chip-label-text-color": label,
    "--m3e-chip-icon-color": label,
  };
});

const plainVars = computed(() => {
  const [container, label] = TONES[props.tone] || TONES.neutral;
  return {
    "--status-icon-color": ICON_COLORS[props.tone] || ICON_COLORS.neutral,
    "--status-badge-bg": container,
    "--status-badge-fg": label,
  };
});
</script>

<template>
  <span
    v-if="plain"
    class="status-plain"
    :class="{ mono, 'has-label': !!$slots.default, badge }"
    :style="plainVars"
  >
    <span v-if="icon" class="material-symbols-rounded status-plain-icon" aria-hidden="true">{{ icon }}</span>
    <span v-if="$slots.default" class="status-plain-label"><slot /></span>
  </span>
  <m3e-chip v-else class="status-chip" :class="{ mono }" variant="elevated" :style="vars">
    <span v-if="icon" class="material-symbols-rounded" slot="icon" aria-hidden="true">{{ icon }}</span>
    <slot />
  </m3e-chip>
</template>

<style scoped>
.status-chip {
  --m3e-chip-container-height: 26px;
  --m3e-chip-label-text-font-size: 12px;
  --m3e-chip-label-text-line-height: 16px;
  --m3e-chip-label-text-font-weight: 500;
  --m3e-chip-label-text-tracking: 0.03em;
  /* 胶囊内边距：留足呼吸空间，避免文字贴边 */
  --m3e-chip-padding-start: 14px;
  --m3e-chip-padding-end: 14px;
  --m3e-chip-with-icon-padding-start: 10px;
  --m3e-chip-with-icon-padding-end: 10px;
  --m3e-elevated-chip-elevation: none;
  --m3e-elevated-chip-hover-elevation: none;
  max-width: 100%;
}

.status-chip.mono {
  --m3e-chip-label-text-font-size: 12px;
  font-family: var(--mono);
}

/* 无底色状态图标：颜色只由图标承载，尺寸固定便于列表行对齐 */
.status-plain {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  flex: none;
  min-width: 22px;
  min-height: 22px;
  color: var(--status-icon-color, var(--on-surface-variant));
  font-size: 12px;
  line-height: 16px;
  font-weight: 500;
  letter-spacing: 0.02em;
  white-space: nowrap;
}

.status-plain-icon {
  font-size: 20px;
  color: inherit;
}

.status-plain.has-label {
  min-width: 0;
}

.status-plain-label {
  color: inherit;
}

.status-plain.mono {
  font-family: var(--mono);
}

/* 紧凑徽标：语义色底 + 同容器上的文字/图标色，尺寸与列表里的合同徽标对齐（18px 高、6px 圆角内边距） */
.status-plain.badge {
  gap: 2px;
  min-width: 0;
  min-height: 18px;
  padding: 0 6px;
  border-radius: var(--r-sm);
  background: var(--status-badge-bg, var(--surface-container-highest));
  color: var(--status-badge-fg, var(--on-surface-variant));
  line-height: 18px;
  white-space: nowrap;
}

.status-plain.badge .status-plain-icon {
  font-size: 13px;
}
</style>