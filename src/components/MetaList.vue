<script setup>
defineProps({
  /* [{ k, v, mono?, title? }] */
  items: { type: Array, default: () => [] },
  labelWidth: { type: String, default: "78px" },
});
</script>

<template>
  <div class="meta-list" :style="{ '--m3-kv-label': labelWidth }">
    <div v-for="(it, i) in items" :key="i" class="meta-row">
      <span class="meta-k">{{ it.k }}</span>
      <span class="meta-v" :class="{ mono: it.mono }" :title="it.title || undefined">{{ it.v }}</span>
    </div>
  </div>
</template>

<style scoped>
.meta-list {
  display: flex;
  flex-direction: column;
  gap: 5px;
  font-size: 12px;
  line-height: 16px;
}

.meta-row {
  display: grid;
  grid-template-columns: var(--m3-kv-label, 78px) minmax(0, 1fr);
  gap: 10px;
  align-items: start;
}

.meta-k {
  color: var(--on-surface-variant);
}

.meta-v {
  color: var(--on-surface);
  word-break: break-all;
  user-select: text;
}
</style>
