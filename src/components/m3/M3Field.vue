<script setup>
defineProps({
  label: { type: String, required: true },
  forId: { type: String, default: "" },
});
</script>

<template>
  <div class="m3-field">
    <label v-if="forId" class="m3-field__label" :for="forId">{{ label }}</label>
    <span v-else class="m3-field__label">{{ label }}</span>
    <slot />
  </div>
</template>

<style scoped>
.m3-field {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

/* Label medium: 12sp / 16sp / 0.5sp, Medium */
.m3-field__label {
  padding-left: 2px;
  font-size: 12px;
  line-height: 16px;
  font-weight: 500;
  letter-spacing: 0.03em;
  color: var(--on-surface-variant);
}
</style>