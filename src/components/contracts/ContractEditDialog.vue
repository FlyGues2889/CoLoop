<script setup>
import { inject, ref } from "vue";
import AppDialog from "../AppDialog.vue";
import { CONTRACT_CTX } from "./contractContext.js";

const ctx = inject(CONTRACT_CTX);
const {
  editDirty,
  editStep,
  editStepEnterable,
  editSteps,
  editing,
  generateContract,
  generating,
  onEditStepChange,
  saveContract,
  saving,
  setEditStep,
} = ctx;

const formRef = ref(null);

function save() {
  return saveContract(formRef.value);
}
</script>

<template>
<AppDialog
  :open="!!editing"
  dismissible
  width="760px"
  height="760px"
  aria-label="协作契约"
  @close="editing = null"
>
  <template #header>
    <h2 class="dlg-title">{{ editing?._mode === "edit" ? (editing.locked ? "编辑契约并升版" : "编辑契约") : "新建契约" }}</h2>
    <m3e-stepper class="task-stepper" @change="onEditStepChange">
      <m3e-step
        v-for="(s, i) in editSteps"
        :key="s.id"
        :selected="editStep === i"
        :completed="i < editStep"
        :disabled="i > editStep && !editStepEnterable(i)"
      >
        <span slot="icon" class="material-symbols-rounded" aria-hidden="true">{{ s.icon }}</span>
        {{ s.label }}
      </m3e-step>
    </m3e-stepper>
  </template>

  <div v-if="editing" ref="formRef" class="task-form">
    <m3e-list v-if="editStep === 0" variant="segmented" class="form-list" aria-label="方案与契约">
      <m3e-list-item class="form-item" data-task-field="title">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">title</span>
        <h3 class="fl-title">契约名称</h3>
        <div slot="supporting-text" class="fl-body">
          <input
            class="form-input"
            type="text"
            aria-label="契约名称"
            placeholder="例如：图片水印协作流程"
            :value="editing.title"
            @input="editing.title = $event.target.value"
          />
          <p v-if="editing.error && editing.errorField === 'title'" class="inline-error" role="alert">
            <span class="material-symbols-rounded" aria-hidden="true">error</span>
            <span>{{ editing.error }}</span>
          </p>
        </div>
      </m3e-list-item>
      <m3e-list-item class="form-item">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">edit_note</span>
        <h3 class="fl-title">需求说明</h3>
        <div slot="supporting-text" class="fl-body">
          <textarea
            class="form-ta"
            aria-label="需求说明"
            placeholder="要协作完成的目标、背景与约束"
            :value="editing.goal"
            @input="editing.goal = $event.target.value"
          ></textarea>
        </div>
      </m3e-list-item>
      <m3e-list-item class="form-item" data-task-field="body">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">description</span>
        <h3 class="fl-title">方案正文（Markdown）</h3>
        <div slot="supporting-text" class="fl-body">
          <textarea
            class="form-ta contract-body-ta"
            aria-label="方案正文"
            placeholder="接口定义、职责归属、幂等约束"
            :value="editing.body"
            @input="editing.body = $event.target.value"
          ></textarea>
          <p v-if="editing.error && editing.errorField === 'body'" class="inline-error" role="alert">
            <span class="material-symbols-rounded" aria-hidden="true">error</span>
            <span>{{ editing.error }}</span>
          </p>
        </div>
      </m3e-list-item>
      <m3e-list-item class="form-item" data-task-field="clauses">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">gavel</span>
        <h3 class="fl-title">可检条款</h3>
        <div slot="supporting-text" class="fl-body">
          <p class="fl-hint">每行一条：标题 | 归属 | 断言</p>
          <textarea
            class="form-ta contract-body-ta"
            aria-label="可检条款"
            placeholder="后端只加一次水印 | 后端 | 后端仅一处加水印，前端不做水印处理"
            :value="editing.clausesText"
            @input="editing.clausesText = $event.target.value"
          ></textarea>
        </div>
      </m3e-list-item>
    </m3e-list>

    <m3e-list v-else variant="segmented" class="form-list" aria-label="拆分任务">
      <m3e-list-item>
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">info</span>
        <h3 class="fl-title">下一步</h3>
        <div slot="supporting-text" class="fl-body">
          <p class="quiet">{{ editing.locked ? "保存并升版后，在契约详情页拆分任务。" : "保存并审批锁定后，在契约详情页拆分任务。" }}</p>
        </div>
      </m3e-list-item>
    </m3e-list>
  </div>

  <template #actions>
    <div v-if="editStep === 0 && editing" class="dlg-foot-ai">
      <m3e-button
        variant="outlined"
        size="small"
        :disabled="generating || saving"
        @click="generateContract"
      >
        <span
          class="material-symbols-rounded"
          slot="icon"
          :class="{ spin: generating }"
          aria-hidden="true"
        >{{ generating ? "progress_activity" : "auto_awesome" }}</span>
        {{ generating ? "补全中…" : "AI补全" }}
      </m3e-button>
      <p v-if="editing.aiError" class="inline-error" role="alert">
        <span class="material-symbols-rounded" aria-hidden="true">error</span>
        <span>{{ editing.aiError }}</span>
      </p>
    </div>
    <span class="grow"></span>
    <m3e-icon-button v-if="editStep > 0" variant="tonal" @click="setEditStep(0)">
      <span class="material-symbols-rounded" aria-hidden="true">arrow_back</span>
    </m3e-icon-button>
    <m3e-button variant="outlined" @click="editing = null">取消</m3e-button>
    <m3e-button
      v-if="editStep === 0"
      variant="filled"
      :disabled="saving || !editDirty"
      :title="editing?.locked && !editDirty ? '未修改契约内容' : ''"
      @click="save"
    >
      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">save</span>
      {{
        saving
          ? editing?.locked ? "升版中…" : "保存中…"
          : editing?.locked ? `保存并升版 v${(editing.version || 1) + 1}` : "保存草稿"
      }}
    </m3e-button>
    <m3e-button v-else variant="filled" @click="setEditStep(0)">
      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">arrow_forward</span>
      返回契约
    </m3e-button>
  </template>
</AppDialog>
</template>

<style scoped>
.dlg-foot-ai {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 4px;
  min-width: 0;
  max-width: min(360px, 100%);
}
</style>
