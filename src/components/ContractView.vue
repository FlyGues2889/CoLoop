<script setup>
import { provide } from "vue";
import "@m3e/web/stepper";
import AppDialog from "./AppDialog.vue";
import EmptyState from "./EmptyState.vue";
import PageFab from "./PageFab.vue";
import PageHeader from "./PageHeader.vue";
import PageSkeleton from "./PageSkeleton.vue";
import TaskDispatchDialog from "./TaskDispatchDialog.vue";
import TaskMergeDialogs from "./TaskMergeDialogs.vue";
import BatchConfirmDialog from "./BatchConfirmDialog.vue";
import ContractList from "./contracts/ContractList.vue";
import ContractDetail from "./contracts/ContractDetail.vue";
import ContractEditDialog from "./contracts/ContractEditDialog.vue";
import ContractSplitDialog from "./contracts/ContractSplitDialog.vue";
import ContractTaskEditDialog from "./contracts/ContractTaskEditDialog.vue";
import ContractVerifyDialog from "./contracts/ContractVerifyDialog.vue";
import { CONTRACT_CTX } from "./contracts/contractContext.js";
import { useContractView } from "../composables/useContractView.js";

const ctx = useContractView();
provide(CONTRACT_CTX, ctx);

const {
  root,
  loading,
  loadError,
  contracts,
  refreshPage,
  startNew,
  sel,
  batchEligible,
  batchExcludedCount,
  batchConfirm,
  taskTitle,
  agentName,
  confirmDelete,
  removeContract,
  gateWarn,
  gateWarnTitle,
  mergeDlg,
  cancelGateWarn,
  confirmGateWarn,
  cancelMergeDirty,
  confirmMergeDirty,
  hub,
  dispatchTask,
  runBatchDispatch,
  agents,
  info,
  unattendedIds,
  rowBusy,
  dispatchFor,
  confirmDispatchFromDialog,
  reproposeFromDialog,
} = ctx;
</script>

<template>
  <m3e-content-pane class="page tasks-page contracts-page fixed-layout task-ui">
    <div class="contracts-body">
      <PageHeader title="协作组" />

      <div class="contracts-wrap task-ui">
        <PageFab v-if="root && contracts.length">
          <m3e-fab variant="primary" aria-label="新建契约" title="新建契约" @click="startNew">
            <span class="material-symbols-rounded" aria-hidden="true">add</span>
          </m3e-fab>
        </PageFab>

        <EmptyState v-if="!root" icon="folder_open" title="暂无项目" brand fill />
        <template v-else>
          <PageSkeleton v-if="loading" class="contracts-skeleton" variant="contracts" />
          <EmptyState
            v-else-if="loadError && !contracts.length"
            icon="cloud_off"
            title="协作组加载失败"
            :sub="loadError"
            fill
          >
            <m3e-button variant="tonal" @click="refreshPage({ manual: true })">
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">refresh</span>
              重试
            </m3e-button>
          </EmptyState>
          <EmptyState
            v-else-if="!contracts.length"
            icon="handshake"
            title="暂无协作契约"
            sub="创建协作契约后，可拆分任务并派发给 Agent。"
            fill
          >
            <m3e-button variant="filled" @click="startNew">
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">add</span>
              新建契约
            </m3e-button>
          </EmptyState>
          <div v-else class="split">
            <ContractList />
            <ContractDetail />
          </div>
        </template>

        <!-- 删除确认 -->
        <AppDialog :open="!!confirmDelete" alert dismissible max-width="440px" @close="confirmDelete = null">
          <template #header><h2 class="dlg-title">删除契约</h2></template>
          <p class="quiet">确定删除《{{ confirmDelete?.title }}》吗？未执行的任务（草稿、待审批）会一并删除；已开始执行的任务会保留，但不再受契约版本约束。</p>
          <template #actions>
            <span class="grow"></span>
            <m3e-button variant="outlined" @click="confirmDelete = null">取消</m3e-button>
            <m3e-button variant="filled" @click="removeContract">删除</m3e-button>
          </template>
        </AppDialog>

        <!-- 批量派发确认：弹窗只负责确认配置，确认后立刻关闭，进度与结果展示在详情页状态条 -->
        <AppDialog :open="batchConfirm" dismissible max-width="500px" @close="batchConfirm = false">
          <template #header><h2 class="dlg-title">批量派发任务</h2></template>
          <div class="batch-dispatch">
            <p class="quiet">
              将派发《{{ sel?.title || "未命名契约" }}》下 {{ batchEligible.length }} 个草稿任务：
            </p>
            <m3e-list variant="segmented" class="batch-dispatch-list" aria-label="待派发任务">
              <m3e-list-item v-for="t in batchEligible" :key="t.id">
                <span slot="leading" class="material-symbols-rounded" aria-hidden="true">send</span>
                <span class="batch-task-title" :title="taskTitle(t)">{{ taskTitle(t) }}</span>
                <span slot="trailing" class="tiny batch-task-agent">{{ agentName(t.agent) }}</span>
              </m3e-list-item>
            </m3e-list>
            <p v-if="batchExcludedCount" class="tiny batch-dispatch-note">
              另有 {{ batchExcludedCount }} 个草稿任务暂不满足派发条件（缺少可用 Agent 或契约版本已过期），本次会跳过。
            </p>
          </div>
          <template #actions>
            <span class="grow"></span>
            <m3e-button variant="outlined" @click="batchConfirm = false">取消</m3e-button>
            <m3e-button variant="filled" :disabled="!batchEligible.length" @click="runBatchDispatch">
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">send</span>
              派发 {{ batchEligible.length }} 个任务
            </m3e-button>
          </template>
        </AppDialog>

        <ContractEditDialog />
        <ContractSplitDialog />
        <ContractTaskEditDialog />
        <ContractVerifyDialog />

        <!-- 合并确认弹窗（未配置测试门禁警告 + 主工作区脏改动重叠三选一）：与任务页共用 -->
        <TaskMergeDialogs
          :gate-warn="gateWarn"
          :gate-title="gateWarnTitle"
          :merge-dlg="mergeDlg"
          @cancel-gate="cancelGateWarn"
          @confirm-gate="confirmGateWarn"
          @cancel-dirty="cancelMergeDirty"
          @confirm-dirty="confirmMergeDirty"
        />

        <!-- 批量操作确认弹窗：派发 / 重新派发 / 合并 / 提交 / 标记完成 / 权限预设 / 归档 / 删除统一走这里 -->
        <BatchConfirmDialog
          :open="!!hub.runner.confirm"
          :plan="hub.runner.confirm"
          @confirm="hub.runner.confirmRun()"
          @cancel="hub.runner.cancelAsk()"
        />

        <!-- 派发确认弹窗：与任务页共用同一组件，草稿派发 / 失败任务重新派发都先经过这里 -->
        <TaskDispatchDialog
          :task="dispatchTask"
          :title="dispatchTask ? taskTitle(dispatchTask) : ''"
          :agents="agents"
          :info="info"
          :contracts="contracts"
          :unattended-ids="unattendedIds"
          :busy="dispatchTask ? rowBusy(dispatchTask) : false"
          @close="dispatchFor = ''"
          @confirm="confirmDispatchFromDialog"
          @repropose="reproposeFromDialog"
        />
      </div>
    </div>
  </m3e-content-pane>
</template>
