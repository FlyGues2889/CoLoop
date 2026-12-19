<script setup>
defineProps({
  /* [{ k, v, mono? }] */
  items: { type: Array, default: () => [] },
  labelWidth: { type: String, default: "78px" },
});
</script>

<template>
  <div class="m3-meta-list" :style="{ '--m3-kv-label': labelWidth }">
    <div v-for="(it, i) in items" :key="i" class="m3-meta-row">
      <span class="m3-meta-k">{{ it.k }}</span>
      <span class="m3-meta-v" :class="{ mono: it.mono }" :title="it.title || undefined">{{ it.v }}</span>
    </div>
  </div>
</template>

<style scoped>
.m3-meta-list {
  display: flex;
  flex-direction: column;
  gap: 5px;
  font-size: 12.5px;
  line-height: 18px;
}

.m3-meta-row {
  display: grid;
  grid-template-columns: var(--m3-kv-label, 78px) 1fr;
  gap: 10px;
  align-items: start;
}

.m3-meta-k {
  color: var(--on-surface-variant);
}

.m3-meta-v {
  color: var(--on-surface);
  word-break: break-all;
  user-select: text;
}
</style>