<script setup>
defineProps({
  /* filled | tonal | outlined | text（M3 common button 的 color style） */
  variant: { type: String, default: "filled" },
  /* md = 40dp（M3 small button）；sm = 32dp（M3 XS button） */
  size: { type: String, default: "md" },
  icon: { type: String, default: "" },
  iconFilled: { type: Boolean, default: false },
  loading: { type: Boolean, default: false },
  disabled: { type: Boolean, default: false },
  type: { type: String, default: "button" },
});
</script>

<template>
  <button
    :type="type"
    class="m3-btn"
    :class="[`m3-btn--${variant}`, `m3-btn--${size}`]"
    :disabled="disabled || loading"
  >
    <span
      v-if="loading || icon"
      class="m3-btn__icon"
      :class="loading ? 'msr is-spinning' : iconFilled ? 'msr-fill' : 'msr'"
      aria-hidden="true"
    >{{ loading ? "progress_activity" : icon }}</span>
    <span class="m3-btn__label"><slot /></span>
  </button>
</template>

<style scoped>
/* From M3: 40dp default height, full round corner, 16dp leading/trailing space,
   20dp leading icon, 8dp icon-label gap; pressed shape morphs to CornerSmall (8dp).
   From M3 Expressive: emphasized label weight for the primary action. */
.m3-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  height: 40px;
  padding: 0 16px;
  border: 1px solid transparent;
  border-radius: var(--r-full);
  background: transparent;
  font-size: 14px;
  line-height: 20px;
  font-weight: 500;
  letter-spacing: 0.007em;
  white-space: nowrap;
  transition:
    background-color var(--dur-expressive-fast-effects) var(--ease-expressive-fast-effects),
    color var(--dur-expressive-fast-effects) var(--ease-expressive-fast-effects),
    border-color var(--dur-expressive-fast-effects) var(--ease-expressive-fast-effects),
    box-shadow var(--dur-expressive-fast-effects) var(--ease-expressive-fast-effects),
    border-radius var(--dur-expressive-fast-spatial) var(--ease-expressive-fast-spatial),
    opacity var(--dur-expressive-fast-effects) var(--ease-expressive-fast-effects);
}

.m3-btn:active:not(:disabled) {
  border-radius: var(--r-sm);
}

.m3-btn:disabled {
  opacity: 0.38;
  pointer-events: none;
}

.m3-btn__icon {
  flex: none;
  font-size: 20px;
  line-height: 1;
}

.m3-btn__icon.is-spinning {
  animation: m3-spin 1s linear infinite;
}

@keyframes m3-spin {
  to {
    transform: rotate(360deg);
  }
}

.m3-btn--sm {
  height: 32px;
  padding: 0 16px;
}

.m3-btn--filled {
  background: var(--primary);
  color: var(--on-primary);
  font-weight: 600;
}

.m3-btn--filled:hover:not(:disabled) {
  background: color-mix(in srgb, var(--primary) 90%, var(--on-primary));
  box-shadow: var(--elevation-1);
}

.m3-btn--tonal {
  background: var(--secondary-container);
  color: var(--on-secondary-container);
}

.m3-btn--tonal:hover:not(:disabled) {
  background: color-mix(in srgb, var(--secondary-container) 90%, var(--on-secondary-container));
  box-shadow: var(--elevation-1);
}

.m3-btn--outlined {
  border-color: var(--outline-variant);
  color: var(--on-surface-variant);
}

.m3-btn--outlined:hover:not(:disabled) {
  background: color-mix(in srgb, var(--on-surface) 8%, transparent);
  color: var(--on-surface);
}

.m3-btn--text {
  padding-left: 12px;
  padding-right: 12px;
  color: var(--primary);
}

.m3-btn--text:hover:not(:disabled) {
  background: color-mix(in srgb, var(--primary) 8%, transparent);
}

.m3-btn--text.m3-btn--sm {
  padding-left: 10px;
  padding-right: 10px;
}
</style>