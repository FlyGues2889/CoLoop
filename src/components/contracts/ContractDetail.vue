<script setup>
import { inject } from "vue";
import MarkdownView from "../MarkdownView.vue";
import StatusChip from "../StatusChip.vue";
import EmptyState from "../EmptyState.vue";
import DetailNotice from "../DetailNotice.vue";
import ContractTaskRow from "./ContractTaskRow.vue";
import TaskBatchItem from "../tasks/TaskBatchItem.vue";
import { CONTRACT_CTX } from "./contractContext.js";

const ctx = inject(CONTRACT_CTX);
const selection = ctx?.selection;
const hub = ctx?.hub;
const {
  approveContract,
  confirmDelete,
  detailTab,
  goResolveConflict,
  mergeConflict,
  openSplit,
  runVerify,
  sel,
  selConflictTask,
  selDone,
  selPending,
  selReview,
  selTasks,
  selVerify,
  splitting,
  startEdit,
  statusText,
  statusTone,
  taskTitle,
  verifying,
  versionLabel,
  opStatus,
  clearOpStatus,
  batchEligible,
  batchDispatching,
  openBatchConfirm,
} = ctx;

const detailTabs = [
  { value: "overview", label: "概览" },
  { value: "clauses", label: "条款" },
  { value: "body", label: "方案" },
  { value: "tasks", label: "任务" },
];
</script>

<template>
<div class="detail-col">
  <m3e-card v-if="sel" :key="sel.id" class="detail">
    <div class="detail-fixed">
      <div class="detail-head">
        <div class="grow">
          <h3>{{ sel.title }}</h3>
          <div class="detail-sub">
            <span class="mono tiny">{{ sel.id }} · {{ versionLabel(sel) }}</span>
            <StatusChip plain :tone="statusTone(sel)">{{ statusText(sel) }}</StatusChip>
          </div>
        </div>
        <m3e-button
          v-if="sel.status !== 'locked'"
          variant="filled"
          size="small"
          @click="approveContract(sel)"
        >
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">lock</span>
          审批并锁定 v1
        </m3e-button>
        <m3e-button v-else variant="tonal" size="small" @click="approveContract(sel)">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">upgrade</span>
          升版 v{{ (sel.version || 1) + 1 }}
        </m3e-button>
      </div>

      <div class="row action-row">
        <m3e-button
          variant="tonal"
          :disabled="splitting || selPending > 0"
          :title="selPending > 0 ? '组内还有草稿或执行中的任务，先完成再验收' : ''"
          @click="runVerify"
        >
          <span
            class="material-symbols-rounded"
            slot="icon"
            :class="{ spin: verifying }"
            aria-hidden="true"
          >{{ verifying ? "progress_activity" : "fact_check" }}</span>
          {{ verifying ? "验收中…" : "联合验收" }}
        </m3e-button>
        <m3e-button variant="tonal" :disabled="splitting" @click="openSplit(sel)">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">add_task</span>
          按契约拆分任务
        </m3e-button>
        <m3e-button
          variant="tonal"
          :disabled="splitting || batchDispatching || !batchEligible.length"
          :title="batchDispatching ? '批量派发进行中，进度见顶部状态条' : !batchEligible.length ? '当前没有可派发的草稿任务' : ''"
          @click="openBatchConfirm"
        >
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">send</span>
          批量派发{{ batchEligible.length ? `（${batchEligible.length}）` : "" }}
        </m3e-button>
        <span class="grow"></span>
        <m3e-icon-button
          variant="standard"
          aria-label="编辑契约"
          title="编辑契约"
          @click="startEdit(sel)"
        >
          <span class="material-symbols-rounded" aria-hidden="true">edit</span>
        </m3e-icon-button>
        <m3e-icon-button
          variant="standard"
          aria-label="删除契约"
          title="删除契约"
          @click="confirmDelete = sel"
        >
          <span class="material-symbols-rounded" aria-hidden="true">delete</span>
        </m3e-icon-button>
      </div>

      <DetailNotice
        v-if="selVerify && !selVerify.passed"
        tone="bad"
        icon="error"
        title="联合验收未通过"
        :detail="`${selVerify.clauses.filter((x) => !x.passed).map((x) => `${x.id} ${x.title}`).join('、')} · 未通过前组内任务无法合并`"
      />

      <!-- 合并被冲突阻断：给出后端原因并指路到任务页处理 -->
      <DetailNotice
        v-if="selConflictTask && mergeConflict"
        tone="bad"
        icon="error"
        :title="`合并被冲突阻断：${taskTitle(selConflictTask)}`"
        :detail="mergeConflict.message"
      >
        <template #action>
          <m3e-button variant="tonal" size="extra-small" @click="goResolveConflict">
            去任务页处理
          </m3e-button>
        </template>
      </DetailNotice>

      <!-- 契约操作状态条：保存 / 升版 / 拆分分配 / 批量派发的进度与结果统一显示在这里 -->
      <DetailNotice
        v-if="opStatus && (opStatus.contractId === '__new__' || !sel || opStatus.contractId === sel.id)"
        :tone="opStatus.tone"
        :icon="opStatus.icon || (opStatus.busy ? 'progress_activity' : 'info')"
        :title="opStatus.title"
        :detail="opStatus.detail || ''"
        :busy="!!opStatus.busy"
        :dismissible="!opStatus.busy && !!opStatus.dismissible"
        @dismiss="clearOpStatus()"
      >
        <template v-if="opStatus.action && !opStatus.busy" #action>
          <m3e-button variant="tonal" size="extra-small" @click="opStatus.action.run()">
            {{ opStatus.action.label }}
          </m3e-button>
        </template>
      </DetailNotice>
    </div>

    <m3e-tabs class="detail-tabs" variant="primary" aria-label="契约详情分区">
      <m3e-tab
        v-for="t in detailTabs"
        :key="t.value"
        :for="`contract-tab-${t.value}`"
        :selected="detailTab === t.value"
        @click="detailTab = t.value"
      >
        {{ t.label }}
      </m3e-tab>

      <m3e-tab-panel id="contract-tab-overview" class="detail-panel scroll-y">
        <m3e-list v-if="detailTab === 'overview'" variant="segmented">
          <m3e-list-item>
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">flag</span>
            目标
          </m3e-list-item>
          <m3e-list-item>
            <MarkdownView v-if="sel.goal" class="goal" :source="sel.goal" />
            <p v-else class="quiet">暂无目标说明</p>
          </m3e-list-item>
        </m3e-list>
      </m3e-tab-panel>

      <m3e-tab-panel id="contract-tab-clauses" class="detail-panel scroll-y">
        <m3e-list v-if="detailTab === 'clauses'" variant="segmented">
          <m3e-list-item>
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">gavel</span>
            条款与职责归属
            <span slot="trailing" class="tiny">{{ (sel.clauses || []).length }}</span>
          </m3e-list-item>
          <m3e-list-item>
            <div v-if="(sel.clauses || []).length" class="tab-block clause-list">
              <div v-for="cl in sel.clauses" :key="cl.id" class="clause-item">
                <div class="clause-head">
                  <span class="mono clause-id">{{ cl.id }}</span>
                  <b>{{ cl.title }}</b>
                  <span v-if="cl.owner" class="clause-owner">{{ cl.owner }}</span>
                  <StatusChip
                    v-if="selVerify"
                    plain
                    :tone="selVerify.clauses.find((v) => v.id === cl.id)?.passed ? 'ok' : 'bad'"
                  >{{ selVerify.clauses.find((v) => v.id === cl.id)?.passed ? "通过" : "未通过" }}</StatusChip>
                </div>
                <p v-if="cl.assertion" class="quiet">断言：{{ cl.assertion }}</p>
                <p
                  v-if="selVerify?.clauses.find((v) => v.id === cl.id)?.reason"
                  class="tiny clause-reason"
                >依据：{{ selVerify.clauses.find((v) => v.id === cl.id)?.reason }}</p>
              </div>
            </div>
            <p v-else class="quiet">暂无条款</p>
          </m3e-list-item>
        </m3e-list>
      </m3e-tab-panel>

      <m3e-tab-panel id="contract-tab-body" class="detail-panel scroll-y">
        <m3e-list v-if="detailTab === 'body'" variant="segmented">
          <m3e-list-item>
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">description</span>
            方案正文
          </m3e-list-item>
          <m3e-list-item>
            <MarkdownView v-if="sel.body" class="goal" :source="sel.body" />
            <p v-else class="quiet">暂无方案正文</p>
          </m3e-list-item>
        </m3e-list>
      </m3e-tab-panel>

      <m3e-tab-panel id="contract-tab-tasks" class="detail-panel scroll-y">
        <m3e-list v-if="detailTab === 'tasks'" variant="segmented">
          <m3e-list-item>
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">view_kanban</span>
            组内任务
            <span slot="trailing" class="tiny">
              {{ selDone }}/{{ selTasks.length }} 已合并 · {{ selReview }} 待审查
            </span>
            <div v-if="!selTasks.length" slot="supporting-text" class="tab-block">
              <p class="quiet">暂无组内任务</p>
            </div>
          </m3e-list-item>
          <TaskBatchItem v-if="selection && hub" :selection="selection" :hub="hub" />
          <ContractTaskRow v-for="t in selTasks" :key="t.id" :task="t" />
        </m3e-list>
      </m3e-tab-panel>
    </m3e-tabs>
  </m3e-card>
  <m3e-card v-else class="detail">
    <EmptyState icon="handshake" title="选择一个契约查看详情" />
  </m3e-card>
</div>
</template>
