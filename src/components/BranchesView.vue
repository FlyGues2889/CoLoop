<script setup>
import AppDialog from "./AppDialog.vue";
import MergeDirtyDialog from "./MergeDirtyDialog.vue";
import PageHeader from "./PageHeader.vue";
import SectionLabel from "./SectionLabel.vue";
import EmptyState from "./EmptyState.vue";
import StatusChip from "./StatusChip.vue";
import PageSkeleton from "./PageSkeleton.vue";
import PageFab from "./PageFab.vue";
import BranchCommitGraph from "./BranchCommitGraph.vue";
import BranchChangesPanel from "./BranchChangesPanel.vue";
import MarkdownView from "./MarkdownView.vue";
import DetailNotice from "./DetailNotice.vue";
import TaskDispatchDialog from "./TaskDispatchDialog.vue";
import TaskMergeDialogs from "./TaskMergeDialogs.vue";
import BranchSidebar from "./branches/BranchSidebar.vue";
import BranchDetailPanel from "./branches/BranchDetailPanel.vue";
import BranchSideMenus from "./branches/BranchSideMenus.vue";
import BranchDialogs from "./branches/BranchDialogs.vue";
import { useBranchesView } from "../composables/useBranchesView.js";

const ctx = useBranchesView();
const {
  proj,
  go,
  openTask,
  openActivity,
  work,
  info,
  tasks,
  pre,
  merging,
  deleting,
  agents,
  mergeDlg,
  gateWarn,
  resolveStates,
  resolveBusy,
  resolvePending,
  resolvePoll,
  completing,
  confirmDel,
  loading,
  refreshing,
  loadError,
  pageActive,
  activatedOnce,
  selectedKey,
  filter,
  search,
  collapsed,
  gitOverview,
  gitLoading,
  gitReqSeq,
  commitFallbackNote,
  modeNoteText,
  isExtended,
  refs,
  repoState,
  localBranches,
  remoteBranches,
  tagRefs,
  currentBranchName,
  mainBranchName,
  hasRemote,
  currentRef,
  syncAhead,
  syncBehind,
  STATUS,
  canMarkComplete,
  isCompleting,
  setCompleting,
  statusOf,
  LEGACY_TASK_TITLES,
  taskTitle,
  FILTERS,
  normFilter,
  pickFilter,
  taskBranches,
  historyTasks,
  taskFor,
  refsOf,
  referencedByOf,
  refGoal,
  branchPill,
  branchItem,
  remoteItem,
  tagItem,
  sections,
  searchTextOf,
  visibleSections,
  menuItems,
  sideMenuItems,
  SECTION_BATCH,
  secLimits,
  sectionLimit,
  sectionItems,
  sectionRemaining,
  loadMoreSection,
  resetSectionLimits,
  filterCount,
  menuId,
  setCollapsed,
  sel,
  selBranchName,
  selBadge,
  selTitleIcon,
  selSubline,
  selectItem,
  ensureSelection,
  gatePre,
  gateAcceptance,
  gateCfg,
  gateRunning,
  gateDlg,
  gateForm,
  gateSaving,
  gateRunAfter,
  loadGateCfg,
  gateConfigured,
  gateTest,
  selGates,
  selGateRuns,
  selGateRunning,
  openGateDlg,
  setGateMode,
  gateHelperAgent,
  generateGateCfg,
  setTaskLocal,
  taskActions,
  mergeFlow,
  mfGateWarn,
  mfGateWarnTitle,
  mfMergeDlg,
  dispatchFor,
  confirmDispatchFromDialog,
  reproposeFromDialog,
  taskHub,
  historyMenuItems,
  openHistoryMenu,
  onItemContextMenu,
  onItemKeydown,
  onMoreKeydown,
  runGates,
  saveGateCfg,
  findLocalBranch,
  blockReason,
  mergeBlockReason,
  dirtyBlockOf,
  otherDirtyOfPlan,
  loadAgents,
  agentReady,
  canAgentResolve,
  selResolve,
  selConflictFiles,
  resolvedCount,
  refreshResolveState,
  stopResolvePoll,
  syncResolvePoll,
  resolveWithAgent,
  abortResolve,
  openTempResolve,
  closeTempResolve,
  precheckOne,
  applySnap,
  syncChecks,
  loadGitData,
  syncing,
  refresh,
  gateConfiguredNow,
  mergeBranch,
  confirmMergeDirty,
  confirmGateWarn,
  markCompleteBranch,
  markCompleteTask,
  askDelete,
  removeBranch,
  activeTab,
  graphScope,
  graphState,
  selectedCommit,
  commitDetail,
  graphSeq,
  detailSeq,
  selTabs,
  tabHas,
  graphScopeOptions,
  graphRev,
  graphFallbackBranches,
  graphKey,
  graphError,
  fallbackFilesForCommit,
  detailBase,
  fallbackDetail,
  loadDetail,
  loadGraph,
  selectCommit,
  pickCommitFile,
  onGraphScopeChange,
  setTab,
  onTabsChange,
  commitMessage,
  stashNote,
  wsBusy,
  selectedChange,
  wsSeq,
  wsReq,
  changesBranch,
  changesRefInfo,
  branchFilesFallback,
  setPathsBusy,
  setStashBusy,
  closeWorkspaceDiff,
  onChangesFileClick,
  stagePaths,
  unstagePaths,
  stageAll,
  unstageAll,
  discardTarget,
  discardBusy,
  askDiscard,
  confirmDiscard,
  doCommit,
  pushStash,
  popStash,
  stashDropDlg,
  askDropStash,
  confirmDropStash,
  switchBusy,
  remoteBusy,
  renameBusy,
  tagDelBusy,
  syncBusy,
  historyBusy,
  branchDlg,
  renameDlg,
  tagDlg,
  tagDelDlg,
  confirmGit,
  resetDlg,
  startOptions,
  openNewBranch,
  validBranchName,
  submitNewBranch,
  switchToBranch,
  checkoutRemote,
  openRenameDlg,
  submitRename,
  openTagDlg,
  submitTag,
  askDeleteTag,
  confirmDeleteTag,
  tagTargetLabel,
  doFetch,
  doPull,
  doPush,
  handleGraphAction,
  runConfirmGit,
  submitReset,
  copyText,
  pathSegs,
  lastGitSig,
  memory,
  saveMemory,
  ago,
  fullTime,
  shortHash,
  setSearch,
  setCommitMessage,
  setStashNote,
  setConfirmDel,
  setGateDlg,
  setBranchDlg,
  setRenameDlg,
  setTagDlg,
  setTagDelDlg,
  setDiscardTarget,
  setStashDropDlg,
  setConfirmGit,
  setResetDlg,
  setGateWarn,
  setMergeDlg,
  setDispatchFor,
  setGateFormField,
  setBranchDlgField,
  setRenameDlgField,
  setTagDlgField,
  setResetDlgField,
} = ctx;
</script>

<template>
  <m3e-content-pane class="page br-page" :class="{ 'fixed-layout': !!(info && info.is_git) }">
    <div class="br-body">
    <PageHeader title="分支">
      <template #actions>
        <div v-if="proj.root && info && info.is_git" class="hdr-actions">
          <m3e-split-button
            variant="tonal"
            size="small"
            class="sync-split"
            :disabled="!isExtended || !hasRemote || !!syncBusy"
            :title="!isExtended ? '基础模式：暂不支持远端同步' : !hasRemote ? '没有配置远端' : '同步远端更新'"
          >
            <m3e-button
              slot="leading-button"
              :disabled="!isExtended || !hasRemote || !!syncBusy"
              :title="!isExtended ? '基础模式：暂不支持 Fetch' : !hasRemote ? '没有配置远端' : '获取远端更新'"
              @click="doFetch"
            >
              <span class="material-symbols-rounded" slot="icon" :class="{ spin: !!syncBusy }" aria-hidden="true">{{
                syncBusy ? "progress_activity" : "sync"
              }}</span>
              同步
            </m3e-button>
            <m3e-icon-button
              slot="trailing-button"
              aria-label="更多同步操作"
              title="拉取 Pull / 推送 Push"
              :disabled="!isExtended || !hasRemote || !!syncBusy"
            >
              <span class="material-symbols-rounded" aria-hidden="true">keyboard_arrow_down</span>
              <m3e-menu-trigger for="sync-menu"></m3e-menu-trigger>
            </m3e-icon-button>
          </m3e-split-button>
          <m3e-button
            variant="tonal"
            size="small"
            :disabled="!isExtended"
            :title="!isExtended ? '基础模式：暂不支持新建分支' : '新建本地分支'"
            @click="openNewBranch()"
          >
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">add</span>
            新建分支
          </m3e-button>
        </div>
      </template>
    </PageHeader>

    <m3e-menu id="sync-menu" class="sync-menu" position-x="before" position-y="below">
      <m3e-menu-item @click="doPull">
        <span slot="icon" class="material-symbols-rounded" :class="{ spin: syncBusy === 'pull' }" aria-hidden="true">{{
          syncBusy === "pull" ? "progress_activity" : "arrow_downward"
        }}</span>
        拉取 Pull<template v-if="syncBehind"> · 落后 {{ syncBehind }}</template>
      </m3e-menu-item>
      <m3e-menu-item @click="doPush">
        <span slot="icon" class="material-symbols-rounded" :class="{ spin: syncBusy === 'push' }" aria-hidden="true">{{
          syncBusy === "push" ? "progress_activity" : "arrow_upward"
        }}</span>
        推送 Push<template v-if="syncAhead"> · 领先 {{ syncAhead }}</template>
      </m3e-menu-item>
    </m3e-menu>

    <PageFab v-if="proj.root">
      <m3e-fab
        variant="secondary-container"
        size="small"
        :disabled="refreshing"
        :aria-label="refreshing ? '刷新中' : '刷新分支'"
        :title="refreshing ? '刷新中' : '刷新分支'"
        @click="refresh({ manual: true })"
      >
        <span class="material-symbols-rounded" :class="{ spin: refreshing }" aria-hidden="true">{{
          refreshing ? "progress_activity" : "refresh"
        }}</span>
      </m3e-fab>
    </PageFab>

    <EmptyState v-if="!proj.root" icon="folder_open" title="暂无项目" brand fill>
      <m3e-button variant="filled" @click="go('map')">
        打开地图
      </m3e-button>
    </EmptyState>

    <template v-else-if="info">
      <EmptyState
        v-if="!info.is_git"
        icon="call_split"
        :title="`${info.name} 还不是 Git 仓库`"
        sub="在项目目录执行 git init 并首次提交"
        fill
      />

      <template v-else>
        <div class="split br-split">
          <BranchSidebar :ctx="ctx" />

          <!-- 右侧：详情 -->
          <BranchDetailPanel :ctx="ctx" />
        </div>
      </template>
    </template>

    <EmptyState v-else-if="loadError" icon="error" :title="loadError" fill />

    <PageSkeleton v-else class="br-skeleton" variant="branches" />

    <!-- 侧栏每项的更多操作菜单 -->

    <!-- 侧栏每项的更多操作菜单 -->
    <BranchSideMenus :ctx="ctx" />

    <!-- 弹窗分组 -->
    <BranchDialogs :ctx="ctx" />
    </div>
  </m3e-content-pane>
</template>

<style scoped src="./BranchesView.css"></style>
