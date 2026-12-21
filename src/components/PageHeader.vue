<script setup>
defineProps({
  title: { type: String, required: true },
});
</script>

<template>
  <header class="page-head">
    <m3e-heading variant="headline"  size="medium" level="1" emphasized>{{ title }}</m3e-heading>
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

.page-actions {
  display: flex;
  align-items: center;
  gap: 8px;
}
</style>
