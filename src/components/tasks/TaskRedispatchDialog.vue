<script setup>
import { inject } from "vue";
import AppDialog from "../AppDialog.vue";
import ComboPicker from "../combos/ComboPicker.vue";
import MarkdownView from "../MarkdownView.vue";
import { TASK_PAGE } from "./taskContext.js";

const ctx = inject(TASK_PAGE);
const {
  DEFAULT_OPT,
  agents,
  confirmRedispatch,
  ensureModels,
  modelSelectOptions,
  pickRedispatchAgent,
  redispatchDdReady,
  redispatchFor,
  redispatchForm,
  redispatchReuse,
  redispatchReplyRef,
  redispatchTarget,
  selectableAgents,
  setRedispatchModel,
  setRedispatchReuse,
  setRedispatchThought,
  taskTitle,
  thoughtInfo,
  thoughtOptions,
  thoughtSelectOptions,
} = ctx;
</script>

<template>
<!-- 带补充说明重新派发（不支持 session/load 或缺少 session_id 的降级路径） -->
<AppDialog :open="!!redispatchTarget" dismissible width="760px" max-height="760px"
  @close="redispatchFor = ''">
  <template #header>
    <div class="dlg-title">重新派发</div>
    <div class="dlg-sub">{{ redispatchTarget ? taskTitle(redispatchTarget) : "" }}</div>
  </template>
  <div v-if="redispatchTarget" class="task-form resume-form">
    <p class="tiny dlg-hint resume-hint">
      将开启新会话，并带入原任务说明与上一次回复。
    </p>
    <div class="redispatch-refs">
      <div class="redispatch-ref">
        <div class="ref-label">原任务说明</div>
        <MarkdownView class="ref-text" :source="redispatchTarget.goal || '（无任务说明）'" />
      </div>
      <div v-if="redispatchReplyRef" class="redispatch-ref">
        <div class="ref-label">上一次回复（引用）</div>
        <div class="ref-text ref-reply">{{ redispatchReplyRef }}</div>
      </div>
    </div>
    <m3e-list variant="segmented" class="form-list" aria-label="重新派发设置">
      <ComboPicker
        :root="ctx.proj.root"
        :agents="agents"
        :form="redispatchForm"
        :model-options="modelSelectOptions"
        :thought-options="thoughtOptions"
        :pick-agent="pickRedispatchAgent"
        :set-model="setRedispatchModel"
        :set-thought="setRedispatchThought"
        :ensure-models="ensureModels"
      />

      <m3e-list-item class="form-item goal-item">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">edit_note</span>
        <h3 class="fl-title">补充信息</h3>
        <div slot="supporting-text" class="fl-body">
          <textarea class="form-ta" aria-label="补充信息" autocomplete="off" spellcheck="false"
            placeholder="说明需要修正或补充的内容" :value="redispatchForm.note"
            @input="redispatchForm.note = $event.target.value"></textarea>
        </div>
      </m3e-list-item>

      <m3e-list-item class="form-item">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">layers</span>
        <h3 class="fl-title">复用范围</h3>
        <div slot="supporting-text" class="fl-body">
          <m3e-radio-group class="agent-radios" aria-label="复用范围"
            @change="setRedispatchReuse($event.target.value)">
            <label class="agent-radio" :class="{ on: redispatchReuse === 'previous' }">
              <m3e-radio value="previous" :checked="redispatchReuse === 'previous'"></m3e-radio>
              <span class="agent-radio-name">复用上次结果与上下文</span>
            </label>
            <label class="agent-radio" :class="{ on: redispatchReuse === 'fresh' }">
              <m3e-radio value="fresh" :checked="redispatchReuse === 'fresh'"></m3e-radio>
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
            @change="pickRedispatchAgent(agents.find((a) => a.id === $event.target.value))">
            <label v-for="a in selectableAgents" :key="a.id" class="agent-radio"
              :class="{ on: redispatchForm.agent === a.id }">
              <m3e-radio :value="a.id" :checked="redispatchForm.agent === a.id"></m3e-radio>
              <span class="agent-radio-name">{{ a.display }}</span>
            </label>
          </m3e-radio-group>
        </div>
      </m3e-list-item>

      <m3e-list-item class="form-item">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">memory</span>
        <h3 class="fl-title">模型</h3>
        <div slot="supporting-text" class="fl-body">
          <m3e-dropdown label="模型" hide-label hide-subscript="always"
            :value="redispatchForm.model || DEFAULT_OPT" @change="setRedispatchModel($event.target.value)">
            <template v-if="redispatchDdReady">
              <m3e-option v-for="o in modelSelectOptions(redispatchForm.agent)" :key="o.value"
                :value="o.value" :disabled="o.disabled">
                {{ o.label }}
              </m3e-option>
            </template>
          </m3e-dropdown>
        </div>
      </m3e-list-item>

      <m3e-list-item class="form-item">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">psychology</span>
        <h3 class="fl-title">
          思考强度{{ thoughtInfo(redispatchForm.agent)?.name ? ` · ${thoughtInfo(redispatchForm.agent).name}` : ""
          }}
        </h3>
        <div slot="supporting-text" class="fl-body">
          <m3e-dropdown label="思考强度" hide-label hide-subscript="always"
            :value="redispatchForm.thoughtLevel || DEFAULT_OPT"
            :disabled="!thoughtOptions(redispatchForm.agent).length"
            @change="setRedispatchThought($event.target.value)">
            <template v-if="redispatchDdReady">
              <m3e-option v-for="o in thoughtSelectOptions(redispatchForm.agent)" :key="o.value"
                :value="o.value" :disabled="o.disabled">
                {{ o.label }}
              </m3e-option>
            </template>
          </m3e-dropdown>
        </div>
      </m3e-list-item>
    </m3e-list>
  </div>
  <template #actions>
    <m3e-button variant="text" @click="redispatchFor = ''">
      <m3e-dialog-action return-value="cancel">取消</m3e-dialog-action>
    </m3e-button>
    <m3e-button variant="filled" @click="confirmRedispatch">
      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">restart_alt</span>
      <m3e-dialog-action return-value="redispatch">重新派发</m3e-dialog-action>
    </m3e-button>
  </template>
</AppDialog>
</template>

<style scoped>
/* 继续会话 / 带补充说明重新派发弹窗 */
.resume-hint.dlg-hint {
  margin-bottom: 10px;
}

.redispatch-refs {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-bottom: 12px;
  min-width: 0;
}

.dlg-hint {
  margin: 0;
  color: var(--on-surface-variant);
}

.redispatch-ref {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 10px 12px;
  border-radius: var(--r-md);
  background: var(--surface-container-lowest);
  min-width: 0;
}

.ref-label {
  font-size: 11px;
  line-height: 16px;
  font-weight: 600;
  color: var(--on-surface-variant);
}

.ref-text {
  max-height: 140px;
  overflow-y: auto;
  font-size: 13px;
  line-height: 19px;
  color: var(--on-surface);
  overflow-wrap: anywhere;
  user-select: text;
}

.ref-reply {
  white-space: pre-wrap;
}
</style>
