<script setup>
import { reactive } from "vue";

/* 任务表单弹窗底部公共区：AI 补全、无人值守开关、步骤提示 + 宿主操作按钮插槽 */
const props = defineProps({
  ctx: { type: Object, required: true },
  error: { type: String, default: "" },
});
const ctx = reactive(props.ctx);
</script>

<template>
  <div class="dlg-foot-left grow">
    <div v-if="ctx.taskStep === 0 && ctx.editing && ctx.editing.acceptanceMode !== 'manual'"
      class="dlg-foot-ai">
      <m3e-button variant="outlined" size="small"
        :disabled="ctx.editing.acceptanceBusy" @click="ctx.generateAcceptance()">
        <span class="material-symbols-rounded" slot="icon"
          :class="{ spin: ctx.editing.acceptanceBusy }" aria-hidden="true">{{
            ctx.editing.acceptanceBusy ? "progress_activity" : "auto_awesome" }}</span>
        {{ ctx.editing.acceptanceBusy ? "补全中…" : "AI补全" }}
      </m3e-button>
    </div>
    <label class="unattended-toggle" :class="{ on: !!(ctx.editing && ctx.editing.unattended) }">
      <span class="unattended-copy">
        <span class="unattended-title">无人值守模式</span>
        <span class="unattended-info material-symbols-rounded" role="img"
          aria-label="执行中自动允许所有操作，不再逐次询问"
          title="执行中自动允许所有操作，不再逐次询问">info</span>
      </span>
      <m3e-switch :checked="!!(ctx.editing && ctx.editing.unattended)"
        aria-label="无人值守模式"
        @change="ctx.toggleUnattended($event.target.checked)"></m3e-switch>
    </label>
    <span v-if="ctx.autosaveNote" class="tiny">{{ ctx.autosaveNote }}</span>
    <p v-if="error" class="inline-error footer-error" role="alert">
      <span class="material-symbols-rounded" aria-hidden="true">error</span>
      <span>{{ error }}</span>
    </p>
  </div>
  <span v-if="ctx.nextStepBlocked && ctx.nextStepHint" class="tiny step-block-hint">{{
    ctx.nextStepHint }}</span>
  <slot />
</template>

<style scoped>
.dlg-foot-left {
  display: flex;
  align-items: center;
  gap: 12px;
  flex-wrap: wrap;
  min-width: 0;
}

.dlg-foot-ai {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 4px;
  min-width: 0;
  max-width: min(260px, 100%);
}

.unattended-toggle {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  cursor: pointer;
  user-select: none;
}

.unattended-copy {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  min-width: 0;
}

.unattended-title {
  color: var(--on-surface);
}

.unattended-info {
  font-size: 18px;
  color: var(--on-surface-variant);
  cursor: help;
}

.step-block-hint {
  align-self: center;
  color: var(--on-surface-variant);
}

.footer-error {
  margin: 0;
  max-width: 100%;
}
</style>