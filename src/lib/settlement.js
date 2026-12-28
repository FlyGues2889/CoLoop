/* 任务结算状态纯逻辑：只依赖任务对象上的 settlement 字段，不引入 Vue / 组件，可直接单测。
   判定口径与后端 `coloop_service::settlement` 一致：state ∈ complete / partial / interrupted / uncertain。 */

export const SETTLEMENT_STATES = ["complete", "partial", "interrupted", "uncertain"];

/* 各状态标题文案（与共享契约 4 一致，不要改写措辞） */
export const SETTLEMENT_LABELS = {
  complete: "已完成收尾",
  partial: "部分完成：有步骤失败",
  interrupted: "被中断：有未完成步骤",
  uncertain: "结果不明：外部操作可能已生效，需人工确认",
};

/* 提示条 / chip 配色：complete 视为已收尾，其余按严重度递进 */
export const SETTLEMENT_TONES = {
  complete: "ok",
  partial: "warn",
  interrupted: "warn",
  uncertain: "bad",
};

export const SETTLEMENT_ICONS = {
  complete: "check_circle",
  partial: "pending_actions",
  interrupted: "cancel",
  uncertain: "help",
};

/* 取消执行的统一说明：取消只停调度，已经产生的外部副作用不会回滚 */
export const CANCEL_NOTICE = "取消只停调度、不撤销已发生动作";

/* 收尾步骤名称（与回合记录里的 outbox 种类对齐） */
export const SETTLEMENT_ITEM_LABELS = {
  sync_main: "同步主分支",
  verify_acceptance: "AI 验证验收标准",
  cascade_refs: "级联引用任务",
  cleanup_worktree: "清理 worktree",
};

export function settlementOf(task) {
  return task && typeof task === "object" && task.settlement && typeof task.settlement === "object"
    ? task.settlement
    : null;
}

export function settlementState(task) {
  const s = settlementOf(task);
  const state = String(s?.state || "");
  return SETTLEMENT_STATES.includes(state) ? state : "";
}

export function settlementLabel(task) {
  const state = settlementState(task);
  return state ? SETTLEMENT_LABELS[state] : "";
}

export function settlementTone(task) {
  const state = settlementState(task);
  return state ? SETTLEMENT_TONES[state] : "neutral";
}

export function settlementIcon(task) {
  const state = settlementState(task);
  return state ? SETTLEMENT_ICONS[state] : "";
}

/** 是否属于「未收尾」：complete 已收尾，partial / interrupted / uncertain 都需要人工看一眼 */
export function isUnsettled(task) {
  const state = settlementState(task);
  return state !== "" && state !== "complete";
}

/** 收尾步骤计数串：例如「完成 1 · 失败 1 · 中断 1」 */
export function settlementCountsText(task) {
  const s = settlementOf(task);
  if (!s) return "";
  const parts = [];
  if (s.done) parts.push(`完成 ${s.done}`);
  if (s.failed) parts.push(`失败 ${s.failed}`);
  if (s.interrupted) parts.push(`中断 ${s.interrupted}`);
  if (s.uncertain) parts.push(`不明 ${s.uncertain}`);
  if (s.pending) parts.push(`待处理 ${s.pending}`);
  return parts.join(" · ");
}

/** 详情说明文案：状态标题 + 计数 + 取消说明；供 DetailNotice / 列表 tooltip 使用 */
export function settlementCopy(task) {
  const state = settlementState(task);
  if (!state) return "";
  const counts = settlementCountsText(task);
  const lines = [SETTLEMENT_LABELS[state]];
  if (counts) lines.push(counts);
  lines.push(CANCEL_NOTICE);
  return lines.join("\n");
}

export function settlementItemLabel(kind) {
  return SETTLEMENT_ITEM_LABELS[kind] || kind || "收尾";
}

/** 是否可重试失败步骤（后端 settlement.retryable） */
export function settlementRetryable(task) {
  return !!settlementOf(task)?.retryable;
}

/** 是否可人工确认结果（后端 settlement.confirmable） */
export function settlementConfirmable(task) {
  return !!settlementOf(task)?.confirmable;
}
