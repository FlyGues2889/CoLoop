<script setup>
defineProps({
  selected: { type: Boolean, default: false },
});
const emit = defineEmits(["click"]);

function onKey(e) {
  // 卡片内的图标按钮自己处理键盘事件，不触发选中
  if (e.target !== e.currentTarget) return;
  if (e.key === "Enter" || e.key === " ") {
    e.preventDefault();
    emit("click", e);
  }
}
</script>

<template>
  <div
    class="m3-list-item"
    :class="{ 'is-selected': selected }"
    role="button"
    tabindex="0"
    @click="emit('click', $event)"
    @keydown.enter="onKey"
    @keydown.space="onKey"
  >
    <span class="m3-li-top">
      <span class="m3-li-title"><slot name="title" /></span>
      <span class="m3-li-spacer"></span>
      <slot name="trailing" />
    </span>
    <span v-if="$slots.meta" class="m3-li-meta"><slot name="meta" /></span>
  </div>
</template>

<style scoped>
/* From M3 expressive List tokens: item expressive shape rest 4dp → hover 12dp →
   selected 16dp; selected container = secondary-container / on-secondary-container。 */
.m3-list-item {
  display: flex;
  flex-direction: column;
  gap: 5px;
  width: 100%;
  padding: 12px 14px;
  border: none;
  border-radius: var(--r-sm);
  background: var(--surface-container);
  color: var(--on-surface);
  text-align: left;
  transition:
    background-color var(--dur-expressive-fast-effects) var(--ease-expressive-fast-effects),
    color var(--dur-expressive-fast-effects) var(--ease-expressive-fast-effects),
    border-radius var(--dur-expressive-fast-spatial) var(--ease-expressive-fast-spatial);
}

.m3-list-item:hover {
  background: var(--surface-container-high);
  border-radius: var(--r-md);
}

.m3-list-item.is-selected {
  background: var(--secondary-container);
  color: var(--on-secondary-container);
  border-radius: var(--r-lg);
}

.m3-li-top {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.m3-li-title {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 14px;
  line-height: 20px;
  font-weight: 600;
}

.m3-li-spacer {
  flex: 1;
  min-width: 0;
}

.m3-li-meta {
  display: flex;
  align-items: center;
  gap: 5px;
  min-width: 0;
  overflow: hidden;
  white-space: nowrap;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.m3-list-item.is-selected .m3-li-meta {
  color: var(--on-secondary-container);
  opacity: 0.78;
}
</style>