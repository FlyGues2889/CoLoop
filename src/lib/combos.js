/* Agent 组合预设纯逻辑：规范化 / 去重 / 可用性复核，不引入 Vue / 组件，可直接单测。
   与后端 `coloop_service::combo` 规则对齐：成员集合无序，按规范化成员键排序后拼接去重。 */

export const COMBO_NAME_MIN = 2;
export const COMBO_NAME_MAX = 20;

function trimStr(v) {
  return String(v == null ? "" : v).trim();
}

/** 规范化单个成员：空模型 / 思考强度归为 null */
export function normalizeMember(raw) {
  const m = raw || {};
  const agent = trimStr(m.agent);
  const model = trimStr(m.model) || null;
  const thoughtLevel = trimStr(m.thought_level ?? m.thoughtLevel) || null;
  return { agent, model, thought_level: thoughtLevel };
}

/** 成员唯一键：agent|model|thought_level，与后端 member_key 一致 */
export function comboMemberKey(member) {
  const m = normalizeMember(member);
  return `${m.agent}|${m.model || ""}|${m.thought_level || ""}`;
}

/** 组合成员集合键：成员键排序后用分号拼接，顺序无关 */
export function comboMembersKey(members) {
  return (members || [])
    .map(comboMemberKey)
    .sort()
    .join(";");
}

/** 规范化组合，并给出字段错误（与后端 validate 同口径，前端先拦一道） */
export function normalizeCombo(raw) {
  const c = raw || {};
  const name = trimStr(c.name);
  const errors = [];
  const nameChars = Array.from(name);
  if (nameChars.length < COMBO_NAME_MIN || nameChars.length > COMBO_NAME_MAX) {
    errors.push(`组合名称需 ${COMBO_NAME_MIN}–${COMBO_NAME_MAX} 字（当前 ${nameChars.length} 字）`);
  }
  const members = (Array.isArray(c.members) ? c.members : []).map(normalizeMember);
  if (!members.length) errors.push("组合至少包含一个成员");
  for (const m of members) {
    if (!m.agent) errors.push("成员缺少 Agent 配置");
  }
  return {
    id: trimStr(c.id),
    name,
    members,
    errors,
  };
}

/** 当前表单成员是否与某个成员配置一致（用于高亮已选中的组合） */
export function memberMatches(a, b) {
  const ma = normalizeMember(a);
  const mb = normalizeMember(b);
  return ma.agent === mb.agent && ma.model === mb.model && ma.thought_level === mb.thought_level;
}

/**
 * 前端本地复核成员可用性。
 * agents: 项目 Agent 列表（含 id / exists / ok / expired / display）；
 * modelOptions(id) / thoughtOptions(id) 返回 [{ value }]。
 * 后端 combo_list 已带 available/reason；这里再按本地探测结果复核一遍，前后端判定一致。
 */
export function memberAvailability(member, agents, modelOptions, thoughtOptions) {
  const m = normalizeMember(member);
  const agent = (agents || []).find((a) => a.id === m.agent);
  if (!agent) {
    return { available: false, reason: `当前不可用：未知 Agent ${m.agent}` };
  }
  if (!agent.exists) {
    return { available: false, reason: `当前不可用：${agent.display || m.agent} CLI 未安装` };
  }
  if (agent.ok !== true) {
    return {
      available: false,
      reason: agent.expired ? `当前不可用：${agent.display || m.agent} 自检已过期` : `当前不可用：${agent.display || m.agent} 尚未通过自检`,
    };
  }
  if (m.model) {
    const models = (modelOptions && modelOptions(m.agent)) || [];
    if (!models.some((o) => o.value === m.model)) {
      return { available: false, reason: `当前不可用：模型 ${m.model} 不在该 Agent 可用列表` };
    }
  }
  if (m.thought_level) {
    const thoughts = (thoughtOptions && thoughtOptions(m.agent)) || [];
    if (!thoughts.some((o) => o.value === m.thought_level)) {
      return { available: false, reason: `当前不可用：思考强度 ${m.thought_level} 无效` };
    }
  }
  return { available: true, reason: "" };
}

/** 与现有组合去重：成员集合完全一致即视为重复（顺序无关）；返回中文错误，否则返回空串。
   existing: 已保存组合列表；incoming: 待保存组合（含 members）；selfId: 编辑时排除自身。 */
export function dedupeComboError(existing, incoming, selfId = "") {
  const incomingKey = comboMembersKey(incoming?.members || []);
  for (const other of existing || []) {
    if (selfId && other.id === selfId) continue;
    if (comboMembersKey(other.members || []) === incomingKey) {
      return `已存在相同成员的组合：${(other.name || "").trim()}`;
    }
  }
  return "";
}

/** 给组合的每个成员补上可用性与原因；后端结论优先，本地复核不一致时以前端结论为准 */
export function comboAvailableMembers(combo, agents, modelOptions, thoughtOptions) {
  const members = (combo?.members || []).map((m) => {
    const local = memberAvailability(m, agents, modelOptions, thoughtOptions);
    const available = local.available && m.available !== false;
    return {
      ...normalizeMember(m),
      available,
      reason: available ? "" : local.reason || m.reason || "当前不可用",
    };
  });
  return members;
}
