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
/* 空占位参考 pystudio 的 emptyState：不要底色卡片和圆形图标底，
   只留图标 + 一行说明 + 一行提示，整体退到次要色。 */
.m3-empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 6px;
  padding: 20px 12px;
  text-align: center;
  color: var(--on-surface-variant);
}

.m3-empty--fill {
  min-height: calc(100vh - 190px);
}

.m3-empty__icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: var(--outline);
}

.m3-empty__icon .msr {
  font-size: 32px;
  line-height: 1;
}

.m3-empty__title {
  margin: 0;
  font-size: 13px;
  line-height: 1.6;
}

.m3-empty__sub {
  margin: 0;
  max-width: 420px;
  font-size: 12px;
  line-height: 1.5;
  opacity: 0.8;
}

.m3-empty__actions {
  display: flex;
  justify-content: center;
  align-items: center;
  gap: 8px;
  margin-top: 12px;
  flex-wrap: wrap;
}
</style>
