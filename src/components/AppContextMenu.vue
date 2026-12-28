<script setup>
import { ref, computed, watch, nextTick, onMounted, onUnmounted } from "vue";
import { contextMenuState, closeContextMenu } from "../composables/useContextMenu.js";

/* 全局单例右键菜单：锚点 div 跟随鼠标坐标，m3e-menu 由 Floating UI 负责翻转/贴边。
   支持分组（dividerBefore）、禁用项（hint 作为 title 提示）、危险项、分组标题行和二级子菜单。 */

const menuEl = ref(null);
const anchorEl = ref(null);
const layerEl = ref(null);
const subEls = ref({});
const items = computed(() => contextMenuState.items || []);

/* m3e-menu 用 Floating 定位，但它的 shift 带 limitShift 限制：锚点是 0×0 的鼠标点 / 按钮下沿时，
   长菜单既翻不上去也移不动，下半截会超出窗口。show 之后按实测矩形把菜单平移回视口内。
   子菜单与晚到的布局变化同样通过 style 监听兜住；已经放得下时不写入样式，不会互相触发。 */
const clampQueued = new WeakSet();

function clampIntoViewport(menu) {
  if (!menu || !menu.isConnected) return;
  const pad = 8;
  for (let i = 0; i < 2; i++) {
    const r = menu.getBoundingClientRect();
    if (!r.width || !r.height) return;
    let dx = 0;
    let dy = 0;
    if (r.bottom > window.innerHeight - pad) dy = window.innerHeight - pad - r.bottom;
    if (r.top + dy < pad) dy = pad - r.top;
    if (r.right > window.innerWidth - pad) dx = window.innerWidth - pad - r.right;
    if (r.left + dx < pad) dx = pad - r.left;
    if (!dx && !dy) return;
    menu.style.left = `${(parseFloat(menu.style.left) || r.left) + dx}px`;
    menu.style.top = `${(parseFloat(menu.style.top) || r.top) + dy}px`;
  }
}

function scheduleClamp(menu) {
  if (!menu || clampQueued.has(menu)) return;
  clampQueued.add(menu);
  /* show() 返回后菜单项样式还在逐帧落地、高度持续变大：连续几帧收进视口，高度稳定后停 */
  let frames = 0;
  let stable = 0;
  let lastH = -1;
  const tick = () => {
    if (!menu.isConnected) {
      clampQueued.delete(menu);
      return;
    }
    const r = menu.getBoundingClientRect();
    if (r.height > 0) {
      clampIntoViewport(menu);
      stable = r.height === lastH ? stable + 1 : 0;
      lastH = r.height;
    }
    frames++;
    if (frames < 45 && stable < 6) requestAnimationFrame(tick);
    else clampQueued.delete(menu);
  };
  requestAnimationFrame(tick);
}

function subId(index) {
  return `app-ctx-submenu-${index}`;
}

function hasChildren(it) {
  return !!(it && Array.isArray(it.children) && it.children.length);
}

function titleOf(it) {
  return it?.hint || "";
}

function setSubRef(el, index) {
  if (el) subEls.value[index] = el;
  else delete subEls.value[index];
}

function hideAll() {
  const menu = menuEl.value;
  try {
    if (menu?.hideAll) menu.hideAll(false);
    else menu?.hide?.();
  } catch (_) { /* 菜单元素可能尚未升级 */ }
  for (const el of Object.values(subEls.value || {})) {
    try { el?.hide?.(); } catch (_) { /* noop */ }
  }
}

function reset() {
  hideAll();
  if (contextMenuState.open) closeContextMenu();
}

function runItem(it) {
  if (!it || it.disabled || it.header || hasChildren(it)) return;
  const fn = it.onSelect;
  reset();
  if (typeof fn === "function") nextTick(() => { try { fn(); } catch (e) { console.error(e); } });
}

watch(
  () => contextMenuState.seq,
  async () => {
    hideAll();
    if (!contextMenuState.open) return;
    await nextTick();
    if (!contextMenuState.open || !anchorEl.value) return;
    anchorEl.value.style.left = `${Math.max(0, contextMenuState.x)}px`;
    anchorEl.value.style.top = `${Math.max(0, contextMenuState.y)}px`;
    await nextTick();
    const menu = menuEl.value;
    if (!menu || !contextMenuState.open) return;
    try {
      await menu.show(anchorEl.value);
      scheduleClamp(menu);
    } catch (e) {
      console.warn("context menu show failed", e);
    }
  }
);

function inMenu(target) {
  return !!(target && target.closest && target.closest("m3e-menu"));
}

function onPointerDown(ev) {
  if (!contextMenuState.open) return;
  if (inMenu(ev.target)) return;
  reset();
}

function onKeyDown(ev) {
  if (!contextMenuState.open) return;
  if (ev.key === "Escape") reset();
}

function onScroll(ev) {
  if (!contextMenuState.open) return;
  if (inMenu(ev.target)) return;
  reset();
}

function onBlur() {
  if (contextMenuState.open) reset();
}

let menuObserver = null;

onMounted(() => {
  document.addEventListener("pointerdown", onPointerDown, true);
  document.addEventListener("keydown", onKeyDown, true);
  window.addEventListener("scroll", onScroll, true);
  window.addEventListener("resize", onBlur);
  window.addEventListener("blur", onBlur);
  /* 子菜单 / 延迟布局的菜单在定位后同样需要收进视口 */
  menuObserver = new MutationObserver((records) => {
    for (const rec of records) {
      const el = rec.target;
      if (el && el.nodeType === 1 && el.classList?.contains("app-ctx-menu")) scheduleClamp(el);
    }
  });
  if (layerEl.value) {
    menuObserver.observe(layerEl.value, {
      subtree: true,
      attributes: true,
      attributeFilter: ["style"],
    });
  }
});

onUnmounted(() => {
  document.removeEventListener("pointerdown", onPointerDown, true);
  document.removeEventListener("keydown", onKeyDown, true);
  window.removeEventListener("scroll", onScroll, true);
  window.removeEventListener("resize", onBlur);
  window.removeEventListener("blur", onBlur);
  menuObserver?.disconnect();
  menuObserver = null;
  hideAll();
});
</script>

<template>
  <div ref="layerEl" class="app-ctx-layer" aria-hidden="true">
    <div ref="anchorEl" class="app-ctx-anchor"></div>
    <template v-if="contextMenuState.open">
      <m3e-menu ref="menuEl" class="app-ctx-menu" position-x="after" position-y="below">
        <template v-for="(it, i) in items" :key="it.key || `ctx-${i}`">
          <m3e-menu-gap v-if="it.dividerBefore && i > 0" />
          <div v-if="it.header" class="app-ctx-header" role="presentation">{{ it.label }}</div>
          <m3e-menu-item
            v-else-if="hasChildren(it)"
            :disabled="!!it.disabled"
            :title="titleOf(it)"
            :class="{ 'ctx-danger': it.danger }"
          >
            <span v-if="it.icon" slot="icon" class="material-symbols-rounded app-ctx-ic" aria-hidden="true">{{ it.icon }}</span>
            <m3e-menu-trigger :for="subId(i)">{{ it.label }}</m3e-menu-trigger>
          </m3e-menu-item>
          <m3e-menu-item
            v-else
            :disabled="!!it.disabled"
            :title="titleOf(it)"
            :class="{ 'ctx-danger': it.danger }"
            @click="runItem(it)"
          >
            <span v-if="it.icon" slot="icon" class="material-symbols-rounded app-ctx-ic" aria-hidden="true">{{ it.icon }}</span>
            <span class="app-ctx-label">{{ it.label }}</span>
          </m3e-menu-item>
        </template>
      </m3e-menu>
      <template v-for="(it, i) in items" :key="`sub-${it.key || i}`">
        <m3e-menu
          v-if="hasChildren(it)"
          :id="subId(i)"
          :ref="(el) => setSubRef(el, i)"
          class="app-ctx-menu app-ctx-submenu"
          position-x="after"
          position-y="below"
        >
          <template v-for="(ch, j) in it.children" :key="ch.key || `sub-${i}-${j}`">
            <m3e-menu-gap v-if="ch.dividerBefore && j > 0" />
            <m3e-menu-item
              v-if="!ch.header"
              :disabled="!!ch.disabled"
              :title="titleOf(ch)"
              :class="{ 'ctx-danger': ch.danger }"
              @click="runItem(ch)"
            >
              <span v-if="ch.icon" slot="icon" class="material-symbols-rounded app-ctx-ic" aria-hidden="true">{{ ch.icon }}</span>
              <span class="app-ctx-label">{{ ch.label }}</span>
            </m3e-menu-item>
            <div v-else class="app-ctx-header" role="presentation">{{ ch.label }}</div>
          </template>
        </m3e-menu>
      </template>
    </template>
  </div>
</template>

<style>
.app-ctx-layer {
  position: fixed;
  inset: 0;
  z-index: 1400;
  pointer-events: none;
}
.app-ctx-anchor {
  position: fixed;
  left: 0;
  top: 0;
  width: 0;
  height: 0;
  pointer-events: none;
}
.app-ctx-menu {
  pointer-events: auto;
  z-index: 1500;
  width: min(252px, calc(100vw - 24px));
  --m3e-menu-container-min-width: min(200px, calc(100vw - 24px));
  --m3e-menu-container-max-width: min(300px, calc(100vw - 24px));
  --m3e-menu-container-max-height: min(560px, calc(100vh - 72px));
}
.app-ctx-submenu {
  width: min(232px, calc(100vw - 24px));
  --m3e-menu-container-max-height: min(420px, calc(100vh - 72px));
}
.app-ctx-menu .ctx-danger {
  --m3e-menu-item-color: var(--error);
}
.app-ctx-menu .ctx-danger::slotted(*) {
  color: var(--error);
}
.app-ctx-header {
  display: flex;
  align-items: center;
  height: 32px;
  margin: 0 12px 4px;
  padding: 0 4px;
  border-bottom: 1px solid var(--outline-variant);
  font-size: 12px;
  font-weight: 600;
  letter-spacing: 0.02em;
  color: var(--on-surface-variant);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  user-select: none;
}
.app-ctx-ic {
  font-size: 20px;
  line-height: 1;
}
.app-ctx-label {
  display: block;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
</style>