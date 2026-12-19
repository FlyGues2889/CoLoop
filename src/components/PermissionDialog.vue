<script setup>
/* 权限请求：单次允许 / 本会话全部允许 / 拒绝；高危操作只能逐次确认 */
import AppDialog from "./AppDialog.vue";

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
  <AppDialog open alert min-width="460px" @close="emit('answer', false, false)">
    <template #header>
      <span class="dlg-title">权限请求</span>
      <span class="dlg-sub">
        {{ `${req.tool || req.kind} · ${kindLabels[req.kind] || req.kind} · ${req.timeoutSecs} 秒后自动拒绝` }}
      </span>
    </template>

    <div class="detail">
      <div v-if="req.dangerous" class="warn">
        <span class="material-symbols-rounded-fill" aria-hidden="true">warning</span>
        <span>{{ req.dangerReason || "高危操作" }}：批量放行不覆盖，必须逐次确认。</span>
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
      <p v-if="!req.dangerous" class="hint">
        全部允许：本会话内后续请求不再询问，高危操作仍会逐次确认。
      </p>
    </div>

    <template #actions>
      <m3e-button variant="text" @click="emit('answer', false, false)">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">close</span>
        拒绝
      </m3e-button>
      <m3e-button v-if="!req.dangerous" variant="tonal" @click="emit('answer', true, true)">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">done_all</span>
        全部允许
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
  border-radius: var(--r-lg);
  background: var(--surface-container-lowest);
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

.hint {
  margin: 0;
  padding-top: 4px;
  border-top: 1px solid var(--outline-variant);
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}
</style>
