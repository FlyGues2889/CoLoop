<script setup>
import { inject, computed } from "vue";
import EmptyState from "../EmptyState.vue";
import StatusChip from "../StatusChip.vue";
import MarkdownView from "../MarkdownView.vue";
import DetailNotice from "../DetailNotice.vue";
import TaskSettlementNotice from "./TaskSettlementNotice.vue";
import TaskContextManifest from "./TaskContextManifest.vue";
import TaskTurnsPanel from "./TaskTurnsPanel.vue";
import RelayProgressCard from "./RelayProgressCard.vue";
import AppDialog from "../AppDialog.vue";
import { PERMISSION_PRESETS, presetHighlighted, presetHint, presetLabel } from "../../lib/presets.js";
import TaskReviewPanel from "./TaskReviewPanel.vue";
import { TASK_PAGE } from "./taskContext.js";
import { useTaskDetailLocal } from "../../composables/useTaskDetailLocal.js";

const ctx = inject(TASK_PAGE);
const {
  CATEGORY_ICONS,
  LIVE_EVENTS_PREVIEW,
  abortResolve,
  abortingResolve,
  agentName,
  ago,
  archiveBusy,
  archiveTasks,
  askDispatch,
  askInterject,
  askRedispatch,
  askResume,
  baseName,
  canDispatchTask,
  canEditTask,
  canMarkComplete,
  canRedispatch,
  canResume,
  canResumeAgent,
  cancelTask,
  cancelling,
  commitTask,
  confirmCandidate,
  confirmingKb,
  contractOf,
  contractStale,
  copyReplyText,
  detailTab,
  detailTabs,
  dismissCandidate,
  dispatchActionOf,
  dispatchBlockReason,
  dispatchBusyLabel,
  fmtTime,
  fullTime,
  go,
  hasReply,
  hasTurns,
  hub,
  isCommitting,
  isCompleting,
  isDispatching,
  isInquiryCategory,
  isMerging,
  isPrimaryBusy,
  isRedispatchBusy,
  isResumeBusy,
  kindCls,
  kindLabel,
  liveEventsOpen,
  liveReplyOpen,
  liveThoughtOpen,
  markCompleteTask,
  mergeTask,
  openActivity,
  openReplyHistory,
  openTask,
  proj,
  propose,
  redispatchFallbackReason,
  refContent,
  removeTask,
  resolverLine,
  resolverOf,
  resumeBlockReason,
  sectorApprovalMeta,
  sectorName,
  sel,
  selContractClause,
  selFinalReply,
  selLive,
  selLiveActive,
  selLiveEarlierReplies,
  selLiveElapsed,
  selLiveReplySegsDesc,
  selLiveStatus,
  selLiveTimeline,
  selLiveTimelineShown,
  selLiveTimelineTotal,
  selOutcomeError,
  selReferencedBy,
  selRefs,
  selReplyEntries,
  selResolveConflicts,
  selResolveUnresolved,
  selResult,
  selThoughtExpandable,
  selThoughtPreview,
  selWorkRows,
  sendingInterject,
  showPrimaryDispatch,
  startEdit,
  statusOf,
  taskBusy,
  taskCategory,
  taskSectors,
  taskTitle,
  toggleAcceptance,
  useRedispatchFallback,
  work,
} = ctx;

const {
  selParent,
  refTarget,
  onRefContext,
  onRefKeydown,
  onResolverContext,
  onResolverKeydown,
  acceptanceStatus,
  presetDialogOpen,
  presetBusy,
  openPresetDialog,
  choosePreset,
} = useTaskDetailLocal(ctx);

/* proposal.raw 有时是板块 id 列表的 JSON 串（板块已由 chips 展示），这种不当作 Markdown 正文渲染 */
const proposalRaw = computed(() => {
  const raw = sel.value?.proposal?.raw;
  const s = String(raw ?? "").trim();
  if (!s) return "";
  if (s.startsWith("[") || s.startsWith("{")) {
    try {
      const parsed = JSON.parse(s);
      if (parsed && typeof parsed === "object") return "";
    } catch {
      /* 非 JSON，按 Markdown 正文处理 */
    }
  }
  return raw;
});
</script>

<template>
<!-- 详情 -->
<div class="detail-col">
  <m3e-card v-if="sel" :key="sel.id" class="detail">
    <div class="detail-fixed">
      <div class="detail-head">
        <div class="grow">
          <h3>
            <span v-if="taskCategory(sel)" class="tk-cat" role="img" :title="`分类：${taskCategory(sel)}`"
              :aria-label="`分类：${taskCategory(sel)}`">
              <span class="material-symbols-rounded" aria-hidden="true">{{
                CATEGORY_ICONS[taskCategory(sel)]
                ||
                "label" }}</span>
            </span>
            {{ taskTitle(sel) }}
          </h3>
          <div class="detail-sub">
            <span v-if="sel.archived" class="tk-arch-tag">已归档<template v-if="sel.archived_at"> · {{ fullTime(sel.archived_at) }}</template></span>
            <span class="mono tiny">#{{ sel.id }}</span>
          </div>
        </div>
        <StatusChip plain class="status-pill" :tone="statusOf(sel.status).cls"
          :icon="statusOf(sel.status).icon" :title="statusOf(sel.status).label"
          :aria-label="statusOf(sel.status).label">{{ statusOf(sel.status).label
          }}</StatusChip>
      </div>

      <DetailNotice
        v-if="sel.last_error || ['failed', 'terminated'].includes(sel.status)"
        :tone="sel.last_error || sel.status === 'failed' ? 'bad' : 'warn'"
        :icon="sel.last_error || sel.status === 'failed' ? 'error' : 'warning'"
        :title="sel.last_error ? (sel.status === 'failed' ? '执行失败' : '最近一次错误') : '执行已中断'"
        :detail="sel.last_error || ''"
      />

      <TaskSettlementNotice v-if="sel" />

      <div class="row action-row">
        <!-- 草稿：主动作是继续编辑；派发在弹窗里确认 -->
        <template v-if="sel.status === 'draft'">
          <m3e-button variant="filled" :disabled="!canEditTask(sel)" @click="startEdit(sel)">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">edit</span>
            继续编辑
          </m3e-button>
          <m3e-button variant="tonal" :disabled="!canDispatchTask(sel)" :title="dispatchBlockReason(sel)"
            @click="askDispatch(sel)">
            <span class="material-symbols-rounded" slot="icon" :class="{ spin: isPrimaryBusy(sel.id) }"
              aria-hidden="true">{{ isPrimaryBusy(sel.id) ? "progress_activity" :
                dispatchActionOf(sel).icon
              }}</span>
            {{ isPrimaryBusy(sel.id) ? dispatchBusyLabel(sel) : dispatchActionOf(sel).label }}
          </m3e-button>
        </template>
        <m3e-button v-else-if="showPrimaryDispatch(sel) || isPrimaryBusy(sel.id)" variant="filled"
          :disabled="!canDispatchTask(sel)" :title="dispatchBlockReason(sel)" @click="askDispatch(sel)">
          <span class="material-symbols-rounded" slot="icon" :class="{ spin: isPrimaryBusy(sel.id) }"
            aria-hidden="true">{{ isPrimaryBusy(sel.id) ? "progress_activity" : dispatchActionOf(sel).icon
            }}</span>
          {{ isPrimaryBusy(sel.id) ? dispatchBusyLabel(sel) : dispatchActionOf(sel).label }}
        </m3e-button>
        <m3e-button v-if="sel.status === 'running'" variant="tonal" :disabled="!!cancelling[sel.id]"
          :title="cancelling[sel.id] ? '正在停止 Agent 进程' : '中止执行，保留会话'" @click="cancelTask(sel)">
          <span class="material-symbols-rounded" slot="icon" :class="{ spin: !!cancelling[sel.id] }"
            aria-hidden="true">{{ cancelling[sel.id] ? "progress_activity" : "stop_circle" }}</span>
          {{ cancelling[sel.id] ? "取消中…" : "取消执行" }}
        </m3e-button>
        <m3e-button v-if="canResume(sel) || isResumeBusy(sel.id) || ['completed', 'merged'].includes(sel.status)" variant="tonal"
          :disabled="!canResume(sel) || !canResumeAgent(sel) || taskBusy(sel.id)"
          :title="isResumeBusy(sel.id) ? '正在继续上次会话' : resumeBlockReason(sel)"
          @click="askResume(sel)">
          <span class="material-symbols-rounded" slot="icon" :class="{ spin: isResumeBusy(sel.id) }"
            aria-hidden="true">{{ isResumeBusy(sel.id) ? "progress_activity" : "resume" }}</span>
          {{ isResumeBusy(sel.id) ? "继续中…" : "继续会话" }}
        </m3e-button>
        <m3e-button v-if="useRedispatchFallback(sel) || isRedispatchBusy(sel.id)" variant="tonal"
          :disabled="taskBusy(sel.id) || (!isRedispatchBusy(sel.id) && !canRedispatch(sel))"
          :title="isRedispatchBusy(sel.id) ? '正在重新派发' : redispatchFallbackReason(sel)"
          @click="askRedispatch(sel)">
          <span class="material-symbols-rounded" slot="icon" :class="{ spin: isRedispatchBusy(sel.id) }"
            aria-hidden="true">{{ isRedispatchBusy(sel.id) ? "progress_activity" : "restart_alt" }}</span>
          {{ isRedispatchBusy(sel.id) ? "重新派发中…" : "重新派发" }}
        </m3e-button>
        <m3e-button v-if="contractOf(sel.contract_id)" variant="tonal" size="small"
          @click="go('contracts'); work.selectContract(sel.contract_id)">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">fact_check</span>
          联合验收
        </m3e-button>
        <m3e-icon-button v-if="sel.status === 'review' && sel.branch" variant="outlined"
          aria-label="合并到主分支" :title="isMerging(sel.id) ? '合并中' : '合并到主分支'"
          :disabled="isMerging(sel.id) || isCommitting(sel.id) || isDispatching(sel.id)"
          @click="mergeTask(sel)">
          <span class="material-symbols-rounded" :class="{ spin: isMerging(sel.id) }"
            aria-hidden="true">{{
              isMerging(sel.id) ? "progress_activity" : "merge" }}</span>
        </m3e-icon-button>
        <m3e-icon-button v-if="sel.status === 'review' && sel.branch" variant="standard" aria-label="提交"
          :title="isCommitting(sel.id) ? '提交中' : '提交'"
          :disabled="isCommitting(sel.id) || isMerging(sel.id) || isDispatching(sel.id)"
          @click="commitTask(sel)">
          <span class="material-symbols-rounded" :class="{ spin: isCommitting(sel.id) }"
            aria-hidden="true">{{
              isCommitting(sel.id) ? "progress_activity" : "commit" }}</span>
        </m3e-icon-button>
        <m3e-icon-button v-if="canMarkComplete(sel.status) && !isDispatching(sel.id)" variant="standard"
          aria-label="标记完成" title="标记完成" :disabled="isCompleting(sel.id) || isDispatching(sel.id)"
          @click="markCompleteTask(sel)">
          <span class="material-symbols-rounded" :class="{ spin: isCompleting(sel.id) }"
            aria-hidden="true">{{
              isCompleting(sel.id) ? "progress_activity" : "task_alt" }}</span>
        </m3e-icon-button>
        <m3e-icon-button variant="standard" aria-label="查看活动" title="查看活动" @click="openActivity(sel)">
          <span class="material-symbols-rounded" aria-hidden="true">history</span>
        </m3e-icon-button>
        <span class="grow"></span>
        <m3e-icon-button variant="standard" :aria-label="sel.archived ? '取消归档' : '归档'"
          :title="sel.status === 'running' ? '执行中的任务不能归档' : sel.archived ? '取消归档' : '归档'"
          :disabled="archiveBusy || sel.status === 'running' || isDispatching(sel.id)"
          @click="archiveTasks(sel.id, !sel.archived)">
          <span class="material-symbols-rounded" aria-hidden="true">{{ sel.archived ? "unarchive" :
            "archive"
          }}</span>
        </m3e-icon-button>
        <m3e-icon-button v-if="sel.status !== 'draft' && !['merged', 'completed'].includes(sel.status)"
          variant="standard" aria-label="编辑" :title="canEditTask(sel) ? '编辑' : '任务处理中，暂不可编辑'"
          :disabled="!canEditTask(sel)" @click="startEdit(sel)">
          <span class="material-symbols-rounded" aria-hidden="true">edit</span>
        </m3e-icon-button>
        <m3e-icon-button variant="standard" aria-label="删除" title="删除" :disabled="taskBusy(sel.id)"
          @click="removeTask(sel)">
          <span class="material-symbols-rounded" aria-hidden="true">delete</span>
        </m3e-icon-button>
      </div>

      <DetailNotice
        v-if="sel.merge_state"
        :tone="sel.status === 'failed' ? 'bad' : 'info'"
        :icon="sel.status === 'running' ? 'progress_activity' : sel.status === 'failed' ? 'error' : 'call_merge'"
        :busy="sel.status === 'running'"
        title="解决冲突中"
        :detail="`已解决 ${Math.max(0, selResolveConflicts.length - selResolveUnresolved.length)} / ${selResolveConflicts.length}${selResolveUnresolved.length ? `\n未解决：${selResolveUnresolved.join('、')}` : ''}`"
      >
        <template #action>
          <m3e-button variant="outlined" size="extra-small" :disabled="!!abortingResolve[sel.id]"
            @click="abortResolve(sel)">
            <m3e-loading-indicator v-if="abortingResolve[sel.id]" slot="icon"
              class="resolve-banner-btn-loader" aria-hidden="true"></m3e-loading-indicator>
            <span v-else class="material-symbols-rounded" slot="icon" aria-hidden="true">undo</span>
            {{ abortingResolve[sel.id] ? "放弃中…" : "放弃解决" }}
          </m3e-button>
        </template>
      </DetailNotice>

    </div>

    <m3e-tabs class="detail-tabs" variant="primary" aria-label="任务详情分区">
      <m3e-tab v-for="t in detailTabs" :key="t.value" :for="`task-tab-${t.value}`"
        :selected="detailTab === t.value" @click="detailTab = t.value">
        {{ t.label }}
      </m3e-tab>

      <!-- 回复：按轮次从新到旧。面板必须常驻：m3e-tab 挂载时按 for 绑定 control，面板若用 v-if 后创建，
           m3e-tabs 算不出 panelIndex，所有面板都会被隐藏 -->
      <m3e-tab-panel id="task-tab-reply" class="detail-panel scroll-y">
        <!-- 回复卡片：只展示最新一轮回答，不展示权限审批 / 工具调用等过程信息 -->
        <m3e-list variant="segmented">
          <m3e-list-item>
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">forum</span>
            回复
            <m3e-icon-button v-if="selFinalReply" slot="trailing" variant="standard" size="extra-small"
              aria-label="复制" @click="copyReplyText(selFinalReply)">
              <span class="material-symbols-rounded" aria-hidden="true">content_copy</span>
            </m3e-icon-button>
            <div slot="supporting-text" class="tab-block">
              <p v-if="selOutcomeError" class="err" style="margin: 0">
                {{ selOutcomeError }}
              </p>
              <MarkdownView v-if="selFinalReply" class="answer big" :source="selFinalReply" />
              <p v-else-if="selResult && !selOutcomeError" class="quiet">无文字回复</p>
              <p v-else-if="!selResult && sel.status === 'running'" class="quiet">执行中</p>
              <p v-else-if="!selResult" class="quiet">暂无回复</p>
              <p v-if="sel.last_error && !selOutcomeError" class="err" style="margin: 0">{{ sel.last_error
              }}</p>
            </div>
          </m3e-list-item>

          <m3e-list-action v-if="selReplyEntries.length" class="reply-more-item nav-item"
            @click="openReplyHistory">
            查看全部消息
          </m3e-list-action>
        </m3e-list>

        <m3e-list variant="segmented">
          <m3e-list-item>
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">difference</span>
            改动文件 · {{ sel.changed_files?.length || 0 }}
            <div slot="supporting-text" class="tab-block">
              <div v-if="sel.changed_files?.length" class="file-strip">
                <span v-for="f in (sel.changed_files || []).slice(0, 4)" :key="f" class="file-chip"
                  :title="f">
                  <span class="material-symbols-rounded" aria-hidden="true">description</span>{{
                    baseName(f) }}
                </span>
                <span v-if="sel.changed_files.length > 4" class="file-more">
                  +{{ sel.changed_files.length - 4 }}
                </span>
              </div>
              <p v-else class="quiet">无改动</p>
            </div>
          </m3e-list-item>
        </m3e-list>

        <!-- 知识候选：任务完成后的通知与判断留在任务内，确认后才写入知识库 -->
        <m3e-list v-if="sel.knowledge_candidate" variant="segmented">
          <m3e-list-item>
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">library_books</span>
            知识候选
            <StatusChip slot="trailing" plain class="status-pill" tone="warn" icon="pending_actions"
              title="待确认" aria-label="待确认" />
            <div slot="supporting-text" class="tab-block kb-cand">
              <MarkdownView class="kb-cand-text" :source="sel.knowledge_candidate.text" />
              <div class="row kb-cand-actions">
                <m3e-button variant="filled" size="extra-small" :disabled="!!confirmingKb[sel.id]"
                  @click="confirmCandidate(sel, 'norm')">
                  <span v-if="confirmingKb[sel.id]" class="material-symbols-rounded spin" slot="icon"
                    aria-hidden="true">progress_activity</span>
                  存规范
                </m3e-button>
                <m3e-button variant="tonal" size="extra-small" :disabled="!!confirmingKb[sel.id]"
                  @click="confirmCandidate(sel, 'consensus')">
                  <span v-if="confirmingKb[sel.id]" class="material-symbols-rounded spin" slot="icon"
                    aria-hidden="true">progress_activity</span>
                  存为共识
                </m3e-button>
                <m3e-button variant="text" size="extra-small" @click="dismissCandidate(sel)">
                  忽略
                </m3e-button>
              </div>
            </div>
          </m3e-list-item>
        </m3e-list>

      </m3e-tab-panel>


      <!-- 概览：Agent 信息（只读）+ 提示词 + 验收标准 -->
      <m3e-tab-panel id="task-tab-overview" class="detail-panel scroll-y">
        <m3e-list variant="segmented">
          <m3e-list-item>
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">smart_toy</span>
            Agent 信息
            <StatusChip v-if="taskCategory(sel)" slot="trailing" tone="neutral">
              {{ taskCategory(sel) }}
            </StatusChip>
          </m3e-list-item>
          <m3e-list-action v-if="sel.branch" class="branch-nav-item nav-item" @click="go('branches')">
            分支
            <span slot="supporting-text" class="branch-sub">
              <span class="branch-line mono" :title="sel.branch">{{ sel.branch }}</span>
            </span>
            </m3e-list-action>
          <m3e-list-item v-if="sel.worktree">
            Worktree
            <span slot="supporting-text" class="branch-line mono" :title="sel.worktree">{{ sel.worktree
            }}</span>
          </m3e-list-item>
          <m3e-list-action v-if="selParent" class="branch-nav-item nav-item" @click="openTask(selParent)">
            来源任务
            <span slot="supporting-text" class="branch-sub">
              <span class="ref-title" :title="taskTitle(selParent)">{{ taskTitle(selParent) }}</span>
              <span class="branch-line mono" :title="`#${sel.parent_id}`">#{{ sel.parent_id }}</span>
            </span>
          </m3e-list-action>

          <m3e-list-item class="preset-row" @click="openPresetDialog">
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">verified_user</span>
            权限预设
            <StatusChip plain slot="trailing"
              :tone="presetHighlighted(sel.permission_preset) ? 'warn' : 'neutral'">
              {{ presetLabel(sel.permission_preset) }}
            </StatusChip>
            <span slot="supporting-text" class="meta-val meta-sub">{{ presetHint(sel.permission_preset) }}</span>
          </m3e-list-item>

          <m3e-list-item v-for="m in selWorkRows" :key="m.k">
            {{ m.k }}
            <span slot="supporting-text" class="meta-val meta-sub" :title="m.title || undefined">{{ m.v
            }}</span>
          </m3e-list-item>

        </m3e-list>

        <RelayProgressCard :task="sel" />

        <m3e-list v-if="sel.contract_id && contractOf(sel.contract_id)" variant="segmented">
          <m3e-list-item>
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">handshake</span>
            契约约束
            <span slot="trailing" class="tiny">
              v{{ contractOf(sel.contract_id).version }}{{ sel.contract_clause ? ` · ${sel.contract_clause}` : "" }}
            </span>
            <div slot="supporting-text" class="tab-block">
              <div class="contract-summary">
                <b>《{{ contractOf(sel.contract_id).title }}》</b>
                <StatusChip plain :tone="contractStale(sel) ? 'warn' : 'ok'">
                  {{ contractStale(sel) ? "版本过期，需重新对齐" : "版本一致" }}
                </StatusChip>
              </div>
              <p v-if="selContractClause" class="quiet">
                {{ selContractClause.id }} {{ selContractClause.title }}（{{ selContractClause.owner || "未指定归属" }}）：{{ selContractClause.assertion }}
              </p>
              <MarkdownView class="goal"
                :source="contractOf(sel.contract_id).body || contractOf(sel.contract_id).goal || ''" />
            </div>
          </m3e-list-item>
        </m3e-list>

        <m3e-list variant="segmented">
          <m3e-list-item>
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">edit_note</span>
            提示词
          </m3e-list-item>
          <m3e-list-item>
            <MarkdownView class="goal" :source="sel.goal || '（无任务说明）'" />
          </m3e-list-item>
        </m3e-list>

        <m3e-list v-if="sel.acceptance.length" variant="segmented">
          <m3e-list-item>
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">fact_check</span>
            验收标准
            <StatusChip
              slot="trailing"
              plain
              :tone="acceptanceStatus.tone"
              :icon="acceptanceStatus.icon"
              :title="acceptanceStatus.detail"
            >{{ acceptanceStatus.label }}</StatusChip>
          </m3e-list-item>
          <m3e-list-item>
            <div class="tab-block acc-block">
              <div v-for="(a, i) in sel.acceptance" :key="i" class="acc-line" :class="{ done: a.done }"
                :title="a.note ? `AI 验证：${a.note}` : ''"
                @click="!taskBusy(sel.id) && toggleAcceptance(sel, i)">
                <m3e-checkbox :checked="a.done" :disabled="taskBusy(sel.id)" @click.stop
                  @change="toggleAcceptance(sel, i)"></m3e-checkbox>
                <MarkdownView class="atext" :source="a.text" inline :links="false" />
                <span v-if="a.note" class="tiny acc-note">{{ a.note }}</span>
              </div>
            </div>
          </m3e-list-item>
        </m3e-list>

        <m3e-list v-if="selRefs.length" variant="segmented">
          <m3e-list-item>
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">link</span>
            引用任务
            <span slot="trailing" class="tiny">{{ selRefs.length }}</span>
          </m3e-list-item>
          <m3e-list-item v-for="r in selRefs" :key="r.id" class="ref-item nav-item" @click="openTask(r)"
            @contextmenu.prevent.stop="onRefContext($event, r, 'ref')"
            @keydown="onRefKeydown($event, r, 'ref')">
            <span class="ref-title" :title="refContent(r)">{{ refContent(r) }}</span>
            <span slot="supporting-text" class="ref-meta">
              <StatusChip plain class="status-pill" :tone="statusOf(r.status).cls"
                :icon="statusOf(r.status).icon" :title="statusOf(r.status).label"
                :aria-label="statusOf(r.status).label" />
              <span class="mono" :title="`#${r.id}`">#{{ r.id }}</span>
              <span v-if="r.agent" class="ref-agent" :title="agentName(r.agent)">{{ agentName(r.agent)
              }}</span>
            </span>
          </m3e-list-item>
        </m3e-list>

        <m3e-list v-if="sel.resolved_by || selReferencedBy.length" variant="segmented">
          <m3e-list-item>
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">hub</span>
            关联任务
            <span slot="trailing">{{ selReferencedBy.length }}</span>
          </m3e-list-item>
          <m3e-list-action v-if="sel.resolved_by" class="ref-item nav-item"
            @click="resolverOf(sel.resolved_by) && openTask(resolverOf(sel.resolved_by))"
            @contextmenu.prevent.stop="onResolverContext($event)"
            @keydown="onResolverKeydown($event)">
            <span class="ref-title" :title="resolverLine(sel)">{{ resolverLine(sel) }}</span>
            <span slot="supporting-text" class="ref-meta">
              <StatusChip v-if="resolverOf(sel.resolved_by)" plain class="status-pill"
                :tone="statusOf(resolverOf(sel.resolved_by).status).cls"
                :icon="statusOf(resolverOf(sel.resolved_by).status).icon"
                :title="statusOf(resolverOf(sel.resolved_by).status).label"
                :aria-label="statusOf(resolverOf(sel.resolved_by).status).label" />
              <span class="mono" :title="`#${sel.resolved_by}`">#{{ sel.resolved_by }}</span>
              <span v-if="resolverOf(sel.resolved_by)?.agent" class="ref-agent"
                :title="agentName(resolverOf(sel.resolved_by).agent)">{{
                  agentName(resolverOf(sel.resolved_by).agent) }}</span>
            </span>
          </m3e-list-action>
          <m3e-list-action v-for="r in selReferencedBy" :key="r.id" class="ref-item nav-item"
            @click="openTask(r)"
            @contextmenu.prevent.stop="onRefContext($event, r, 'branch')"
            @keydown="onRefKeydown($event, r, 'branch')">
            <span class="ref-title" :title="refContent(r)">{{ refContent(r) }}</span>
            <span slot="supporting-text" class="ref-meta">
              <StatusChip plain class="status-pill" :tone="statusOf(r.status).cls"
                :icon="statusOf(r.status).icon" :title="statusOf(r.status).label"
                :aria-label="statusOf(r.status).label" />
              <span class="mono" :title="`#${r.id}`">#{{ r.id }}</span>
              <span v-if="r.agent" class="ref-agent" :title="agentName(r.agent)">{{ agentName(r.agent)
              }}</span>
            </span>
            </m3e-list-action>
        </m3e-list>

        <TaskContextManifest v-if="sel" :root="proj.root" :task="sel" />
      </m3e-tab-panel>

      <!-- 工作：涉及板块 + 工作状态 -->
      <m3e-tab-panel id="task-tab-work" class="detail-panel scroll-y">
        <m3e-list variant="segmented">
          <m3e-list-item>
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">view_module</span>
            涉及板块
            <div slot="supporting-text" class="tab-block">
              <p v-if="isInquiryCategory(taskCategory(sel))" class="quiet">
                询问任务只回答问题，不修改文件
              </p>
              <div v-else class="chips">
                <StatusChip v-for="sid in taskSectors(sel)" :key="sid" tone="accent">
                  {{ sectorName(sid) }}
                </StatusChip>
                <span v-if="!taskSectors(sel).length" class="quiet">
                  {{ sel.sector_mode === "agent" ? "由 Agent 评估决定" : "不限（整个项目）" }}
                </span>
              </div>
            </div>
          </m3e-list-item>

          <m3e-list-item v-if="sel.sector_mode === 'agent' && !isInquiryCategory(taskCategory(sel))">
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">psychology</span>
            Agent 板块建议
            <StatusChip slot="trailing" plain class="status-pill" :tone="sectorApprovalMeta(sel).cls"
              :icon="sectorApprovalMeta(sel).icon" :title="sectorApprovalMeta(sel).label"
              :aria-label="sectorApprovalMeta(sel).label" />
            <div v-if="sel.proposal || !sel.sector_approved" slot="supporting-text"
              class="tab-block proposal-block">
              <template v-if="sel.proposal">
                <div class="chips">
                  <StatusChip v-for="sid in sel.proposal.sectors" :key="sid" tone="accent">
                    {{ sectorName(sid) }}
                  </StatusChip>
                  <span v-if="!sel.proposal.sectors.length" class="tiny">整个项目</span>
                </div>
                <MarkdownView v-if="proposalRaw" class="proposal-raw tiny"
                  :source="proposalRaw" />
              </template>
              <div v-if="!sel.sector_approved" class="row proposal-actions">
                <m3e-button v-if="!sel.proposal" variant="filled" size="extra-small"
                  :disabled="taskBusy(sel.id)" @click="propose(sel)">
                  <span class="material-symbols-rounded" slot="icon"
                    :class="{ spin: isPrimaryBusy(sel.id) }" aria-hidden="true">{{ isPrimaryBusy(sel.id) ?
                      "progress_activity" : "psychology" }}</span>
                  {{ isPrimaryBusy(sel.id) ? dispatchBusyLabel(sel) : "Agent 评估" }}
                </m3e-button>
                <template v-else>
                  <m3e-button variant="filled" size="extra-small" :disabled="!canDispatchTask(sel)"
                    :title="dispatchBlockReason(sel)" @click="askDispatch(sel)">
                    <span class="material-symbols-rounded" slot="icon"
                      :class="{ spin: isPrimaryBusy(sel.id) }" aria-hidden="true">{{ isPrimaryBusy(sel.id)
                        ?
                        "progress_activity" : "play_arrow" }}</span>
                    {{ isPrimaryBusy(sel.id) ? dispatchBusyLabel(sel) : "批准开工" }}
                  </m3e-button>
                  <m3e-button variant="outlined" size="extra-small" :disabled="taskBusy(sel.id)"
                    @click="propose(sel)">
                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">autorenew</span>
                    重新评估
                  </m3e-button>
                </template>
              </div>
            </div>
          </m3e-list-item>
        </m3e-list>

        <m3e-list variant="segmented">
          <m3e-list-item>
            <StatusChip slot="leading" plain class="status-pill" :tone="statusOf(sel.status).cls"
              :icon="statusOf(sel.status).icon" :title="statusOf(sel.status).label"
              :aria-label="statusOf(sel.status).label" />
            工作状态
            <span v-if="sel.updated_at && sel.status !== 'running'" slot="supporting-text" class="tiny">
              {{ `更新时间 ${ago(sel.updated_at)}` }}
            </span>

            <m3e-button variant="outlined" size="small" slot="trailing"
              :disabled="sel.status !== 'running' || sendingInterject"
              :title="sel.status !== 'running' ? '仅任务执行中可发送补充信息' : '向执行中的会话补充要求'"
              @click="askInterject(sel)">
              发送补充信息
            </m3e-button>
          </m3e-list-item>

          <m3e-list-item v-if="sel.status === 'running'">
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">radar</span>
            实时动态
            <div slot="supporting-text" class="tab-block live-block">
              <div class="live-panel">
                <div class="live-head">
                  <m3e-loading-indicator class="live-run" aria-label="正在执行"></m3e-loading-indicator>
                  <span class="live-stage grow">{{ selLiveStatus }}</span>
                  <span class="live-agent tiny" :title="agentName(sel.agent)">{{ agentName(sel.agent)
                  }}</span>
                  <span class="tiny">{{ selLiveElapsed }}</span>
                </div>
                <div v-if="selLive && selLive.asking" class="live-asking">
                  <span class="material-symbols-rounded" aria-hidden="true">forum</span>
                  <span class="grow">{{ selLive.asking }}</span>
                </div>
              </div>
            </div>
          </m3e-list-item>

          <m3e-list-item v-if="selLiveActive && selLive && selLiveReplySegsDesc.length">
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">forum</span>
            实时回复
            <div slot="supporting-text" class="tab-block">
              <div class="live-box">
                <MarkdownView class="live-reply" :source="selLiveReplySegsDesc[0]" streaming />
              </div>
              <template v-if="selLiveEarlierReplies.length">
                <div class="live-more">
                  <m3e-button variant="text" size="small" @click="liveReplyOpen = !liveReplyOpen">
                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{
                      liveReplyOpen ? "expand_less" : "expand_more" }}</span>
                    {{ liveReplyOpen ? "收起" : `展开前 ${selLiveEarlierReplies.length} 轮` }}
                  </m3e-button>
                </div>
                <template v-if="liveReplyOpen">
                  <template v-for="(seg, i) in selLiveEarlierReplies" :key="`rseg-${i}`">
                    <m3e-divider class="reply-divider"></m3e-divider>
                    <div class="live-box">
                      <MarkdownView class="live-reply" :source="seg" streaming />
                    </div>
                  </template>
                </template>
              </template>
            </div>
          </m3e-list-item>

          <m3e-list-item v-if="selLiveActive">
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">timeline</span>
            过程事件
            <span v-if="selLiveTimelineTotal" slot="trailing" class="tiny">{{ selLiveTimelineTotal
            }}</span>
            <div slot="supporting-text" class="tab-block">
              <div v-if="selLiveTimeline.length" class="live-timeline">
                <div v-for="e in selLiveTimelineShown" :key="e.key" class="live-ev">
                  <span class="live-etime">{{ fmtTime(e.ts) }}</span>
                  <StatusChip :tone="kindCls(e.kind)" class="live-chip">{{ kindLabel(e.kind) }}
                  </StatusChip>
                  <span class="live-etext" :title="e.text">{{ e.text }}</span>
                </div>
              </div>
              <p v-else class="quiet">暂无事件</p>
              <div v-if="selLiveTimelineTotal > LIVE_EVENTS_PREVIEW" class="live-more">
                <m3e-button variant="text" size="small" @click="liveEventsOpen = !liveEventsOpen">
                  <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{
                    liveEventsOpen ? "expand_less" : "expand_more" }}</span>
                  {{ liveEventsOpen ? "收起" : `展开全部 ${selLiveTimelineTotal} 条` }}
                </m3e-button>
              </div>
            </div>
          </m3e-list-item>

          <m3e-list-item v-if="selLiveActive && selLive && selLive.thought">
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">psychology</span>
            思考过程
            <div slot="supporting-text" class="tab-block">
              <template v-if="selThoughtExpandable">
                <p v-if="!liveThoughtOpen" class="live-thought-preview">{{ selThoughtPreview }}</p>
                <div v-else class="live-box">
                  <MarkdownView class="live-thought" :source="selLive.thought" streaming />
                </div>
                <div class="live-more">
                  <m3e-button variant="text" size="small" @click="liveThoughtOpen = !liveThoughtOpen">
                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{
                      liveThoughtOpen ? "expand_less" : "expand_more" }}</span>
                    {{ liveThoughtOpen ? "收起" : "展开全文" }}
                  </m3e-button>
                </div>
              </template>
              <div v-else class="live-box">
                <MarkdownView class="live-thought" :source="selLive.thought" streaming />
              </div>
            </div>
          </m3e-list-item>
        </m3e-list>
      </m3e-tab-panel>

      <!-- 审查：diff / 文件树 / 内嵌终端 / PR（项 7）。面板常驻 DOM，仅激活时挂载内容（同「回复」面板的约束） -->
      <m3e-tab-panel id="task-tab-review" class="detail-panel scroll-y">
        <TaskReviewPanel v-if="detailTab === 'review'" />
      </m3e-tab-panel>

      <!-- 回合：按回合检查点（可看差异 / 回退文件）+ 运行记录（事件日志与收尾 outbox） -->
      <m3e-tab-panel id="task-tab-turns" class="detail-panel scroll-y">
        <TaskTurnsPanel v-if="detailTab === 'turns' && hasTurns" />
      </m3e-tab-panel>
    </m3e-tabs>

    <AppDialog :open="presetDialogOpen" dismissible width="520px" max-height="560px"
      aria-label="切换权限预设" @close="presetDialogOpen = false">
      <template #header>
        <div class="dlg-title">权限预设</div>
      </template>
      <m3e-list variant="segmented">
        <m3e-list-item v-for="p in PERMISSION_PRESETS" :key="p.id" class="preset-option"
          :selected="sel.permission_preset === p.id" @click="choosePreset(p.id)">
          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">
            {{ sel.permission_preset === p.id ? "check_circle" : "radio_button_unchecked" }}
          </span>
          <h3>{{ p.label }}</h3>
          <div slot="supporting-text" class="quiet">{{ p.hint }}</div>
        </m3e-list-item>
      </m3e-list>
    </AppDialog>
  </m3e-card>

  <EmptyState v-else icon="checklist" title="暂无任务" />
</div>
</template>

<style scoped src="./TaskDetail.css"></style>
