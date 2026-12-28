<script setup>
import { inject } from "vue";
import { TASK_PAGE } from "./taskContext.js";
import TaskSelectionControls from "./TaskSelectionControls.vue";
import TaskBatchStatusStrip from "./TaskBatchStatusStrip.vue";

const ctx = inject(TASK_PAGE);
const {
  MORE_FILTERS,
  PRIMARY_FILTERS,
  SORT_OPTIONS,
  archiveBusy,
  archiveFinished,
  archivedTasks,
  confirmPurge,
  contractFilter,
  contractOf,
  countOf,
  ensureSelectedVisible,
  filter,
  filterLabel,
  finishedCount,
  moreFilterLabel,
  moreFilterValue,
  onMoreFilterChange,
  search,
  sectorFilter,
  sectorName,
  setFilter,
  setSearch,
  setShowContractTasks,
  setSort,
  showContractTasks,
  sortBy,
  toolbarDdReady,
  selection,
  hub,
} = ctx;
</script>

<template>
<div class="task-tools">
  <div class="list-tools">
    <m3e-search-bar class="tk-search" clearable clear-label="清空搜索" @input="setSearch($event.target.value)"
      @clear="setSearch('')">
      <span slot="leading" class="material-symbols-rounded tk-search-ic" aria-hidden="true">search</span>
      <input slot="input" aria-label="搜索任务" placeholder="搜索任务" autocomplete="off" autocorrect="off"
        autocapitalize="off" spellcheck="false" :value="search" @input="setSearch($event.target.value)" />
    </m3e-search-bar>
    <!-- 归档相关操作收进溢出菜单，搜索行只留搜索框 -->
    <span v-if="finishedCount || (filter === 'archived' && archivedTasks.length)" class="list-more">
      <m3e-icon-button variant="standard" aria-label="归档操作" title="归档操作">
        <m3e-menu-trigger for="task-archive-menu">
          <span class="material-symbols-rounded" aria-hidden="true">more_vert</span>
        </m3e-menu-trigger>
      </m3e-icon-button>
      <m3e-menu id="task-archive-menu" position-x="after" position-y="below">
        <m3e-menu-item v-if="finishedCount" :disabled="archiveBusy" @click="archiveFinished">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">archive</span>
          归档已结束 · {{ finishedCount }}
        </m3e-menu-item>
        <m3e-menu-item v-if="filter === 'archived' && archivedTasks.length" :disabled="archiveBusy"
          @click="confirmPurge = true">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">delete_sweep</span>
          清空已归档
        </m3e-menu-item>
      </m3e-menu>
    </span>
  </div>

  <div class="filter-row" role="toolbar" aria-label="任务筛选与排序">
    <m3e-button-group class="filter-group" variant="connected" size="extra-small" aria-label="按状态筛选任务"
      @change="setFilter($event.target.dataset.filter || filter)">
      <m3e-button v-for="f in PRIMARY_FILTERS" :key="f" :variant="filter === f ? 'tonal' : 'text'"
        size="extra-small" toggle :data-filter="f" :selected="filter === f"
        :aria-label="`${filterLabel(f)} · ${countOf(f)}`" :title="`${filterLabel(f)} · ${countOf(f)}`">
        {{ filterLabel(f) }}
        <span class="fcnt">{{ countOf(f) }}</span>
      </m3e-button>
    </m3e-button-group>
    <m3e-dropdown class="status-more-select" label="更多状态" hide-label hide-subscript="always"
      :value="moreFilterValue" @change="onMoreFilterChange">
      <template v-if="toolbarDdReady">
        <m3e-option value="__more__">{{ moreFilterLabel }}</m3e-option>
        <m3e-option v-for="f in MORE_FILTERS" :key="f" :value="f">{{ filterLabel(f) }} · {{ countOf(f)
        }}</m3e-option>
      </template>
    </m3e-dropdown>
    <m3e-dropdown class="sort-select" label="排序" hide-label hide-subscript="always" :value="sortBy"
      @change="setSort($event.target.value || sortBy)">
      <template v-if="toolbarDdReady">
        <m3e-option v-for="o in SORT_OPTIONS" :key="o.value" :value="o.value">{{ o.label }}</m3e-option>
      </template>
    </m3e-dropdown>
    <label class="contract-task-toggle">
      <m3e-checkbox
        :checked="showContractTasks"
        @change="setShowContractTasks($event.target.checked)"
      ></m3e-checkbox>
      显示协作组任务
    </label>
    <m3e-input-chip v-if="sectorFilter" class="sector-filter-chip" variant="tonal" removable
      remove-label="清除板块筛选" @remove="sectorFilter = ''; ensureSelectedVisible()">
      板块：{{ sectorName(sectorFilter) }}
    </m3e-input-chip>
    <m3e-input-chip v-if="contractFilter" class="sector-filter-chip" variant="tonal" removable
      remove-label="清除协作组筛选" @remove="contractFilter = ''; ensureSelectedVisible()">
      契约：{{ contractOf(contractFilter)?.title || contractFilter }}
    </m3e-input-chip>
    <span class="grow"></span>
    <TaskSelectionControls :selection="selection" :hub="hub" />
  </div>

  <TaskBatchStatusStrip :hub="hub" />
</div>
</template>

<style scoped>
/* 列表工具区：搜索行 + 状态两行 + 排序一行 */
.task-tools {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin-bottom: 12px;
  min-width: 0;
}

.list-tools {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.tk-search {
  flex: 1;
  min-width: 0;
  --m3e-search-bar-container-color: var(--surface-container-high);
  --m3e-search-bar-container-height: 42px;
}

.tk-search-ic {
  font-size: 22px;
  color: var(--on-surface-variant);
}

.list-tools>m3e-button,
.list-more {
  flex: none;
}

.list-more {
  display: inline-flex;
  align-items: center;
}

.filter-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  min-width: 0;
}

.filter-row m3e-button-group {
  --m3e-button-extra-small-container-height: 32px;
  --m3e-button-extra-small-leading-space: 8px;
  --m3e-button-extra-small-trailing-space: 8px;
  --m3e-button-extra-small-icon-label-space: 3px;
  --m3e-button-extra-small-icon-size: 16px;
  --m3e-button-extra-small-label-text-font-size: 12px;
  --m3e-button-extra-small-label-text-line-height: 16px;
}

.filter-row m3e-button {
  --m3e-button-height: 32px;
  --m3e-button-padding-inline-start: 6px;
  --m3e-button-padding-inline-end: 6px;
  --m3e-button-hero-icon-size: 18px;
}

.filter-row .fcnt {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 16px;
  height: 16px;
  margin-left: 4px;
  padding: 0 4px;
  border-radius: var(--r-full);
  background: color-mix(in srgb, currentColor 14%, transparent);
  font-size: 11px;
  font-weight: 600;
  line-height: 1;
}

/* 状态 / 排序：文字下拉，状态多余项收进「更多状态」 */
.status-more-select,
.sort-select {
  flex: none;
  width: 132px;
  --m3e-form-field-width: 132px;
  --m3e-form-field-icon-size: 18px;
  --m3e-form-field-font-size: 12px;
  --m3e-form-field-line-height: 16px;
  --m3e-form-field-label-font-size: 12px;
  --m3e-form-field-label-line-height: 16px;
  --m3e-form-field-subscript-font-size: 12px;
  --m3e-form-field-subscript-line-height: 16px;
  --md-sys-density-scale: -4;
}

/* 状态下拉要能放下「已归档 · 118」这类最长选项，不再被截成「已归档 · …」 */
.status-more-select {
  width: 136px;
  --m3e-form-field-width: 136px;
}

.contract-task-toggle {
  display: inline-flex;
  align-items: center;
  flex: none;
  font-size: 14px;
  white-space: nowrap;
  cursor: pointer;
  user-select: none;
}

.filter-row .status-more-select m3e-option,
.filter-row .sort-select m3e-option {
  font-size: 13px;
}

.sector-filter-chip {
  --md-sys-density-scale: -2;
  max-width: 240px;
}
</style>
