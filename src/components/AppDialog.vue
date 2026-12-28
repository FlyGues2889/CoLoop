<script>
/* 所有弹窗共用的打开栈：回车只作用于最顶层的弹窗 */
const openDialogStack = [];

/* 是否有模态弹窗正在打开（App.vue 的标题栏穿透用：showModal 打开期间页面其余部分 inert） */
export function hasOpenModalDialog() {
  return openDialogStack.length > 0;
}
</script>

<script setup>
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";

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
const headerEl = ref(null);
const actionsEl = ref(null);
/* 头部（含标题、步骤条、说明）与底部操作区会随内容或窗口宽度换行变高，
   实测两端高度后再扣减，正文固定高度才不会溢出到滚动容器外 */
const headerH = ref(0);
const actionsH = ref(0);
let chromeObserver = null;
/* 弹窗 shadowRoot 样式只注入一次：dialog 面板与 UA scrim 从标题栏下沿开始，
   不再盖住自绘标题栏（标题栏仍可拖动 / 最小化 / 关闭） */
let shadowStylesInjected = false;

async function injectShadowStyles() {
  const el = dlg.value;
  if (!el || shadowStylesInjected) return;
  const root = el.shadowRoot;
  if (!root) return;
  shadowStylesInjected = true;
  try {
    if (el.updateComplete) await el.updateComplete.catch(() => {});
  } catch (_) {}
  const style = document.createElement("style");
  style.textContent = `
    .base { top: var(--titlebar-h, 40px) !important; bottom: 0 !important; }
    .base::backdrop, .base[open]::backdrop {
      top: var(--titlebar-h, 40px) !important;
      bottom: 0 !important;
      left: 0 !important;
      right: 0 !important;
    }
    /* 头部 / 底部固定，正文区在自身高度内滚动：
       flex 链上的容器都要 min-height: 0，否则正文撑高后外层不会收缩、滚动条落空 */
    .container { min-height: 0; }
    .content { min-height: 0; }
  `;
  root.appendChild(style);
}

function measureChrome() {
  headerH.value = headerEl.value?.offsetHeight || 0;
  actionsH.value = actionsEl.value?.offsetHeight || 0;
}

/* 宽度和高度都不允许超过窗口：任何窗口尺寸下弹窗四周都留出至少 24px 边距；
   高度扣除自绘标题栏，剩余区域内由 UA margin:auto 垂直居中 */
const style = computed(() => {
  const vw = "calc(100vw - 48px)";
  const vh = "calc(100vh - var(--titlebar-h, 40px) - 24px)";
  const s = {
    "--m3e-dialog-max-width": `min(${props.width || props.maxWidth}, ${vw})`,
    "--m3e-dialog-max-height": `min(${props.height || props.maxHeight}, ${vh})`,
  };
  if (props.width) s["--m3e-dialog-min-width"] = `min(${props.width}, ${vw})`;
  else if (props.minWidth) s["--m3e-dialog-min-width"] = `min(${props.minWidth}, ${vw})`;
  if (props.height) {
    /* 头部与底部操作区按实测高度扣减（另加 m3e 外层 padding：头部 24+16，操作区 24*2），
       剩余高度交由正文区固定占用 */
    const headerPad = headerEl.value ? 40 : 0;
    const actionsPad = actionsEl.value ? 48 : 0;
    /* m3e-dialog 自带的滚动容器 .content 还有边框/内边距占用，需要一并扣掉，否则固定高度时外层会出现滚动条 */
    const contentChrome = 10;
    const chrome = headerH.value + actionsH.value + headerPad + actionsPad + contentChrome;
    s["--app-dialog-content-height"] = `max(120px, calc(min(${props.height}, ${vh}) - ${chrome}px))`;
  }
  return s;
});

async function apply(open) {
  const el = dlg.value;
  if (!el) return;
  await injectShadowStyles();
  try {
    if (open) await el.show();
    else await el.hide();
  } catch (_) {
    /* 元素已卸载或正在过渡：忽略 */
  }
}

watch(() => props.open, apply);

/* 弹窗打开时入栈，关闭或卸载时出栈 */
const dialogEntry = {
  root: () => dlg.value?.$el || dlg.value || null,
};

function stackPush() {
  stackRemove();
  openDialogStack.push(dialogEntry);
}

function stackRemove() {
  const i = openDialogStack.indexOf(dialogEntry);
  if (i >= 0) openDialogStack.splice(i, 1);
}

/* 输入框 / 下拉 / 可选控件 / 按钮自身获得焦点时不抢回车 */
function isTypingTarget(el) {
  if (!el || !el.tagName) return false;
  const tag = el.tagName;
  if (tag === "TEXTAREA" || tag === "SELECT") return true;
  if (tag === "INPUT") {
    const type = (el.getAttribute?.("type") || "text").toLowerCase();
    if (!["text", "search", "email", "url", "tel", "password", "number", ""].includes(type)) return true;
  }
  if (el.isContentEditable) return true;
  if (el.closest?.("m3e-dropdown, m3e-select, m3e-menu, m3e-option, m3e-switch, m3e-checkbox, m3e-radio, m3e-filter-chip")) {
    return true;
  }
  if (el.getAttribute?.("aria-expanded") === "true" || el.closest?.('[aria-expanded="true"]')) return true;
  return false;
}

function isUsableButton(btn) {
  if (!btn) return false;
  if (btn.disabled || btn.hasAttribute?.("disabled")) return false;
  if (btn.getAttribute?.("aria-disabled") === "true") return false;
  if (btn.hidden || btn.offsetParent === null) return false;
  return true;
}

function pickPrimaryButton(actions) {
  const buttons = Array.from(actions.querySelectorAll("m3e-button, button"));
  const variantOf = (b) => b.variant || b.getAttribute?.("variant") || "";
  const usable = buttons.filter(isUsableButton);
  const filled = usable.filter((b) => variantOf(b) === "filled");
  if (filled.length) return filled[filled.length - 1];
  const nonText = usable.filter((b) => variantOf(b) !== "text");
  if (nonText.length) return nonText[nonText.length - 1];
  return usable[usable.length - 1] || null;
}

function onDocKeydown(e) {
  if (e.key !== "Enter" || e.shiftKey || e.ctrlKey || e.metaKey || e.altKey) return;
  if (e.defaultPrevented || e.isComposing) return;
  if (openDialogStack[openDialogStack.length - 1] !== dialogEntry) return;
  const root = dialogEntry.root();
  if (!root) return;
  const actions = root.querySelector(".dlg-actions");
  if (!actions) return;
  const active = document.activeElement;
  if (isTypingTarget(active)) return;
  if (active && active.closest?.("button, m3e-button, m3e-icon-button, [role='button']")) return;
  const primary = pickPrimaryButton(actions);
  if (!primary) return;
  e.preventDefault();
  primary.click();
}

function syncStack(open) {
  if (open) stackPush();
  else stackRemove();
}

onMounted(() => {
  apply(props.open);
  if (props.open) stackPush();
  document.addEventListener("keydown", onDocKeydown);
  nextTick(measureChrome);
  nextTick(injectShadowStyles);
  if (typeof ResizeObserver !== "undefined") {
    chromeObserver = new ResizeObserver(measureChrome);
    if (headerEl.value) chromeObserver.observe(headerEl.value);
    if (actionsEl.value) chromeObserver.observe(actionsEl.value);
  }
});

onBeforeUnmount(() => {
  stackRemove();
  document.removeEventListener("keydown", onDocKeydown);
  if (chromeObserver) {
    chromeObserver.disconnect();
    chromeObserver = null;
  }
});

watch(
  () => [props.open, props.height],
  () => nextTick(measureChrome)
);

watch(() => props.open, (open) => {
  syncStack(open);
});

function onClosed() {
  stackRemove();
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
    :disableClose="disableClose"
    @closed="onClosed"
  >
    <div v-if="$slots.header" ref="headerEl" slot="header" class="dlg-header"><slot name="header" /></div>
    <div class="dlg-scroll" :class="{ 'is-fixed-height': !!height }">
      <slot />
    </div>
    <div v-if="$slots.actions" ref="actionsEl" slot="actions" class="dlg-actions"><slot name="actions" /></div>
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
   这里只做内容包裹，不再叠加第二层可滚动父容器；
   链路 min-height: 0 在 shadow 注入样式里兜底 */
.dlg-scroll {
  min-width: 0;
  min-height: 0;
  padding: 2px 0 4px;
}

.dlg-scroll.is-fixed-height {
  height: var(--app-dialog-content-height);
  min-height: 0;
}
</style>