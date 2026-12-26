<script setup>
import { reactive } from "vue";
import TaskRefPicker from "./TaskRefPicker.vue";
import TaskRefMenu from "./TaskRefMenu.vue";
import TaskUnattendedField from "./TaskUnattendedField.vue";

/* 任务内容三步表单：普通任务弹窗与协作组拆分 / 契约任务编辑共用同一套 DOM、校验提示与字段 */
const props = defineProps({
  ctx: { type: Object, required: true },
});
const ctx = reactive(props.ctx);
</script>

<template>
  <m3e-list v-if="ctx.taskStep === 0" variant="segmented" class="form-list" aria-label="任务内容">
    <m3e-list-item v-if="ctx.contractInfo" class="form-item contract-info-item">
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">handshake</span>
      <h3 class="fl-title">所属契约</h3>
      <div slot="supporting-text" class="fl-body contract-info-body">
        <div class="contract-info-line">
          <b>《{{ ctx.contractInfo.title }}》</b>
          <span class="tiny">v{{ ctx.contractInfo.version }}</span>
        </div>
        <div class="contract-info-meta">
          <span>{{ ctx.contractInfo.clause }} {{ ctx.contractInfo.clauseTitle }}</span>
          <span v-if="ctx.contractInfo.owner">{{ ctx.contractInfo.owner }}</span>
        </div>
        <p v-if="ctx.contractInfo.assertion" class="quiet contract-assertion">
          断言：{{ ctx.contractInfo.assertion }}
        </p>
        <details v-if="ctx.contractInfo.body" class="contract-body-details">
          <summary>查看契约方案正文</summary>
          <div class="contract-body-text">{{ ctx.contractInfo.body }}</div>
        </details>
      </div>
    </m3e-list-item>

    <m3e-list-item class="form-item" data-task-field="category">
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">category</span>
      <h3 id="task-cat-label" class="fl-title">分类</h3>
      <div slot="supporting-text" class="fl-body">
        <m3e-filter-chip-set class="chips cat-chips" aria-label="分类"
          @beforeinput="ctx.onCategoryBeforeInput"
          @change="ctx.onCategoryChange">
          <m3e-filter-chip v-for="c in ctx.CATEGORIES" :key="c" :value="c"
            :selected="ctx.categorySelectValue === c">{{ c }}
          </m3e-filter-chip>
          <m3e-filter-chip value="__custom__" :selected="ctx.categorySelectValue === '__custom__'">
            自定义分类
          </m3e-filter-chip>
        </m3e-filter-chip-set>
        <input v-if="ctx.showCustomCategory" class="form-input" type="text" aria-label="自定义分类"
          autocomplete="off" spellcheck="false"
          :value="ctx.editCustomCategory ? ctx.editing.category : ''"
          placeholder="自定义分类，例如：性能优化"
          @input="ctx.editing.category = $event.target.value; ctx.clearFieldError?.('category')">
        <p v-if="ctx.fieldErrors?.category" class="inline-error" role="alert">
          <span class="material-symbols-rounded" aria-hidden="true">error</span>
          <span>{{ ctx.fieldErrors.category }}</span>
        </p>
        <p v-if="ctx.editIsInquiry" class="cat-note">
          <span class="material-symbols-rounded" aria-hidden="true">info</span>
          询问分类不修改文件，也不涉及板块。
        </p>
      </div>
    </m3e-list-item>

    <m3e-list-item class="form-item" data-task-field="title">
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">title</span>
      <h3 id="task-title-label" class="fl-title">标题</h3>
      <div slot="supporting-text" class="fl-body">
        <input class="form-input" type="text" aria-label="任务标题" autocomplete="off" spellcheck="false"
          :value="ctx.editing.title" placeholder="例如：修复登录超时"
          @input="ctx.editing.title = $event.target.value; ctx.clearFieldError?.('title')">
        <p v-if="ctx.fieldErrors?.title" class="inline-error" role="alert">
          <span class="material-symbols-rounded" aria-hidden="true">error</span>
          <span>{{ ctx.fieldErrors.title }}</span>
        </p>
        <span v-if="!(ctx.editing.title || '').trim() && !ctx.contractForm" class="fl-hint">
          留空显示为 分类#ID
        </span>
      </div>
    </m3e-list-item>

    <m3e-list-item class="form-item goal-item" data-task-field="goal">
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">edit_note</span>
      <h3 id="task-goal-label" class="fl-title">
        {{ ctx.splitGoal ? "任务说明" : "任务说明" }}
      </h3>
      <div slot="supporting-text" class="fl-body">
        <template v-if="ctx.splitGoal">
          <div class="contract-constraint" aria-label="契约约束">
            <span class="constraint-label">契约约束（只读）</span>
            <pre class="constraint-text">{{ ctx.goalConstraint }}</pre>
          </div>
          <label class="sub-label" for="task-goal-extra">任务补充说明</label>
          <textarea id="task-goal-extra" class="form-ta" aria-label="任务补充说明"
            autocomplete="off" spellcheck="false" placeholder="补充实现范围、约束或注意事项"
            :value="ctx.editing.goalExtra"
            @input="ctx.setGoalExtra($event.target.value)"></textarea>
        </template>
        <textarea v-else class="form-ta" aria-label="任务说明" autocomplete="off" spellcheck="false"
          placeholder="目标、范围与约束" :value="ctx.editing.goal"
          @input="ctx.editing.goal = $event.target.value; ctx.clearFieldError?.('goal')"></textarea>
        <p v-if="ctx.fieldErrors?.goal" class="inline-error" role="alert">
          <span class="material-symbols-rounded" aria-hidden="true">error</span>
          <span>{{ ctx.fieldErrors.goal }}</span>
        </p>
      </div>
    </m3e-list-item>

    <m3e-list-item class="form-item accept-item" data-task-field="acceptance">
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">fact_check</span>
      <h3 id="task-accept-label" class="fl-title">验收标准</h3>
      <div slot="supporting-text" class="fl-body">
        <m3e-button-group class="accept-mode" variant="connected" size="extra-small"
          aria-label="验收标准来源"
          @change="$event.target.dataset.mode && ctx.setAcceptanceMode($event.target.dataset.mode)">
          <m3e-button variant="tonal" size="extra-small" toggle data-mode="ai"
            :selected="ctx.editing.acceptanceMode !== 'manual'"
            :disabled="ctx.editing.acceptanceBusy">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">auto_awesome</span>
            AI 补全
          </m3e-button>
          <m3e-button variant="tonal" size="extra-small" toggle data-mode="manual"
            :selected="ctx.editing.acceptanceMode === 'manual'"
            :disabled="ctx.editing.acceptanceBusy">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">edit</span>
            手工填写
          </m3e-button>
        </m3e-button-group>
        <textarea class="form-ta" aria-label="验收标准" autocomplete="off" spellcheck="false"
          :placeholder="ctx.editing.acceptanceMode === 'manual' ? '每行一条' : '每行一条；留空由 AI 补全'"
          :value="ctx.editing.acceptanceText"
          @input="ctx.editing.acceptanceText = $event.target.value; ctx.clearFieldError?.('acceptance')"></textarea>
        <p v-if="ctx.editing.acceptanceError" class="inline-error" role="alert">
          <span class="material-symbols-rounded" aria-hidden="true">error</span>
          <span>{{ ctx.editing.acceptanceError }}</span>
        </p>
        <p v-if="ctx.fieldErrors?.acceptance" class="inline-error" role="alert">
          <span class="material-symbols-rounded" aria-hidden="true">error</span>
          <span>{{ ctx.fieldErrors.acceptance }}</span>
        </p>
      </div>
    </m3e-list-item>

    <TaskRefPicker :ctx="ctx" />

    <m3e-list-item v-if="!ctx.contractForm && ctx.contracts.some((c) => c.status === 'locked')"
      class="form-item">
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">handshake</span>
      <h3 class="fl-title">所属契约</h3>
      <div slot="supporting-text" class="fl-body">
        <m3e-dropdown label="所属契约" hide-label hide-subscript="always"
          :value="ctx.editing.contract_id || '__none__'"
          :disabled="ctx.editing._mode === 'edit'"
          @change="ctx.setEditContract($event.target.value)">
          <template v-if="ctx.editDdReady">
            <m3e-option value="__none__">不绑定契约</m3e-option>
            <m3e-option v-for="c in ctx.contracts.filter((x) => x.status === 'locked')"
              :key="c.id" :value="c.id">
              {{ c.title }} · v{{ c.version }}（{{ (c.clauses || []).length }} 条）
            </m3e-option>
          </template>
        </m3e-dropdown>
        <p class="fl-hint">派发与合并受契约版本约束</p>
      </div>
    </m3e-list-item>
  </m3e-list>

  <template v-else-if="ctx.taskStep === 1">
    <m3e-list v-if="ctx.editIsInquiry" variant="segmented" class="form-list unattended-list" aria-label="无人值守">
      <TaskUnattendedField :ctx="ctx" />
    </m3e-list>
    <m3e-list variant="segmented" class="form-list" aria-label="执行配置">
    <m3e-list-item class="form-item" data-task-field="agent">
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">smart_toy</span>
      <h3 class="fl-title">执行 Agent</h3>
      <div slot="supporting-text" class="fl-body">
        <m3e-radio-group class="agent-radios" aria-label="执行 Agent"
          @change="ctx.pickAgent(ctx.agents.find((a) => a.id === $event.target.value))">
          <label v-for="a in ctx.selectableAgents" :key="a.id" class="agent-radio"
            :class="{ on: ctx.editing.agent === a.id }">
            <m3e-radio :value="a.id" :checked="ctx.editing.agent === a.id"></m3e-radio>
            <span class="agent-radio-name">{{ a.display }}</span>
          </label>
        </m3e-radio-group>
        <p v-if="ctx.fieldErrors?.agent" class="inline-error" role="alert">
          <span class="material-symbols-rounded" aria-hidden="true">error</span>
          <span>{{ ctx.fieldErrors.agent }}</span>
        </p>
      </div>
    </m3e-list-item>
    <m3e-list-item class="form-item">
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">memory</span>
      <h3 class="fl-title">模型</h3>
      <div slot="supporting-text" class="fl-body">
        <m3e-dropdown label="模型" hide-label hide-subscript="always"
          :value="ctx.editing.model || ctx.DEFAULT_OPT"
          @change="ctx.setEditModel($event.target.value)">
          <template v-if="ctx.editDdReady">
            <m3e-option v-for="o in ctx.modelSelectOptions(ctx.editing.agent)" :key="o.value"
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
        思考强度{{ ctx.thoughtInfo(ctx.editing.agent)?.name ? ` · ${ctx.thoughtInfo(ctx.editing.agent).name}` : "" }}
      </h3>
      <div slot="supporting-text" class="fl-body">
        <m3e-dropdown label="思考强度" hide-label hide-subscript="always"
          :value="ctx.editing.thoughtLevel || ctx.DEFAULT_OPT"
          :disabled="!ctx.thoughtOptions(ctx.editing.agent).length"
          @change="ctx.setEditThought($event.target.value)">
          <template v-if="ctx.editDdReady">
            <m3e-option v-for="o in ctx.thoughtSelectOptions(ctx.editing.agent)" :key="o.value"
              :value="o.value" :disabled="o.disabled">
              {{ o.label }}
            </m3e-option>
          </template>
        </m3e-dropdown>
      </div>
    </m3e-list-item>
    </m3e-list>
  </template>

  <template v-else-if="!ctx.editIsInquiry">
    <m3e-list variant="segmented" class="form-list unattended-list" aria-label="无人值守">
      <TaskUnattendedField :ctx="ctx" />
    </m3e-list>
    <m3e-list variant="segmented" class="form-list" aria-label="板块">
    <m3e-list-item class="form-item">
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">view_module</span>
      <h3 class="fl-title">板块</h3>
      <div slot="supporting-text" class="fl-body">
        <m3e-button-group class="chips" variant="connected" size="extra-small" aria-label="板块决定方式"
          @change="$event.target.dataset.mode && ctx.setSectorMode($event.target.dataset.mode)">
          <m3e-button variant="tonal" size="extra-small" toggle data-mode="fixed"
            :selected="ctx.editing.sectorMode === 'fixed'">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">view_module</span>
            指定板块
          </m3e-button>
          <m3e-button variant="tonal" size="extra-small" toggle data-mode="agent"
            :selected="ctx.editing.sectorMode === 'agent'">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">smart_toy</span>
            Agent 决定
          </m3e-button>
        </m3e-button-group>
      </div>
    </m3e-list-item>
    <m3e-list-item v-if="ctx.editing.sectorMode === 'fixed'" class="form-item sector-pick-item">
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">folder_open</span>
      <h3 class="fl-title">指定板块</h3>
      <div slot="supporting-text" class="fl-body">
        <span class="fl-hint">不选为整个项目</span>
        <div class="sector-atlas">
          <div v-for="blk in ctx.sectorBlocks" :key="blk.key || 'singles'" class="sector-folder">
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
                :selected="ctx.isSectorOn(k.s.id)" :title="k.s.dir === '.' ? '根目录' : k.s.dir"
                @change="ctx.toggleSector(k.s.id)">
                {{ k.label }}
                <span class="sector-chip-meta">{{ k.s.files }} 文件</span>
              </m3e-filter-chip>
            </m3e-filter-chip-set>
          </div>
        </div>
      </div>
    </m3e-list-item>
    </m3e-list>
  </template>

  <TaskRefMenu :ctx="ctx" />
</template>

<style scoped>
.unattended-list {
  margin-bottom: 8px;
}

/* 弹窗内板块按文件夹分组，组内 chip 正常横向换行 */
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

.accept-mode {
  align-self: flex-start;
  flex: none;
}

.fl-body .sector-atlas {
  margin-top: 0;
}

/* ---- 契约任务：只读契约信息与契约约束 ---- */
.contract-info-body {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}

.contract-info-line {
  display: flex;
  align-items: baseline;
  gap: 6px;
  flex-wrap: wrap;
}

.contract-info-meta {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.contract-assertion {
  margin: 0;
  font-size: 13px;
  line-height: 18px;
}

.contract-body-details {
  font-size: 13px;
  line-height: 18px;
  color: var(--on-surface-variant);
}

.contract-body-details summary {
  cursor: pointer;
  user-select: none;
}

.contract-body-text {
  margin-top: 6px;
  max-height: 160px;
  overflow: auto;
  padding: 8px 10px;
  border-radius: 8px;
  background: var(--surface-container-high, rgba(0, 0, 0, 0.04));
  white-space: pre-wrap;
  word-break: break-word;
  color: var(--on-surface);
}

.contract-constraint {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 8px 10px;
  border-radius: 8px;
  background: var(--surface-container-high, rgba(0, 0, 0, 0.04));
  min-width: 0;
}

.constraint-label {
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.constraint-text {
  margin: 0;
  font: inherit;
  font-size: 13px;
  line-height: 18px;
  white-space: pre-wrap;
  word-break: break-word;
}

.sub-label {
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.fl-body .inline-error {
  margin: 0;
}
</style>