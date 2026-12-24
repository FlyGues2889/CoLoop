<script setup>
defineProps({
  title: { type: String, default: "" },
  sub: { type: String, default: "" },
  /* 占位图标（Material Symbols 名称） */
  icon: { type: String, default: "inbox" },
  /* 使用应用图标作为品牌标识（用于整页的首次使用 / 无项目空状态） */
  brand: { type: Boolean, default: false },
  /* 铺满页面可用高度并整体居中（用于整页空状态） */
  fill: { type: Boolean, default: false },
});
</script>

<template>
  <div class="empty" :class="{ 'is-fill': fill }">
    <img v-if="brand" class="empty-brand" src="/appIcon.svg" alt="" aria-hidden="true" />
    <span v-else class="material-symbols-rounded empty-icon" aria-hidden="true">{{ icon }}</span>
    <p v-if="title || $slots.title" class="empty-title">
      <slot name="title">{{ title }}</slot>
    </p>
    <p v-if="sub || $slots.sub" class="empty-sub">
      <slot name="sub">{{ sub }}</slot>
    </p>
    <div v-if="$slots.default" class="empty-actions">
      <slot />
    </div>
  </div>
</template>

<style scoped>
/* 空占位：不要底色卡片和圆形图标底，只留图标 + 一行说明 + 一行提示，整体退到次要色。 */
.empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 6px;
  padding: 20px 12px;
  text-align: center;
  color: var(--on-surface-variant);
}

.empty.is-fill {
  min-height: calc(100vh - 190px);
}

.empty-icon {
  font-size: 32px;
  color: var(--outline);
}

.empty-brand {
  width: 64px;
  height: 64px;
  flex: none;
  object-fit: contain;
}

.empty-title {
  margin: 0;
  font-size: 14px;
  line-height: 20px;
  font-weight: 500;
}

.empty-sub {
  margin: 0;
  max-width: 420px;
  font-size: 12px;
  line-height: 16px;
  opacity: 0.8;
}

.empty-actions {
  display: flex;
  justify-content: center;
  align-items: center;
  gap: 8px;
  margin-top: 12px;
  flex-wrap: wrap;
}
</style>
