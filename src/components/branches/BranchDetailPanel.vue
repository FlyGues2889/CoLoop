<script setup>
import StatusChip from "../StatusChip.vue";
import DetailNotice from "../DetailNotice.vue";
import MarkdownView from "../MarkdownView.vue";
import BranchCommitGraph from "../BranchCommitGraph.vue";
import BranchChangesPanel from "../BranchChangesPanel.vue";
import EmptyState from "../EmptyState.vue";

const props = defineProps({ ctx: { type: Object, required: true } });
const { proj, go, openTask, openActivity, work, info, tasks, pre, merging, deleting, agents, mergeDlg, gateWarn, resolveStates, resolveBusy, resolvePending, resolvePoll, completing, confirmDel, loading, refreshing, loadError, pageActive, activatedOnce, selectedKey, filter, search, collapsed, gitOverview, gitLoading, gitReqSeq, commitFallbackNote, modeNoteText, isExtended, refs, repoState, localBranches, remoteBranches, tagRefs, currentBranchName, mainBranchName, hasRemote, currentRef, syncAhead, syncBehind, STATUS, canMarkComplete, isCompleting, setCompleting, statusOf, LEGACY_TASK_TITLES, taskTitle, FILTERS, normFilter, pickFilter, taskBranches, historyTasks, taskFor, refsOf, referencedByOf, refGoal, branchPill, branchItem, remoteItem, tagItem, sections, searchTextOf, visibleSections, menuItems, sideMenuItems, SECTION_BATCH, secLimits, sectionLimit, sectionItems, sectionRemaining, loadMoreSection, resetSectionLimits, filterCount, menuId, setCollapsed, sel, selBranchName, selBadge, selTitleIcon, selSubline, selectItem, ensureSelection, gatePre, gateAcceptance, gateCfg, gateRunning, gateDlg, gateForm, gateSaving, gateRunAfter, loadGateCfg, gateConfigured, gateTest, selGates, selGateRuns, selGateRunning, openGateDlg, setGateMode, gateHelperAgent, generateGateCfg, setTaskLocal, taskActions, mergeFlow, mfGateWarn, mfGateWarnTitle, mfMergeDlg, dispatchFor, confirmDispatchFromDialog, reproposeFromDialog, taskHub, historyMenuItems, openHistoryMenu, onItemContextMenu, onItemKeydown, onMoreKeydown, runGates, saveGateCfg, findLocalBranch, blockReason, mergeBlockReason, dirtyBlockOf, otherDirtyOfPlan, loadAgents, agentReady, canAgentResolve, selResolve, selConflictFiles, resolvedCount, refreshResolveState, stopResolvePoll, syncResolvePoll, resolveWithAgent, abortResolve, openTempResolve, closeTempResolve, precheckOne, applySnap, syncChecks, loadGitData, syncing, refresh, gateConfiguredNow, mergeBranch, confirmMergeDirty, confirmGateWarn, markCompleteBranch, markCompleteTask, askDelete, removeBranch, activeTab, graphScope, graphState, selectedCommit, commitDetail, graphSeq, detailSeq, selTabs, tabHas, graphScopeOptions, graphRev, graphFallbackBranches, graphKey, graphError, fallbackFilesForCommit, detailBase, fallbackDetail, loadDetail, loadGraph, selectCommit, pickCommitFile, onGraphScopeChange, setTab, onTabsChange, commitMessage, stashNote, wsBusy, selectedChange, wsSeq, wsReq, changesBranch, changesRefInfo, branchFilesFallback, setPathsBusy, setStashBusy, closeWorkspaceDiff, onChangesFileClick, stagePaths, unstagePaths, stageAll, unstageAll, discardTarget, discardBusy, askDiscard, confirmDiscard, doCommit, pushStash, popStash, stashDropDlg, askDropStash, confirmDropStash, switchBusy, remoteBusy, renameBusy, tagDelBusy, syncBusy, historyBusy, branchDlg, renameDlg, tagDlg, tagDelDlg, confirmGit, resetDlg, startOptions, openNewBranch, validBranchName, submitNewBranch, switchToBranch, checkoutRemote, openRenameDlg, submitRename, openTagDlg, submitTag, askDeleteTag, confirmDeleteTag, tagTargetLabel, doFetch, doPull, doPush, handleGraphAction, runConfirmGit, submitReset, copyText, pathSegs, lastGitSig, memory, saveMemory, ago, fullTime, shortHash, setSearch, setCommitMessage, setStashNote, setConfirmDel, setGateDlg, setBranchDlg, setRenameDlg, setTagDlg, setTagDelDlg, setDiscardTarget, setStashDropDlg, setConfirmGit, setResetDlg, setGateWarn, setMergeDlg, setDispatchFor, setGateFormField, setBranchDlgField, setRenameDlgField, setTagDlgField, setResetDlgField } = props.ctx;
</script>
<template>
          <div class="detail-col">
            <m3e-card v-if="sel" :key="sel.key" class="detail">
              <div class="detail-fixed">
                <div class="detail-head">
                  <span class="detail-kind material-symbols-rounded" aria-hidden="true">{{ selTitleIcon }}</span>
                  <div class="grow detail-title-box">
                    <h3 :class="{ mono: sel.kind !== 'history' }">{{ sel.kind === "history" ? taskTitle(sel.task) : sel.ref.name }}</h3>
                    <span v-if="selSubline" class="tiny detail-sub" :title="selSubline">{{ selSubline }}</span>
                  </div>
                  <StatusChip
                    plain
                    :tone="selBadge.cls"
                    :icon="selBadge.icon"
                    :title="selBadge.label"
                    :aria-label="selBadge.label"
                  >{{ selBadge.label }}</StatusChip>
                </div>

                <DetailNotice
                  v-if="sel.task && (sel.task.last_error || ['failed', 'terminated'].includes(sel.task.status))"
                  :tone="sel.task.last_error || sel.task.status === 'failed' ? 'bad' : 'warn'"
                  :icon="sel.task.last_error || sel.task.status === 'failed' ? 'error' : 'warning'"
                  :title="sel.task.last_error ? (sel.task.status === 'failed' ? '任务执行失败' : '最近一次错误') : '任务执行已中断'"
                  :detail="sel.task.last_error || ''"
                />

                <div class="row ops">
                  <template v-if="sel.kind === 'branch'">
                    <m3e-button
                      v-if="!(sel.ref.current || sel.ref.name === currentBranchName)"
                      variant="tonal"
                      :disabled="!isExtended || !!switchBusy || !!merging || !!deleting || !!selResolve?.in_progress"
                      :title="!isExtended ? '基础模式：暂不支持切换分支' : '切换到该分支'"
                      @click="switchToBranch(sel.ref.name)"
                    >
                      <span
                        class="material-symbols-rounded"
                        slot="icon"
                        :class="{ spin: switchBusy === sel.ref.name }"
                        aria-hidden="true"
                      >{{ switchBusy === sel.ref.name ? "progress_activity" : "swap_horiz" }}</span>
                      {{ switchBusy === sel.ref.name ? "切换中" : "切换" }}
                    </m3e-button>
                    <m3e-button
                      variant="filled"
                      :disabled="!!mergeBlockReason(sel.ref.name) || !!merging || !!deleting || !!selResolve?.in_progress"
                      @click="mergeBranch(sel.ref.name)"
                    >
                      <span
                        class="material-symbols-rounded"
                        slot="icon"
                        :class="{ spin: merging === sel.ref.name }"
                        aria-hidden="true"
                      >{{ merging === sel.ref.name ? "progress_activity" : "merge" }}</span>
                      {{ merging === sel.ref.name ? "合并中" : `合并到 ${mainBranchName}` }}
                    </m3e-button>
                    <m3e-icon-button
                      variant="outlined"
                      aria-label="重命名分支"
                      title="重命名分支"
                      :disabled="!isExtended || renameBusy || !!merging || !!deleting"
                      @click="openRenameDlg(sel.ref.name)"
                    >
                      <span class="material-symbols-rounded" aria-hidden="true">edit</span>
                    </m3e-icon-button>
                    <m3e-icon-button
                      v-if="sel.task && canMarkComplete(sel.task.status)"
                      variant="tonal"
                      aria-label="标记完成"
                      title="标记完成"
                      :disabled="!!merging || !!deleting || isCompleting(sel.ref.name)"
                      @click="markCompleteBranch(sel.ref.name)"
                    >
                      <span
                        class="material-symbols-rounded"
                        :class="{ spin: isCompleting(sel.ref.name) }"
                        aria-hidden="true"
                      >{{ isCompleting(sel.ref.name) ? "progress_activity" : "task_alt" }}</span>
                    </m3e-icon-button>
                    <m3e-icon-button
                      variant="outlined"
                      aria-label="删除分支"
                      title="删除分支"
                      :disabled="sel.ref.current || sel.ref.name === currentBranchName || !!merging || !!deleting"
                      @click="askDelete(sel.ref.name)"
                    >
                      <span
                        class="material-symbols-rounded"
                        :class="{ spin: deleting === sel.ref.name }"
                        aria-hidden="true"
                      >{{ deleting === sel.ref.name ? "progress_activity" : "delete" }}</span>
                    </m3e-icon-button>
                    <span class="grow"></span>
                    <m3e-button
                      v-if="sel.task"
                      variant="text"
                      size="extra-small"
                      @click="openTask(sel.task.id)"
                    >
                      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">checklist</span>
                      打开任务
                    </m3e-button>
                    <m3e-button
                      variant="text"
                      size="extra-small"
                      :disabled="!isExtended"
                      :title="!isExtended ? '基础模式：暂不支持新建标签' : '在当前分支新建标签'"
                      @click="openTagDlg(sel.ref.name)"
                    >
                      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">new_label</span>
                      新建标签
                    </m3e-button>
                  </template>

                  <template v-else-if="sel.kind === 'remote'">
                    <m3e-button
                      variant="filled"
                      :disabled="!isExtended || !!remoteBusy || !!merging || !!deleting"
                      :title="!isExtended ? '基础模式：暂不支持新建分支' : `检出为本地分支并切换`"
                      @click="checkoutRemote(sel.ref)"
                    >
                      <span
                        class="material-symbols-rounded"
                        slot="icon"
                        :class="{ spin: !!remoteBusy }"
                        aria-hidden="true"
                      >{{ remoteBusy ? "progress_activity" : "download" }}</span>
                      {{ remoteBusy ? "检出中" : "检出为本地分支" }}
                    </m3e-button>
                    <m3e-icon-button
                      variant="outlined"
                      aria-label="复制远端分支名"
                      title="复制完整引用名"
                      @click="copyText(sel.ref.fullName || sel.ref.name, '远端引用名')"
                    >
                      <span class="material-symbols-rounded" aria-hidden="true">content_copy</span>
                    </m3e-icon-button>
                  </template>

                  <template v-else-if="sel.kind === 'tag'">
                    <m3e-button
                      variant="filled"
                      :disabled="!isExtended"
                      :title="!isExtended ? '基础模式：暂不支持新建分支' : '从此标签创建并切换新分支'"
                      @click="openNewBranch(sel.ref.fullName || sel.ref.name)"
                    >
                      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">add</span>
                      从此标签新建分支
                    </m3e-button>
                    <m3e-icon-button
                      variant="outlined"
                      aria-label="删除标签"
                      title="删除标签"
                      :disabled="!isExtended || tagDelBusy"
                      @click="askDeleteTag(sel.ref.name)"
                    >
                      <span class="material-symbols-rounded" aria-hidden="true">delete</span>
                    </m3e-icon-button>
                    <m3e-icon-button
                      variant="outlined"
                      aria-label="复制标签名"
                      title="复制标签名"
                      @click="copyText(sel.ref.name, '标签名')"
                    >
                      <span class="material-symbols-rounded" aria-hidden="true">content_copy</span>
                    </m3e-icon-button>
                  </template>

                  <template v-else-if="sel.kind === 'history'">
                    <m3e-button variant="filled" @click="openTask(sel.task.id)">
                      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">checklist</span>
                      打开任务
                    </m3e-button>
                    <m3e-icon-button
                      v-if="canMarkComplete(sel.task.status)"
                      variant="tonal"
                      aria-label="标记完成"
                      title="标记完成"
                      :disabled="isCompleting(sel.task.id)"
                      @click="markCompleteTask(sel.task)"
                    >
                      <span
                        class="material-symbols-rounded"
                        :class="{ spin: isCompleting(sel.task.id) }"
                        aria-hidden="true"
                      >{{ isCompleting(sel.task.id) ? "progress_activity" : "task_alt" }}</span>
                    </m3e-icon-button>
                  </template>
                </div>

                <template v-if="sel.kind === 'branch'">
                  <p v-if="mergeBlockReason(sel.ref.name)" class="tiny op-hint">
                    {{ mergeBlockReason(sel.ref.name) }}
                  </p>
                  <p v-else-if="!sel.ref.ahead" class="tiny op-hint">
                    没有领先 {{ mainBranchName }} 的新提交，合并将直接清理该分支
                  </p>
                  <p v-if="!isExtended" class="tiny op-hint">
                    基础模式：写操作已禁用
                  </p>
                </template>
                <p v-else-if="sel.kind === 'remote' && !isExtended" class="tiny op-hint">
                  基础模式：远端引用只读
                </p>
                <p v-else-if="sel.kind === 'tag' && !isExtended" class="tiny op-hint">
                  基础模式：标签只读
                </p>
              </div>

              <m3e-tabs
                class="detail-tabs"
                variant="primary"
                aria-label="分支详情分区"
                @change="onTabsChange"
              >
                <m3e-tab
                  v-for="t in selTabs"
                  :key="t.id"
                  :for="`br-tab-${t.id}`"
                  :selected="activeTab === t.id"
                  @click="setTab(t.id)"
                >
                  {{ t.label }}
                </m3e-tab>

                <!-- 概览 -->
                <m3e-tab-panel v-if="tabHas('overview')" id="br-tab-overview" class="detail-panel scroll-y">
                  <m3e-callout v-if="gitOverview.error" variant="error">
                    <span slot="label">读取 Git 扩展状态失败</span>
                    {{ gitOverview.error }}
                  </m3e-callout>
                  <m3e-callout v-if="!isExtended" variant="secondary">
                    <span slot="label">基础模式</span>
                    {{ modeNoteText }}
                  </m3e-callout>
                  <m3e-callout v-if="sel.kind === 'branch' && (repoState.merging || repoState.rebasing || repoState.cherry_picking)" variant="tertiary">
                    <span slot="label">仓库正在处理中</span>
                    {{ repoState.merging ? "合并" : repoState.rebasing ? "变基" : "Cherry-pick" }}尚未完成，请先处理或中止当前操作。
                  </m3e-callout>

                  <!-- 本地分支概览 -->
                  <template v-if="sel.kind === 'branch'">
                    <m3e-list variant="segmented">
                      <m3e-list-item>
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">info</span>
                        当前状态
                        <span slot="supporting-text">{{ sel.ref.current || sel.ref.name === currentBranchName ? "当前所在分支" : "本地分支" }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.ref.ahead">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">trending_up</span>
                        领先 {{ sel.ref.aheadBase || mainBranchName }}
                        <span slot="supporting-text">{{ sel.ref.ahead }} 提交</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.ref.behind">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">trending_down</span>
                        落后上游
                        <span slot="supporting-text">{{ sel.ref.behind }} 提交</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.ref.upstream">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">cloud</span>
                        上游
                        <span slot="supporting-text" class="mono">{{ sel.ref.upstream }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.ref.changed">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">difference</span>
                        改动文件
                        <span slot="supporting-text">{{ sel.ref.changed }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.ref.hash">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">commit</span>
                        HEAD
                        <span slot="supporting-text" class="mono">{{ shortHash(sel.ref.hash) }}</span>
                      </m3e-list-item>
                      <m3e-list-item>
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">notes</span>
                        最近提交
                        <span slot="supporting-text">{{ sel.ref.subject || "无提交" }}</span>
                      </m3e-list-item>
                      <m3e-list-item :title="sel.ref.time ? fullTime(sel.ref.time) : ''">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">schedule</span>
                        时间
                        <span slot="supporting-text">{{ sel.ref.time ? ago(sel.ref.time) : "—" }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.ref.worktree">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">folder_open</span>
                        Worktree
                        <div slot="supporting-text" class="tab-block">
                          <span class="mono path-wrap"><span v-for="(seg, i) in pathSegs(sel.ref.worktree)" :key="i" class="pseg">{{ seg }}</span></span>
                        </div>
                      </m3e-list-item>
                    </m3e-list>

                    <m3e-list v-if="sel.task" variant="segmented">
                      <m3e-list-item>
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">assignment</span>
                        关联任务
                        <div slot="supporting-text" class="tab-block">
                          <div class="task-line">
                            <StatusChip
                              plain
                              :tone="statusOf(sel.task.status).cls"
                              :icon="statusOf(sel.task.status).icon"
                              :title="statusOf(sel.task.status).label"
                              :aria-label="statusOf(sel.task.status).label"
                            />
                            <b>{{ taskTitle(sel.task) }}</b>
                          </div>
                        </div>
                      </m3e-list-item>
                      <m3e-list-item v-for="g in selGates" :key="g.key">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">fact_check</span>
                        {{ g.label }}
                        <div slot="supporting-text" class="tab-block">
                          <div class="gate-val">
                            <StatusChip
                              plain
                              :tone="g.cls"
                              :icon="g.icon"
                              :title="g.text"
                              :aria-label="g.text"
                            />
                            <span class="gtext">{{ g.text }}</span>
                          </div>
                        </div>
                      </m3e-list-item>
                      <m3e-list-item>
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">science</span>
                        测试门禁
                        <div slot="supporting-text" class="tab-block">
                          <div class="gate-tools">
                            <m3e-button
                              variant="tonal"
                              size="small"
                              :disabled="selGateRunning || sel.task.status === 'running' || !!merging || !!deleting"
                              :title="sel.task.status === 'running' ? '任务执行中，等它结束再运行测试' : '在任务工作区执行已配置的检查 / 测试命令'"
                              @click="runGates(sel.task)"
                            >
                              <span
                                class="material-symbols-rounded"
                                slot="icon"
                                :class="{ spin: selGateRunning }"
                                aria-hidden="true"
                              >{{ selGateRunning ? "progress_activity" : "play_arrow" }}</span>
                              {{ selGateRunning ? "运行中…" : gateConfigured ? "运行测试" : "配置并运行" }}
                            </m3e-button>
                            <m3e-button variant="outlined" size="small" :disabled="selGateRunning" @click="openGateDlg('')">
                              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">tune</span>
                              配置命令
                            </m3e-button>
                            <span
                              v-if="sel.task.gate_result"
                              class="tiny gate-time"
                              :title="fullTime(sel.task.gate_result.ran_at)"
                            >
                              {{ ago(sel.task.gate_result.ran_at) }}运行
                              <template v-if="sel.task.gate_result.head"> · HEAD {{ sel.task.gate_result.head.slice(0, 8) }}</template>
                            </span>
                          </div>
                        </div>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.task.gate_result && !sel.task.gate_result.passed">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">error</span>
                        失败输出
                        <div slot="supporting-text" class="tab-block">
                          <MarkdownView class="tiny op-hint" :source="sel.task.gate_result.note" />
                        </div>
                      </m3e-list-item>
                      <m3e-list-item v-if="selGateRuns.length">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">history</span>
                        运行记录
                        <span slot="trailing" class="tiny">{{ selGateRuns.length }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-for="run in selGateRuns" :key="run.key">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">terminal</span>
                        <div class="gate-run">
                          <div class="gate-run-head">
                            <span class="gk">{{ run.label }}</span>
                            <StatusChip
                              plain
                              :tone="run.passed ? 'ok' : 'bad'"
                              :icon="run.passed ? 'check_circle' : 'error'"
                            >{{ run.passed ? "通过" : run.timed_out ? "超时" : "失败" }}</StatusChip>
                            <span class="mono gate-cmd grow" :title="run.command">{{ run.command }}</span>
                            <span class="tiny">{{ run.exit_code ?? "—" }} · {{ run.duration_ms }}ms</span>
                          </div>
                          <pre v-if="run.output" class="gate-out scroll-y">{{ run.output }}</pre>
                        </div>
                      </m3e-list-item>
                    </m3e-list>

                    <!-- 关联任务的引用关系 -->
                    <m3e-list
                      v-if="sel.task && (refsOf(sel.task).length || referencedByOf(sel.task).length)"
                      variant="segmented"
                    >
                      <m3e-list-item v-if="refsOf(sel.task).length">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">link</span>
                        引用任务（本任务完成后一并完成）
                        <span slot="trailing" class="tiny">{{ refsOf(sel.task).length }}</span>
                      </m3e-list-item>
                      <m3e-list-item
                        v-for="r in refsOf(sel.task)"
                        :key="`ref-${r.id}`"
                        class="ref-item nav-item"
                        @click="openTask(r.id)"
                      >
                        <StatusChip
                          slot="leading"
                          plain
                          class="status-pill"
                          :tone="statusOf(r.status).cls"
                          :icon="statusOf(r.status).icon"
                          :title="statusOf(r.status).label"
                          :aria-label="statusOf(r.status).label"
                        />
                        <span class="ref-title" :title="taskTitle(r)">{{ taskTitle(r) }}</span>
                        <span slot="supporting-text" class="ref-meta">
                          <span class="mono" :title="`#${r.id}`">#{{ r.id }}</span>
                          <span v-if="refGoal(r)" class="ref-goal" :title="refGoal(r)">{{ refGoal(r) }}</span>
                        </span>
                      </m3e-list-item>
                      <m3e-list-item v-if="referencedByOf(sel.task).length">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">hub</span>
                        被其他任务引用
                        <span slot="trailing" class="tiny">{{ referencedByOf(sel.task).length }}</span>
                      </m3e-list-item>
                      <m3e-list-item
                        v-for="r in referencedByOf(sel.task)"
                        :key="`refby-${r.id}`"
                        class="ref-item nav-item"
                        @click="openTask(r.id)"
                      >
                        <StatusChip
                          slot="leading"
                          plain
                          class="status-pill"
                          :tone="statusOf(r.status).cls"
                          :icon="statusOf(r.status).icon"
                          :title="statusOf(r.status).label"
                          :aria-label="statusOf(r.status).label"
                        />
                        <span class="ref-title" :title="taskTitle(r)">{{ taskTitle(r) }}</span>
                        <span slot="supporting-text" class="ref-meta">
                          <span class="mono" :title="`#${r.id}`">#{{ r.id }}</span>
                          <span v-if="refGoal(r)" class="ref-goal" :title="refGoal(r)">{{ refGoal(r) }}</span>
                        </span>
                      </m3e-list-item>
                    </m3e-list>

                    <m3e-list v-if="selResolve?.in_progress || selResolve?.path || selConflictFiles.length" variant="segmented">
                      <m3e-list-item>
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">call_merge</span>
                        合并冲突
                        <StatusChip
                          v-if="selResolve?.in_progress"
                          slot="trailing"
                          plain
                          tone="warn"
                          icon="hourglass_top"
                          title="解决冲突中"
                          aria-label="解决冲突中"
                        />
                        <div slot="supporting-text" class="tab-block">
                          <div class="resolve-box">
                          <template v-if="selResolve?.in_progress">
                            <p class="tiny resolve-line">
                              解决冲突中（已解决 {{ resolvedCount(selResolve) }} / {{ (selResolve.conflicts || []).length }}）<span v-if="selResolve.pending"> · 正在准备</span>
                            </p>
                            <ul class="conflict-list">
                              <li v-for="f in (selResolve.conflicts || [])" :key="f">
                                <span
                                  class="material-symbols-rounded"
                                  :class="(selResolve.unresolved || []).includes(f) ? 'cf-open' : 'cf-done'"
                                  aria-hidden="true"
                                >{{ (selResolve.unresolved || []).includes(f) ? "error" : "check_circle" }}</span>
                                <span class="mono">{{ f }}</span>
                              </li>
                            </ul>
                            <div v-if="sel.task" class="resolve-ops">
                              <m3e-button variant="outlined" size="small" :disabled="resolveBusy" @click="abortResolve(sel.task)">
                                <span class="material-symbols-rounded" slot="icon" :class="{ spin: resolveBusy }" aria-hidden="true">{{
                                  resolveBusy ? "progress_activity" : "undo" }}</span>
                                {{ resolveBusy ? "放弃中…" : "放弃解决" }}
                              </m3e-button>
                              <span class="tiny">放弃后任务分支回到合并前状态</span>
                            </div>
                          </template>

                          <template v-else>
                            <ul v-if="selConflictFiles.length" class="conflict-list">
                              <li v-for="f in selConflictFiles" :key="f">
                                <span class="material-symbols-rounded cf-open" aria-hidden="true">error</span>
                                <span class="mono">{{ f }}</span>
                              </li>
                            </ul>

                            <template v-if="sel.task">
                              <div v-if="canAgentResolve(sel.task)" class="resolve-ops">
                                <m3e-button
                                  variant="filled"
                                  size="small"
                                  :disabled="resolveBusy || !!merging || !!deleting || !agentReady(sel.task)"
                                  :title="!agentReady(sel.task) ? 'Agent 自检不可用，请先完成自检' : ctx.canResumeAgent(sel.task) ? '在任务 worktree 里合并主分支，由原会话 Agent 解决冲突并提交' : '在任务 worktree 里合并主分支，开启新会话让 Agent 解决冲突并提交'"
                                  @click="resolveWithAgent(sel)"
                                >
                                  <span class="material-symbols-rounded" slot="icon" :class="{ spin: resolveBusy }" aria-hidden="true">{{
                                    resolveBusy ? "progress_activity" : "auto_fix_normal" }}</span>
                                  {{ resolveBusy ? "准备中…" : "让 Agent 解决冲突" }}
                                </m3e-button>
                                <span class="tiny">{{ agentReady(sel.task) ? (ctx.canResumeAgent(sel.task) ? "沿用原会话解决并提交，完成后需重新运行测试" : "开启新会话解决并提交，完成后需重新运行测试") : "请先到 Agent 页完成自检" }}</span>
                              </div>
                              <p v-else class="tiny resolve-line">
                                当前任务状态（{{ statusOf(sel.task.status).label }}）暂时不能让 Agent 解决冲突。
                              </p>
                            </template>

                            <div v-else-if="selConflictFiles.length" class="resolve-ops">
                              <m3e-button
                                variant="filled"
                                size="small"
                                :disabled="resolveBusy || !!merging || !!deleting"
                                @click="openTempResolve(sel.ref.name)"
                              >
                                <span class="material-symbols-rounded" slot="icon" :class="{ spin: resolveBusy }" aria-hidden="true">{{
                                  resolveBusy ? "progress_activity" : "folder_open" }}</span>
                                {{ resolveBusy ? "准备中…" : "在临时 worktree 中手动解决" }}
                              </m3e-button>
                                <span class="tiny">不改主工作区，在独立目录中合并主分支并保留冲突</span>
                            </div>

                            <template v-if="selResolve?.path">
                              <p class="tiny resolve-line resolve-path">
                                临时 worktree：<span class="mono path-wrap"><span v-for="(seg, i) in pathSegs(selResolve.path)" :key="i" class="pseg">{{ seg }}</span></span>
                              </p>
                              <p class="tiny resolve-line">
                                未解决：{{ (selResolve.unresolved || []).join("、") || "无（解决并提交后可合并）" }}
                              </p>
                              <div class="resolve-ops">
                                <m3e-button variant="outlined" size="small" :disabled="resolveBusy" @click="closeTempResolve(sel.ref.name)">
                                  关闭临时 worktree
                                </m3e-button>
                              </div>
                            </template>
                          </template>
                          </div>
                        </div>
                      </m3e-list-item>
                    </m3e-list>

                    </template>

                  <!-- 远端分支概览 -->
                  <template v-else-if="sel.kind === 'remote'">
                    <m3e-list variant="segmented">
                      <m3e-list-item>
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">link</span>
                        完整引用
                        <span slot="supporting-text" class="mono">{{ sel.ref.fullName || sel.ref.name }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.ref.hash">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">commit</span>
                        提交
                        <span slot="supporting-text" class="mono">{{ shortHash(sel.ref.hash) }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.ref.ahead != null || sel.ref.behind != null">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">swap_vert</span>
                        领先 / 落后上游
                        <span slot="supporting-text">{{ sel.ref.ahead ?? 0 }} / {{ sel.ref.behind ?? 0 }} 提交</span>
                      </m3e-list-item>
                      <m3e-list-item>
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">notes</span>
                        最近提交
                        <span slot="supporting-text">{{ sel.ref.subject || "—" }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.ref.time" :title="fullTime(sel.ref.time)">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">schedule</span>
                        时间
                        <span slot="supporting-text">{{ ago(sel.ref.time) }}</span>
                      </m3e-list-item>
                    </m3e-list>
                    </template>

                  <!-- 标签概览 -->
                  <template v-else-if="sel.kind === 'tag'">
                    <m3e-list variant="segmented">
                      <m3e-list-item>
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">link</span>
                        完整引用
                        <span slot="supporting-text" class="mono">{{ sel.ref.fullName || sel.ref.name }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.ref.hash">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">commit</span>
                        指向提交
                        <span slot="supporting-text" class="mono">{{ shortHash(sel.ref.hash) }}</span>
                      </m3e-list-item>
                      <m3e-list-item>
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">notes</span>
                        提交说明
                        <span slot="supporting-text">{{ sel.ref.subject || "—" }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.ref.time" :title="fullTime(sel.ref.time)">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">schedule</span>
                        时间
                        <span slot="supporting-text">{{ ago(sel.ref.time) }}</span>
                      </m3e-list-item>
                    </m3e-list>
                    </template>

                  <!-- 历史任务概览 -->
                  <template v-else-if="sel.kind === 'history'">
                    <m3e-list variant="segmented">
                      <m3e-list-item>
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">subject</span>
                        任务说明
                        <div slot="supporting-text" class="tab-block">
                          <MarkdownView class="goal" :source="sel.task.goal || '无任务说明'" />
                        </div>
                      </m3e-list-item>
                      <m3e-list-item>
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">call_split</span>
                        分支
                        <span slot="supporting-text" class="mono">{{ sel.task.branch || "—" }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.task.model">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">smart_toy</span>
                        模型
                        <span slot="supporting-text">{{ sel.task.model }}</span>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.task.worktree">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">folder_open</span>
                        Worktree
                        <div slot="supporting-text" class="tab-block">
                          <span class="mono path-wrap"><span v-for="(seg, i) in pathSegs(sel.task.worktree)" :key="i" class="pseg">{{ seg }}</span></span>
                        </div>
                      </m3e-list-item>
                      <m3e-list-item v-if="sel.task.note">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">sticky_note_2</span>
                        备注
                        <div slot="supporting-text" class="tab-block">
                          <MarkdownView :source="sel.task.note" />
                        </div>
                      </m3e-list-item>
                      <m3e-list-item :title="fullTime(sel.task.updated_at)">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">schedule</span>
                        更新时间
                        <span slot="supporting-text">{{ ago(sel.task.updated_at) }}</span>
                      </m3e-list-item>
                    </m3e-list>

                    <m3e-list
                      v-if="refsOf(sel.task).length || referencedByOf(sel.task).length"
                      variant="segmented"
                    >
                      <m3e-list-item v-if="refsOf(sel.task).length">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">link</span>
                        引用任务（本任务完成后一并完成）
                        <span slot="trailing" class="tiny">{{ refsOf(sel.task).length }}</span>
                      </m3e-list-item>
                      <m3e-list-item
                        v-for="r in refsOf(sel.task)"
                        :key="`href-${r.id}`"
                        class="ref-item nav-item"
                        @click="openTask(r.id)"
                      >
                        <StatusChip
                          slot="leading"
                          plain
                          class="status-pill"
                          :tone="statusOf(r.status).cls"
                          :icon="statusOf(r.status).icon"
                          :title="statusOf(r.status).label"
                          :aria-label="statusOf(r.status).label"
                        />
                        <span class="ref-title" :title="taskTitle(r)">{{ taskTitle(r) }}</span>
                        <span slot="supporting-text" class="ref-meta">
                          <span class="mono" :title="`#${r.id}`">#{{ r.id }}</span>
                          <span v-if="refGoal(r)" class="ref-goal" :title="refGoal(r)">{{ refGoal(r) }}</span>
                        </span>
                      </m3e-list-item>
                      <m3e-list-item v-if="referencedByOf(sel.task).length">
                        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">hub</span>
                        被其他任务引用
                        <span slot="trailing" class="tiny">{{ referencedByOf(sel.task).length }}</span>
                      </m3e-list-item>
                      <m3e-list-item
                        v-for="r in referencedByOf(sel.task)"
                        :key="`hrefby-${r.id}`"
                        class="ref-item nav-item"
                        @click="openTask(r.id)"
                      >
                        <StatusChip
                          slot="leading"
                          plain
                          class="status-pill"
                          :tone="statusOf(r.status).cls"
                          :icon="statusOf(r.status).icon"
                          :title="statusOf(r.status).label"
                          :aria-label="statusOf(r.status).label"
                        />
                        <span class="ref-title" :title="taskTitle(r)">{{ taskTitle(r) }}</span>
                        <span slot="supporting-text" class="ref-meta">
                          <span class="mono" :title="`#${r.id}`">#{{ r.id }}</span>
                          <span v-if="refGoal(r)" class="ref-goal" :title="refGoal(r)">{{ refGoal(r) }}</span>
                        </span>
                      </m3e-list-item>
                    </m3e-list>
                    <p v-if="sel.task.branch && !findLocalBranch(sel.task.branch)" class="tiny overview-tip">
                      关联分支已清理，仅显示保留的提交历史。
                    </p>
                  </template>
                </m3e-tab-panel>

                <!-- 提交图 -->
                <m3e-tab-panel v-if="tabHas('graph')" id="br-tab-graph" class="detail-panel graph-panel">
                  <BranchCommitGraph
                    :commits="graphState.commits"
                    :loading="graphState.loading"
                    :error="graphError"
                    :selected-hash="selectedCommit"
                    :detail="commitDetail"
                    :current-branch="currentBranchName"
                    :main-branch="mainBranchName"
                    :scope="graphScope"
                    :scopes="graphScopeOptions"
                    :can-write="isExtended"
                    :fallback-note="commitFallbackNote"
                    @select="selectCommit"
                    @pick-file="pickCommitFile"
                    @scope-change="onGraphScopeChange"
                    @refresh="loadGraph({ force: true })"
                    @copy="copyText"
                    @action="handleGraphAction"
                  />
                </m3e-tab-panel>

                <!-- 更改 -->
                <m3e-tab-panel v-if="tabHas('changes')" id="br-tab-changes" class="detail-panel scroll-y">
                  <BranchChangesPanel
                    v-if="changesBranch"
                    :branch="changesBranch"
                    :ref-info="changesRefInfo"
                    :state="repoState"
                    :extended="isExtended"
                    :loading="gitLoading"
                    :busy="wsBusy"
                    :commit-message="commitMessage"
                    :stash-note="stashNote"
                    :branch-files="branchFilesFallback"
                    :selected-change="selectedChange"
                    :main-branch="mainBranchName"
                    @commit-message="setCommitMessage($event)"
                    @stash-note="setStashNote($event)"
                    @stage="stagePaths"
                    @unstage="unstagePaths"
                    @discard="askDiscard"
                    @stage-all="stageAll"
                    @unstage-all="unstageAll"
                    @commit="doCommit"
                    @refresh="refresh()"
                    @file-click="onChangesFileClick"
                    @close-diff="closeWorkspaceDiff"
                    @stash-push="pushStash"
                    @stash-pop="popStash"
                    @stash-drop="askDropStash"
                  />
                </m3e-tab-panel>
              </m3e-tabs>
            </m3e-card>

            <EmptyState v-else icon="call_split" title="选择一个分支" />
          </div>
</template>

<style scoped src="./BranchDetailPanel.css"></style>
