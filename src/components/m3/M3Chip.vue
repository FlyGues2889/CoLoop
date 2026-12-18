<script setup>
defineProps({
  selected: { type: Boolean, default: false },
  disabled: { type: Boolean, default: false },
  count: { type: [String, Number], default: null },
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
    <span v-if="selected" class="m3-chip__check msr-fill" aria-hidden="true">done</span>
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
    background-color var(--dur-expressive-fast-effects) var(--ease-expressive-fast-effects),
    color var(--dur-expressive-fast-effects) var(--ease-expressive-fast-effects),
    border-color var(--dur-expressive-fast-effects) var(--ease-expressive-fast-effects),
    border-radius var(--dur-expressive-fast-spatial) var(--ease-expressive-fast-spatial),
    opacity var(--dur-expressive-fast-effects) var(--ease-expressive-fast-effects);
}

.m3-chip:hover:not(:disabled) {
  background: color-mix(in srgb, var(--on-surface) 8%, transparent);
  color: var(--on-surface);
}

.m3-chip:active:not(:disabled) {
  border-radius: var(--r-sm);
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
}

.m3-chip__count {
  margin-left: 2px;
  opacity: 0.72;
  font-weight: 500;
}
</style>