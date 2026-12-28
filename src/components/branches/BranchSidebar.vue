<script setup>
import StatusChip from "../StatusChip.vue";
import EmptyState from "../EmptyState.vue";

const props = defineProps({ ctx: { type: Object, required: true } });
const { proj, go, openTask, openActivity, work, info, tasks, pre, merging, deleting, agents, mergeDlg, gateWarn, resolveStates, resolveBusy, resolvePending, resolvePoll, completing, confirmDel, loading, refreshing, loadError, pageActive, activatedOnce, selectedKey, filter, search, collapsed, gitOverview, gitLoading, gitReqSeq, commitFallbackNote, modeNoteText, isExtended, refs, repoState, localBranches, remoteBranches, tagRefs, currentBranchName, mainBranchName, hasRemote, currentRef, syncAhead, syncBehind, STATUS, canMarkComplete, isCompleting, setCompleting, statusOf, LEGACY_TASK_TITLES, taskTitle, FILTERS, normFilter, pickFilter, taskBranches, historyTasks, taskFor, refsOf, referencedByOf, refGoal, branchPill, branchItem, remoteItem, tagItem, sections, searchTextOf, visibleSections, menuItems, sideMenuItems, SECTION_BATCH, secLimits, sectionLimit, sectionItems, sectionRemaining, loadMoreSection, resetSectionLimits, filterCount, menuId, setCollapsed, sel, selBranchName, selBadge, selTitleIcon, selSubline, selectItem, ensureSelection, gatePre, gateAcceptance, gateCfg, gateRunning, gateDlg, gateForm, gateSaving, gateRunAfter, loadGateCfg, gateConfigured, gateTest, selGates, selGateRuns, selGateRunning, openGateDlg, setGateMode, gateHelperAgent, generateGateCfg, setTaskLocal, taskActions, mergeFlow, mfGateWarn, mfGateWarnTitle, mfMergeDlg, dispatchFor, confirmDispatchFromDialog, reproposeFromDialog, taskHub, historyMenuItems, openHistoryMenu, onItemContextMenu, onItemKeydown, onMoreKeydown, runGates, saveGateCfg, findLocalBranch, blockReason, mergeBlockReason, dirtyBlockOf, otherDirtyOfPlan, loadAgents, agentReady, canAgentResolve, selResolve, selConflictFiles, resolvedCount, refreshResolveState, stopResolvePoll, syncResolvePoll, resolveWithAgent, abortResolve, openTempResolve, closeTempResolve, precheckOne, applySnap, syncChecks, loadGitData, syncing, refresh, gateConfiguredNow, mergeBranch, confirmMergeDirty, confirmGateWarn, markCompleteBranch, markCompleteTask, askDelete, removeBranch, activeTab, graphScope, graphState, selectedCommit, commitDetail, graphSeq, detailSeq, selTabs, tabHas, graphScopeOptions, graphRev, graphFallbackBranches, graphKey, graphError, fallbackFilesForCommit, detailBase, fallbackDetail, loadDetail, loadGraph, selectCommit, pickCommitFile, onGraphScopeChange, setTab, onTabsChange, commitMessage, stashNote, wsBusy, selectedChange, wsSeq, wsReq, changesBranch, changesRefInfo, branchFilesFallback, setPathsBusy, setStashBusy, closeWorkspaceDiff, onChangesFileClick, stagePaths, unstagePaths, stageAll, unstageAll, discardTarget, discardBusy, askDiscard, confirmDiscard, doCommit, pushStash, popStash, stashDropDlg, askDropStash, confirmDropStash, switchBusy, remoteBusy, renameBusy, tagDelBusy, syncBusy, historyBusy, branchDlg, renameDlg, tagDlg, tagDelDlg, confirmGit, resetDlg, startOptions, openNewBranch, validBranchName, submitNewBranch, switchToBranch, checkoutRemote, openRenameDlg, submitRename, openTagDlg, submitTag, askDeleteTag, confirmDeleteTag, tagTargetLabel, doFetch, doPull, doPush, handleGraphAction, runConfirmGit, submitReset, copyText, pathSegs, lastGitSig, memory, saveMemory, ago, fullTime, shortHash, setSearch, setCommitMessage, setStashNote, setConfirmDel, setGateDlg, setBranchDlg, setRenameDlg, setTagDlg, setTagDelDlg, setDiscardTarget, setStashDropDlg, setConfirmGit, setResetDlg, setGateWarn, setMergeDlg, setDispatchFor, setGateFormField, setBranchDlgField, setRenameDlgField, setTagDlgField, setResetDlgField } = props.ctx;
</script>
<template>
          <aside class="br-side">
            <div class="side-head">
              <div class="side-repo">
                <span class="material-symbols-rounded" aria-hidden="true">account_tree</span>
                <div class="side-repo-text">
                  <b class="side-repo-name">{{ info.name }}</b>
                  <span class="tiny mono side-repo-branch">{{ currentBranchName || "detached HEAD" }}</span>
                </div>
                <span v-if="repoState.dirty_total" class="dirty-pill" :title="`${repoState.dirty_total} 个未提交改动`">
                  {{ repoState.dirty_total }} 改动
                </span>
                <span class="mode-pill" :class="{ ext: isExtended }" :title="isExtended ? '完整 Git 功能' : '部分 Git 功能不可用'">
                  {{ isExtended ? "完整" : "基础" }}
                </span>
              </div>
              <m3e-search-bar
                class="br-search"
                clearable
                clear-label="清空搜索"
                @input="setSearch($event.target.value)"
                @clear="setSearch('')"
              >
                <span slot="leading" class="material-symbols-rounded br-search-ic" aria-hidden="true">search</span>
                <input
                  slot="input"
                  aria-label="搜索分支、标签或任务"
                  placeholder="搜索分支、标签或任务"
                  autocomplete="off"
                  autocorrect="off"
                  autocapitalize="off"
                  spellcheck="false"
                  :value="search"
                  @input="setSearch($event.target.value)"
                />
              </m3e-search-bar>
              <div class="side-filter-row" role="toolbar" aria-label="筛选与排序">
                <m3e-button
                  v-for="f in FILTERS"
                  :key="f.id"
                  :variant="filter === f.id ? 'tonal' : 'text'"
                  size="extra-small"
                  toggle
                  :data-filter="f.id"
                  :selected="filter === f.id"
                  :aria-label="`${f.label} · ${filterCount(f.id)}`"
                  :title="`${f.label} · ${filterCount(f.id)}`"
                  @click="pickFilter(f.id)"
                >
                  {{ f.label }}
                  <span class="fcnt">{{ filterCount(f.id) }}</span>
                </m3e-button>
              </div>
            </div>

            <div class="side-groups scroll-y">
              <m3e-accordion v-if="visibleSections.length" multi class="side-accordion">
                <m3e-expansion-panel
                  v-for="sec in visibleSections"
                  :key="sec.id"
                  class="side-panel"
                  :open="!collapsed[sec.id]"
                  @opened="setCollapsed(sec.id, false)"
                  @closed="setCollapsed(sec.id, true)"
                >
                  <span slot="header" class="group-head">
                    <span class="group-label">{{ sec.label }}</span>
                    <span class="group-count">{{ sec.items.length }}</span>
                  </span>
                  <m3e-selection-list
                    :id="`br-sec-${sec.id}`"
                    variant="segmented"
                    hide-selection-indicator
                    class="branch-list"
                    :aria-label="`${sec.label}列表`"
                    @change="selectItem($event.target.value)"
                  >
                    <m3e-list-option
                      v-for="it in sectionItems(sec)"
                      :key="it.key"
                      :value="it.key"
                      :selected="selectedKey === it.key"
                      class="br-item nav-item"
                      @contextmenu="onItemContextMenu($event, it)"
                      @keydown="onItemKeydown($event, it)"
                    >
                    <span class="br-item-icon material-symbols-rounded" slot="leading" aria-hidden="true">{{ it.icon }}</span>
                      <span class="br-item-top">
                        <span class="ttl mono">{{ it.label }}</span>
                        <span class="trail">
                          <StatusChip
                            v-if="it.showPill"
                            plain
                            :tone="it.pill.cls"
                            :icon="it.pill.icon"
                            :title="it.pill.text"
                            :aria-label="it.pill.text"
                          >{{ it.pill.text }}</StatusChip>
                          <m3e-icon-button
                            v-if="it.kind === 'history'"
                            variant="text"
                            size="extra-small"
                            width="narrow"
                            aria-label="更多操作"
                            title="更多操作"
                            @click.stop="openHistoryMenu($event, it.task)"
                            @keydown.stop="onMoreKeydown($event, it.task)"
                          >
                            <span class="material-symbols-rounded" aria-hidden="true">more_vert</span>
                          </m3e-icon-button>
                          <m3e-icon-button
                            v-else
                            variant="text"
                            size="extra-small"
                            width="narrow"
                            aria-label="更多操作"
                            title="更多操作"
                            @click.stop
                            @keydown.stop
                          >
                            <m3e-menu-trigger :for="menuId(it)">
                              <span class="material-symbols-rounded" aria-hidden="true">more_vert</span>
                            </m3e-menu-trigger>
                          </m3e-icon-button>
                        </span>
                      </span>
                      <span slot="supporting-text" class="tmeta br-meta">
                        <span class="br-goal">{{ it.goal }}</span>
                        <span class="br-sub">
                          <span :title="it.time ? fullTime(it.time) : ''">{{ it.time ? ago(it.time) : "—" }}</span>
                          <template v-if="it.kind === 'branch'">
                            <span>·</span>
                            <span>{{ it.ahead ? `领先 ${it.ahead} 提交` : "无新提交" }}</span>
                          </template>
                          <template v-else-if="it.kind === 'remote' && it.ref.ahead">
                            <span>·</span>
                            <span>领先 {{ it.ref.ahead }}</span>
                          </template>
                          <template v-else-if="it.kind === 'tag' && it.ref.hash">
                            <span>·</span>
                            <span>{{ shortHash(it.ref.hash) }}</span>
                          </template>
                        </span>
                      </span>
                    </m3e-list-option>
                  </m3e-selection-list>
                  <div v-if="sectionRemaining(sec) > 0" class="sec-more">
                    <m3e-button variant="outlined" size="small" @click="loadMoreSection(sec)">
                      加载更多（剩余 {{ sectionRemaining(sec) }} 条）
                    </m3e-button>
                  </div>
                </m3e-expansion-panel>
              </m3e-accordion>
              <EmptyState
                v-else
                :icon="search.trim() ? 'search_off' : filter === 'history' ? 'history' : filter === 'tag' ? 'label' : filter === 'remote' ? 'cloud' : 'call_split'"
                :title="search.trim() ? '没有匹配的分支' : filter === 'history' ? '暂无历史记录' : filter === 'tag' ? '暂无标签' : filter === 'remote' ? '没有远端分支' : filter === 'all' ? '暂无分支' : '没有该类分支'"
              />
            </div>
          </aside>
</template>

<style scoped src="./BranchSidebar.css"></style>
