<script setup>
import { computed, inject, watch } from "vue";
import AppDialog from "../AppDialog.vue";
import DiffViewer from "../DiffViewer.vue";
import StatusChip from "../StatusChip.vue";
import SettlementChip from "./SettlementChip.vue";
import { settlementState, settlementCountsText } from "../../lib/settlement.js";
import { TASK_PAGE } from "./taskContext.js";

/* 回合：按回合的检查点与回退 + 运行记录（事件与收尾步骤） */
const ctx = inject(TASK_PAGE);
const {
  sel,
  detailTab,
  taskTitle,
  ago,
  fullTime,
  baseName,
  turnsById,
  journalOf,
  revertingOf,
  expandedOf,
  diffOf,
  loadTurns,
  loadJournal,
  toggleDiff,
  revertAsk,
  askRevert,
  cancelRevert,
  confirmRevert,
} = ctx;

const EMPTY_TURNS = { turns: [], loading: false, loaded: false, error: "" };

const turnsState = computed(() => {
  const id = sel.value?.id;
  if (!id) return EMPTY_TURNS;
  return turnsById.value[id] || EMPTY_TURNS;
});
const orderedTurns = computed(() =>
  (turnsState.value.turns || []).slice().sort((a, b) => b.turn - a.turn)
);
const desynced = computed(
  () => !!(sel.value?.session_desynced || turnsState.value.session_desynced)
);
const revertedTurn = computed(
  () => Number(sel.value?.reverted_turn || turnsState.value.reverted_turn || 0)
);
const journal = computed(() => journalOf(sel.value?.id || ""));
const journalEvents = computed(() => (journal.value.events || []).slice(-8).reverse());
const journalOutbox = computed(() => (journal.value.outbox || []).slice(-8).reverse());
const milestoneSpan = computed(() => {
  const a = Number(journal.value.turn_ended_at || 0);
  const b = Number(journal.value.finalized_at || 0);
  if (!a || !b || b < a) return "";
  const d = b - a;
  return d < 60 ? `${d} 秒` : `${Math.floor(d / 60)} 分 ${d % 60} 秒`;
});

const TURN_KINDS = { dispatch: "派发", resume: "继续会话", redispatch: "重新派发" };
const OUTBOX_KINDS = {
  sync_main: "同步主分支",
  verify_acceptance: "AI 验证验收标准",
  cascade_refs: "级联引用任务",
  cleanup_worktree: "清理 worktree",
};
const EVENT_LABELS = {
  turn_started: "回合开始",
  turn_ended: "回合结束",
  finalized: "收尾完成",
  orphan_recovered: "中断回收",
  checkpoint_captured: "保存回合检查点",
  checkpoint_reverted: "回退到历史回合",
  outbox_done: "收尾步骤完成",
  outbox_failed: "收尾步骤失败",
  task_delegated: "委派子任务",
};
const STATUS_TEXT = {
  review: "待审查",
  failed: "失败",
  terminated: "已终止",
  completed: "已完成",
  merged: "已合并",
  running: "执行中",
};

function turnKindLabel(kind) {
  return TURN_KINDS[kind] || (kind ? String(kind) : "执行");
}
function outboxLabel(kind) {
  return OUTBOX_KINDS[kind] || kind || "收尾";
}
function outboxIcon(status) {
  if (status === "done") return "check_circle";
  if (status === "failed") return "error";
  if (status === "interrupted") return "cancel";
  return "progress_activity";
}
function outboxTone(status) {
  if (status === "done") return "ok";
  if (status === "failed") return "bad";
  if (status === "interrupted") return "warn";
  return "neutral";
}
function outboxStatusText(status) {
  return { done: "完成", failed: "失败", interrupted: "中断", pending: "进行中" }[status] || status || "";
}
function eventLabel(kind) {
  return EVENT_LABELS[kind] || kind || "事件";
}
function statusText(status) {
  return STATUS_TEXT[status] || status || "—";
}
function eventNote(e) {
  const p = e?.payload || {};
  switch (e?.kind) {
    case "turn_started":
      return [turnKindLabel(p.kind), p.model].filter(Boolean).join(" · ");
    case "turn_ended":
      return p.error ? `出错：${String(p.error).slice(0, 48)}` : `结束原因：${p.stop_reason || "—"}`;
    case "finalized":
      return `状态：${statusText(p.status)} · 改动 ${Array.isArray(p.changed_files) ? p.changed_files.length : 0} 个文件`;
    case "checkpoint_captured":
      return `第 ${p.turn ?? "?"} 回合 · ${p.files ?? 0} 个文件 +${p.added ?? 0} −${p.deleted ?? 0}`;
    case "checkpoint_reverted":
      return `文件回到第 ${p.turn ?? "?"} 回合，剩余 ${p.remaining_turns ?? "?"} 个检查点`;
    case "orphan_recovered":
      return p.had_turn_ended ? "模型回合已结束，收尾未完成" : "执行中被应用退出打断";
    default:
      return "";
  }
}
function clockText(ts) {
  const n = Number(ts) || 0;
  if (!n) return "—";
  const d = new Date(n * 1000);
  const p = (x) => String(x).padStart(2, "0");
  return `${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
}
function stampText(ts) {
  const n = Number(ts) || 0;
  return n ? fullTime(n) : "—";
}

/* 回退前置条件（只读提示）：真正校验在后端，改动任何文件之前全部检查一遍 */
function revertBlockReason(c) {
  const t = sel.value;
  if (!t) return "";
  if (t.status === "running") return "任务执行中，结束后才能回退";
  if (t.merge_state) return "任务正在解决合并冲突，暂不能回退";
  if (!t.worktree) return "任务 worktree 已清理，无法回退文件";
  if (revertingOf(t.id)) return "正在回退…";
  return "";
}
function canRevert(c) {
  return !revertBlockReason(c);
}
function diffState(turn) {
  return diffOf(sel.value?.id || "", turn) || { loading: false, diff: "", error: "" };
}

/* 只有真正切到「回合」页签时才请求：避免任务页每次选中任务都多两次 IPC */
watch(
  () => [sel.value?.id, detailTab.value],
  ([id, tab]) => {
    if (tab === "turns" && id) {
      void loadTurns(id);
      void loadJournal(id);
    }
  },
  { immediate: true }
);
/* 任务状态 / 检查点数量变化（跑完一轮、回退、重新派发）：刷新当前任务的检查点与运行记录 */
watch(
  () => [sel.value?.status, sel.value?.checkpoint_turns, sel.value?.updated_at],
  ([status, ck], old) => {
    const id = sel.value?.id;
    if (!id || detailTab.value !== "turns") return;
    if (old && status === old[0] && ck === old[1]) return;
    void loadTurns(id, { force: true });
    void loadJournal(id, { force: true });
  }
);

const confirming = computed(() => !!revertAsk.value && revertAsk.value.taskId === sel.value?.id);
</script>

<template>
  <div class="turns-panel">
    <!-- 收尾结算：同步主分支 / AI 验证 / 级联引用 / 清理 worktree 的完成情况 -->
    <m3e-list v-if="sel && settlementState(sel)" variant="segmented">
      <m3e-list-item>
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">analytics</span>
        收尾结算
        <SettlementChip slot="trailing" :task="sel" />
        <div slot="supporting-text" class="tab-block">
          <p v-if="settlementCountsText(sel)" class="tiny quiet turn-note">{{ settlementCountsText(sel) }}</p>
        </div>
      </m3e-list-item>
    </m3e-list>

    <!-- 文件已回退但会话没法回退：下一次继续会话会开新会话并带交接说明 -->
    <m3e-list v-if="desynced" variant="segmented">
      <m3e-list-item>
        <span slot="leading" class="material-symbols-rounded warn-icon" aria-hidden="true">sync_problem</span>
        会话与文件已失配
        <StatusChip slot="trailing" plain class="turn-chip" tone="warn" icon="pending_actions"
          :title="revertedTurn ? `已回退到第 ${revertedTurn} 回合` : '已回退'"
          :aria-label="revertedTurn ? `已回退到第 ${revertedTurn} 回合` : '已回退'" />
        <div slot="supporting-text" class="tab-block">
          <p class="tiny quiet turn-note">
            <template v-if="revertedTurn">文件已回退到第 {{ revertedTurn }} 回合结束时的状态；</template>Agent
            的旧会话不会回退。下次「继续会话」会自动开启新会话，并带入交接说明。
          </p>
        </div>
      </m3e-list-item>
    </m3e-list>

    <!-- 回合检查点：最新回合在上 -->
    <m3e-list variant="segmented" class="turn-list">
      <m3e-list-item class="turn-head-item">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">history</span>
        回合检查点 · {{ turnsState.turns?.length || 0 }}
        <div slot="supporting-text" class="tab-block">
          <div v-if="turnsState.loading && !turnsState.turns?.length" class="turn-loading tiny quiet">
            <span class="material-symbols-rounded spin" aria-hidden="true">progress_activity</span>
            读取回合检查点…
          </div>
          <p v-else-if="turnsState.error" class="tiny err turn-note">{{ turnsState.error }}</p>
          <p v-else-if="!turnsState.turns?.length" class="tiny quiet turn-note">首轮执行结束后会自动保存。</p>
        </div>
      </m3e-list-item>

      <m3e-list-item v-for="c in orderedTurns" :key="c.turn" class="turn-item">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">{{
          c.reverted_at ? "history" : "flag" }}</span>
        <span class="turn-title">第 {{ c.turn }} 回合 · {{ turnKindLabel(c.kind) }}</span>
        <StatusChip v-if="c.reverted_at" slot="trailing" plain class="turn-chip" tone="warn"
          icon="undo" title="已回退到此回合" aria-label="已回退到此回合" />
        <span v-else slot="trailing" class="turn-time tiny quiet" :title="stampText(c.at)">{{
          ago(c.at) }}</span>
        <div slot="supporting-text" class="tab-block">
          <div class="turn-label">{{ c.label || "（无说明）" }}</div>
          <div class="turn-stats tiny">
            <span class="turn-stat"><span class="material-symbols-rounded" aria-hidden="true">description</span>{{
              c.files?.length || 0 }} 个文件</span>
            <span class="turn-add">+{{ c.added || 0 }}</span>
            <span class="turn-del">−{{ c.deleted || 0 }}</span>
            <span v-if="c.commit" class="mono quiet" :title="c.commit">{{ String(c.commit).slice(0, 7) }}</span>
            <span v-if="c.stop_reason && c.stop_reason !== 'end_turn'" class="quiet">· {{ c.stop_reason }}</span>
          </div>
          <div v-if="c.files?.length" class="turn-files">
            <span v-for="f in c.files.slice(0, 4)" :key="f.path" class="file-chip turn-file-chip" :title="f.path">
              <span class="material-symbols-rounded" aria-hidden="true">{{ f.status === "A" ? "add" : f.status === "D" ? "remove" : "edit" }}</span>{{ baseName(f.path) }}
              <span class="turn-file-delta">+{{ f.added }} −{{ f.deleted }}</span>
            </span>
            <span v-if="c.files.length > 4" class="file-more">+{{ c.files.length - 4 }}</span>
          </div>
          <div class="row turn-actions">
            <m3e-button variant="tonal" size="extra-small" @click="toggleDiff(sel.id, c.turn)">
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{
                expandedOf(sel.id) === c.turn ? "expand_less" : "difference" }}</span>
              {{ expandedOf(sel.id) === c.turn ? "收起差异" : "查看差异" }}
            </m3e-button>
            <m3e-button variant="text" size="extra-small" :disabled="!canRevert(c)"
              :title="revertBlockReason(c) || `把任务 worktree 的文件回退到第 ${c.turn} 回合结束时`"
              @click="askRevert(sel.id, c.turn)">
              <span v-if="revertingOf(sel.id) === c.turn" class="material-symbols-rounded spin" slot="icon"
                aria-hidden="true">progress_activity</span>
              <span v-else class="material-symbols-rounded" slot="icon" aria-hidden="true">settings_backup_restore</span>
              {{ revertingOf(sel.id) === c.turn ? "回退中…" : c.reverted_at ? "再次回退到此" : "回退到此回合" }}
            </m3e-button>
          </div>
          <p v-if="revertBlockReason(c) && revertingOf(sel.id) !== c.turn" class="tiny quiet turn-block-hint">{{
            revertBlockReason(c) }}</p>
          <div v-if="expandedOf(sel.id) === c.turn" class="turn-diff">
            <DiffViewer :diff="diffState(c.turn).diff" :loading="diffState(c.turn).loading"
              :file="c.files?.length === 1 ? c.files[0].path : ''"
              :empty-text="diffState(c.turn).error || '这一回合没有文件改动'" />
          </div>
        </div>
      </m3e-list-item>
    </m3e-list>

    <!-- 运行记录：事件日志 + 两个里程碑 + outbox 收尾任务 -->
    <m3e-list variant="segmented" class="journal-card">
      <m3e-list-item>
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">receipt_long</span>
        运行记录
        <span slot="trailing" class="turn-time tiny quiet" :title="stampText(journal.finalized_at || journal.turn_ended_at)">{{
          journal.loading && !journal.loaded ? "读取中…" : journal.finalized_at ? ago(journal.finalized_at) : "—" }}</span>
        <div slot="supporting-text" class="tab-block">
          <div class="jm-row">
            <div class="jm-step">
              <span class="material-symbols-rounded" aria-hidden="true">flag</span>
              <div class="jm-step-text">
                <b>回合结束</b>
                <span class="tiny quiet" :title="stampText(journal.turn_ended_at)">{{
                  clockText(journal.turn_ended_at) }}</span>
              </div>
            </div>
            <span class="material-symbols-rounded jm-arrow" aria-hidden="true">arrow_forward</span>
            <div class="jm-step">
              <span class="material-symbols-rounded ok-icon" aria-hidden="true">check_circle</span>
              <div class="jm-step-text">
                <b>收尾完成</b>
                <span class="tiny quiet" :title="stampText(journal.finalized_at)">{{
                  clockText(journal.finalized_at) }}</span>
              </div>
            </div>
            <span v-if="milestoneSpan" class="jm-span tiny quiet">收尾 {{ milestoneSpan }}</span>
          </div>
          <p v-if="journal.error" class="tiny err turn-note">{{ journal.error }}</p>
          <p v-else-if="journal.loaded && !(journal.events || []).length" class="tiny quiet turn-note">
            还没有运行记录：派发或继续会话后会写入事件日志。
          </p>
          <div v-if="journalOutbox.length" class="ob-wrap">
            <span v-for="o in journalOutbox" :key="o.id" class="ob-chip" :class="`ob-${o.status}`"
              :title="`${outboxLabel(o.kind)}：${o.result || outboxStatusText(o.status)}`">
              <span class="material-symbols-rounded" :class="{ spin: o.status === 'pending' }" aria-hidden="true">{{
                outboxIcon(o.status) }}</span>
              <span class="ob-name">{{ outboxLabel(o.kind) }}</span>
              <span class="ob-state tiny">{{ outboxStatusText(o.status) }}</span>
            </span>
          </div>
          <ol v-if="journalEvents.length" class="je-list">
            <li v-for="e in journalEvents" :key="e.id" class="je-row">
              <span class="je-time tiny quiet mono">{{ clockText(e.ts) }}</span>
              <span class="je-dot" :class="`je-${String(e.kind || '').split('_')[0]}`" aria-hidden="true"></span>
              <span class="je-kind">{{ eventLabel(e.kind) }}</span>
              <span class="je-note tiny quiet">{{ eventNote(e) }}</span>
            </li>
          </ol>
        </div>
      </m3e-list-item>
    </m3e-list>

    <!-- 回退确认：列出影响与安全约束 -->
    <AppDialog :open="confirming" alert dismissible max-width="480px" @close="cancelRevert">
      <template #header>
        <div class="dlg-title">回退到第 {{ revertAsk?.turn }} 回合</div>
        <div class="dlg-sub">{{ sel ? taskTitle(sel) : "" }}</div>
      </template>
      <div class="revert-body">
        <p class="dlg-text">
          任务 worktree 的文件会恢复到第 {{ revertAsk?.turn }} 回合结束时的状态，之后回合的检查点会被删除。
          任务分支 HEAD 不动，回退出来的差异留在任务分支的工作区里。
        </p>
        <p class="dlg-text warn">
          Agent 的对话没法回退：任务会被标记「会话已失配」，下次「继续会话」将开启新会话并带上交接说明。
        </p>
      </div>
      <template #actions>
        <m3e-button variant="text" :disabled="revertingOf(sel.id) > 0" @click="cancelRevert">取消</m3e-button>
        <m3e-button variant="filled" :disabled="revertingOf(sel.id) > 0" @click="confirmRevert">
          <span v-if="revertingOf(sel.id) > 0" class="material-symbols-rounded spin" slot="icon"
            aria-hidden="true">progress_activity</span>
          <span v-else class="material-symbols-rounded" slot="icon" aria-hidden="true">settings_backup_restore</span>
          {{ revertingOf(sel.id) > 0 ? "回退中…" : "回退文件" }}
        </m3e-button>
      </template>
    </AppDialog>
  </div>
</template>

<style scoped>
.turns-panel {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.turn-note {
  margin: 0;
  line-height: 18px;
  overflow-wrap: anywhere;
}

.turn-loading {
  display: flex;
  align-items: center;
  gap: 8px;
}

.turn-title {
  font-weight: 500;
}

.turn-time {
  white-space: nowrap;
}

.turn-label {
  font-size: 13px;
  line-height: 18px;
  overflow-wrap: anywhere;
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.turn-stats {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  color: var(--on-surface-variant);
}

.turn-stat {
  display: inline-flex;
  align-items: center;
  gap: 2px;
}

.turn-stat .material-symbols-rounded {
  font-size: 14px;
  line-height: 14px;
}

.turn-add {
  color: var(--ok);
  font-weight: 500;
}

.turn-del {
  color: var(--error);
  font-weight: 500;
}

.turn-files {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  min-width: 0;
}

.turn-file-chip {
  max-width: 100%;
}

.turn-file-delta {
  margin-left: 4px;
  font-size: 11px;
  opacity: 0.8;
}

.turn-actions {
  gap: 6px;
  flex-wrap: wrap;
}

.turn-block-hint {
  margin: -4px 0 0;
}

.turn-diff {
  margin-top: 4px;
  border-radius: var(--r-md);
  overflow: hidden;
  background: var(--surface-container-lowest);
}

.turn-diff :deep(.diff-body) {
  max-height: 320px;
}

.turn-chip {
  flex: none;
}

.warn-icon {
  color: var(--tertiary, #7a5900);
}

.ok-icon {
  color: var(--ok);
}

/* ---- 运行记录 ---- */
.jm-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  padding: 8px 10px;
  border-radius: var(--r-md);
  background: var(--well);
}

.jm-step {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.jm-step > .material-symbols-rounded {
  font-size: 18px;
  line-height: 18px;
  color: var(--primary);
}

.jm-step-text {
  display: flex;
  flex-direction: column;
  line-height: 16px;
}

.jm-step-text b {
  font-size: 12px;
  font-weight: 500;
}

.jm-arrow {
  font-size: 16px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.jm-span {
  margin-left: auto;
}

.ob-wrap {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.ob-chip {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 2px 8px 2px 4px;
  border-radius: 999px;
  background: var(--surface-container);
  font-size: 12px;
  line-height: 18px;
  max-width: 100%;
}

.ob-chip .material-symbols-rounded {
  font-size: 15px;
  line-height: 15px;
}

.ob-done .material-symbols-rounded {
  color: var(--ok);
}

.ob-failed .material-symbols-rounded {
  color: var(--error);
}

.ob-interrupted .material-symbols-rounded {
  color: var(--tertiary, #7a5900);
}

.ob-pending .material-symbols-rounded {
  color: var(--primary);
}

.ob-name {
  font-weight: 500;
}

.ob-state {
  color: var(--on-surface-variant);
}

.je-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.je-row {
  display: flex;
  align-items: baseline;
  gap: 6px;
  min-width: 0;
  line-height: 18px;
}

.je-time {
  flex: none;
  font-size: 11px;
}

.je-dot {
  flex: none;
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--outline, #8a8a8a);
  align-self: center;
}

.je-turn .je-dot,
.je-checkpoint .je-dot {
  background: var(--primary);
}

.je-finalized .je-dot {
  background: var(--ok);
}

.je-orphan .je-dot {
  background: var(--error);
}

.je-kind {
  flex: none;
  font-size: 12px;
  font-weight: 500;
}

.je-note {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.revert-body {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.dlg-text {
  margin: 0;
  font-size: 14px;
  line-height: 20px;
  color: var(--on-surface-variant);
}

.dlg-text.warn {
  color: var(--tertiary, #7a5900);
}

.spin {
  animation: turns-spin 0.9s linear infinite;
}

@keyframes turns-spin {
  to {
    transform: rotate(360deg);
  }
}

@media (prefers-reduced-motion: reduce) {
  .spin {
    animation: none;
  }
}
</style>