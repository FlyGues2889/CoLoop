<script setup>
import { inject } from "vue";
import AppDialog from "../AppDialog.vue";
import StatusChip from "../StatusChip.vue";
import { CONTRACT_CTX } from "./contractContext.js";

const ctx = inject(CONTRACT_CTX);
const {
  verifyResult,
} = ctx;
</script>

<template>
<AppDialog
  :open="!!verifyResult"
  dismissible
  max-width="600px"
  aria-label="联合验收结果"
  @close="verifyResult = null"
>
  <template #header>
    <h2 class="dlg-title">契约联合验收</h2>
    <div class="dlg-sub">{{ verifyResult?.note }}</div>
  </template>
  <div v-if="verifyResult" class="task-form">
    <m3e-list variant="segmented" class="form-list">
      <m3e-list-item v-for="cl in verifyResult.clauses" :key="cl.id" class="form-item">
        <span
          slot="leading"
          class="material-symbols-rounded"
          aria-hidden="true"
        >{{ cl.passed ? "check_circle" : "error" }}</span>
        <h3 class="fl-title">{{ cl.id }} {{ cl.title }}</h3>
        <div slot="supporting-text" class="fl-body">
          <p class="quiet">断言：{{ cl.assertion }}</p>
          <p class="tiny clause-reason">{{ cl.reason || "（无依据）" }}</p>
        </div>
        <StatusChip slot="trailing" plain :tone="cl.passed ? 'ok' : 'bad'">
          {{ cl.passed ? "通过" : "未通过" }}
        </StatusChip>
      </m3e-list-item>
    </m3e-list>
  </div>
  <template #actions>
    <span class="grow"></span>
    <m3e-button variant="filled" @click="verifyResult = null">关闭</m3e-button>
  </template>
</AppDialog>
</template>
