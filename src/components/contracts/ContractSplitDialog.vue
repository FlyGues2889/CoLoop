<script setup>
import { inject, computed, ref } from "vue";
import AppDialog from "../AppDialog.vue";
import TaskFormFields from "../tasks/TaskFormFields.vue";
import TaskAgentFields from "../tasks/TaskAgentFields.vue";
import TaskFormFooter from "../tasks/TaskFormFooter.vue";
import { CONTRACT_CTX } from "./contractContext.js";

const ctx = inject(CONTRACT_CTX);
const {
  splitFor,
  splitOpen,
  splitGroups,
  splitRows,
  splitActiveIdx,
  splitActiveRow,
  splitCtx,
  splitError,
  splitting,
  splitDirty,
  confirmDiscardSplit,
  requestCloseSplit,
  resumeSplitEdit,
  closeSplitNow,
  selectSplitRow,
  addSplitRow,
  removeSplitRow,
  toggleSplitEnabled,
  submitSplit,
  rowErrorText,
  unifiedAgent,
  unifiedCtx,
  setUnifiedAgent,
} = ctx;

const enabledCount = computed(() => splitRows.value.filter((r) => r.enabled).length);
const paneRef = ref(null);
const editorBodyRef = ref(null);

function nextStep() {
  if (splitCtx.focusMissingStep(splitCtx.taskStep, editorBodyRef.value)) return;
  splitCtx.setTaskStep(splitCtx.taskStep + 1);
}

function createTasks() {
  return submitSplit({ root: editorBodyRef.value, pane: paneRef.value });
}
</script>

<template>
  <AppDialog :open="splitOpen" dismissible :disable-close="splitDirty || splitting"
    width="960px" height="760px" aria-label="按契约拆分任务" @close="requestCloseSplit">
    <template #header>
      <h2 class="dlg-title">按契约拆分任务</h2>
    </template>

    <div v-if="splitFor" class="split-dialog">
      <aside ref="paneRef" class="split-pane" aria-label="子任务列表">
        <div class="split-pane-head">
          <div class="split-contract">
            <span class="material-symbols-rounded" aria-hidden="true">handshake</span>
            <b>{{ splitFor.title || "未命名契约" }}</b>
            <span class="tiny">v{{ splitFor.version || 1 }}</span>
          </div>
          <p class="tiny split-tip">勾选要创建的子任务，右侧补全内容</p>
        </div>

        <div class="split-groups">
          <m3e-list v-for="g in splitGroups" :key="g.id" variant="segmented"
            class="split-group density-3" :aria-label="`${g.id} ${g.title || '条款'}`">
            <m3e-list-item class="split-clause-item">
              <span slot="leading" class="clause-id">{{ g.id }}</span>
              <span class="clause-title" :title="g.title">{{ g.title || "未命名条款" }}</span>
              <span v-if="g.owner" slot="trailing" class="tiny clause-owner">{{ g.owner }}</span>
            </m3e-list-item>
            <m3e-list-item v-for="{ row, index } in g.rows" :key="row.key" class="split-row"
              :class="{ active: index === splitActiveIdx, off: !row.enabled, invalid: !!rowErrorText(row) }"
              role="button" tabindex="0" :aria-current="index === splitActiveIdx ? 'true' : undefined"
              @click="selectSplitRow(index)"
              @keydown.enter.prevent="selectSplitRow(index)"
              @keydown.space.prevent="selectSplitRow(index)">
              <m3e-checkbox slot="leading" class="split-row-check" :checked="row.enabled"
                :disabled="splitting"
                :aria-label="`创建子任务 ${row.form.title || '未命名'}`"
                @click.stop
                @change="toggleSplitEnabled(row, $event.target.checked)"></m3e-checkbox>
              <span class="split-row-title" :title="row.form.title">{{
                row.form.title || "未命名子任务" }}</span>
              <div slot="supporting-text" class="split-row-main">
                <div class="split-row-meta">
                  <span>{{ splitCtx.agentName(row.form.agent) }}</span>
                  <span v-if="row.form.category">· {{ row.form.category }}</span>
                </div>
                <p v-if="rowErrorText(row)" class="split-row-error" role="alert">
                  {{ rowErrorText(row) }}
                </p>
              </div>
              <m3e-icon-button slot="trailing" size="small" aria-label="删除子任务" title="删除子任务"
                :disabled="splitting" @click.stop="removeSplitRow(row)">
                <span class="material-symbols-rounded" aria-hidden="true">close</span>
              </m3e-icon-button>
            </m3e-list-item>
            <m3e-list-item v-if="!g.rows.length" class="split-empty tiny">暂无子任务</m3e-list-item>
            <m3e-list-action class="split-add" :disabled="splitting" @click="addSplitRow(g.id)">
              <span slot="leading" class="material-symbols-rounded" aria-hidden="true">add</span>
              添加子任务
            </m3e-list-action>
          </m3e-list>
        </div>
      </aside>

      <section class="split-editor" aria-label="子任务编辑">
        <template v-if="unifiedAgent">
          <header class="split-editor-head">
            <div class="split-editor-title-row">
              <div class="split-editor-heading">
                <h3 class="split-editor-title">统一执行配置</h3>
                <span class="split-editor-kicker">应用到全部 {{ enabledCount }} 个已勾选子任务</span>
              </div>
            </div>
          </header>
          <div ref="editorBodyRef" class="split-editor-body">
            <p class="split-unified-hint">统一设置执行 Agent、模型与思考强度；取消勾选后可逐项调整每个子任务。</p>
            <TaskAgentFields :ctx="unifiedCtx" />
          </div>
        </template>
        <template v-else-if="splitActiveRow">
          <header class="split-editor-head">
            <div class="split-editor-title-row">
              <div class="split-editor-heading">
                <h3 class="split-editor-title">分任务详细信息</h3>
                <span class="split-editor-kicker" :title="splitActiveRow.form.title">{{
                  splitActiveRow.form.title || "未命名子任务" }}</span>
              </div>
              <span v-if="!splitActiveRow.enabled" class="tiny">未勾选，不会创建</span>
            </div>
            <m3e-stepper class="task-stepper split-editor-stepper" aria-label="任务内容"
              @change="splitCtx.onTaskStepChange">
              <m3e-step v-for="(s, i) in splitCtx.taskSteps" :key="s.id" :selected="splitCtx.taskStep === i"
                :completed="i < splitCtx.taskStep"
                :disabled="i > splitCtx.taskStep && !splitCtx.taskStepEnterable(i)">
                <span slot="icon" class="material-symbols-rounded" aria-hidden="true">{{ s.icon }}</span>
                {{ s.label }}
              </m3e-step>
            </m3e-stepper>
          </header>
          <div ref="editorBodyRef" class="split-editor-body">
            <TaskFormFields :ctx="splitCtx" />
          </div>
        </template>
        <div v-else class="split-editor-empty">
          <span class="material-symbols-rounded" aria-hidden="true">checklist</span>
          <p>还没有子任务，从左侧条款添加。</p>
        </div>
      </section>
    </div>

    <template #actions>
      <TaskFormFooter :ctx="splitCtx" :error="splitError" :show-ai="!unifiedAgent">
        <template #ai-extra>
          <label class="unified-toggle" :class="{ disabled: splitting }">
            <m3e-checkbox :checked="unifiedAgent" :disabled="splitting"
              aria-label="统一配置"
              @change="setUnifiedAgent($event.target.checked)"></m3e-checkbox>
            统一配置
          </label>
        </template>
        <m3e-icon-button v-if="!unifiedAgent && splitActiveRow && splitCtx.taskStep > 0" variant="tonal"
          aria-label="上一步" title="上一步" :disabled="splitting"
          @click="splitCtx.setTaskStep(splitCtx.taskStep - 1)">
          <span class="material-symbols-rounded" aria-hidden="true">arrow_back</span>
        </m3e-icon-button>
        <m3e-button variant="outlined" :disabled="splitting" @click="requestCloseSplit">取消</m3e-button>
        <m3e-button v-if="!unifiedAgent && splitActiveRow && splitCtx.taskStep < splitCtx.taskSteps.length - 1"
          variant="tonal" :disabled="splitting" @click="nextStep">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">arrow_forward</span>
          下一步
        </m3e-button>
        <m3e-button variant="filled" :disabled="splitting" @click="createTasks">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">playlist_add_check</span>
          {{ `创建 ${enabledCount} 个子任务` }}
        </m3e-button>
      </TaskFormFooter>
    </template>
  </AppDialog>

  <AppDialog :open="confirmDiscardSplit" alert dismissible max-width="420px"
    @close="resumeSplitEdit">
    <template #header>
      <h2 class="dlg-title">放弃未创建的子任务？</h2>
    </template>
    <p class="quiet">关闭后，当前填写和拆分的子任务不会保存。</p>
    <template #actions>
      <span class="grow"></span>
      <m3e-button variant="outlined" @click="resumeSplitEdit">继续编辑</m3e-button>
      <m3e-button variant="filled" @click="closeSplitNow">放弃</m3e-button>
    </template>
  </AppDialog>
</template>

<style scoped>
.split-dialog {
  display: grid;
  grid-template-columns: 276px minmax(0, 1fr);
  gap: 16px;
  height: 100%;
  min-height: 0;
}

.split-pane,
.split-editor {
  min-height: 0;
  min-width: 0;
}

.split-pane {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding-right: 10px;
  overflow-y: auto;
  overscroll-behavior: contain;
}

.split-pane.split-attention {
  animation: split-pane-attention 1.5s var(--ease-effects, ease) 1;
}

@keyframes split-pane-attention {
  0%, 100% { box-shadow: inset 0 0 0 0 transparent; }
  20%, 60% { box-shadow: inset 0 0 0 2px var(--error); }
  40%, 80% { box-shadow: inset 0 0 0 1px var(--error); }
}

.split-pane-head {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}

.split-contract {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  font-size: 14px;
  line-height: 20px;
}

.split-contract .material-symbols-rounded {
  font-size: 18px;
  color: var(--on-surface-variant);
}

.split-contract b {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.split-tip {
  margin: 0;
  color: var(--on-surface-variant);
}

.split-groups {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

/* 每个条款独立一个 segmented list：条款标题为首个 item，子任务为后续 item */
.split-group {
  --md-sys-density-scale: -3;
  flex: none;
  min-width: 0;
  overflow: visible;
  --m3e-list-block-padding: 0px;
  --m3e-segmented-list-item-container-color: var(--surface-container-low);
  --m3e-segmented-list-item-container-shape: 10px;
  --m3e-segmented-list-segment-gap: 6px;
}

.split-clause-item {
  --m3e-list-item-container-color: transparent;
  --m3e-list-item-padding-inline: 4px;
  --m3e-list-item-padding-block: 2px;
  --m3e-list-item-leading-space: 0px;
}

.clause-id {
  flex: none;
  padding: 1px 6px;
  border-radius: 6px;
  background: var(--secondary-container);
  color: var(--on-secondary-container);
  font-size: 11px;
  line-height: 16px;
}

.clause-title {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 13px;
  line-height: 18px;
  font-weight: 600;
}

.clause-owner {
  flex: none;
  color: var(--on-surface-variant);
}

.split-row {
  cursor: pointer;
  min-width: 0;
  --m3e-list-item-container-color: var(--surface-container-low);
  --m3e-list-item-container-shape: 10px;
  --m3e-list-item-padding-inline: 8px 4px;
  --m3e-list-item-padding-block: 8px;
}

.split-row.active {
  --m3e-list-item-container-color: var(--secondary-container);
  --m3e-list-item-label-text-color: var(--on-secondary-container);
  --m3e-list-item-supporting-text-color: var(--on-secondary-container);
  --m3e-list-item-leading-color: var(--on-secondary-container);
  --m3e-list-item-trailing-color: var(--on-secondary-container);
}

.split-row.active .split-row-meta {
  color: color-mix(in srgb, var(--on-secondary-container) 76%, transparent);
}

.split-row.active m3e-icon-button {
  --m3e-icon-button-icon-color: var(--on-secondary-container);
}

.split-row.active .split-row-error {
  color: var(--on-secondary-container);
  font-weight: 500;
}

.split-row.off {
  opacity: 0.68;
}

.split-row.invalid {
  box-shadow: 0 0 0 1px var(--error);
  border-radius: 10px;
}

.split-row:focus-visible {
  outline: 2px solid var(--primary);
  outline-offset: 1px;
}

.split-row-check {
  --m3e-checkbox-size: 18px;
}

.split-row-main {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.split-row-title {
  display: block;
  min-width: 0;
  font-size: 13px;
  line-height: 18px;
  font-weight: 500;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.split-row-meta {
  display: flex;
  align-items: center;
  gap: 4px;
  flex-wrap: wrap;
  font-size: 11px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.split-row-error {
  margin: 2px 0 0;
  font-size: 12px;
  line-height: 16px;
  color: var(--error);
  overflow-wrap: anywhere;
}

.split-empty {
  --m3e-list-item-container-color: transparent;
  --m3e-list-item-padding-inline: 8px;
  --m3e-list-item-padding-block: 4px;
  color: var(--on-surface-variant);
}

.split-add {
  --m3e-list-item-container-color: transparent;
  --m3e-list-item-label-text-color: var(--primary);
  --m3e-list-item-leading-color: var(--primary);
  --m3e-list-item-padding-inline: 8px 6px;
  --m3e-list-item-padding-block: 4px;
}

.split-add .material-symbols-rounded {
  font-size: 18px;
}

/* 右侧详情：标题固定在滚动区外，内容区独立滚动 */
.split-editor {
  display: flex;
  flex-direction: column;
  gap: 0;
  overflow: hidden;
  padding: 0 4px 0 0;
}

.split-editor-head {
  position: sticky;
  top: 0;
  z-index: 2;
  flex: none;
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 0 2px 10px;
  background: var(--m3e-dialog-container-color, transparent);
}

.split-editor-title-row {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 8px;
  min-width: 0;
}

.split-editor-stepper {
  width: 100%;
}

.split-editor-heading {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}

.split-editor-kicker {
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.split-editor-title {
  margin: 0;
  line-height: 22px;
  font-size: 20px;
  overflow-wrap: anywhere;
  color: var(--on-surface);
}

.split-editor-body {
  flex: 1 1 0;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  padding: 2px 4px 12px 2px;
}

.split-unified-hint {
  margin: 0 2px 10px;
  font-size: 12px;
  line-height: 18px;
  color: var(--on-surface-variant);
}

.unified-toggle {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  flex: none;
  cursor: pointer;
  user-select: none;
  font-size: 13px;
  line-height: 18px;
  color: var(--on-surface-variant);
  white-space: nowrap;
}

.unified-toggle m3e-checkbox {
  --m3e-checkbox-size: 18px;
}

.unified-toggle.disabled {
  opacity: 0.56;
  cursor: default;
}

.split-editor-empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  min-height: 240px;
  color: var(--on-surface-variant);
  text-align: center;
}

.split-editor-empty .material-symbols-rounded {
  font-size: 32px;
  opacity: 0.72;
}

.split-editor-empty p {
  margin: 0;
}

@media (max-width: 720px) {
  .split-dialog {
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: auto minmax(0, 1fr);
  }

  .split-pane {
    max-height: 200px;
    padding-right: 0;
    padding-bottom: 10px;
    border-right: 0;
    border-bottom: 1px solid var(--outline-variant);
  }
}
</style>