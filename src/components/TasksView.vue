<script setup>
import { provide } from "vue";
import "@m3e/web/search";
import "@m3e/web/radio-group";
import "@m3e/web/stepper";
import ActivityView from "./ActivityView.vue";
import AppDialog from "./AppDialog.vue";
import TaskMergeDialogs from "./TaskMergeDialogs.vue";
import PageHeader from "./PageHeader.vue";
import EmptyState from "./EmptyState.vue";
import PageSkeleton from "./PageSkeleton.vue";
import PageFab from "./PageFab.vue";
import TaskDispatchDialog from "./TaskDispatchDialog.vue";
import TaskToolbar from "./tasks/TaskToolbar.vue";
import TaskList from "./tasks/TaskList.vue";
import TaskDetail from "./tasks/TaskDetail.vue";
import CollabComparePanel from "./tasks/CollabComparePanel.vue";
import TaskEditDialog from "./tasks/TaskEditDialog.vue";
import TaskResumeDialog from "./tasks/TaskResumeDialog.vue";
import TaskInterjectDialog from "./tasks/TaskInterjectDialog.vue";
import TaskRedispatchDialog from "./tasks/TaskRedispatchDialog.vue";
import TaskReplyHistoryDialog from "./tasks/TaskReplyHistoryDialog.vue";
import BatchConfirmDialog from "./BatchConfirmDialog.vue";
import { TASK_PAGE } from "./tasks/taskContext.js";
import { useTasksView } from "../composables/useTasksView.js";

const page = useTasksView();
provide(TASK_PAGE, page);

const {
  mode,
  proj,
  editing,
  refreshing,
  loadProject,
  activitySession,
  activitySector,
  go,
  dispatchTask,
  taskTitle,
  agents,
  info,
  contracts,
  unattendedIds,
  taskBusy,
  confirmDispatch,
  reproposeFromDialog,
  confirmDelete,
  confirmRemoveTask,
  hub,
  confirmPurge,
  archivedTasks,
  purgeArchived,
  busy,
  gateWarn,
  gateWarnTitle,
  mergeDlg,
  cancelGateWarn,
  confirmGateWarn,
  cancelMergeDirty,
  confirmMergeDirty,
  startNewFromFab,
  setDispatchFor,
  clearConfirmDelete,
  setConfirmPurge,
} = page;
</script>

<template>
  <m3e-content-pane class="page tasks-page task-ui"
    :class="{ 'fixed-layout': mode === 'activity' || mode === 'compare' || (mode === 'tasks' && !!proj.root) }">
    <div class="tasks-body">
      <PageHeader title="任务">
        <template #actions>
          <m3e-button-group class="mode-bar" variant="connected" size="extra-small" aria-label="任务视图"
            @change="mode = $event.target.dataset.mode || mode">
            <m3e-button variant="tonal" size="extra-small" toggle data-mode="tasks" :selected="mode === 'tasks'">
              任务
            </m3e-button>
            <m3e-button variant="tonal" size="extra-small" toggle data-mode="compare" :selected="mode === 'compare'">
              候选对比
            </m3e-button>
            <m3e-button variant="tonal" size="extra-small" toggle data-mode="activity" :selected="mode === 'activity'">
              活动
            </m3e-button>
          </m3e-button-group>
        </template>
      </PageHeader>

      <!-- 右下角 FAB：主动作（新建任务，medium）在上，辅助动作（刷新，small）其次 -->
      <PageFab v-if="mode === 'tasks' && proj.root">
        <m3e-fab variant="primary" :disabled="!proj.root || !!editing" aria-label="新建任务" title="新建任务" @click="startNewFromFab">
          <span class="material-symbols-rounded" aria-hidden="true">add</span>
        </m3e-fab>
        <m3e-fab variant="secondary-container" size="small" :disabled="refreshing || !proj.root"
          :aria-label="refreshing ? '刷新中' : '刷新任务'" :title="refreshing ? '刷新中' : '刷新任务'"
          @click="loadProject(proj.root, { manual: true })">
          <span class="material-symbols-rounded" :class="{ spin: refreshing }" aria-hidden="true">{{ refreshing ?
            "progress_activity" : "refresh" }}</span>
        </m3e-fab>
      </PageFab>

      <ActivityView v-if="mode === 'activity'" embedded :focus-session="activitySession" :sector-id="activitySector" />

      <template v-else>
        <EmptyState v-if="!proj.root" icon="folder_open" title="暂无项目" brand fill>
          <m3e-button variant="filled" @click="go('map')">
            打开地图
          </m3e-button>
        </EmptyState>

        <template v-else>
          <TaskEditDialog />
          <!-- 派发确认弹窗（共享组件）：详情里的派发 / 批准 / 评估入口都先经过这里 -->
          <TaskDispatchDialog
            :task="dispatchTask"
            :title="dispatchTask ? taskTitle(dispatchTask) : ''"
            :agents="agents"
            :info="info"
            :contracts="contracts"
            :unattended-ids="unattendedIds"
            :busy="dispatchTask ? taskBusy(dispatchTask.id) : false"
            @close="setDispatchFor('')"
            @confirm="confirmDispatch"
            @repropose="reproposeFromDialog"
          />

          <!-- 删除任务确认 -->
          <AppDialog :open="!!confirmDelete" alert dismissible max-width="440px" @close="clearConfirmDelete">
            <template #header>
              <div class="dlg-title">删除任务</div>
              <div class="dlg-sub">{{ confirmDelete ? confirmDelete.title : "" }}</div>
            </template>
            <p class="dlg-text">删除后无法恢复。</p>
            <template #actions>
              <m3e-button variant="text" @close="clearConfirmDelete">
                <m3e-dialog-action return-value="cancel">取消</m3e-dialog-action>
              </m3e-button>
              <m3e-button variant="filled" @click="confirmRemoveTask">
                <span class="material-symbols-rounded" slot="icon" aria-hidden="true">delete</span>
                <m3e-dialog-action return-value="delete">删除</m3e-dialog-action>
              </m3e-button>
            </template>
          </AppDialog>
          <TaskResumeDialog />
          <TaskInterjectDialog />
          <TaskRedispatchDialog />
          <!-- 批量操作确认弹窗：资格重算后的将执行/跳过清单，删除为危险态 -->
          <BatchConfirmDialog
            :open="!!hub.runner.confirm"
            :plan="hub.runner.confirm"
            @confirm="hub.runner.confirmRun()"
            @cancel="hub.runner.cancelAsk()"
          />
          <!-- 清空已归档确认 -->
          <AppDialog :open="confirmPurge" alert dismissible max-width="440px" @close="setConfirmPurge(false)">
            <template #header>
              <div class="dlg-title">清空已归档</div>
            </template>
            <p class="dlg-text">将删除 {{ archivedTasks.length }} 个已归档任务记录，无法恢复。</p>
            <template #actions>
              <m3e-button variant="text" @close="setConfirmPurge(false)">
                <m3e-dialog-action return-value="cancel">取消</m3e-dialog-action>
              </m3e-button>
              <m3e-button variant="filled" @click="purgeArchived">
                <span class="material-symbols-rounded" slot="icon" aria-hidden="true">delete_sweep</span>
                <m3e-dialog-action return-value="purge">清空</m3e-dialog-action>
              </m3e-button>
            </template>
          </AppDialog>

          <CollabComparePanel v-if="mode === 'compare'" />
          <PageSkeleton v-else-if="busy" class="tk-skeleton" variant="tasks" />
          <!-- 搜索 / 筛选 / 排序 -->
          <template v-else>
            <TaskToolbar />

            <div class="split">
              <TaskList />

              <TaskDetail />
            </div>
          </template>
        </template>
      </template>

      <!-- 合并确认弹窗（未配置测试门禁警告 + 主工作区脏改动重叠三选一）：与协作组共用 -->
      <TaskMergeDialogs :gate-warn="gateWarn" :gate-title="gateWarnTitle" :merge-dlg="mergeDlg"
        @cancel-gate="cancelGateWarn" @confirm-gate="confirmGateWarn" @cancel-dirty="cancelMergeDirty"
        @confirm-dirty="confirmMergeDirty" />

      <TaskReplyHistoryDialog />
    </div>
  </m3e-content-pane>
</template>

<style scoped>
/* 固定布局：页头、筛选与左侧列表不动，右侧详情像弹窗一样固定头部与操作，只滚动正文 */
.tasks-page.fixed-layout {
  height: 100%;
  min-height: 0;
  padding-bottom: 0;
}

/* 固定布局的 flex 列放在内容面板内部：m3e-content-pane 的滚动容器是普通块级流 */
.tasks-page.fixed-layout>.tasks-body {
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

/* 固定区块（页头 / 弹窗 / 空状态 / 内嵌视图）默认不参与伸缩；.split 与 .act-embed 在下面显式占满剩余高度。
   协作组已是独立页面，不再需要从这里排除 .contracts-wrap */
.tasks-page.fixed-layout>.tasks-body>* {
  flex: none;
}

.tasks-page.fixed-layout>.tasks-body>.split {
  flex: 1 1 0;
  min-height: 0;
  grid-template-rows: minmax(0, 1fr);
  align-items: stretch;
  overflow: hidden;
}

.tasks-page.fixed-layout .list {
  min-width: 0;
  min-height: 0;
  overflow-x: hidden;
  overflow-y: auto;
  overscroll-behavior: contain;
  padding-right: 2px;
  /* 底部给右下角浮层留位：滚到底时「加载更多」与最后一行不被 FAB 压住 */
  padding-bottom: var(--fab-safe, 104px);
  margin-bottom: 1rem;
}

.tasks-page.fixed-layout .detail-col {
  min-width: 0;
  min-height: 0;
  height: auto;
  max-height: none;
  margin-bottom: 1rem;
  overflow: hidden;
  display: flex;
  flex-direction: column;
}

/* 活动页（嵌入）：页头固定，左侧会话列表占满剩余高度并在内部滚动 */
.tasks-page.fixed-layout>.tasks-body>.act-embed {
  flex: 1 1 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

/* 首次进入（无缓存）时的骨架屏占满固定布局剩余高度 */
.tk-skeleton {
  flex: 1 1 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

.dlg-text {
  margin: 0;
  font-size: 14px;
  line-height: 20px;
  color: var(--on-surface-variant);
}

@container stage (max-width: 680px) {
  .tasks-page.fixed-layout {
    height: auto;
    padding-bottom: 64px;
  }

  .tasks-page.fixed-layout>.tasks-body {
    height: auto;
    display: block;
    overflow: visible;
  }

  .tasks-page.fixed-layout>.tasks-body>.split {
    /* 单栏时用 minmax(0, 1fr) 锁住轨道宽度：长标题/长说明无空格时不会把整列撑到几千 px */
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: none;
    overflow: visible;
  }

  .tasks-page.fixed-layout .list,
  .tasks-page.fixed-layout .detail-col {
    height: auto;
    max-height: none;
    overflow: visible;
    padding-bottom: 0;
  }

  .tasks-page.fixed-layout>.tasks-body>.act-embed {
    flex: none;
    overflow: visible;
  }
}
</style>
