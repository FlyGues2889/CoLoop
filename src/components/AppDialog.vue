<script setup>
import { computed, onMounted, ref, watch } from "vue";

/* m3e-dialog 的 open 属性只做状态标记，真正的开合要走 show() / hide()。
   这里把外部的 v-model:open 翻译成命令式调用，并把组件自己的关闭（ESC、遮罩、关闭按钮）回传出去。 */
const props = defineProps({
  open: { type: Boolean, default: false },
  dismissible: { type: Boolean, default: false },
  alert: { type: Boolean, default: false },
  disableClose: { type: Boolean, default: false },
  minWidth: { type: String, default: "" },
  maxWidth: { type: String, default: "560px" },
  /* 弹窗内容区的最大高度上限；实际高度还会受窗口高度约束，内容超出时在正文区滚动 */
  maxHeight: { type: String, default: "640px" },
});

const emit = defineEmits(["update:open", "close"]);
const dlg = ref(null);

/* 宽度和高度都不允许超过窗口：任何窗口尺寸下弹窗四周都留出至少 24px 边距 */
const style = computed(() => {
  const s = {
    "--m3e-dialog-max-width": `min(${props.maxWidth}, calc(100vw - 48px))`,
    "--m3e-dialog-max-height": `min(${props.maxHeight}, calc(100vh - 48px))`,
    "--dlg-body-max": `calc(min(${props.maxHeight}, calc(100vh - 48px)) - 164px)`,
  };
  if (props.minWidth) s["--m3e-dialog-min-width"] = `min(${props.minWidth}, calc(100vw - 48px))`;
  return s;
});

async function apply(open) {
  const el = dlg.value;
  if (!el) return;
  try {
    if (open) await el.show();
    else await el.hide();
  } catch (_) {
    /* 元素已卸载或正在过渡：忽略 */
  }
}

watch(() => props.open, apply);
onMounted(() => apply(props.open));

function onClosed() {
  emit("update:open", false);
  emit("close");
}
</script>

<template>
  <m3e-dialog
    ref="dlg"
    :style="style"
    :dismissible="dismissible"
    :alert="alert"
    :disable-close="disableClose"
    @closed="onClosed"
  >
    <div v-if="$slots.header" slot="header" class="dlg-header"><slot name="header" /></div>
    <div class="dlg-scroll scroll-y">
      <slot />
    </div>
    <div v-if="$slots.actions" slot="actions" class="dlg-actions"><slot name="actions" /></div>
  </m3e-dialog>
</template>

<style scoped>
.dlg-header {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}

.dlg-header :deep(.dlg-title) {
  font-size: 20px;
  line-height: 28px;
  font-weight: 600;
}

.dlg-header :deep(.dlg-sub) {
  font-size: 12px;
  line-height: 16px;
  letter-spacing: 0.03em;
  color: var(--on-surface-variant);
}

.dlg-actions {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
  flex-wrap: wrap;
}

/* 正文滚动区：弹窗固定头尾，只滚动中间内容 */
.dlg-scroll {
  max-height: max(180px, var(--dlg-body-max, calc(100vh - 220px)));
  overflow-y: auto;
  overflow-x: hidden;
  overscroll-behavior: contain;
  padding: 2px 4px 4px 2px;
  margin-right: -4px;
  min-width: 0;
  flex: 1 1 auto;
}
</style>