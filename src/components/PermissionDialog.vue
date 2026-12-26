<script setup>
/* 权限请求：单次允许 / 本会话无限制 / 拒绝；本会话无限制后所有操作自动放行，不再询问。
   也承载「跨出板块申请」：sectorOutside 为真时展示板块范围说明与对应提示。 */
import { computed } from "vue";
import AppDialog from "./AppDialog.vue";
import { presetLabel } from "../lib/presets.js";

const props = defineProps({
  req: { type: Object, required: true },
});
const emit = defineEmits(["answer"]);

const presetId = computed(() => props.req.permissionPreset || "supervised");
const dangerHint = computed(() =>
  ["accept_edits", "auto"].includes(presetId.value)
    ? "高危操作仍需人工确认（当前预设不放行高危）"
    : "高危操作，需要逐次确认。"
);

const kindLabels = {
  read: "读取",
  edit: "写入",
  execute: "命令",
  fetch: "网络",
  other: "操作",
};
</script>

<template>
  <AppDialog open alert min-width="460px" @close="emit('answer', false, false)">
    <template #header>
      <span class="dlg-title">{{ req.sectorOutside ? "跨出板块申请" : "权限请求" }}</span>
      <span class="dlg-sub">
        {{ `${req.tool || req.kind} · ${kindLabels[req.kind] || req.kind} · 预设：${presetLabel(req.permissionPreset)} · ${req.timeoutSecs} 秒后自动拒绝` }}
      </span>
    </template>

    <div class="detail">
      <div v-if="req.sectorOutside" class="warn">
        <span class="material-symbols-rounded-fill" aria-hidden="true">warning</span>
        <span>{{ req.sectorReason || "该操作超出当前任务的板块限制" }}；选择「本会话无限制」后本会话自动放行。</span>
      </div>
      <div v-else-if="req.dangerous" class="warn">
        <span class="material-symbols-rounded-fill" aria-hidden="true">warning</span>
        <span>{{ req.dangerReason || "高危操作" }}；{{ dangerHint }}</span>
      </div>
      <div v-if="req.title" class="line">
        <span class="k">操作</span>
        <span class="v">{{ req.title }}</span>
      </div>
      <div v-if="req.paths && req.paths.length" class="line">
        <span class="k">路径</span>
        <span class="v mono">{{ req.paths.join("\n") }}</span>
      </div>
      <div v-if="req.command" class="line">
        <span class="k">命令</span>
        <span class="v mono">{{ req.command }}</span>
      </div>
    </div>

    <template #actions>
      <m3e-button variant="text" @click="emit('answer', false, false)">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">close</span>
        拒绝
      </m3e-button>
      <m3e-button variant="tonal" @click="emit('answer', true, true)">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">done_all</span>
        本会话无限制
      </m3e-button>
      <m3e-button variant="filled" @click="emit('answer', true, false)">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">check</span>
        允许一次
      </m3e-button>
    </template>
  </AppDialog>
</template>

<style scoped>
.detail {
  padding: 14px 16px;
  border-radius: var(--r-md);
  background: var(--well);
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.warn {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 8px 10px;
  border-radius: var(--r-md);
  background: var(--warn-container);
  color: var(--on-warn-container);
  font-size: 12px;
  line-height: 16px;
}

.warn .material-symbols-rounded-fill {
  font-size: 16px;
  margin-top: 2px;
}

.line {
  display: flex;
  gap: 12px;
  align-items: baseline;
}

.k {
  flex: none;
  width: 32px;
  font-size: 12px;
  line-height: 16px;
  font-weight: 600;
  color: var(--on-surface-variant);
}

.v {
  flex: 1;
  min-width: 0;
  font-size: 14px;
  line-height: 20px;
  white-space: pre-wrap;
  word-break: break-all;
  user-select: text;
}

</style>
