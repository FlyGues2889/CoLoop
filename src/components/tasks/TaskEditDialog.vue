<script setup>
import { inject } from "vue";
import AppDialog from "../AppDialog.vue";
import TaskFormFields from "./TaskFormFields.vue";
import { TASK_PAGE } from "./taskContext.js";

const ctx = inject(TASK_PAGE);
const {
  autosaveNote,
  cancelEdit,
  editing,
  editPrimaryAction,
  editingCanSave,
  generateAcceptance,
  nextStepBlocked,
  nextStepHint,
  onTaskStepChange,
  saveNew,
  saveOnly,
  setTaskStep,
  taskStep,
  taskStepEnterable,
  taskSteps,
  toggleUnattended,
} = ctx;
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

  <div v-if="editing" class="task-form">
    <TaskFormFields :ctx="ctx" />
  </div>

  <template #actions>
    <div class="dlg-foot-left grow">
      <div v-if="taskStep === 0 && editing && editing.acceptanceMode !== 'manual'" class="dlg-foot-ai">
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
      <label class="unattended-toggle" :class="{ on: !!(editing && editing.unattended) }">
        <span class="unattended-copy">
          <span class="unattended-title">无人值守模式</span>
          <span class="unattended-info material-symbols-rounded" role="img"
            aria-label="执行中自动允许所有操作，不再逐次询问"
            title="执行中自动允许所有操作，不再逐次询问">info</span>
        </span>
        <m3e-switch :checked="!!(editing && editing.unattended)" aria-label="无人值守模式"
          @change="toggleUnattended($event.target.checked)"></m3e-switch>
      </label>
      <span v-if="autosaveNote" class="tiny">{{ autosaveNote }}</span>
    </div>
    <span v-if="nextStepBlocked && nextStepHint" class="tiny step-block-hint">{{ nextStepHint }}</span>
    <m3e-icon-button v-if="taskStep > 0" variant="tonal" @click="setTaskStep(taskStep - 1)">
      <span class="material-symbols-rounded" aria-hidden="true">arrow_back</span>
    </m3e-icon-button>
    <m3e-button variant="outlined" :disabled="!editingCanSave"
      :title="editingCanSave ? '仅保存，不派发' : '补全任务内容并选择 Agent 后可保存'" @click="saveOnly">
      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">save</span>
      保存
    </m3e-button>
    <m3e-button v-if="taskStep < taskSteps.length - 1" variant="filled" :disabled="nextStepBlocked"
      :title="nextStepBlocked ? nextStepHint : ''" @click="setTaskStep(taskStep + 1)">
      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">arrow_forward</span>
      下一步
    </m3e-button>
    <m3e-button v-else variant="filled" :disabled="!editingCanSave"
      :title="editingCanSave ? '' : '补全任务内容并选择 Agent 后可继续'" @click="saveNew">
      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{ editPrimaryAction.icon
      }}</span>
      {{ editPrimaryAction.label }}
    </m3e-button>
  </template>
</AppDialog>
</template>

<style scoped>
/* 任务弹窗左下角：AI 补全 + 无人值守模式开关 */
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
</style>