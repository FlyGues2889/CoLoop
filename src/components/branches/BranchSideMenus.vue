<script setup>

const props = defineProps({ ctx: { type: Object, required: true } });
const { proj, go, openTask, openActivity, work, info, tasks, pre, merging, deleting, agents, mergeDlg, gateWarn, resolveStates, resolveBusy, resolvePending, resolvePoll, completing, confirmDel, loading, refreshing, loadError, pageActive, activatedOnce, selectedKey, filter, search, collapsed, gitOverview, gitLoading, gitReqSeq, commitFallbackNote, modeNoteText, isExtended, refs, repoState, localBranches, remoteBranches, tagRefs, currentBranchName, mainBranchName, hasRemote, currentRef, syncAhead, syncBehind, STATUS, canMarkComplete, isCompleting, setCompleting, statusOf, LEGACY_TASK_TITLES, taskTitle, FILTERS, normFilter, pickFilter, taskBranches, historyTasks, taskFor, refsOf, referencedByOf, refGoal, branchPill, branchItem, remoteItem, tagItem, sections, searchTextOf, visibleSections, menuItems, sideMenuItems, SECTION_BATCH, secLimits, sectionLimit, sectionItems, sectionRemaining, loadMoreSection, resetSectionLimits, filterCount, menuId, setCollapsed, sel, selBranchName, selBadge, selTitleIcon, selSubline, selectItem, ensureSelection, gatePre, gateAcceptance, gateCfg, gateRunning, gateDlg, gateForm, gateSaving, gateRunAfter, loadGateCfg, gateConfigured, gateTest, selGates, selGateRuns, selGateRunning, openGateDlg, setGateMode, gateHelperAgent, generateGateCfg, setTaskLocal, taskActions, mergeFlow, mfGateWarn, mfGateWarnTitle, mfMergeDlg, dispatchFor, confirmDispatchFromDialog, reproposeFromDialog, taskHub, historyMenuItems, openHistoryMenu, onItemContextMenu, onItemKeydown, onMoreKeydown, runGates, saveGateCfg, findLocalBranch, blockReason, mergeBlockReason, dirtyBlockOf, otherDirtyOfPlan, loadAgents, agentReady, canAgentResolve, selResolve, selConflictFiles, resolvedCount, refreshResolveState, stopResolvePoll, syncResolvePoll, resolveWithAgent, abortResolve, openTempResolve, closeTempResolve, precheckOne, applySnap, syncChecks, loadGitData, syncing, refresh, gateConfiguredNow, mergeBranch, confirmMergeDirty, confirmGateWarn, markCompleteBranch, markCompleteTask, askDelete, removeBranch, activeTab, graphScope, graphState, selectedCommit, commitDetail, graphSeq, detailSeq, selTabs, tabHas, graphScopeOptions, graphRev, graphFallbackBranches, graphKey, graphError, fallbackFilesForCommit, detailBase, fallbackDetail, loadDetail, loadGraph, selectCommit, pickCommitFile, onGraphScopeChange, setTab, onTabsChange, commitMessage, stashNote, wsBusy, selectedChange, wsSeq, wsReq, changesBranch, changesRefInfo, branchFilesFallback, setPathsBusy, setStashBusy, closeWorkspaceDiff, onChangesFileClick, stagePaths, unstagePaths, stageAll, unstageAll, discardTarget, discardBusy, askDiscard, confirmDiscard, doCommit, pushStash, popStash, stashDropDlg, askDropStash, confirmDropStash, switchBusy, remoteBusy, renameBusy, tagDelBusy, syncBusy, historyBusy, branchDlg, renameDlg, tagDlg, tagDelDlg, confirmGit, resetDlg, startOptions, openNewBranch, validBranchName, submitNewBranch, switchToBranch, checkoutRemote, openRenameDlg, submitRename, openTagDlg, submitTag, askDeleteTag, confirmDeleteTag, tagTargetLabel, doFetch, doPull, doPush, handleGraphAction, runConfirmGit, submitReset, copyText, pathSegs, lastGitSig, memory, saveMemory, ago, fullTime, shortHash, setSearch, setCommitMessage, setStashNote, setConfirmDel, setGateDlg, setBranchDlg, setRenameDlg, setTagDlg, setTagDelDlg, setDiscardTarget, setStashDropDlg, setConfirmGit, setResetDlg, setGateWarn, setMergeDlg, setDispatchFor, setGateFormField, setBranchDlgField, setRenameDlgField, setTagDlgField, setResetDlgField } = props.ctx;
</script>
<template>
    <m3e-menu
      v-for="it in sideMenuItems"
      :id="menuId(it)"
      :key="`m-${it.key}`"
      position-x="after"
      position-y="below"
    >
      <template v-if="it.kind === 'branch'">
        <m3e-menu-item
          @click="selectItem(it.key)"
        >
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">visibility</span>
          查看详情
        </m3e-menu-item>
        <m3e-menu-item
          :disabled="!isExtended || !!switchBusy || it.ref.current || it.ref.name === currentBranchName || !!merging || !!deleting"
          @click="switchToBranch(it.ref.name)"
        >
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">swap_horiz</span>
          切换到此分支
        </m3e-menu-item>
        <m3e-menu-item
          :disabled="!isExtended || renameBusy || !!merging || !!deleting"
          @click="openRenameDlg(it.ref.name)"
        >
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">edit</span>
          重命名…
        </m3e-menu-item>
        <m3e-menu-item
          :disabled="!!mergeBlockReason(it.ref.name) || !!merging || !!deleting"
          @click="mergeBranch(it.ref.name)"
        >
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">merge</span>
          合并到 {{ mainBranchName }}
        </m3e-menu-item>
        <m3e-menu-item
          :disabled="!isExtended"
          @click="openTagDlg(it.ref.name)"
        >
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">new_label</span>
          新建标签…
        </m3e-menu-item>
        <m3e-menu-item @click="copyText(it.ref.name, '分支名')">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">content_copy</span>
          复制分支名
        </m3e-menu-item>
        <m3e-menu-gap></m3e-menu-gap>
        <m3e-menu-item
          :disabled="it.ref.current || it.ref.name === currentBranchName || !!merging || !!deleting"
          @click="askDelete(it.ref.name)"
        >
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">delete</span>
          删除分支…
        </m3e-menu-item>
      </template>

      <template v-else-if="it.kind === 'remote'">
        <m3e-menu-item @click="selectItem(it.key)">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">visibility</span>
          查看详情
        </m3e-menu-item>
        <m3e-menu-item
          :disabled="!isExtended || !!remoteBusy"
          @click="checkoutRemote(it.ref)"
        >
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">download</span>
          检出为本地分支
        </m3e-menu-item>
        <m3e-menu-item @click="copyText(it.ref.fullName || it.ref.name, '远端引用名')">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">content_copy</span>
          复制完整引用名
        </m3e-menu-item>
      </template>

      <template v-else-if="it.kind === 'tag'">
        <m3e-menu-item @click="selectItem(it.key)">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">visibility</span>
          查看详情
        </m3e-menu-item>
        <m3e-menu-item
          :disabled="!isExtended"
          @click="openNewBranch(it.ref.fullName || it.ref.name)"
        >
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">add</span>
          从此标签新建分支…
        </m3e-menu-item>
        <m3e-menu-item @click="copyText(it.ref.name, '标签名')">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">content_copy</span>
          复制标签名
        </m3e-menu-item>
        <m3e-menu-gap></m3e-menu-gap>
        <m3e-menu-item
          :disabled="!isExtended || tagDelBusy"
          @click="askDeleteTag(it.ref.name)"
        >
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">delete</span>
          删除标签…
        </m3e-menu-item>
      </template>
    </m3e-menu>
</template>
