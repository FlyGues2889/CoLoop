<script setup>
import { inject } from "vue";
import AppDialog from "../AppDialog.vue";
import TaskRefPicker from "./TaskRefPicker.vue";
import TaskRefMenu from "./TaskRefMenu.vue";
import { TASK_PAGE } from "./taskContext.js";

const ctx = inject(TASK_PAGE);
const {
  CATEGORIES,
  DEFAULT_OPT,
  agents,
  autosaveNote,
  cancelEdit,
  categorySelectValue,
  contracts,
  editContract,
  editCustomCategory,
  editDdReady,
  editIsInquiry,
  editPrimaryAction,
  editing,
  editingCanSave,
  generateAcceptance,
  isSectorOn,
  modelSelectOptions,
  nextStepBlocked,
  nextStepHint,
  onCategoryBeforeInput,
  onCategoryChange,
  onTaskStepChange,
  pickAgent,
  saveNew,
  saveOnly,
  sectorBlocks,
  selectableAgents,
  setAcceptanceMode,
  setEditContract,
  setEditModel,
  setEditThought,
  setSectorMode,
  setTaskStep,
  showCustomCategory,
  taskStep,
  taskSteps,
  thoughtInfo,
  thoughtOptions,
  thoughtSelectOptions,
  toggleSector,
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
    <m3e-stepper class="task-stepper" :aria-label="editing && editing._mode === 'edit' ? '编辑任务' : '新建任务'"
      @change.self="onTaskStepChange">
      <m3e-step v-for="(s, i) in taskSteps" :key="s.id" :selected="taskStep === i" :completed="i < taskStep">
        <span slot="icon" class="material-symbols-rounded" aria-hidden="true">{{ s.icon }}</span>
        {{ s.label }}
      </m3e-step>
    </m3e-stepper>
  </template>

  <div v-if="editing" class="task-form">
    <m3e-list v-if="taskStep === 0" variant="segmented" class="form-list" aria-label="任务内容">
      <m3e-list-item class="form-item">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">category</span>
        <h3 id="task-cat-label" class="fl-title">分类</h3>
        <div slot="supporting-text" class="fl-body">
          <m3e-filter-chip-set class="chips cat-chips" aria-label="分类" @beforeinput="onCategoryBeforeInput"
            @change="onCategoryChange">
            <m3e-filter-chip v-for="c in CATEGORIES" :key="c" :value="c"
              :selected="categorySelectValue === c">{{ c
              }}</m3e-filter-chip>
            <m3e-filter-chip value="__custom__" :selected="categorySelectValue === '__custom__'">
              自定义分类
            </m3e-filter-chip>
          </m3e-filter-chip-set>
          <input v-if="showCustomCategory" class="form-input" type="text" aria-label="自定义分类"
            autocomplete="off" spellcheck="false" :value="editCustomCategory ? editing.category : ''"
            placeholder="自定义分类，例如：性能优化" @input="editing.category = $event.target.value">
          <p v-if="editIsInquiry" class="cat-note">
            <span class="material-symbols-rounded" aria-hidden="true">info</span>
            询问分类不修改文件，也不涉及板块。
          </p>
        </div>
      </m3e-list-item>

      <m3e-list-item class="form-item">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">title</span>
        <h3 id="task-title-label" class="fl-title">标题</h3>
        <div slot="supporting-text" class="fl-body">
          <input class="form-input" type="text" aria-label="任务标题" autocomplete="off" spellcheck="false"
            :value="editing.title" placeholder="例如：修复登录超时" @input="editing.title = $event.target.value">
          <span v-if="!(editing.title || '').trim()" class="fl-hint">留空显示为 分类#ID</span>
        </div>
      </m3e-list-item>

      <m3e-list-item class="form-item goal-item">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">edit_note</span>
        <h3 id="task-goal-label" class="fl-title">任务说明</h3>
        <div slot="supporting-text" class="fl-body">
          <textarea class="form-ta" aria-label="任务说明" autocomplete="off" spellcheck="false"
            placeholder="目标、范围与约束" :value="editing.goal"
            @input="editing.goal = $event.target.value"></textarea>
        </div>
      </m3e-list-item>

      <m3e-list-item class="form-item accept-item">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">fact_check</span>
        <h3 id="task-accept-label" class="fl-title">验收标准</h3>
        <div slot="supporting-text" class="fl-body">
          <m3e-button-group class="accept-mode" variant="connected" size="extra-small" aria-label="验收标准来源"
            @change="$event.target.dataset.mode && setAcceptanceMode($event.target.dataset.mode)">
            <m3e-button variant="tonal" size="extra-small" toggle data-mode="ai"
              :selected="editing.acceptanceMode !== 'manual'" :disabled="editing.acceptanceBusy">
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">auto_awesome</span>
              AI 生成
            </m3e-button>
            <m3e-button variant="tonal" size="extra-small" toggle data-mode="manual"
              :selected="editing.acceptanceMode === 'manual'" :disabled="editing.acceptanceBusy">
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">edit</span>
              手工填写
            </m3e-button>
          </m3e-button-group>
          <div v-if="editing.acceptanceMode !== 'manual'" class="accept-ai-tools">
            <span class="fl-hint">派发或评估前由 AI 自动生成</span>
            <m3e-button variant="outlined" size="small" :disabled="editing.acceptanceBusy"
              @click="generateAcceptance()">
              <span class="material-symbols-rounded" slot="icon" :class="{ spin: editing.acceptanceBusy }"
                aria-hidden="true">{{ editing.acceptanceBusy ? "progress_activity" : "auto_awesome" }}</span>
              {{ editing.acceptanceBusy ? "生成中…" : (editing.acceptanceText.trim() ? "重新生成" : "AI 生成") }}
            </m3e-button>
          </div>
          <p v-if="editing.acceptanceError" class="disp-block accept-err">
            <span class="material-symbols-rounded" aria-hidden="true">error</span>
            {{ editing.acceptanceError }}
          </p>
          <textarea class="form-ta" aria-label="验收标准" autocomplete="off" spellcheck="false"
            :placeholder="editing.acceptanceMode === 'manual' ? '每行一条' : '每行一条；留空由 AI 生成'"
            :value="editing.acceptanceText" @input="editing.acceptanceText = $event.target.value"></textarea>
          <p class="fl-hint">任务完成后逐条验证并自动勾选。</p>
        </div>
      </m3e-list-item>

      <TaskRefPicker />

      <m3e-list-item v-if="!editIsInquiry && contracts.some((c) => c.status === 'locked')"
        class="form-item">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">handshake</span>
        <h3 class="fl-title">所属契约</h3>
        <div slot="supporting-text" class="fl-body">
          <m3e-dropdown label="所属契约" hide-label hide-subscript="always"
            :value="editing.contract_id || '__none__'"
            :disabled="editing._mode === 'edit'"
            @change="setEditContract($event.target.value)">
            <template v-if="editDdReady">
              <m3e-option value="__none__">不绑定契约</m3e-option>
              <m3e-option v-for="c in contracts.filter((x) => x.status === 'locked')"
                :key="c.id" :value="c.id">
                {{ c.title }} · v{{ c.version }}（{{ (c.clauses || []).length }} 条）
              </m3e-option>
            </template>
          </m3e-dropdown>
          <p v-if="editContract" class="fl-hint">
            已锁定 v{{ editContract.version }}，派发时自动注入契约正文
          </p>
          <p v-else class="fl-hint">绑定后按契约条款执行，派发与合并受版本约束</p>
        </div>
      </m3e-list-item>
    </m3e-list>

    <m3e-list v-else-if="taskStep === 1" variant="segmented" class="form-list" aria-label="执行配置">
      <m3e-list-item class="form-item">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">smart_toy</span>
        <h3 class="fl-title">执行 Agent</h3>
        <div slot="supporting-text" class="fl-body">
          <m3e-radio-group class="agent-radios" aria-label="执行 Agent"
            @change="pickAgent(agents.find((a) => a.id === $event.target.value))">
            <label v-for="a in selectableAgents" :key="a.id" class="agent-radio"
              :class="{ on: editing.agent === a.id }">
              <m3e-radio :value="a.id" :checked="editing.agent === a.id"></m3e-radio>
              <span class="agent-radio-name">{{ a.display }}</span>
            </label>
          </m3e-radio-group>
        </div>
      </m3e-list-item>
      <m3e-list-item class="form-item">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">memory</span>
        <h3 class="fl-title">模型</h3>
        <div slot="supporting-text" class="fl-body">
          <m3e-dropdown label="模型" hide-label hide-subscript="always" :value="editing.model || DEFAULT_OPT"
            @change="setEditModel($event.target.value)">
            <template v-if="editDdReady">
              <m3e-option v-for="o in modelSelectOptions(editing.agent)" :key="o.value" :value="o.value"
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
          思考强度{{ thoughtInfo(editing.agent)?.name ? ` · ${thoughtInfo(editing.agent).name}` : "" }}
        </h3>
        <div slot="supporting-text" class="fl-body">
          <m3e-dropdown label="思考强度" hide-label hide-subscript="always"
            :value="editing.thoughtLevel || DEFAULT_OPT" :disabled="!thoughtOptions(editing.agent).length"
            @change="setEditThought($event.target.value)">
            <template v-if="editDdReady">
              <m3e-option v-for="o in thoughtSelectOptions(editing.agent)" :key="o.value" :value="o.value"
                :disabled="o.disabled">
                {{ o.label }}
              </m3e-option>
            </template>
          </m3e-dropdown>
        </div>
      </m3e-list-item>
    </m3e-list>

    <m3e-list v-else-if="!editIsInquiry" variant="segmented" class="form-list" aria-label="板块">
      <m3e-list-item class="form-item">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">view_module</span>
        <h3 class="fl-title">板块</h3>
        <div slot="supporting-text" class="fl-body">
          <m3e-button-group class="chips" variant="connected" size="extra-small" aria-label="板块决定方式"
            @change="$event.target.dataset.mode && setSectorMode($event.target.dataset.mode)">
            <m3e-button variant="tonal" size="extra-small" toggle data-mode="fixed"
              :selected="editing.sectorMode === 'fixed'">
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">view_module</span>
              指定板块
            </m3e-button>
            <m3e-button variant="tonal" size="extra-small" toggle data-mode="agent"
              :selected="editing.sectorMode === 'agent'">
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">smart_toy</span>
              Agent 决定
            </m3e-button>
          </m3e-button-group>
        </div>
      </m3e-list-item>
      <m3e-list-item v-if="editing.sectorMode === 'fixed'" class="form-item sector-pick-item">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">folder_open</span>
        <h3 class="fl-title">指定板块</h3>
        <div slot="supporting-text" class="fl-body">
          <span class="fl-hint">不选为整个项目</span>
          <div class="sector-atlas">
            <div v-for="blk in sectorBlocks" :key="blk.key || 'singles'" class="sector-folder">
              <div class="sector-folder-head">
                <span class="material-symbols-rounded" aria-hidden="true">{{ blk.type === 'group' ?
                  'folder' :
                  'folder_open' }}</span>
                <span class="sector-folder-name">{{ blk.type === 'group' ? blk.name : '独立板块' }}</span>
                <span class="sector-folder-count">{{ blk.kids.length }}</span>
              </div>
              <m3e-filter-chip-set multi class="chips sector-chips"
                :aria-label="blk.type === 'group' ? `${blk.name} 文件夹板块` : '独立板块'">
                <m3e-filter-chip v-for="k in blk.kids" :key="k.s.id" :value="k.s.id"
                  :selected="isSectorOn(k.s.id)" :title="k.s.dir === '.' ? '根目录' : k.s.dir"
                  @change="toggleSector(k.s.id)">
                  {{ k.label }}
                  <span class="sector-chip-meta">{{ k.s.files }} 文件</span>
                </m3e-filter-chip>
              </m3e-filter-chip-set>
            </div>
          </div>
        </div>
      </m3e-list-item>
    </m3e-list>

    <TaskRefMenu />
  </div>

  <template #actions>
    <div class="dlg-foot-left grow">
      <label class="unattended-toggle" :class="{ on: !!(editing && editing.unattended) }">
        <span class="unattended-copy">
          <span class="unattended-title">无人值守模式</span>
          <span class="unattended-info material-symbols-rounded" role="img" aria-label="执行中自动允许所有操作，不再逐次询问"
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
/* 新建任务弹窗：板块按文件夹分组，组内 chip 正常横向换行 */
.sector-atlas {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 0;
  border-radius: 0;
  background: transparent;
}

.sector-folder {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}

.sector-folder-head {
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 0 2px;
  font-size: 12px;
  line-height: 16px;
  font-weight: 600;
  letter-spacing: 0.03em;
  color: var(--on-surface-variant);
}

.sector-folder-head .material-symbols-rounded {
  font-size: 14px;
}

.sector-folder-name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.sector-folder-count {
  margin-left: 2px;
  opacity: 0.72;
}

.sector-chips {
  gap: 8px;
  min-width: 0;
}

.sector-chip-meta {
  margin-left: 5px;
  font-size: 12px;
  opacity: 0.78;
}

.accept-item .form-ta {
  min-height: 104px;
}

.cat-note {
  display: flex;
  align-items: center;
  gap: 6px;
  margin: 0;
  padding: 0 4px;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.cat-note .material-symbols-rounded {
  font-size: 16px;
}

/* 任务弹窗左下角：无人值守模式开关 */
.dlg-foot-left {
  display: flex;
  align-items: center;
  gap: 12px;
  flex-wrap: wrap;
  min-width: 0;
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

.accept-mode {
  align-self: flex-start;
  flex: none;
}

.step-block-hint {
  align-self: center;
  color: var(--on-surface-variant);
}

.fl-body .sector-atlas {
  margin-top: 0;
}
</style>
