/* 多 Agent 轻量模式纯逻辑：执行方式、成员规范化 / 校验、接力顺序、批次聚合状态与进度文案。
   不引入 Vue / 组件，供表单、候选对比视图与单测共用。字段口径与共享契约第 5 节一致。 */

import { comboMemberKey, normalizeMember } from "./combos.js";

/* ---- 执行方式：单个 / 对比 / 接力 / 协作组（默认单个） ---- */
export const COLLAB_MODES = ["single", "compare", "relay", "collab"];

export const MODE_META = {
  single: {
    label: "单个",
    icon: "smart_toy",
    hint: "一个 Agent 执行任务，沿用原有派发流程",
  },
  compare: {
    label: "对比",
    icon: "groups",
    hint: "多个 Agent 并行产出候选，各自独立分支与 worktree，事后择优采用",
  },
  relay: {
    label: "接力",
    icon: "route",
    hint: "多个 Agent 按顺序接力执行，后一位拿到前一位的回复继续",
  },
  collab: {
    label: "协作组",
    icon: "handshake",
    hint: "由协作组契约流程创建与派发任务，此处不直接新建",
  },
};

export function isCollabMode(mode) {
  return COLLAB_MODES.includes(mode);
}

export function modeLabel(mode) {
  return MODE_META[mode]?.label || MODE_META.single.label;
}

/* ---- 成员规范化 ---- */
/* 表单成员：thoughtLevel / thoughtConfigId 与现有单任务表单字段一致；RPC 成员转 snake_case */
export function normalizeFormMember(raw) {
  const m = normalizeMember(raw);
  return {
    agent: m.agent,
    model: m.model,
    thoughtLevel: m.thought_level,
    thoughtConfigId: raw?.thought_config_id || raw?.thoughtConfigId || null,
  };
}

export function memberToRpc(member) {
  const m = normalizeFormMember(member);
  return {
    agent: m.agent,
    model: m.model,
    thought_level: m.thoughtLevel,
    thought_config_id: m.thoughtConfigId || null,
  };
}

export function memberKey(member) {
  return comboMemberKey(member);
}

/* 成员是否有效：至少选了 Agent */
export function isValidMember(member) {
  return !!String(member?.agent || "").trim();
}

/**
 * 规范化成员列表：剔空、去重、补默认值。
 * 返回 { members, errors }：errors 为中文校验文案数组，空数组表示通过。
 * requireMin：对比 / 接力要求 ≥2；单个不经过这里。
 */
export function normalizeMembers(raw, { requireMin = 2 } = {}) {
  const list = Array.isArray(raw) ? raw : [];
  const seen = new Set();
  const members = [];
  for (const rawMember of list) {
    const m = normalizeFormMember(rawMember);
    if (!isValidMember(m)) continue;
    const key = memberKey(m);
    if (seen.has(key)) continue;
    seen.add(key);
    members.push(m);
  }
  const errors = [];
  if (requireMin && members.length < 2) {
    errors.push(`至少需要 ${requireMin} 位成员，当前 ${members.length} 位`);
  }
  return { members, errors };
}

export function membersValid(members) {
  return normalizeMembers(members).errors.length === 0;
}

/* 接力顺序移动：返回新数组；index 越界 / 到顶到底时原样返回 */
export function moveMember(members, index, dir) {
  const list = Array.isArray(members) ? members.slice() : [];
  const target = index + (dir === "up" ? -1 : 1);
  if (index < 0 || index >= list.length || target < 0 || target >= list.length) {
    return list;
  }
  const [item] = list.splice(index, 1);
  list.splice(target, 0, item);
  return list;
}

export function addMember(members, seed = {}) {
  const list = Array.isArray(members) ? members.slice() : [];
  list.push(normalizeFormMember(seed));
  return list;
}

export function removeMember(members, index) {
  const list = Array.isArray(members) ? members.slice() : [];
  if (index < 0 || index >= list.length) return list;
  list.splice(index, 1);
  return list;
}

/* ---- 批次聚合状态（对比模式） ---- */
export const BATCH_STATUSES = ["running", "done", "partial", "uncertain", "promoted", "terminated"];

export const BATCH_STATUS_LABELS = {
  running: "进行中",
  done: "已完成",
  partial: "部分完成",
  uncertain: "结果不明",
  promoted: "已采用",
  terminated: "已终止",
};

export const BATCH_STATUS_TONES = {
  running: "accent",
  done: "ok",
  partial: "warn",
  uncertain: "bad",
  promoted: "ok",
  terminated: "neutral",
};

export function batchStatusOf(batch) {
  const status = String(batch?.status || "");
  return BATCH_STATUSES.includes(status) ? status : "running";
}

export function batchStatusLabel(status) {
  return BATCH_STATUS_LABELS[status] || status || "";
}

export function batchStatusTone(status) {
  return BATCH_STATUS_TONES[status] || "neutral";
}

/* ---- 接力进度 ---- */
export function relayPlanOf(task) {
  const plan = Array.isArray(task?.relay_plan) ? task.relay_plan : [];
  return plan.map(normalizeFormMember).filter(isValidMember);
}

export function relayIndexOf(task) {
  const n = Number(task?.relay_index);
  return Number.isFinite(n) && n >= 0 ? n : 0;
}

export function relayStepCount(task) {
  return relayPlanOf(task).length;
}

/** 当前接力步骤：{ index, total, agent }；无接力计划返回 null */
export function relayCurrentStep(task) {
  const plan = relayPlanOf(task);
  if (!plan.length) return null;
  const index = Math.min(relayIndexOf(task), plan.length - 1);
  return { index, total: plan.length, agent: plan[index]?.agent || "" };
}

/** 接力进度文案：「接力 2/3 · Codex」；agentName 可选，缺省用 Agent id */
export function relayProgressText(task, agentName) {
  const cur = relayCurrentStep(task);
  if (!cur) return "";
  const who = agentName?.(cur.agent) || cur.agent || "";
  return who ? `接力 ${cur.index + 1}/${cur.total} · ${who}` : `接力 ${cur.index + 1}/${cur.total}`;
}

/* ---- 候选任务标识 ---- */
export function isCompareCandidate(task) {
  return String(task?.collab_role || "") === "candidate";
}

export function isPrimaryTask(task) {
  return String(task?.collab_role || "") === "primary";
}

/** 候选角标：「候选 #2」；主任务返回「主任务」；普通任务返回空串 */
export function compareRoleLabel(task) {
  if (isPrimaryTask(task)) return "主任务";
  if (isCompareCandidate(task)) {
    const idx = Number(task?.candidate_index);
    return Number.isFinite(idx) && idx > 0 ? `候选 #${idx}` : "候选";
  }
  return "";
}

/** 从已有任务反推执行方式：接力计划优先，其次批次候选，再看契约任务 */
export function modeOfTask(task) {
  if (relayPlanOf(task).length) return "relay";
  if (task?.collab_batch_id) return "compare";
  if (task?.contract_id) return "collab";
  return "single";
}
