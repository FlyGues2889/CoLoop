<script setup>
import { nextTick, onActivated, onMounted, ref } from "vue";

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

const rootEl = ref(null);
const plainParent = ref(false);
const flexParent = ref(false);

/* 父容器没有底色卡片（透明）时，让空态占满父容器并在正中心显示图标与提示文字；
   有底色的卡片（如 m3e-card 详情卡片）保持原有顶部内边距布局。 */
function checkParentBackground() {
  const parent = rootEl.value?.parentElement;
  const el = rootEl.value;
  if (el) {
    for (const side of ["top", "right", "bottom", "left"]) {
      el.style.removeProperty(`--empty-pad-${side}`);
    }
  }
  if (!parent) {
    plainParent.value = false;
    flexParent.value = false;
    return;
  }
  if (parent.tagName === "M3E-CARD") {
    plainParent.value = false;
    flexParent.value = false;
    return;
  }
  const cs = getComputedStyle(parent);
  const bg = cs.backgroundColor || "";
  const transparent =
    !bg ||
    bg === "transparent" ||
    /^rgba?\([^)]*,\s*0(?:\.0+)?\)$/.test(bg);
  const hasImage = cs.backgroundImage && cs.backgroundImage !== "none";
  plainParent.value = transparent && !hasImage;
  flexParent.value = plainParent.value && /flex|grid/.test(cs.display || "");
  if (!el) return;
  /* flex/grid 父容器的内边距会压缩内容区：把空态盒扩展到父容器内边距外沿，
     让图标与提示文字落在父容器（而非去掉内边距后的内容区）的正中心 */
  if (flexParent.value) {
    el.style.setProperty("--empty-pad-top", cs.paddingTop);
    el.style.setProperty("--empty-pad-right", cs.paddingRight);
    el.style.setProperty("--empty-pad-bottom", cs.paddingBottom);
    el.style.setProperty("--empty-pad-left", cs.paddingLeft);
  }
}

/* 挂载 / KeepAlive 激活时页面可能尚未完成布局（getComputedStyle 读不到 display），
   等渲染落地并到下一帧再检测父容器背景与内边距 */
function scheduleParentCheck() {
  nextTick(checkParentBackground);
  requestAnimationFrame(checkParentBackground);
}

onMounted(scheduleParentCheck);
onActivated(scheduleParentCheck);
</script>

<template>
  <div ref="rootEl" class="empty"
    :class="{ 'is-fill': fill, 'is-plain-parent': plainParent, 'is-flex-parent': flexParent }">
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

/* 透明父容器：占满父容器高度，图标与提示文字整体居中 */
.empty.is-plain-parent {
  align-self: stretch;
  box-sizing: border-box;
  height: 100%;
}

/* flex/grid 父容器带内边距时，把空态盒扩展到父容器内边距外沿，确保落在父容器正中心 */
.empty.is-plain-parent.is-flex-parent {
  flex: 1 1 auto;
  height: calc(100% + var(--empty-pad-top, 0px) + var(--empty-pad-bottom, 0px));
  min-height: calc(100% + var(--empty-pad-top, 0px) + var(--empty-pad-bottom, 0px));
  margin-top: calc(-1 * var(--empty-pad-top, 0px));
  margin-right: calc(-1 * var(--empty-pad-right, 0px));
  margin-bottom: calc(-1 * var(--empty-pad-bottom, 0px));
  margin-left: calc(-1 * var(--empty-pad-left, 0px));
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
