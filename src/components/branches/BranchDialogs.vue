<script setup>
import AppDialog from "../AppDialog.vue";
import MergeDirtyDialog from "../MergeDirtyDialog.vue";
import TaskDispatchDialog from "../TaskDispatchDialog.vue";
import TaskMergeDialogs from "../TaskMergeDialogs.vue";

const props = defineProps({ ctx: { type: Object, required: true } });
const { proj, go, openTask, openActivity, work, info, tasks, pre, merging, deleting, agents, mergeDlg, gateWarn, resolveStates, resolveBusy, resolvePending, resolvePoll, completing, confirmDel, loading, refreshing, loadError, pageActive, activatedOnce, selectedKey, filter, search, collapsed, gitOverview, gitLoading, gitReqSeq, commitFallbackNote, modeNoteText, isExtended, refs, repoState, localBranches, remoteBranches, tagRefs, currentBranchName, mainBranchName, hasRemote, currentRef, syncAhead, syncBehind, STATUS, canMarkComplete, isCompleting, setCompleting, statusOf, LEGACY_TASK_TITLES, taskTitle, FILTERS, normFilter, pickFilter, taskBranches, historyTasks, taskFor, refsOf, referencedByOf, refGoal, branchPill, branchItem, remoteItem, tagItem, sections, searchTextOf, visibleSections, menuItems, sideMenuItems, SECTION_BATCH, secLimits, sectionLimit, sectionItems, sectionRemaining, loadMoreSection, resetSectionLimits, filterCount, menuId, setCollapsed, sel, selBranchName, selBadge, selTitleIcon, selSubline, selectItem, ensureSelection, gatePre, gateAcceptance, gateCfg, gateRunning, gateDlg, gateForm, gateSaving, gateRunAfter, loadGateCfg, gateConfigured, gateTest, selGates, selGateRuns, selGateRunning, openGateDlg, setGateMode, gateHelperAgent, generateGateCfg, setTaskLocal, taskActions, mergeFlow, mfGateWarn, mfGateWarnTitle, mfMergeDlg, dispatchFor, confirmDispatchFromDialog, reproposeFromDialog, taskHub, historyMenuItems, openHistoryMenu, onItemContextMenu, onItemKeydown, onMoreKeydown, runGates, saveGateCfg, findLocalBranch, blockReason, mergeBlockReason, dirtyBlockOf, otherDirtyOfPlan, loadAgents, agentReady, canAgentResolve, selResolve, selConflictFiles, resolvedCount, refreshResolveState, stopResolvePoll, syncResolvePoll, resolveWithAgent, abortResolve, openTempResolve, closeTempResolve, precheckOne, applySnap, syncChecks, loadGitData, syncing, refresh, gateConfiguredNow, mergeBranch, confirmMergeDirty, confirmGateWarn, markCompleteBranch, markCompleteTask, askDelete, removeBranch, activeTab, graphScope, graphState, selectedCommit, commitDetail, graphSeq, detailSeq, selTabs, tabHas, graphScopeOptions, graphRev, graphFallbackBranches, graphKey, graphError, fallbackFilesForCommit, detailBase, fallbackDetail, loadDetail, loadGraph, selectCommit, pickCommitFile, onGraphScopeChange, setTab, onTabsChange, commitMessage, stashNote, wsBusy, selectedChange, wsSeq, wsReq, changesBranch, changesRefInfo, branchFilesFallback, setPathsBusy, setStashBusy, closeWorkspaceDiff, onChangesFileClick, stagePaths, unstagePaths, stageAll, unstageAll, discardTarget, discardBusy, askDiscard, confirmDiscard, doCommit, pushStash, popStash, stashDropDlg, askDropStash, confirmDropStash, switchBusy, remoteBusy, renameBusy, tagDelBusy, syncBusy, historyBusy, branchDlg, renameDlg, tagDlg, tagDelDlg, confirmGit, resetDlg, startOptions, openNewBranch, validBranchName, submitNewBranch, switchToBranch, checkoutRemote, openRenameDlg, submitRename, openTagDlg, submitTag, askDeleteTag, confirmDeleteTag, tagTargetLabel, doFetch, doPull, doPush, handleGraphAction, runConfirmGit, submitReset, copyText, pathSegs, lastGitSig, memory, saveMemory, ago, fullTime, shortHash, setSearch, setCommitMessage, setStashNote, setConfirmDel, setGateDlg, setBranchDlg, setRenameDlg, setTagDlg, setTagDelDlg, setDiscardTarget, setStashDropDlg, setConfirmGit, setResetDlg, setGateWarn, setMergeDlg, setDispatchFor, setGateFormField, setBranchDlgField, setRenameDlgField, setTagDlgField, setResetDlgField } = props.ctx;
</script>
<template>
    <AppDialog
      :open="!!confirmDel"
      alert
      dismissible
      max-width="480px"
      @close="setConfirmDel(null)"
    >
      <template #header>
        <div class="dlg-title">删除分支</div>
        <div class="dlg-sub">{{ confirmDel ? confirmDel.branch : "" }}</div>
      </template>

      <p v-if="confirmDel" class="del-text">
        <template v-if="taskFor(confirmDel.branch)">
          关联任务「{{ taskTitle(taskFor(confirmDel.branch)) }}」会标记为已终止。
        </template>
        强制删除会丢失未合并的提交。
      </p>

      <template #actions>
        <m3e-button variant="text" @click="setConfirmDel(null)">
          <m3e-dialog-action return-value="cancel">取消</m3e-dialog-action>
        </m3e-button>
        <m3e-button variant="filled" @click="removeBranch(false)">
          <m3e-dialog-action return-value="safe">安全删除</m3e-dialog-action>
        </m3e-button>
        <m3e-button variant="outlined" @click="removeBranch(true)">
          <m3e-dialog-action return-value="force">强制删除</m3e-dialog-action>
        </m3e-button>
      </template>
    </AppDialog>

    <!-- 测试门禁命令配置 -->
    <AppDialog
      :open="gateDlg"
      dismissible
      max-width="560px"
      @close="setGateDlg(false)"
    >
      <template #header>
        <div class="dlg-title">测试门禁命令</div>
        <div class="dlg-sub">单条命令超时 5 分钟</div>
      </template>

      <div class="gate-form">
        <div class="gate-mode">
          <span class="tiny">命令生成方式</span>
          <div class="row">
            <m3e-button
              :variant="gateForm.mode === 'ai' ? 'filled' : 'outlined'"
              size="small"
              :disabled="gateForm.busy || gateSaving"
              @click="setGateMode('ai')"
            >
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">auto_awesome</span>
              AI 补全
            </m3e-button>
            <m3e-button
              :variant="gateForm.mode === 'manual' ? 'filled' : 'outlined'"
              size="small"
              :disabled="gateForm.busy || gateSaving"
              @click="setGateMode('manual')"
            >
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">edit</span>
              手工填写
            </m3e-button>
          </div>
          <span v-if="gateForm.mode === 'ai'" class="tiny">按项目语言与脚本生成，可修改。</span>
        </div>
        <m3e-text-field
          label="检查命令（lint，可选）"
          variant="filled"
          autocomplete="off"
          spellcheck="false"
          :value="gateForm.lint_command"
          :disabled="gateForm.busy"
          placeholder="例如：pnpm run lint"
          @input="setGateFormField('lint_command', $event.target.value)"
        ></m3e-text-field>
        <m3e-text-field
          label="测试命令（test，可选）"
          variant="filled"
          autocomplete="off"
          spellcheck="false"
          :value="gateForm.test_command"
          :disabled="gateForm.busy"
          placeholder="例如：cargo test 或 pnpm test"
          @input="setGateFormField('test_command', $event.target.value)"
        ></m3e-text-field>
        <p class="tiny gate-form-hint">两项都留空即不启用</p>
      </div>

      <template #actions>
        <div v-if="gateForm.mode === 'ai'" class="dlg-foot-ai">
          <m3e-button
            variant="outlined"
            size="small"
            :disabled="gateForm.busy || gateSaving"
            @click="generateGateCfg(false)"
          >
            <span
              class="material-symbols-rounded"
              slot="icon"
              :class="{ spin: gateForm.busy }"
              aria-hidden="true"
            >{{ gateForm.busy ? "progress_activity" : "auto_awesome" }}</span>
            {{ gateForm.busy ? "补全中…" : "AI补全" }}
          </m3e-button>
          <p v-if="gateForm.error" class="inline-error" role="alert">
            <span class="material-symbols-rounded" aria-hidden="true">error</span>
            <span>{{ gateForm.error }}</span>
          </p>
        </div>
        <span class="grow"></span>
        <m3e-button variant="text" :disabled="gateSaving" @click="setGateDlg(false)">取消</m3e-button>
        <m3e-button :variant="gateRunAfter ? 'tonal' : 'filled'" :disabled="gateSaving || gateForm.busy" @click="saveGateCfg(false)">
          {{ gateSaving ? "保存中…" : "保存" }}
        </m3e-button>
        <m3e-button v-if="gateRunAfter" variant="filled" :disabled="gateSaving || gateForm.busy" @click="saveGateCfg(true)">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">play_arrow</span>
          保存并运行
        </m3e-button>
      </template>
    </AppDialog>

    <!-- 新建分支 -->
    <AppDialog
      :open="!!branchDlg"
      dismissible
      max-width="480px"
      @close="setBranchDlg(null)"
    >
      <template #header>
        <div class="dlg-title">新建分支</div>
      </template>
      <div v-if="branchDlg" class="dlg-form">
        <m3e-text-field
          label="分支名"
          variant="filled"
          autocomplete="off"
          spellcheck="false"
          :value="branchDlg.name"
          :disabled="branchDlg.busy"
          placeholder="例如 feature/login"
          @input="setBranchDlgField('name', $event.target.value)"
          @keydown.enter.prevent="submitNewBranch"
        ></m3e-text-field>
        <m3e-form-field>
          <label slot="label" for="br-new-start">起点</label>
          <m3e-select
            id="br-new-start"
            :value="branchDlg.start"
            :disabled="branchDlg.busy"
            @change="setBranchDlgField('start', $event.target.value)"
          >
            <m3e-option
              v-for="o in startOptions"
              :key="o.value"
              :value="o.value"
              :selected="branchDlg.start === o.value"
            >{{ o.label }}</m3e-option>
          </m3e-select>
        </m3e-form-field>
        <label class="switch-line">
          <m3e-switch
            :checked="branchDlg.checkout"
            :disabled="branchDlg.busy"
            @change="setBranchDlgField('checkout', $event.target.checked)"
          ></m3e-switch>
          <span>创建后立即切换</span>
        </label>
      </div>
      <template #actions>
        <m3e-button variant="text" :disabled="branchDlg?.busy" @click="setBranchDlg(null)">取消</m3e-button>
        <m3e-button
          variant="filled"
          :disabled="!branchDlg || branchDlg.busy || !branchDlg.name.trim() || !isExtended"
          @click="submitNewBranch"
        >{{ branchDlg?.busy ? "创建中…" : "创建" }}</m3e-button>
      </template>
    </AppDialog>

    <!-- 重命名分支 -->
    <AppDialog
      :open="!!renameDlg"
      dismissible
      max-width="480px"
      @close="setRenameDlg(null)"
    >
      <template #header>
        <div class="dlg-title">重命名分支</div>
        <div class="dlg-sub">{{ renameDlg ? renameDlg.oldName : "" }}</div>
      </template>
      <div v-if="renameDlg" class="dlg-form">
        <m3e-text-field
          label="新分支名"
          variant="filled"
          autocomplete="off"
          spellcheck="false"
          :value="renameDlg.name"
          :disabled="renameDlg.busy"
          @input="setRenameDlgField('name', $event.target.value)"
          @keydown.enter.prevent="submitRename"
        ></m3e-text-field>
        <p class="tiny dlg-hint">重命名只改本地分支引用，不会改变上游跟踪设置。</p>
      </div>
      <template #actions>
        <m3e-button variant="text" :disabled="renameDlg?.busy" @click="setRenameDlg(null)">取消</m3e-button>
        <m3e-button
          variant="filled"
          :disabled="!renameDlg || renameDlg.busy || !renameDlg.name.trim() || renameDlg.name.trim() === renameDlg.oldName"
          @click="submitRename"
        >{{ renameDlg?.busy ? "保存中…" : "重命名" }}</m3e-button>
      </template>
    </AppDialog>

    <!-- 新建标签 -->
    <AppDialog
      :open="!!tagDlg"
      dismissible
      max-width="480px"
      @close="setTagDlg(null)"
    >
      <template #header>
        <div class="dlg-title">新建标签</div>
        <div class="dlg-sub">目标：{{ tagDlg ? tagTargetLabel(tagDlg.target) : "" }}</div>
      </template>
      <div v-if="tagDlg" class="dlg-form">
        <m3e-text-field
          label="标签名"
          variant="filled"
          autocomplete="off"
          spellcheck="false"
          :value="tagDlg.name"
          :disabled="tagDlg.busy"
          placeholder="例如 v0.2.0"
          @input="setTagDlgField('name', $event.target.value)"
          @keydown.enter.prevent="submitTag"
        ></m3e-text-field>
      </div>
      <template #actions>
        <m3e-button variant="text" :disabled="tagDlg?.busy" @click="setTagDlg(null)">取消</m3e-button>
        <m3e-button
          variant="filled"
          :disabled="!tagDlg || tagDlg.busy || !tagDlg.name.trim() || !isExtended"
          @click="submitTag"
        >{{ tagDlg?.busy ? "创建中…" : "创建标签" }}</m3e-button>
      </template>
    </AppDialog>

    <!-- 删除标签确认 -->
    <AppDialog
      :open="!!tagDelDlg"
      alert
      dismissible
      max-width="440px"
      @close="setTagDelDlg(null)"
    >
      <template #header>
        <div class="dlg-title">删除标签</div>
        <div class="dlg-sub">{{ tagDelDlg ? tagDelDlg.name : "" }}</div>
      </template>
      <p class="del-text">只删除本地标签引用，不会影响任何提交。</p>
      <template #actions>
        <m3e-button variant="text" :disabled="tagDelBusy" @click="setTagDelDlg(null)">取消</m3e-button>
        <m3e-button variant="filled" :disabled="tagDelBusy" @click="confirmDeleteTag">{{
          tagDelBusy ? "删除中…" : "删除标签"
        }}</m3e-button>
      </template>
    </AppDialog>

    <!-- 丢弃改动确认 -->
    <AppDialog
      :open="!!discardTarget"
      alert
      dismissible
      max-width="480px"
      @close="setDiscardTarget(null)"
    >
      <template #header>
        <div class="dlg-title">丢弃更改</div>
        <div class="dlg-sub">丢弃后无法恢复</div>
      </template>
      <div v-if="discardTarget" class="discard-box">
        <p class="del-text">将丢弃以下 {{ discardTarget.items.length }} 个文件的未提交改动：</p>
        <ul class="discard-list scroll-y">
          <li v-for="c in discardTarget.items" :key="c.path" class="mono">{{ c.path }}</li>
        </ul>
      </div>
      <template #actions>
        <m3e-button variant="text" :disabled="discardBusy" @click="setDiscardTarget(null)">取消</m3e-button>
        <m3e-button variant="filled" :disabled="discardBusy" @click="confirmDiscard">{{
          discardBusy ? "丢弃中…" : "丢弃更改"
        }}</m3e-button>
      </template>
    </AppDialog>

    <!-- 删除 Stash 确认 -->
    <AppDialog
      :open="!!stashDropDlg"
      alert
      dismissible
      max-width="440px"
      @close="setStashDropDlg(null)"
    >
      <template #header>
        <div class="dlg-title">删除 Stash</div>
        <div class="dlg-sub">{{ stashDropDlg ? stashDropDlg.ref : "" }}</div>
      </template>
      <p v-if="stashDropDlg" class="del-text">
        {{ stashDropDlg.message || "（无说明）" }}
        <br />删除后将无法恢复这条 Stash。
      </p>
      <template #actions>
        <m3e-button variant="text" @click="setStashDropDlg(null)">取消</m3e-button>
        <m3e-button variant="filled" @click="confirmDropStash">删除</m3e-button>
      </template>
    </AppDialog>

    <!-- Cherry-pick / Revert 确认 -->
    <AppDialog
      :open="!!confirmGit"
      dismissible
      max-width="480px"
      @close="setConfirmGit(null)"
    >
      <template #header>
        <div class="dlg-title">{{ confirmGit ? confirmGit.title : "" }}</div>
        <div class="dlg-sub mono">{{ confirmGit ? confirmGit.hash : "" }}</div>
      </template>
      <p v-if="confirmGit" class="del-text">{{ confirmGit.text }}</p>
      <template #actions>
        <m3e-button variant="text" :disabled="historyBusy" @click="setConfirmGit(null)">取消</m3e-button>
        <m3e-button variant="filled" :disabled="historyBusy" @click="runConfirmGit">{{
          historyBusy ? "执行中…" : confirmGit?.confirmLabel || "执行"
        }}</m3e-button>
      </template>
    </AppDialog>

    <!-- Reset 模式选择 -->
    <AppDialog
      :open="!!resetDlg"
      dismissible
      max-width="480px"
      @close="setResetDlg(null)"
    >
      <template #header>
        <div class="dlg-title">Reset 当前分支</div>
        <div class="dlg-sub mono">{{ resetDlg ? resetDlg.hash : "" }}</div>
      </template>
      <div v-if="resetDlg" class="dlg-form">
        <m3e-form-field>
          <label slot="label" for="br-reset-mode">重置模式</label>
          <m3e-select
            id="br-reset-mode"
            :value="resetDlg.mode"
            :disabled="resetDlg.busy"
            @change="setResetDlgField('mode', $event.target.value)"
          >
            <m3e-option value="soft" :selected="resetDlg.mode === 'soft'">Soft · 只移动 HEAD，改动保留在暂存区</m3e-option>
            <m3e-option value="mixed" :selected="resetDlg.mode === 'mixed'">Mixed · 移动 HEAD，改动保留在工作区</m3e-option>
            <m3e-option value="hard" :selected="resetDlg.mode === 'hard'">Hard · 移动 HEAD 并丢弃暂存区与工作区改动</m3e-option>
          </m3e-select>
        </m3e-form-field>
        <m3e-callout v-if="resetDlg.mode === 'hard'" variant="error">
          <span slot="label">危险操作</span>
          Hard 重置会永久丢弃未提交的改动，请确认工作区已清理或已 Stash。
        </m3e-callout>
        <p class="tiny dlg-hint">将当前分支重置到 {{ shortHash(resetDlg.hash) }}。</p>
      </div>
      <template #actions>
        <m3e-button variant="text" :disabled="resetDlg?.busy" @click="setResetDlg(null)">取消</m3e-button>
        <m3e-button variant="filled" :disabled="!resetDlg || resetDlg.busy || !isExtended" @click="submitReset">{{
          resetDlg?.busy ? "重置中…" : "Reset"
        }}</m3e-button>
      </template>
    </AppDialog>

    <!-- 未配置测试门禁：警告确认后仍可合并 -->
    <AppDialog
      :open="!!gateWarn"
      alert
      dismissible
      max-width="480px"
      @close="setGateWarn(null)"
    >
      <template #header>
        <div class="dlg-title">未配置测试门禁</div>
        <div class="dlg-sub">{{ gateWarn?.branch || "" }}</div>
      </template>
      <p class="del-text">
        当前项目尚未配置检查 / 测试命令，合并前不会自动运行验证。仍要合并到
        {{ mainBranchName }} 吗？
      </p>
      <template #actions>
        <m3e-button variant="text" @click="setGateWarn(null)">
          <m3e-dialog-action return-value="cancel">取消</m3e-dialog-action>
        </m3e-button>
        <m3e-button variant="filled" @click="confirmGateWarn">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">merge</span>
          <m3e-dialog-action return-value="merge">仍然合并</m3e-dialog-action>
        </m3e-button>
      </template>
    </AppDialog>

    <MergeDirtyDialog
      :open="!!mergeDlg"
      :branch="mergeDlg?.branch || ''"
      :overlap="mergeDlg?.overlap || []"
      :other-dirty="mergeDlg?.other_dirty || []"
      @cancel="setMergeDlg(null)"
      @confirm="confirmMergeDirty"
    />

    <!-- hub 派发确认弹窗（历史任务条目主派发动作） -->
    <TaskDispatchDialog
      :task="dispatchFor"
      :title="dispatchFor ? taskTitle(dispatchFor) : ''"
      :agents="agents"
      :info="info"
      :contracts="[]"
      :busy="dispatchFor ? taskActions.taskBusy(dispatchFor.id) : false"
      @close="setDispatchFor(null)"
      @confirm="confirmDispatchFromDialog"
      @repropose="reproposeFromDialog"
    />

    <!-- hub 合并流程弹窗（未配置门禁警告 + 主工作区脏改动三选一） -->
    <TaskMergeDialogs
      :gate-warn="mfGateWarn"
      :gate-title="mfGateWarnTitle"
      :merge-dlg="mfMergeDlg"
      @cancel-gate="mergeFlow.cancelGateWarn"
      @confirm-gate="mergeFlow.confirmGateWarn"
      @cancel-dirty="mergeFlow.cancelMergeDirty"
      @confirm-dirty="mergeFlow.confirmMergeDirty"
    />
</template>

<style scoped src="./BranchDialogs.css"></style>
