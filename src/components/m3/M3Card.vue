<script setup>
defineProps({
  as: { type: String, default: "section" },
  /* filled | outlined | elevated（M3 card 三种官方变体） */
  variant: { type: String, default: "filled" },
  pad: { type: String, default: "16px" },
});
</script>

<template>
  <component :is="as" class="m3-card" :class="`m3-card--${variant}`" :style="{ padding: pad }">
    <slot />
  </component>
</template>

<style scoped>
/* From M3 cards (Compose tokens): CornerMedium 12dp, 16dp padding;
   filled card = surface-container-highest, outlined card = surface + outline-variant,
   elevated card = surface-container-low + Level 1 elevation。 */
.m3-card {
  border-radius: var(--r-md);
}

.m3-card--filled {
  background: var(--surface-container-highest);
}

.m3-card--outlined {
  background: var(--surface);
  box-shadow: inset 0 0 0 1px var(--outline-variant);
}

.m3-card--elevated {
  background: var(--surface-container-low);
  box-shadow: var(--elevation-1);
}
</style>