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
  /* 强制固定宽高（不随步骤内容变化）；高度固定时正文区在固定高度内滚动 */
  width: { type: String, default: "" },
  height: { type: String, default: "" },
});

const emit = defineEmits(["update:open", "close"]);
const dlg = ref(null);

/* 宽度和高度都不允许超过窗口：任何窗口尺寸下弹窗四周都留出至少 24px 边距 */
const style = computed(() => {
  const vw = "calc(100vw - 48px)";
  const vh = "calc(100vh - 48px)";
  const s = {
    "--m3e-dialog-max-width": `min(${props.width || props.maxWidth}, ${vw})`,
    "--m3e-dialog-max-height": `min(${props.height || props.maxHeight}, ${vh})`,
  };
  if (props.width) s["--m3e-dialog-min-width"] = `min(${props.width}, ${vw})`;
  else if (props.minWidth) s["--m3e-dialog-min-width"] = `min(${props.minWidth}, ${vw})`;
  if (props.height) {
    /* 头部 80px + 底部操作区 88px（实测固定值），剩余高度交由正文区固定占用 */
    s["--app-dialog-content-height"] = `max(120px, calc(min(${props.height}, ${vh}) - 168px))`;
  }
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
    <div class="dlg-scroll" :class="{ 'is-fixed-height': !!height }">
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
  margin: 0;
  font-size: 24px;
  line-height: 32px;
  font-weight: 600;
  overflow-wrap: anywhere;
}

.dlg-header :deep(.dlg-sub) {
  font-size: 12px;
  line-height: 16px;
  letter-spacing: 0.03em;
  color: var(--on-surface-variant);
  overflow-wrap: anywhere;
}

.dlg-actions {
  position: relative;
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
  flex-wrap: wrap;
}

/* 正文区：滚动由 m3e-dialog 自带的 scroll-container（.content）统一承担，
   这里只做内容包裹，不再叠加第二层可滚动父容器 */
.dlg-scroll {
  min-width: 0;
  padding: 2px 0 4px;
}

.dlg-scroll.is-fixed-height {
  height: var(--app-dialog-content-height);
  min-height: 0;
}
</style>