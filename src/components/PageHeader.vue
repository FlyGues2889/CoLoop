<script setup>
defineProps({
  title: { type: String, required: true },
  subtitle: { type: String, default: "" },
});
</script>

<template>
  <header class="page-head">
    <div class="page-heading">
      <m3e-heading variant="headline" size="medium" level="1" emphasized>{{ title }}</m3e-heading>
      <p v-if="subtitle" class="page-sub">{{ subtitle }}</p>
    </div>
    <div v-if="$slots.actions" class="page-actions">
      <slot name="actions" />
    </div>
  </header>
</template>

<style scoped>
.page-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  margin-bottom: 20px;
}

.page-heading {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.page-sub {
  margin: 0;
  font-size: 13px;
  line-height: 18px;
  color: var(--on-surface-variant);
}

.page-actions {
  display: flex;
  align-items: center;
  gap: 8px;
}
</style>