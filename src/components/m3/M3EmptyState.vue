<script setup>
defineProps({
  title: { type: String, default: "" },
  sub: { type: String, default: "" },
  as: { type: String, default: "div" },
});
</script>

<template>
  <component :is="as" class="m3-empty">
    <p v-if="title || $slots.title" class="m3-empty__title">
      <slot name="title">{{ title }}</slot>
    </p>
    <p v-if="sub || $slots.sub" class="m3-empty__sub">
      <slot name="sub">{{ sub }}</slot>
    </p>
    <div v-if="$slots.default" class="m3-empty__actions">
      <slot />
    </div>
  </component>
</template>

<style scoped>
.m3-empty {
  padding: 32px 24px;
  border-radius: var(--r-md);
  background: var(--surface-container);
  text-align: center;
}

.m3-empty__title {
  margin: 0 0 6px;
  font-size: 20px;
  line-height: 28px;
  font-weight: 600;
  letter-spacing: 0;
}

.m3-empty__sub {
  margin: 0 auto;
  max-width: 420px;
  font-size: 13px;
  line-height: 20px;
  color: var(--on-surface-variant);
}

.m3-empty__actions {
  display: flex;
  justify-content: center;
  align-items: center;
  gap: 8px;
  margin-top: 16px;
  flex-wrap: wrap;
}
</style>