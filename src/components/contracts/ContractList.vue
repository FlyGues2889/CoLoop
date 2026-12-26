<script setup>
import { inject } from "vue";
import EmptyState from "../EmptyState.vue";
import StatusChip from "../StatusChip.vue";
import { CONTRACT_CTX } from "./contractContext.js";

const ctx = inject(CONTRACT_CTX);
const {
  contracts,
  selectContract,
  selectedId,
  statusText,
  statusTone,
  tasks,
  versionLabel,
} = ctx;
</script>

<template>
<div class="list">
  <EmptyState
    v-if="!contracts.length"
    icon="handshake"
    title="暂无协作契约"
    sub="先让主 Agent 产出方案与契约，审批锁定后再拆分任务"
  />
  <m3e-selection-list
    v-else
    variant="segmented"
    hide-selection-indicator
    class="task-list"
    aria-label="契约列表"
    @change="selectContract($event.target.value)"
  >
    <m3e-list-option
      v-for="c in contracts"
      :key="c.id"
      :value="c.id"
      :selected="selectedId === c.id"
      class="tk-item nav-item"
    >
      <span class="tk-item-top">
        <span class="ttl">{{ c.title }}</span>
        <StatusChip
          plain
          class="status-pill"
          :tone="statusTone(c)"
          :icon="c.status === 'locked' ? 'lock' : 'edit_note'"
        >{{ statusText(c) }}</StatusChip>
      </span>
      <span slot="supporting-text" class="tmeta">
        <span class="tk-meta-line">
          <span class="mono tiny">{{ versionLabel(c) }}</span>
          <span>· {{ (c.clauses || []).length }} 条条款</span>
        </span>
        <span class="tk-sub">
          <span class="tk-metrics">
            <span class="tk-metric">
              <span class="material-symbols-rounded tk-m-icon" aria-hidden="true">checklist</span>
              {{ tasks.filter((t) => t.contract_id === c.id).length }} 个子任务
            </span>
          </span>
        </span>
      </span>
    </m3e-list-option>
  </m3e-selection-list>
</div>
</template>
