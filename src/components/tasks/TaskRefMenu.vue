<script setup>
import { inject } from "vue";
import StatusChip from "../StatusChip.vue";
import { TASK_PAGE } from "./taskContext.js";

const ctx = inject(TASK_PAGE);
const {
  CATEGORY_ICONS,
  agentName,
  isRefOn,
  refCandidates,
  refContent,
  statusOf,
  taskCategory,
  taskTitle,
  toggleRef,
} = ctx;
</script>

<template>
<m3e-menu id="task-ref-menu" class="ref-menu" position-x="after" position-y="below">
  <m3e-menu-item-checkbox v-for="r in refCandidates" :key="r.id" :checked="isRefOn(r.id)"
    @click.prevent="toggleRef(r.id)">
    <span slot="icon" class="material-symbols-rounded" aria-hidden="true">{{
      CATEGORY_ICONS[taskCategory(r)]
      ||
      "label" }}</span>
    <span class="ref-menu-main">
      <span class="ref-menu-title" :title="taskTitle(r)">{{ taskTitle(r) }}</span>
      <span class="ref-menu-content" :title="refContent(r)">{{ refContent(r) }}</span>
      <span class="ref-menu-meta">
        <span class="mono" :title="`#${r.id}`">#{{ r.id }}</span>
        <span v-if="r.agent" class="ref-menu-agent" :title="agentName(r.agent)">{{ agentName(r.agent)
        }}</span>
      </span>
    </span>
    <span slot="trailing-icon" class="ref-menu-status">
      <StatusChip plain :tone="statusOf(r.status).cls" :icon="statusOf(r.status).icon"
        :title="statusOf(r.status).label" :aria-label="statusOf(r.status).label" />
    </span>
  </m3e-menu-item-checkbox>
</m3e-menu>
</template>

<style scoped>
.ref-menu {
  /* 菜单宽度必须显式给定：m3e 菜单项内部的 .wrapper 是 min-width:auto 的 flex 项，
     若只给 max-width，长标题会把 .wrapper 撑出菜单表面，导致文字溢出 */
  width: min(420px, calc(100vw - 48px));
  /* 极窄窗口下 min-width 也不能超过 视口 - 48px，否则菜单左右边缘会顶出窗口 */
  --m3e-menu-container-min-width: min(280px, calc(100vw - 48px));
  --m3e-menu-container-max-width: min(420px, calc(100vw - 48px));
  --m3e-menu-container-max-height: min(360px, calc(100vh - 160px));
}

/* 菜单项默认固定 44px 高（单行）；引用任务项是「标题 + 说明 + 编号/Agent」三行，
   必须放开高度，否则内容向上下各溢出 6px，被菜单的 paint containment 裁切并与相邻项重叠 */
.ref-menu m3e-menu-item-checkbox {
  display: block;
  height: auto;
  min-height: 0;
}

.ref-menu-main {
  display: flex;
  flex: 1 1 0;
  width: 0;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
  padding-block: 6px;
}

.ref-menu-status {
  display: inline-flex;
  align-items: center;
  justify-content: center;
}

.ref-menu :deep(.ref-menu-status .status-plain) {
  min-width: 0;
  min-height: 0;
}

.ref-menu :deep(.ref-menu-status .status-plain-icon) {
  font-size: 16px;
}

.ref-menu-title {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.ref-menu-content {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 12px;
  line-height: 16px;
  font-weight: 400;
  color: var(--on-surface-variant);
}

.ref-menu-meta {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  max-width: 100%;
  overflow: hidden;
  font-size: 12px;
  line-height: 16px;
  font-weight: 400;
  color: var(--on-surface-variant);
}

.ref-menu-meta .mono {
  flex: 0 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.ref-menu-agent {
  flex: 0 0 auto;
  min-width: 0;
  max-width: 40%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

m3e-menu-item-checkbox[checked] .ref-menu-content,
m3e-menu-item-checkbox[checked] .ref-menu-meta {
  color: inherit;
  opacity: 0.82;
}
</style>
