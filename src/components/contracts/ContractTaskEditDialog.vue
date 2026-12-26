<script setup>
import { inject, ref } from "vue";
import AppDialog from "../AppDialog.vue";
import TaskFormFields from "../tasks/TaskFormFields.vue";
import TaskFormFooter from "../tasks/TaskFormFooter.vue";
import { CONTRACT_CTX } from "./contractContext.js";

const ctx = inject(CONTRACT_CTX);
const {
  editRow,
  editCtx,
  editError,
  editSaving,
  cancelEditTask,
  saveEditTask,
} = ctx;

const formRef = ref(null);

function nextStep() {
  if (editCtx.focusMissingStep(editCtx.taskStep, formRef.value)) return;
  editCtx.setTaskStep(editCtx.taskStep + 1);
}

function save() {
  return saveEditTask(formRef.value);
}
</script>

<template>
  <AppDialog :open="!!editRow" dismissible width="760px" height="760px" aria-label="编辑子任务"
    @close="cancelEditTask">
    <template #header>
      <h2 class="dlg-title">编辑任务</h2>
      <m3e-stepper class="task-stepper" aria-label="编辑任务" @change="editCtx.onTaskStepChange">
        <m3e-step v-for="(s, i) in editCtx.taskSteps" :key="s.id" :selected="editCtx.taskStep === i"
          :completed="i < editCtx.taskStep"
          :disabled="i > editCtx.taskStep && !editCtx.taskStepEnterable(i)">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">{{ s.icon }}</span>
          {{ s.label }}
        </m3e-step>
      </m3e-stepper>
    </template>

    <div v-if="editRow" ref="formRef" class="task-form">
      <TaskFormFields :ctx="editCtx" />
    </div>

    <template #actions>
      <TaskFormFooter :ctx="editCtx" :error="editError">
        <m3e-icon-button v-if="editCtx.taskStep > 0" variant="tonal" aria-label="上一步" title="上一步"
          :disabled="editSaving" @click="editCtx.setTaskStep(editCtx.taskStep - 1)">
          <span class="material-symbols-rounded" aria-hidden="true">arrow_back</span>
        </m3e-icon-button>
        <m3e-button variant="outlined" :disabled="editSaving" @click="cancelEditTask">取消</m3e-button>
        <m3e-button v-if="editCtx.taskStep < editCtx.taskSteps.length - 1" variant="filled"
          :disabled="editSaving" @click="nextStep">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">arrow_forward</span>
          下一步
        </m3e-button>
        <m3e-button v-else variant="filled" :disabled="editSaving"
          @click="save">
          <span class="material-symbols-rounded" slot="icon"
            :class="{ spin: editSaving }" aria-hidden="true">{{
              editSaving ? "progress_activity" : "save" }}</span>
          {{ editSaving ? "保存中…" : "保存修改" }}
        </m3e-button>
      </TaskFormFooter>
    </template>
  </AppDialog>
</template>