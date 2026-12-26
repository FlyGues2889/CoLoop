<script setup>
import { inject, ref } from "vue";
import AppDialog from "../AppDialog.vue";
import TaskFormFields from "./TaskFormFields.vue";
import { TASK_PAGE } from "./taskContext.js";

const ctx = inject(TASK_PAGE);
const {
  cancelEdit,
  editing,
  editPrimaryAction,
  focusFirstMissing,
  focusMissingStep,
  generateAcceptance,
  onTaskStepChange,
  saveNew,
  saveOnly,
  setTaskStep,
  taskStep,
  taskStepEnterable,
  taskSteps,
} = ctx;

const formRef = ref(null);

function nextStep() {
  if (focusMissingStep(taskStep.value, formRef.value)) return;
  setTaskStep(taskStep.value + 1);
}

function submitOnly() {
  if (focusFirstMissing(formRef.value)) return;
  void saveOnly();
}

function submitPrimary() {
  if (focusFirstMissing(formRef.value)) return;
  void saveNew();
}
</script>

<template>
<!-- 新建 / 编辑任务弹窗 -->
<AppDialog :open="!!editing" dismissible width="760px" height="760px"
  :aria-label="editing && editing._mode === 'edit' ? '编辑任务' : '新建任务'" @close="cancelEdit">
  <template #header>
    <h2 class="dlg-title">
      {{ editing && editing._mode === "edit" ? "编辑任务" : "新建任务" }}
    </h2>
    <m3e-stepper class="task-stepper"
      :aria-label="editing && editing._mode === 'edit' ? '编辑任务' : '新建任务'"
      @change="onTaskStepChange">
      <m3e-step v-for="(s, i) in taskSteps" :key="s.id" :selected="taskStep === i"
        :completed="i < taskStep" :disabled="i > taskStep && !taskStepEnterable(i)">
        <span slot="icon" class="material-symbols-rounded" aria-hidden="true">{{ s.icon }}</span>
        {{ s.label }}
      </m3e-step>
    </m3e-stepper>
  </template>

  <div v-if="editing" ref="formRef" class="task-form">
    <TaskFormFields :ctx="ctx" />
  </div>

  <template #actions>
    <div v-if="taskStep === 0 && editing && editing.acceptanceMode !== 'manual'" class="dlg-foot-left grow">
      <m3e-button variant="outlined" size="small" :disabled="editing.acceptanceBusy"
        @click="generateAcceptance()">
        <span class="material-symbols-rounded" slot="icon" :class="{ spin: editing.acceptanceBusy }"
          aria-hidden="true">{{ editing.acceptanceBusy ? "progress_activity" : "auto_awesome" }}</span>
        {{ editing.acceptanceBusy ? "补全中…" : "AI补全" }}
      </m3e-button>
      <p v-if="editing.acceptanceError" class="inline-error" role="alert">
        <span class="material-symbols-rounded" aria-hidden="true">error</span>
        <span>{{ editing.acceptanceError }}</span>
      </p>
    </div>
    <span v-else class="grow"></span>
    <m3e-icon-button v-if="taskStep > 0" variant="tonal" aria-label="上一步"
      @click="setTaskStep(taskStep - 1)">
      <span class="material-symbols-rounded" aria-hidden="true">arrow_back</span>
    </m3e-icon-button>
    <m3e-button variant="outlined" :disabled="!!editing?._submitting"
      title="仅保存，不派发" @click="submitOnly">
      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">save</span>
      保存
    </m3e-button>
    <m3e-button v-if="taskStep < taskSteps.length - 1" variant="filled"
      :disabled="!!editing?._submitting" @click="nextStep">
      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">arrow_forward</span>
      下一步
    </m3e-button>
    <m3e-button v-else variant="filled" :disabled="!!editing?._submitting"
      @click="submitPrimary">
      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{ editPrimaryAction.icon
      }}</span>
      {{ editPrimaryAction.label }}
    </m3e-button>
  </template>
</AppDialog>
</template>

<style scoped>
.dlg-foot-left {
  display: flex;
  align-items: center;
  gap: 12px;
  flex-wrap: wrap;
  min-width: 0;
}

.dlg-foot-left .inline-error {
  margin: 0;
  max-width: 100%;
}
</style>