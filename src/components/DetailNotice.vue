<script setup>
/* 详情页提示条：统一用 m3e-list + m3e-list-item 承载图标、标题、说明与操作，
   不再手写提示条 DOM；进度、成功、警告、失败与可关闭状态都走这一套。 */
defineProps({
  tone: { type: String, default: "info" },
  icon: { type: String, default: "info" },
  title: { type: String, default: "" },
  detail: { type: String, default: "" },
  busy: { type: Boolean, default: false },
  dismissible: { type: Boolean, default: false },
});
defineEmits(["dismiss"]);
</script>

<template>
  <m3e-list variant="segmented" class="detail-notice" :class="tone" role="status" aria-live="polite">
    <m3e-list-item>
      <span
        slot="leading"
        class="material-symbols-rounded notice-icon"
        :class="{ spin: busy }"
        aria-hidden="true"
      >{{ icon }}</span>
      <span class="notice-title">{{ title }}</span>
      <span v-if="detail" slot="supporting-text" class="notice-detail">{{ detail }}</span>
      <span v-if="$slots.action || dismissible" slot="trailing" class="notice-actions">
        <slot name="action" />
        <m3e-icon-button
          v-if="dismissible && !busy"
          variant="text"
          size="extra-small"
          aria-label="关闭状态提示"
          title="关闭"
          @click="$emit('dismiss')"
        >
          <span class="material-symbols-rounded" aria-hidden="true">close</span>
        </m3e-icon-button>
      </span>
    </m3e-list-item>
  </m3e-list>
</template>

<style scoped>
.detail-notice {
  flex: none;
  width: 100%;
  min-width: 0;
  --m3e-list-block-padding: 0px;
  --m3e-segmented-list-item-container-color: var(--surface-container-high, var(--well));
  --m3e-list-item-padding-inline: 12px;
  --m3e-list-item-padding-block: 8px;
}

.detail-notice.bad {
  --m3e-list-item-leading-color: var(--error);
}

.detail-notice.warn {
  --m3e-list-item-leading-color: var(--tertiary, #7a5900);
}

.detail-notice.ok,
.detail-notice.info {
  --m3e-list-item-leading-color: var(--primary);
}

.notice-icon {
  font-size: 20px;
  line-height: 1;
}

.notice-title {
  display: block;
  min-width: 0;
  font-weight: 500;
  overflow-wrap: anywhere;
}

.notice-detail {
  display: block;
  margin: 0;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
  user-select: text;
}

.notice-actions {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  flex: none;
}
</style>