<script setup>
defineProps({
  title: { type: String, default: "" },
  sub: { type: String, default: "" },
  /* 占位图标（Material Symbols 名称）；默认使用收件箱占位 */
  icon: { type: String, default: "inbox" },
  as: { type: String, default: "div" },
  /* 占满页面可用高度并整体居中（用于整页空状态） */
  fill: { type: Boolean, default: false },
});
</script>

<template>
  <component :is="as" class="m3-empty" :class="{ 'm3-empty--fill': fill }">
    <span class="m3-empty__icon" aria-hidden="true">
      <span class="msr">{{ icon }}</span>
    </span>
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
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  padding: 40px 24px;
  border-radius: var(--r-2xl);
  background: var(--surface-container);
  text-align: center;
}

.m3-empty--fill {
  min-height: calc(100vh - 190px);
}

.m3-empty__icon {
  width: 64px;
  height: 64px;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  margin-bottom: 18px;
  border-radius: var(--r-full);
  background: var(--primary-container);
  color: var(--on-primary-container);
}

.m3-empty__icon .msr {
  font-size: 32px;
  line-height: 1;
}

.m3-empty__title {
  margin: 0;
  font-size: 20px;
  line-height: 28px;
  font-weight: 600;
  letter-spacing: 0;
}

.m3-empty__sub {
  margin: 8px auto 0;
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
  margin-top: 20px;
  flex-wrap: wrap;
}
</style>