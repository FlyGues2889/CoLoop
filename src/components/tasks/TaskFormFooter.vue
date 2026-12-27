<script setup>
import { reactive } from "vue";

/* 任务表单弹窗底部公共区：AI 补全、错误 + 宿主操作按钮插槽 */
const props = defineProps({
  ctx: { type: Object, required: true },
  error: { type: String, default: "" },
  showAi: { type: Boolean, default: true },
});
const ctx = reactive(props.ctx);
</script>

<template>
  <div class="dlg-foot-left grow">
    <div v-if="showAi && ctx.taskStep === 0 && ctx.editing && ctx.editing.acceptanceMode !== 'manual'"
      class="dlg-foot-ai">
      <m3e-button variant="outlined" size="small"
        :disabled="ctx.editing.acceptanceBusy" @click="ctx.generateAcceptance()">
        <span class="material-symbols-rounded" slot="icon"
          :class="{ spin: ctx.editing.acceptanceBusy }" aria-hidden="true">{{
            ctx.editing.acceptanceBusy ? "progress_activity" : "auto_awesome" }}</span>
        {{ ctx.editing.acceptanceBusy ? "补全中…" : "AI补全" }}
      </m3e-button>
    </div>
    <div v-if="$slots['ai-extra']" class="dlg-foot-extra">
      <slot name="ai-extra" />
    </div>
    <p v-if="error" class="inline-error footer-error" role="alert">
      <span class="material-symbols-rounded" aria-hidden="true">error</span>
      <span>{{ error }}</span>
    </p>
  </div>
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

.dlg-foot-extra {
  display: inline-flex;
  align-items: center;
  flex: none;
  min-width: 0;
}

.footer-error {
  margin: 0;
  max-width: 100%;
}
</style>