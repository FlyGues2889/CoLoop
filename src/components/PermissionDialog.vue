<script setup>
/* 权限请求：单次允许 / 本任务内批量放行 / 拒绝 */
import ModalDialog from "./ModalDialog.vue";

const props = defineProps({
  req: { type: Object, required: true },
});
const emit = defineEmits(["answer"]);

const kindLabels = {
  read: "读取",
  edit: "写入",
  execute: "命令",
  fetch: "网络",
  other: "操作",
};
</script>

<template>
  <ModalDialog
    title="权限请求"
    :subtitle="`${req.tool || req.kind} · ${kindLabels[req.kind] || req.kind} · ${req.timeoutSecs} 秒后自动拒绝`"
    :width="460"
    aria-label="权限请求"
    @close="emit('answer', false, false)"
  >
    <div class="detail">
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
      <p class="hint">
        选择「批量允许」后，本任务内同一类请求（同工具或同操作类型）不再逐一询问。
      </p>
    </div>

    <template #foot>
      <button class="btn btn-ghost" @click="emit('answer', false, false)">
        <span class="msr" aria-hidden="true">close</span>拒绝
      </button>
      <button class="btn btn-tonal" @click="emit('answer', true, true)">
        <span class="msr" aria-hidden="true">done_all</span>批量允许
      </button>
      <button class="btn btn-primary" @click="emit('answer', true, false)">
        <span class="msr" aria-hidden="true">check</span>允许一次
      </button>
    </template>
  </ModalDialog>
</template>

<style scoped>
.detail {
  padding: 14px 16px;
  border-radius: var(--r-lg);
  background: var(--surface-container-lowest);
  display: flex;
  flex-direction: column;
  gap: 10px;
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
  font-weight: 600;
  color: var(--on-surface-variant);
}

.v {
  flex: 1;
  min-width: 0;
  font-size: 13px;
  line-height: 1.5;
  white-space: pre-wrap;
  word-break: break-all;
  user-select: text;
}

.hint {
  margin: 0;
  padding-top: 4px;
  border-top: 1px solid var(--outline-variant);
  font-size: 12px;
  line-height: 17px;
  color: var(--on-surface-variant);
}
</style>