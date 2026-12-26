<script setup>
import { inject, computed } from "vue";
import AppDialog from "../AppDialog.vue";
import TaskFormFields from "../tasks/TaskFormFields.vue";
import TaskFormFooter from "../tasks/TaskFormFooter.vue";
import { CONTRACT_CTX } from "./contractContext.js";

const ctx = inject(CONTRACT_CTX);
const {
  splitFor,
  splitGroups,
  splitRows,
  splitActiveIdx,
  splitActiveRow,
  splitCtx,
  splitError,
  splitStage,
  splitting,
  splitDirty,
  confirmDiscardSplit,
  requestCloseSplit,
  closeSplitNow,
  selectSplitRow,
  addSplitRow,
  removeSplitRow,
  toggleSplitEnabled,
  submitSplit,
  rowErrorText,
} = ctx;

const enabledCount = computed(() => splitRows.value.filter((r) => r.enabled).length);
</script>

<template>
  <AppDialog :open="!!splitFor" dismissible :disable-close="splitDirty || splitting"
    width="960px" height="760px" aria-label="按契约拆分任务" @close="requestCloseSplit">
    <template #header>
      <h2 class="dlg-title">按契约拆分任务</h2>
      <m3e-stepper v-if="splitActiveRow" class="task-stepper" aria-label="任务内容"
        @change="splitCtx.onTaskStepChange">
        <m3e-step v-for="(s, i) in splitCtx.taskSteps" :key="s.id" :selected="splitCtx.taskStep === i"
          :completed="i < splitCtx.taskStep"
          :disabled="i > splitCtx.taskStep && !splitCtx.taskStepEnterable(i)">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">{{ s.icon }}</span>
          {{ s.label }}
        </m3e-step>
      </m3e-stepper>
    </template>

    <div v-if="splitFor" class="split-dialog">
      <aside class="split-pane" aria-label="子任务列表">
        <div class="split-pane-head">
          <div class="split-contract">
            <span class="material-symbols-rounded" aria-hidden="true">handshake</span>
            <b>{{ splitFor.title || "未命名契约" }}</b>
            <span class="tiny">v{{ splitFor.version || 1 }}</span>
          </div>
          <p class="tiny split-tip">勾选要创建的子任务，右侧补全内容</p>
        </div>

        <div class="split-groups">
          <section v-for="g in splitGroups" :key="g.id" class="split-group">
            <header class="split-group-head">
              <span class="clause-id">{{ g.id }}</span>
              <span class="clause-title" :title="g.title">{{ g.title || "未命名条款" }}</span>
              <span v-if="g.owner" class="tiny clause-owner">{{ g.owner }}</span>
            </header>
            <div v-if="g.rows.length" class="split-rows">
              <div v-for="{ row, index } in g.rows" :key="row.key" class="split-row"
                :class="{ active: index === splitActiveIdx, off: !row.enabled, invalid: !!rowErrorText(row) }"
                role="button" tabindex="0" :aria-current="index === splitActiveIdx ? 'true' : undefined"
                @click="selectSplitRow(index)"
                @keydown.enter.prevent="selectSplitRow(index)"
                @keydown.space.prevent="selectSplitRow(index)">
                <m3e-checkbox :checked="row.enabled" :disabled="splitting"
                  :aria-label="`创建子任务 ${row.form.title || '未命名'}`"
                  @click.stop
                  @change="toggleSplitEnabled(row, $event.target.checked)"></m3e-checkbox>
                <div class="split-row-main">
                  <div class="split-row-title" :title="row.form.title">{{
                    row.form.title || "未命名子任务" }}</div>
                  <div class="split-row-meta">
                    <span>{{ splitCtx.agentName(row.form.agent) }}</span>
                    <span v-if="row.form.category">· {{ row.form.category }}</span>
                  </div>
                  <p v-if="rowErrorText(row)" class="split-row-error" role="alert">
                    {{ rowErrorText(row) }}
                  </p>
                </div>
                <m3e-icon-button size="small" aria-label="删除子任务" title="删除子任务"
                  :disabled="splitting" @click.stop="removeSplitRow(row)">
                  <span class="material-symbols-rounded" aria-hidden="true">close</span>
                </m3e-icon-button></div>
              </div>
            <p v-else class="split-empty tiny">暂无子任务</p>
            <m3e-button variant="text" size="small" class="split-add" :disabled="splitting"
              @click="addSplitRow(g.id)">
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">add</span>
              添加子任务
            </m3e-button>
          </section>
        </div>
      </aside>

      <section class="split-editor" aria-label="子任务编辑">
        <template v-if="splitActiveRow">
          <div class="split-editor-head">
            <span class="split-editor-title">{{ splitActiveRow.form.title || "未命名子任务" }}</span>
            <span v-if="!splitActiveRow.enabled" class="tiny">未勾选，不会创建</span>
          </div>
          <TaskFormFields :ctx="splitCtx" />
        </template>
        <div v-else class="split-editor-empty">
          <span class="material-symbols-rounded" aria-hidden="true">checklist</span>
          <p>还没有子任务，从左侧条款添加。</p>
        </div>
      </section>
    </div>

    <template #actions>
      <TaskFormFooter :ctx="splitCtx" :error="splitError">
        <m3e-icon-button v-if="splitActiveRow && splitCtx.taskStep > 0" variant="tonal"
          aria-label="上一步" title="上一步" :disabled="splitting"
          @click="splitCtx.setTaskStep(splitCtx.taskStep - 1)">
          <span class="material-symbols-rounded" aria-hidden="true">arrow_back</span>
        </m3e-icon-button>
        <m3e-button variant="outlined" :disabled="splitting" @click="requestCloseSplit">取消</m3e-button>
        <m3e-button v-if="splitActiveRow && splitCtx.taskStep < splitCtx.taskSteps.length - 1"
          variant="filled" :disabled="splitCtx.nextStepBlocked || splitting"
          :title="splitCtx.nextStepBlocked ? splitCtx.nextStepHint : ''"
          @click="splitCtx.setTaskStep(splitCtx.taskStep + 1)">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">arrow_forward</span>
          下一步
        </m3e-button>
        <m3e-button variant="filled" :disabled="splitting" @click="submitSplit">
          <span class="material-symbols-rounded" slot="icon" :class="{ spin: splitting }"
            aria-hidden="true">{{ splitting ? "progress_activity" : "playlist_add_check" }}</span>
          {{ splitting ? splitStage || "处理中…" : `创建 ${enabledCount} 个子任务` }}
        </m3e-button>
      </TaskFormFooter>
    </template>
  </AppDialog>

  <AppDialog :open="confirmDiscardSplit" alert dismissible max-width="420px"
    @close="confirmDiscardSplit = false">
    <template #header>
      <h2 class="dlg-title">放弃未创建的子任务？</h2>
    </template>
    <p class="quiet">关闭后，当前填写和拆分的子任务不会保存。</p>
    <template #actions>
      <span class="grow"></span>
      <m3e-button variant="outlined" @click="confirmDiscardSplit = false">继续编辑</m3e-button>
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
  overflow-y: auto;
  overscroll-behavior: contain;
}

.split-pane {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding-right: 10px;
  border-right: 1px solid var(--outline-variant);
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

.split-group {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}

.split-group-head {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  padding: 0 2px;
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

.split-rows {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.split-row {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  padding: 8px 6px 8px 8px;
  border-radius: 10px;
  border: 1px solid transparent;
  background: var(--surface-container-low);
  cursor: pointer;
  min-width: 0;
}

.split-row.active {
  border-color: var(--primary);
  background: var(--surface-container-high);
}

.split-row.off {
  opacity: 0.68;
}

.split-row.invalid {
  border-color: var(--error);
}

.split-row:focus-visible {
  outline: 2px solid var(--primary);
  outline-offset: 1px;
}

.split-row-main {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.split-row-title {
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
  margin: 0;
  padding: 4px 2px;
  color: var(--on-surface-variant);
}

.split-add {
  align-self: flex-start;
}

.split-editor {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 0 4px 0 0;
}

.split-editor-head {
  display: flex;
  align-items: baseline;
  gap: 8px;
  flex-wrap: wrap;
  padding: 0 2px;
}

.split-editor-title {
  font-size: 15px;
  line-height: 22px;
  font-weight: 600;
  overflow-wrap: anywhere;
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