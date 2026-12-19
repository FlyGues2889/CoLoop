<script setup>
/* 权限请求：单次允许 / 本会话全部允许 / 拒绝；高危操作只能逐次确认 */
import ModalDialog from "./ModalDialog.vue";
import M3Button from "./m3/M3Button.vue";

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
      <div v-if="req.dangerous" class="warn">
        <span class="msr-fill" aria-hidden="true">warning</span>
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
      <p v-if="!req.dangerous" class="hint">全部允许：本会话内后续请求不再询问，高危操作仍会逐次确认。</p>
    </div>

    <template #foot>
      <M3Button variant="text" icon="close" @click="emit('answer', false, false)">拒绝</M3Button>
      <M3Button v-if="!req.dangerous" variant="tonal" icon="done_all" @click="emit('answer', true, true)">
        全部允许
      </M3Button>
      <M3Button variant="filled" icon="check" @click="emit('answer', true, false)">允许一次</M3Button>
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

.warn {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 8px 10px;
  border-radius: var(--r-md);
  background: var(--warn-container);
  color: var(--on-warn-container);
  font-size: 12.5px;
  line-height: 1.5;
}

.warn .msr-fill {
  flex: none;
  font-size: 16px;
  line-height: 19px;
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