<script setup>
import { inject } from "vue";
import AppDialog from "../AppDialog.vue";
import ComboPicker from "../combos/ComboPicker.vue";
import { TASK_PAGE } from "./taskContext.js";

const ctx = inject(TASK_PAGE);
const {
  DEFAULT_OPT,
  agents,
  confirmResume,
  ensureModels,
  modelSelectOptions,
  pickResumeAgent,
  resumeDdReady,
  resumeFor,
  resumeForm,
  resumeReuse,
  resumeTarget,
  selectableAgents,
  setResumeModel,
  setResumeReuse,
  setResumeThought,
  taskTitle,
  thoughtInfo,
  thoughtOptions,
  thoughtSelectOptions,
} = ctx;
</script>

<template>
<!-- 继续会话确认：沿用新建 / 编辑任务弹窗的分段表单与原生输入框 -->
<AppDialog :open="!!resumeTarget" dismissible width="760px" max-height="760px" @close="resumeFor = ''">
  <template #header>
    <div class="dlg-title">继续会话</div>
    <div class="dlg-sub">{{ resumeTarget ? taskTitle(resumeTarget) : "" }}</div>
  </template>
  <div v-if="resumeTarget" class="task-form resume-form">
    <m3e-list variant="segmented" class="form-list" aria-label="继续会话设置">
      <ComboPicker
        :root="ctx.proj.root"
        :agents="agents"
        :form="resumeForm"
        :model-options="modelSelectOptions"
        :thought-options="thoughtOptions"
        :pick-agent="pickResumeAgent"
        :set-model="setResumeModel"
        :set-thought="setResumeThought"
        :ensure-models="ensureModels"
      />

      <m3e-list-item class="form-item goal-item">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">edit_note</span>
        <h3 class="fl-title">补充信息</h3>
        <div slot="supporting-text" class="fl-body">
          <textarea class="form-ta" aria-label="补充信息" autocomplete="off" spellcheck="false"
            placeholder="例如：先修复失败的测试" :value="resumeForm.note"
            @input="resumeForm.note = $event.target.value"></textarea>
        </div>
      </m3e-list-item>

      <m3e-list-item class="form-item">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">layers</span>
        <h3 class="fl-title">复用范围</h3>
        <div slot="supporting-text" class="fl-body">
          <m3e-radio-group class="agent-radios" aria-label="复用范围"
            @change="setResumeReuse($event.target.value)">
            <label class="agent-radio" :class="{ on: resumeReuse === 'previous' }">
              <m3e-radio value="previous" :checked="resumeReuse === 'previous'"></m3e-radio>
              <span class="agent-radio-name">复用上次结果与上下文</span>
            </label>
            <label class="agent-radio" :class="{ on: resumeReuse === 'fresh' }">
              <m3e-radio value="fresh" :checked="resumeReuse === 'fresh'"></m3e-radio>
              <span class="agent-radio-name">全新开始，不带上次上下文</span>
            </label>
          </m3e-radio-group>
        </div>
      </m3e-list-item>

      <m3e-list-item class="form-item">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">smart_toy</span>
        <h3 class="fl-title">执行 Agent</h3>
        <div slot="supporting-text" class="fl-body">
          <m3e-radio-group class="agent-radios" aria-label="执行 Agent"
            @change="pickResumeAgent(agents.find((a) => a.id === $event.target.value))">
            <label v-for="a in selectableAgents" :key="a.id" class="agent-radio"
              :class="{ on: resumeForm.agent === a.id }">
              <m3e-radio :value="a.id" :checked="resumeForm.agent === a.id"></m3e-radio>
              <span class="agent-radio-name">{{ a.display }}</span>
            </label>
          </m3e-radio-group>
          <p v-if="resumeForm.agent && resumeForm.agent !== resumeTarget.agent" class="agent-hint">
            切换平台会开启新会话，并带入原任务说明与上一次回复。
          </p>
        </div>
      </m3e-list-item>

      <m3e-list-item class="form-item">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">memory</span>
        <h3 class="fl-title">模型</h3>
        <div slot="supporting-text" class="fl-body">
          <m3e-dropdown label="模型" hide-label hide-subscript="always" :value="resumeForm.model || DEFAULT_OPT"
            @change="setResumeModel($event.target.value)">
            <template v-if="resumeDdReady">
              <m3e-option v-for="o in modelSelectOptions(resumeForm.agent)" :key="o.value" :value="o.value"
                :disabled="o.disabled">
                {{ o.label }}
              </m3e-option>
            </template>
          </m3e-dropdown>
        </div>
      </m3e-list-item>

      <m3e-list-item class="form-item">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">psychology</span>
        <h3 class="fl-title">
          思考强度{{ thoughtInfo(resumeForm.agent)?.name ? ` · ${thoughtInfo(resumeForm.agent).name}` : "" }}
        </h3>
        <div slot="supporting-text" class="fl-body">
          <m3e-dropdown label="思考强度" hide-label hide-subscript="always"
            :value="resumeForm.thoughtLevel || DEFAULT_OPT"
            :disabled="!thoughtOptions(resumeForm.agent).length"
            @change="setResumeThought($event.target.value)">
            <template v-if="resumeDdReady">
              <m3e-option v-for="o in thoughtSelectOptions(resumeForm.agent)" :key="o.value" :value="o.value"
                :disabled="o.disabled">
                {{ o.label }}
              </m3e-option>
            </template>
          </m3e-dropdown>
        </div>
      </m3e-list-item>
    </m3e-list>
  </div>
  <template #actions>
    <m3e-button variant="text" @click="resumeFor = ''">
      <m3e-dialog-action return-value="cancel">取消</m3e-dialog-action>
    </m3e-button>
    <m3e-button variant="filled" @click="confirmResume">
      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">history</span>
      <m3e-dialog-action return-value="resume">继续执行</m3e-dialog-action>
    </m3e-button>
  </template>
</AppDialog>
</template>

<style scoped>
.agent-hint {
  margin: 0;
  padding: 10px 12px;
  border-radius: var(--r-md);
  background: var(--well);
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}
</style>
