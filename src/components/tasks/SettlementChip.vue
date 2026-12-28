<script setup>
import { computed } from "vue";
import StatusChip from "../StatusChip.vue";
import { settlementState, settlementLabel, settlementTone, settlementIcon, settlementCopy } from "../../lib/settlement.js";

/* 结算状态 chip：列表 / 详情 / 回合 / 活动记录统一复用；无结算状态时不渲染 */
const props = defineProps({
  task: { type: Object, required: true },
  plain: { type: Boolean, default: true },
  showLabel: { type: Boolean, default: true },
  /* 紧凑徽标形态（按语义色带底色），列表 meta 行用 */
  badge: { type: Boolean, default: false },
});

const state = computed(() => settlementState(props.task));
const tone = computed(() => settlementTone(props.task));
const icon = computed(() => settlementIcon(props.task));
const label = computed(() => settlementLabel(props.task));
const title = computed(() => settlementCopy(props.task));
</script>

<template>
  <StatusChip
    v-if="state"
    :plain="plain"
    :badge="badge"
    class="settlement-chip"
    :tone="tone"
    :icon="icon"
    :title="title"
    :aria-label="label"
  >
    <template v-if="showLabel">{{ label }}</template>
  </StatusChip>
</template>

<style scoped>
.settlement-chip {
  flex: none;
}
</style>
