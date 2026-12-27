<script setup>
import { computed } from "vue";
import { openContextMenu } from "../../composables/useContextMenu.js";

/* 选择 / 批量操作按钮组（任务页筛选行右端与小区域 list 操作按钮组 item 共用）：
   - 常态：「多选」outlined 按钮（所有列表入口统一 outlined）
   - 选择模式：「已选 N 项」+ 全选/取消全选 + 批量操作 ▾ + 退出
   - 进度 / 结果 / 明细不在这里展示，统一由 TaskBatchStatusStrip 独立成条承载 */
const props = defineProps({
  selection: { type: Object, required: true },
  hub: { type: Object, required: true },
  compact: { type: Boolean, default: false },
});
const emit = defineEmits(["menu-open"]);

const runner = computed(() => props.hub.runner);
const btnSize = computed(() => (props.compact ? "extra-small" : "small"));

const targets = computed(() =>
  props.selection.orderedSelectedIds.map((id) => props.hub.taskOf(id)).filter(Boolean)
);

const total = computed(() => props.selection.visibleIds.length);
const count = computed(() => props.selection.count);

function openBatchMenu(ev) {
  if (!count.value || runner.value.running) return;
  emit("menu-open");
  openContextMenu(ev.currentTarget || ev, props.hub.batchItems(targets.value));
}
</script>

<template>
  <div class="task-sel-ctl" :class="{ compact, active: selection.active }">
    <m3e-button
      v-if="!selection.active"
      variant="outlined"
      class="sel-enter-btn"
      :size="btnSize"
      title="进入多选模式（也可 Ctrl / Shift + 点击任务）"
      @click.stop="selection.enter()"
    >
      <span slot="icon" class="material-symbols-rounded" aria-hidden="true">checklist</span>
      多选
    </m3e-button>
    <template v-else>
      <span class="sel-count" aria-live="polite">已选 {{ count }} 项</span>
      <m3e-button
        variant="text"
        :size="btnSize"
        :disabled="!total"
        :title="selection.allSelected ? '取消全选' : '全选当前列表全部可见任务'"
        @click.stop="selection.toggleAll()"
      >
        <span slot="icon" class="material-symbols-rounded" aria-hidden="true">{{ selection.allSelected ? "remove_done" : "done_all" }}</span>
        {{ selection.allSelected ? "取消全选" : "全选" }}
      </m3e-button>
      <m3e-button
        variant="tonal"
        :size="btnSize"
        :disabled="!count || runner.running"
        @click.stop="openBatchMenu"
      >
        <span slot="icon" class="material-symbols-rounded" aria-hidden="true">playlist_add_check</span>
        批量操作
        <span slot="trailing-icon" class="material-symbols-rounded" aria-hidden="true">expand_more</span>
      </m3e-button>
      <m3e-button variant="text" :size="btnSize" title="退出多选" @click.stop="selection.exit()">
        <span slot="icon" class="material-symbols-rounded" aria-hidden="true">close</span>
        退出
      </m3e-button>
    </template>
  </div>
</template>