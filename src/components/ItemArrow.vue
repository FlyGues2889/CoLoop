<script setup>
/* 列表内可跳转 / 展开的 action-item 尾部箭头提示：纯视觉提示，不拦截点击，由整项承担交互。 */
</script>

<template>
  <span class="item-arrow" aria-hidden="true">
    <span class="material-symbols-rounded">chevron_right</span>
  </span>
</template>

<style scoped>
.item-arrow {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  border-radius: var(--r-full);
  background: var(--surface-container-high);
  color: var(--on-surface-variant);
  pointer-events: none;
  user-select: none;
  transition:
    background var(--spring-effects),
    color var(--spring-effects);
}

.item-arrow .material-symbols-rounded {
  font-size: 18px;
  line-height: 1;
}
</style>

<style>
/* 父级可点击项悬停 / 聚焦 / 选中时联动高亮箭头 */
.nav-item:hover .item-arrow,
.nav-item:focus-visible .item-arrow,
.nav-item:focus-within .item-arrow {
  background: var(--primary-container);
  color: var(--on-primary-container);
}

.nav-item[selected] .item-arrow,
.nav-item[aria-selected="true"] .item-arrow,
.nav-item[aria-pressed="true"] .item-arrow,
.nav-item.selected .item-arrow {
  background: color-mix(in srgb, var(--on-secondary-container) 12%, transparent);
  color: var(--on-secondary-container);
}
</style>