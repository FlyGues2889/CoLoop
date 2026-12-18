<script setup>
defineProps({
  selected: { type: Boolean, default: false },
  disabled: { type: Boolean, default: false },
  count: { type: [String, Number], default: null },
  /* Material Symbols 图标名；选中时按 M3 规范替换为 check */
  icon: { type: String, default: "" },
});
</script>

<template>
  <button
    type="button"
    class="m3-chip"
    :class="{ 'is-selected': selected }"
    :disabled="disabled"
    :aria-pressed="selected ? 'true' : 'false'"
  >
    <span v-if="selected" class="m3-chip__check msr-fill" aria-hidden="true">check</span>
    <span v-else-if="icon" class="m3-chip__icon msr" aria-hidden="true">{{ icon }}</span>
    <span class="m3-chip__label"><slot /></span>
    <span v-if="count !== null && count !== ''" class="m3-chip__count">{{ count }}</span>
  </button>
</template>

<style scoped>
/* From M3 Filter chip: 32dp height, 18dp leading check icon, unselected CornerSmall (8dp)
   outline, selected CornerFull + secondary-container, pressed shape CornerSmall。 */
.m3-chip {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 32px;
  padding: 0 14px;
  border: 1px solid var(--outline-variant);
  border-radius: var(--r-sm);
  background: transparent;
  color: var(--on-surface-variant);
  font-size: 13px;
  line-height: 20px;
  font-weight: 500;
  letter-spacing: 0.007em;
  white-space: nowrap;
  transition:
    background-color 140ms var(--ease-effects),
    color 140ms var(--ease-effects),
    border-color 140ms var(--ease-effects),
    border-radius var(--dur-spatial-fast) var(--ease-spatial-fast),
    opacity 140ms var(--ease-effects);
}

.m3-chip:hover:not(:disabled) {
  background: color-mix(in srgb, var(--on-surface) 8%, transparent);
  color: var(--on-surface);
}

.m3-chip.is-selected {
  border-color: transparent;
  border-radius: var(--r-full);
  background: var(--secondary-container);
  color: var(--on-secondary-container);
  font-weight: 600;
}

.m3-chip.is-selected:hover:not(:disabled) {
  background: color-mix(in srgb, var(--secondary-container) 90%, var(--on-secondary-container));
  color: var(--on-secondary-container);
}

.m3-chip:disabled {
  opacity: 0.38;
  pointer-events: none;
}

.m3-chip__check {
  flex: none;
  font-size: 18px;
  line-height: 1;
  animation: chip-check-in 220ms var(--ease-expressive-fast-spatial) both;
}

.m3-chip__icon {
  flex: none;
  font-size: 18px;
  line-height: 1;
  animation: chip-icon-in 180ms var(--ease-effects) both;
}

@keyframes chip-check-in {
  from {
    opacity: 0;
    transform: scale(0.4) rotate(-40deg);
  }
  to {
    opacity: 1;
    transform: none;
  }
}

@keyframes chip-icon-in {
  from {
    opacity: 0;
    transform: scale(0.8);
  }
  to {
    opacity: 1;
    transform: none;
  }
}

.m3-chip__count {
  margin-left: 2px;
  opacity: 0.72;
  font-weight: 500;
}
</style>