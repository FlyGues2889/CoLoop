<script setup>
defineProps({
  icon: { type: String, required: true },
  label: { type: String, required: true },
  /* standard | tonal | filled | outlined */
  variant: { type: String, default: "standard" },
  /* sm = 40dp（M3 small icon button）；xs = 32dp（extra small） */
  size: { type: String, default: "sm" },
  iconFilled: { type: Boolean, default: false },
  disabled: { type: Boolean, default: false },
  loading: { type: Boolean, default: false },
});
</script>

<template>
  <button
    type="button"
    class="m3-icon-btn"
    :class="[`m3-icon-btn--${variant}`, `m3-icon-btn--${size}`]"
    :aria-label="label"
    :aria-busy="loading ? 'true' : undefined"
    :title="label"
    :disabled="disabled || loading"
  >
    <span
      class="m3-icon-btn__icon"
      :class="[iconFilled && !loading ? 'msr-fill' : 'msr', { 'is-spinning': loading }]"
      aria-hidden="true"
    >{{ loading ? "progress_activity" : icon }}</span>
  </button>
</template>

<style scoped>
/* From M3 icon button tokens: small 40dp / icon 24dp; extra small 32dp / icon 20dp;
   round at rest, CornerSmall (8dp) when pressed. */
.m3-icon-btn {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 40px;
  height: 40px;
  padding: 0;
  border: none;
  border-radius: var(--r-full);
  background: transparent;
  color: var(--on-surface-variant);
  transition:
    background-color var(--dur-expressive-fast-effects) var(--ease-expressive-fast-effects),
    color var(--dur-expressive-fast-effects) var(--ease-expressive-fast-effects),
    border-radius var(--dur-expressive-fast-spatial) var(--ease-expressive-fast-spatial);
}

.m3-icon-btn:active:not(:disabled) {
  border-radius: var(--r-sm);
}

.m3-icon-btn:disabled {
  opacity: 0.38;
  pointer-events: none;
}

.m3-icon-btn--xs {
  width: 32px;
  height: 32px;
}

.m3-icon-btn__icon {
  font-size: 24px;
  line-height: 1;
}

.m3-icon-btn--xs .m3-icon-btn__icon {
  font-size: 20px;
}

.m3-icon-btn__icon.is-spinning {
  animation: m3-icon-spin 0.9s linear infinite;
}

@keyframes m3-icon-spin {
  to {
    transform: rotate(360deg);
  }
}

@media (prefers-reduced-motion: reduce) {
  .m3-icon-btn__icon.is-spinning {
    animation: none;
  }
}

.m3-icon-btn--standard:hover:not(:disabled) {
  background: color-mix(in srgb, var(--on-surface-variant) 8%, transparent);
  color: var(--on-surface);
}

.m3-icon-btn--tonal {
  background: var(--secondary-container);
  color: var(--on-secondary-container);
}

.m3-icon-btn--tonal:hover:not(:disabled) {
  background: color-mix(in srgb, var(--secondary-container) 90%, var(--on-secondary-container));
}

.m3-icon-btn--filled {
  background: var(--primary);
  color: var(--on-primary);
}

.m3-icon-btn--filled:hover:not(:disabled) {
  background: color-mix(in srgb, var(--primary) 90%, var(--on-primary));
}

.m3-icon-btn--outlined {
  border: 1px solid var(--outline-variant);
  color: var(--on-surface-variant);
}

.m3-icon-btn--outlined:hover:not(:disabled) {
  background: color-mix(in srgb, var(--on-surface-variant) 8%, transparent);
}
</style>