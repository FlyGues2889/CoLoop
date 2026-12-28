<script setup>
import { computed, inject } from "vue";
import StatusChip from "../StatusChip.vue";
import {
  relayPlanOf,
  relayCurrentStep,
  relayProgressText,
} from "../../lib/collabModes.js";
import { TASK_PAGE } from "./taskContext.js";

/* 接力任务详情：成员顺序与当前进度（只读）。无接力计划时不渲染。 */
const props = defineProps({ task: { type: Object, required: true } });
const ctx = inject(TASK_PAGE, null);

const plan = computed(() => relayPlanOf(props.task));
const current = computed(() => relayCurrentStep(props.task));

function agentName(id) {
  return ctx?.agentName ? ctx.agentName(id) : id;
}

const summary = computed(() => relayProgressText(props.task, agentName));

const thoughtLabel = (member) => member.thoughtLevel || "";
</script>

<template>
  <m3e-list v-if="plan.length" variant="segmented" class="relay-list" aria-label="接力进度">
    <m3e-list-item>
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">route</span>
      接力进度
      <StatusChip plain slot="trailing" tone="accent">{{ summary }}</StatusChip>
    </m3e-list-item>
    <m3e-list-item v-for="(member, idx) in plan" :key="idx" class="relay-step"
      :class="{ 'is-current': current && idx === current.index }">
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">
        {{ idx === current?.index ? "play_arrow" : "looks_one" }}
      </span>
      <h3 class="fl-title">
        第 {{ idx + 1 }} 棒
        <StatusChip v-if="idx === current?.index" plain tone="accent">当前</StatusChip>
      </h3>
      <div slot="supporting-text" class="fl-body relay-meta">
        <StatusChip tone="neutral">{{ agentName(member.agent) }}</StatusChip>
        <StatusChip v-if="member.model" tone="neutral">{{ member.model }}</StatusChip>
        <StatusChip v-if="thoughtLabel(member)" tone="neutral">{{ thoughtLabel(member) }}</StatusChip>
      </div>
    </m3e-list-item>
  </m3e-list>
</template>

<style scoped>
.relay-list {
  margin: 8px 0 0;
}

.relay-step.is-current .fl-title {
  color: var(--primary);
}

.relay-meta {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}
</style>
