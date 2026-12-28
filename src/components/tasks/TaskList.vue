<script setup>
import { inject, ref, watch, nextTick, onUnmounted } from "vue";
import EmptyState from "../EmptyState.vue";
import StatusChip from "../StatusChip.vue";
import SettlementChip from "./SettlementChip.vue";
import { presetHighlighted, presetLabel } from "../../lib/presets.js";
import { relayProgressText, compareRoleLabel } from "../../lib/collabModes.js";
import { TASK_PAGE } from "./taskContext.js";
import TaskSelectCheckbox from "./TaskSelectCheckbox.vue";
import { useVirtualList } from "../../composables/useVirtualList.js";

const ctx = inject(TASK_PAGE);
const {
  CATEGORY_ICONS,
  agentName,
  ago,
  contractOf,
  filter,
  fullTime,
  goalSummary,
  hasMoreVisible,
  hub,
  loadMoreTasks,
  pickTask,
  remainingVisible,
  search,
  selectedId,
  selection,
  showGoalLine,
  shownTasks,
  statusOf,
  taskAcceptanceDone,
  taskCategory,
  taskListHiddenTitle,
  taskTitle,
  tasks,
  visible,
} = ctx;

/* 虚拟列表：数据源是 40 条一批的 shownTasks（加载更多 / 哨兵追加都走它），按实测行高裁剪渲染窗口；
   多选 / 右键 / 筛选 / 排序仍走 ctx */
const {
  containerEl,
  visibleItems,
  topPad,
  bottomPad,
  onScroll,
  bindRow,
} = useVirtualList({ source: shownTasks, estimate: 84, overscan: 6 });

/* 行点击：选择语义（Ctrl/Meta 进入或切换、Shift 范围选、选择模式下普通点击切换）由 selection 处理；
   返回 false 才走常态打开任务。 */
function onRowClick(ev, t) {
  if (selection.handleClick(t.id, ev)) {
    ev.preventDefault();
    ev.stopPropagation();
    return;
  }
  pickTask(t.id);
}

/* 右键：选择模式下右键已选行（选中数 > 1）弹批量菜单，否则弹单条菜单 */
function onRowContext(ev, t) {
  ev.preventDefault();
  ev.stopPropagation();
  if (selection.contextTarget(t.id) === "batch") {
    const targets = selection.orderedSelectedIds.map((id) => hub.taskOf(id)).filter(Boolean);
    hub.batchMenu(ev, targets);
  } else {
    hub.singleMenu(ev, t);
  }
}

/* 键盘菜单键 / Shift+F10 锚定到该行，走同一右键菜单 */
function relayText(t) {
  return relayProgressText(t, agentName);
}
function roleLabel(t) {
  return compareRoleLabel(t);
}

function onRowKeydown(ev, t) {
  if (ev.defaultPrevented) return;
  if (ev.key === "ContextMenu" || (ev.shiftKey && ev.key === "F10")) {
    ev.preventDefault();
    ev.stopPropagation();
    onRowContext(ev, t);
  }
}

/* 增量兜底：哨兵进入可视区自动追加一批；虚拟窗口负责把 shownTasks 裁剪成当前可见的几十行 */
const sentinelEl = ref(null);
let observer = null;

function observeSentinel() {
  if (observer || !sentinelEl.value) return;
  observer = new IntersectionObserver(
    (entries) => {
      if (entries.some((e) => e.isIntersecting)) loadMoreTasks();
    },
    { root: containerEl.value, rootMargin: "160px" }
  );
  observer.observe(sentinelEl.value);
}

watch(
  () => hasMoreVisible.value,
  (more) => {
    if (!more) {
      if (observer) { observer.disconnect(); observer = null; }
      return;
    }
    void nextTick(observeSentinel);
  },
  { immediate: true }
);

onUnmounted(() => {
  if (observer) { observer.disconnect(); observer = null; }
});
</script>

<template>
<!-- 列表 -->
<div class="list" ref="containerEl" @scroll="onScroll">
  <EmptyState v-if="!visible.length"
    :icon="search.trim() ? 'search_off' : tasks.length ? 'filter_alt_off' : 'checklist'"
    :title="search.trim() ? '没有匹配的任务' : filter === 'archived' ? '暂无归档任务' : tasks.length ? '没有该状态的任务' : '暂无任务'" />
  <template v-else>
  <div v-if="topPad > 0" class="virt-spacer" :style="{ height: topPad + 'px' }" aria-hidden="true"></div>
  <m3e-selection-list variant="segmented" hide-selection-indicator class="task-list"
    :multi="selection.active" aria-label="任务列表">
    <m3e-list-option v-for="t in visibleItems" :key="t.id" :value="t.id"
      :ref="(el) => bindRow(el, t.id)"
      :selected="selection.active ? selection.isSelected(t.id) : selectedId === t.id"
      class="tk-item nav-item"
      @beforeinput.prevent
      @click="onRowClick($event, t)"
      @contextmenu.prevent.stop="onRowContext($event, t)"
      @keydown="onRowKeydown($event, t)">
      <span slot="leading" v-if="selection.active">
        <TaskSelectCheckbox :checked="selection.isSelected(t.id)" align-top />
      </span>
      <span class="tk-item-top">
        <span v-if="taskCategory(t)" class="tk-cat" role="img" :title="`分类：${taskCategory(t)}`"
          :aria-label="`分类：${taskCategory(t)}`">
          <span class="material-symbols-rounded" aria-hidden="true">{{ CATEGORY_ICONS[taskCategory(t)]
            ||
            "label"
          }}</span>
        </span>
        <span v-if="t.parent_id" class="tk-delegated" role="img"
          :title="`由 #${t.parent_id} 委派${t.delegate_reason ? '：' + t.delegate_reason : ''}`"
          :aria-label="`由 #${t.parent_id} 委派`">
          <span class="material-symbols-rounded" aria-hidden="true">account_tree</span>
        </span>
        <span class="ttl"><span class="tk-ttl-text">{{ taskTitle(t) }}</span></span>
        <!-- 行 1 只留归档标记 + 状态 chip：次要的预设 / 结算状态下沉到 meta 行做紧凑徽标 -->
        <span class="trail">
          <span v-if="t.archived" class="material-symbols-rounded tk-archived" title="已归档"
            aria-label="已归档">archive</span>
          <StatusChip plain class="status-pill" :tone="statusOf(t.status).cls"
            :icon="statusOf(t.status).icon" :title="statusOf(t.status).label"
            :aria-label="statusOf(t.status).label">{{ statusOf(t.status).label }}</StatusChip>
        </span>
      </span>
      <span slot="supporting-text" class="tmeta tk-meta" :title="taskListHiddenTitle(t)">
        <span v-if="showGoalLine(t)" class="tk-goal">{{ goalSummary(t.goal, 64) }}</span>
        <span class="tk-meta-line">
          <span class="tk-meta-id">#{{ t.id }} · {{ agentName(t.agent) }}</span>
          <span v-if="roleLabel(t)" class="tk-contract-badge">{{ roleLabel(t) }}</span>
          <span v-if="relayText(t)" class="tk-contract-badge">
            <span class="material-symbols-rounded" aria-hidden="true">route</span>
            {{ relayText(t) }}
          </span>
          <span v-if="contractOf(t.contract_id)" class="tk-contract-badge"
            :title="`契约《${contractOf(t.contract_id).title}》v${contractOf(t.contract_id).version}${t.contract_clause ? ' · 条款 ' + t.contract_clause : ''}`">
            <span class="material-symbols-rounded" aria-hidden="true">handshake</span>
            {{ contractOf(t.contract_id).title }} · v{{ contractOf(t.contract_id).version }}
          </span>
          <span v-if="presetHighlighted(t.permission_preset)" class="tk-badge tk-preset"
            :title="`权限预设：${presetLabel(t.permission_preset)}`">
            <span class="material-symbols-rounded" aria-hidden="true">verified_user</span>
            {{ presetLabel(t.permission_preset) }}
          </span>
          <SettlementChip :task="t" :show-label="false" badge />
        </span>
        <span class="tk-sub">
          <span class="tk-metrics">
            <span v-if="t.acceptance.length" class="tk-metric">
              <span class="material-symbols-rounded tk-m-icon" aria-hidden="true">fact_check</span>
              {{ taskAcceptanceDone(t) }}/{{ t.acceptance.length }}
            </span>
            <span v-if="t.changed_files?.length" class="tk-metric">
              <span class="material-symbols-rounded tk-m-icon" aria-hidden="true">description</span>
              {{ t.changed_files.length }}
            </span>
          </span>
          <span class="tk-time" :title="fullTime(t.updated_at)">{{ ago(t.updated_at) }}</span>
        </span>
      </span>
    </m3e-list-option>
  </m3e-selection-list>
  <div v-if="bottomPad > 0" class="virt-spacer" :style="{ height: bottomPad + 'px' }" aria-hidden="true"></div>
  <div v-if="hasMoreVisible" class="tk-more">
    <m3e-button variant="outlined" size="small" @click="loadMoreTasks">
      加载更多（剩余 {{ remainingVisible }} 条）
    </m3e-button>
  </div>
  <div ref="sentinelEl" class="tk-sentinel" aria-hidden="true"></div>
  </template>
</div>
</template>

<style scoped>
.virt-spacer {
  width: 100%;
  flex: none;
}

.tk-more {
  display: flex;
  justify-content: center;
  padding: 8px 0 4px;
}

.tk-sentinel {
  height: 1px;
  width: 100%;
}

.ttl {
  flex: 1 1 auto;
  min-width: 0;
  font-size: 14px;
  line-height: 20px;
  font-weight: 600;
}

.tmeta {
  display: flex;
  align-items: center;
  gap: 5px;
  flex: 1;
  font-size: 12px;
  line-height: 16px;
  min-width: 0;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* 右侧状态区定宽不收缩：结算 chip 在列表里只留图标（完整文案走 tooltip / aria-label / 详情卡），
   状态 chip 永远完整，标题列拿剩余宽度做省略 */
.trail {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  flex: none;
  max-width: 62%;
  margin-left: auto;
}

.trail > * {
  flex: none;
}

.tk-ttl-text {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tk-archived {
  font-size: 16px;
  color: var(--on-surface-variant);
}

.tk-goal {
  display: block;
  max-width: 100%;
  font-size: 12px;
  line-height: 16px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* meta 行：单行 flex，编号·Agent 可收缩省略，后面的协作 / 预设 / 结算徽标定宽不被裁 */
.tk-item .tk-meta-line {
  display: flex;
  align-items: center;
  gap: 6px;
  width: 100%;
  margin-top: 0.25rem;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: clip;
}

.tk-meta-id {
  flex: 0 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tk-contract-badge {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  flex: 0 1 auto;
  min-width: 0;
  padding: 0 6px;
  border-radius: var(--r-sm);
  background: var(--secondary-container);
  color: var(--on-secondary-container);
  font-size: 12px;
  line-height: 18px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tk-contract-badge .material-symbols-rounded {
  font-size: 13px;
  flex: none;
}

/* 权限预设 / 结算状态在 meta 行的紧凑徽标：与合同徽标同尺寸（18px 高、6px 圆角内边距） */
.tk-badge {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  flex: none;
  padding: 0 6px;
  border-radius: var(--r-sm);
  font-size: 12px;
  line-height: 18px;
  white-space: nowrap;
}

.tk-preset {
  background: var(--tertiary-container, var(--secondary-container));
  color: var(--on-tertiary-container, var(--on-secondary-container));
}

.tk-preset .material-symbols-rounded {
  font-size: 13px;
}

.tk-meta-line :deep(.settlement-chip) {
  flex: none;
}

.tk-time {
  flex: none;
  margin-left: auto;
  white-space: nowrap;
  font-size: 12px;
  line-height: 16px;
}
</style>
