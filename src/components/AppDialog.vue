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
  maxWidth: { type: String, default: "" },
});

const emit = defineEmits(["update:open", "close"]);
const dlg = ref(null);

const style = computed(() => {
  const s = {};
  if (props.minWidth) s["--m3e-dialog-min-width"] = props.minWidth;
  if (props.maxWidth) s["--m3e-dialog-max-width"] = props.maxWidth;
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
    <slot />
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
</style>
