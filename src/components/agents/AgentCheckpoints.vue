<script setup>
import { computed, inject } from "vue";
import StatusChip from "../StatusChip.vue";
import { AGENTS_CTX } from "./agentsContext.js";
import {
  CHECKPOINT_TONE,
  checkpointIcon,
  checkpointStatusText,
  checkpointFix,
  normalizeCheckpoints,
} from "../../lib/agentCheckpoints.js";

/* Agent 接入四段检查点：CLI 已发现 / 自检通过 / 模型探测可用 / 最近一次真实任务成功。
   状态色点 + detail + 修复按钮；修复动作映射到 Agent 页已有流程。 */
const props = defineProps({
  agent: { type: Object, required: true },
});

const ctx = inject(AGENTS_CTX);
const openNewTask = inject("openNewTask", () => {});

const checkpoints = computed(() => normalizeCheckpoints(props.agent.checkpoints));

function toneOf(cp) {
  return CHECKPOINT_TONE[cp.status] || "neutral";
}

function onFix(cp) {
  const fix = checkpointFix(cp);
  if (!fix) return;
  const s = props.agent;
  switch (fix.action) {
    case "check":
      ctx.runOne(s);
      break;
    case "models":
      ctx.probeModel(s);
      break;
    case "rescan":
      ctx.refreshOne(s);
      break;
    case "task":
      openNewTask();
      break;
    default:
      break;
  }
}
</script>

<template>
  <m3e-list v-if="checkpoints.length" variant="segmented" class="agent-checkpoint-list" aria-label="接入检查点">
    <m3e-list-item v-for="cp in checkpoints" :key="cp.id">
      <span slot="leading" class="material-symbols-rounded cp-ic" :class="toneOf(cp)" aria-hidden="true">
        {{ checkpointIcon(cp.status) }}
      </span>
      {{ cp.label }}
      <span slot="trailing">
        <StatusChip :tone="toneOf(cp)">{{ checkpointStatusText(cp.status) }}</StatusChip>
      </span>
      <span slot="supporting-text" class="cp-support">
        <span class="cp-detail">{{ cp.detail || checkpointStatusText(cp.status) }}</span>
        <m3e-button
          v-if="checkpointFix(cp)"
          variant="text"
          size="extra-small"
          class="cp-fix"
          @click="onFix(cp)"
        >
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">wrench</span>
          {{ checkpointFix(cp).label }}
        </m3e-button>
      </span>
    </m3e-list-item>
  </m3e-list>
</template>

<style scoped src="./AgentCheckpoints.css"></style>
