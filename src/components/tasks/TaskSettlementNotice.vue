<script setup>
import { computed, ref, inject } from "vue";
import DetailNotice from "../DetailNotice.vue";
import AppDialog from "../AppDialog.vue";
import { TASK_PAGE } from "./taskContext.js";
import {
  settlementState,
  settlementLabel,
  settlementTone,
  settlementIcon,
  settlementCountsText,
  settlementRetryable,
  settlementConfirmable,
  isUnsettled,
} from "../../lib/settlement.js";

const ctx = inject(TASK_PAGE);
const { sel, retryOutbox, confirmResult, isActing } = ctx;

const visible = computed(() => !!sel.value && isUnsettled(sel.value));
const state = computed(() => settlementState(sel.value));
const tone = computed(() => settlementTone(sel.value));
const icon = computed(() => settlementIcon(sel.value));
const counts = computed(() => settlementCountsText(sel.value));
const canRetry = computed(() => settlementRetryable(sel.value));
const canConfirm = computed(() => settlementConfirmable(sel.value));

const confirmOpen = ref(false);
const confirmNote = ref("");

function openConfirm() {
  confirmNote.value = "";
  confirmOpen.value = true;
}
function closeConfirm() {
  confirmOpen.value = false;
}
function submitConfirm() {
  const t = sel.value;
  if (!t) return;
  closeConfirm();
  void confirmResult(t, confirmNote.value.trim());
}
</script>

<template>
  <template v-if="visible">
    <DetailNotice :tone="tone" :icon="icon" :title="settlementLabel(sel)" :detail="counts">
      <template #action>
        <m3e-button v-if="canRetry" variant="outlined" size="extra-small"
          :disabled="isActing(sel.id, 'retry')" @click="retryOutbox(sel)">
          <span v-if="isActing(sel.id, 'retry')" class="material-symbols-rounded spin" slot="icon"
            aria-hidden="true">progress_activity</span>
          <span v-else class="material-symbols-rounded" slot="icon" aria-hidden="true">refresh</span>
          重试失败步骤
        </m3e-button>
        <m3e-button v-if="canConfirm" variant="tonal" size="extra-small"
          :disabled="isActing(sel.id, 'confirm')" @click="openConfirm">
          <span v-if="isActing(sel.id, 'confirm')" class="material-symbols-rounded spin" slot="icon"
            aria-hidden="true">progress_activity</span>
          <span v-else class="material-symbols-rounded" slot="icon" aria-hidden="true">fact_check</span>
          确认结果
        </m3e-button>
      </template>
    </DetailNotice>

    <AppDialog :open="confirmOpen" alert dismissible max-width="440px" @close="closeConfirm">
      <template #header>
        <div class="dlg-title">确认结果已生效</div>
        <div class="dlg-sub">{{ sel ? `#${sel.id}` : "" }}</div>
      </template>
      <div class="confirm-body">
        <p class="dlg-text">
          若外部副作用（推送、提交、级联任务等）实际已经生效，确认后任务将标记为「已完成收尾」；
          未生效的步骤不要确认。
        </p>
        <textarea class="form-ta" aria-label="确认备注" autocomplete="off" spellcheck="false"
          placeholder="备注（可选，例如：已推送远端）" :value="confirmNote"
          @input="confirmNote = $event.target.value"></textarea>
      </div>
      <template #actions>
        <m3e-button variant="text" @click="closeConfirm">取消</m3e-button>
        <m3e-button variant="filled" @click="submitConfirm">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">fact_check</span>
          确认已生效
        </m3e-button>
      </template>
    </AppDialog>
  </template>
</template>

<style scoped>
.confirm-body {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
</style>
