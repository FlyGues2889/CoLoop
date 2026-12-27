<script setup>
import { inject } from "vue";
import EmptyState from "../EmptyState.vue";
import StatusChip from "../StatusChip.vue";
import { openContextMenu } from "../../composables/useContextMenu.js";
import { showSnackbar } from "../../composables/useSnackbar.js";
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
  startEdit,
  approveContract,
  confirmDelete,
} = ctx;

async function copyName(c) {
  const val = String(c?.title || "");
  if (!val) return;
  try {
    if (navigator.clipboard?.writeText) await navigator.clipboard.writeText(val);
    else throw new Error("clipboard unavailable");
    showSnackbar("已复制契约名称");
  } catch (_) {
    showSnackbar("复制失败，请手动复制");
  }
}

function openMenu(ev, c) {
  const locked = c.status === "locked";
  const items = [
    { key: "edit", icon: "edit", label: "编辑", onSelect: () => startEdit(c) },
    locked
      ? {
          key: "upgrade",
          icon: "upgrade",
          label: `升版 v${(c.version || 1) + 1}`,
          onSelect: () => approveContract(c),
        }
      : { key: "approve", icon: "lock", label: "审批锁定 v1", onSelect: () => approveContract(c) },
    { key: "copy", icon: "content_copy", label: "复制名称", onSelect: () => copyName(c) },
    { key: "delete", icon: "delete", label: "删除", danger: true, onSelect: () => { confirmDelete.value = c; } },
  ];
  openContextMenu(ev, items);
}

function onKeyMenu(ev, c) {
  if (ev.key === "ContextMenu" || (ev.key === "F10" && ev.shiftKey)) {
    ev.preventDefault();
    ev.stopPropagation();
    openMenu(ev, c);
  }
}
</script>

<template>
<div class="list">
  <EmptyState v-if="!contracts.length" icon="handshake" title="暂无协作契约" />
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
      @contextmenu.prevent.stop="openMenu($event, c)"
      @keydown="onKeyMenu($event, c)"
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
              {{ tasks.filter((t) => t.contract_id === c.id).length }} 个子任务
            </span>
          </span>
        </span>
      </span>
    </m3e-list-option>
  </m3e-selection-list>
</div>
</template>
