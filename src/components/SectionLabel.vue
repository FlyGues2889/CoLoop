<script setup>
defineProps({
  title: { type: String, default: "" },
});
</script>

<template>
  <div class="section-label">
    <m3e-heading variant="title" size="small" level="2" class="section-text">
      <slot>{{ title }}</slot>
    </m3e-heading>
    <div v-if="$slots.trailing" class="section-trailing">
      <slot name="trailing" />
    </div>
  </div>
</template>

<style scoped>
.section-label {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  margin: 22px 4px 8px;
  color: var(--on-surface-variant);
}

.section-text {
  min-width: 0;
  color: var(--on-surface-variant);
}

.section-trailing {
  display: flex;
  align-items: center;
  gap: 8px;
  flex: none;
}
</style>
