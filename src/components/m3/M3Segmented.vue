<script setup>
defineProps({
  modelValue: { type: [String, Number], default: "" },
  /* [{ value, label, icon? }] */
  options: { type: Array, default: () => [] },
  ariaLabel: { type: String, default: "" },
});

const emit = defineEmits(["update:modelValue"]);
</script>

<template>
  <div class="m3-connected-group" role="tablist" :aria-label="ariaLabel || undefined">
    <button
      v-for="o in options"
      :key="o.value"
      type="button"
      role="tab"
      class="m3-connected-group__item"
      :class="{ 'is-selected': modelValue === o.value }"
      :aria-selected="modelValue === o.value"
      @click="emit('update:modelValue', o.value)"
    >
      <span
        v-if="o.icon"
        class="m3-connected-group__icon"
        :class="modelValue === o.value ? 'msr-fill' : 'msr'"
        aria-hidden="true"
      >{{ o.icon }}</span>
      <span>{{ o.label }}</span>
    </button>
  </div>
</template>

<style scoped>
/* M3 Expressive connected button group（替代不再推荐的 segmented button）：
   40dp 容器高、2dp 间距与内边距、外轮廓 full、未选中内项 8dp、选中项 full 形状。 */
.m3-connected-group {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  height: 40px;
  padding: 2px;
  border-radius: var(--r-full);
  background: var(--surface-container);
}

.m3-connected-group__item {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  height: 36px;
  padding: 0 18px;
  border: none;
  border-radius: var(--r-sm);
  background: transparent;
  color: var(--on-surface-variant);
  font-size: 14px;
  line-height: 20px;
  font-weight: 500;
  letter-spacing: 0.007em;
  transition:
    background-color var(--dur-expressive-fast-effects) var(--ease-expressive-fast-effects),
    color var(--dur-expressive-fast-effects) var(--ease-expressive-fast-effects),
    border-radius var(--dur-expressive-fast-spatial) var(--ease-expressive-fast-spatial);
}

.m3-connected-group__item:hover:not(.is-selected) {
  background: color-mix(in srgb, var(--on-surface) 8%, transparent);
  color: var(--on-surface);
}

.m3-connected-group__item.is-selected {
  border-radius: var(--r-full);
  background: var(--secondary-container);
  color: var(--on-secondary-container);
  font-weight: 600;
}

.m3-connected-group__icon {
  font-size: 18px;
  transition: transform var(--dur-spatial-fast) var(--ease-spatial-fast);
}

.m3-connected-group__item:active .m3-connected-group__icon {
  transform: scale(0.88);
}
</style>