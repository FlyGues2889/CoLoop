<script setup>
defineProps({
  title: { type: String, required: true },
});
</script>

<template>
  <header class="m3-page-head">
    <h1>{{ title }}</h1>
    <div v-if="$slots.actions" class="m3-page-actions">
      <slot name="actions" />
    </div>
  </header>
</template>

<style scoped>
.m3-page-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  margin-bottom: 20px;
}

.m3-page-head h1 {
  margin: 0;
  font-size: 28px;
  line-height: 36px;
  font-weight: 500;
  letter-spacing: 0;
}

.m3-page-actions {
  display: flex;
  align-items: center;
  gap: 8px;
}
</style>