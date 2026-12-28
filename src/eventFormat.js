/* 会话事件的展示工具：审计回放（ActivityView）与实时推送（TasksView）共用 */

/* [kind, 标签, 图标] */
export const KINDS = [
  ["all", "全部", "apps"],
  ["tool_call", "工具", "build"],
  ["tool_call_update", "更新", "sync"],
  ["agent_message", "回复", "chat"],
  ["agent_thought", "思考", "psychology"],
  ["permission_request", "权限", "shield"],
  ["elicitation_request", "提问", "question_answer"],
  ["user_interject", "插话", "campaign"],
  ["connection", "连接", "wifi_tethering"],
  ["usage", "用量", "data_usage"],
  ["update", "其它", "more_horiz"],
];

export function kindLabel(k) {
  const f = KINDS.find((x) => x[0] === k);
  return f ? f[1] : k;
}

export function kindCls(k) {
  if (k === "permission_request") return "warn";
  if (k === "elicitation_request") return "accent";
  if (k === "tool_call" || k === "user_interject") return "accent";
  if (k === "agent_message") return "ok";
  if (k === "connection") return "accent";
  return "neutral";
}

export function fmtTime(ts) {
  if (!ts) return "";
  const d = new Date(ts);
  if (isNaN(d)) return String(ts).slice(11, 19);
  return d.toLocaleTimeString("zh-CN", { hour12: false });
}

export function fmtDay(ts) {
  if (!ts) return "";
  const d = new Date(ts);
  if (isNaN(d)) return String(ts);
  return d.toLocaleString("zh-CN", {
    month: "numeric",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function parsePayload(raw) {
  try {
    const d = JSON.parse(raw);
    return d && typeof d === "object" ? d : null;
  } catch (_) {
    return null;
  }
}

/* 回复 / 思考分片的文本 */
export function textOf(raw) {
  const d = parsePayload(raw);
  if (!d) return "";
  return d.content?.text ?? d.text ?? "";
}

/* 工具调用 id：用于把 tool_call_update 合并到同一条 */
export function toolCallId(raw) {
  const d = parsePayload(raw);
  return d?.toolCallId ?? d?.tool_call_id ?? null;
}

/* 单行、限长：事件流 / 活动页的行内摘要不能因为 Agent 的整段 diff 或超长标题撑开 */
function compactSummary(text) {
  const s = String(text ?? "").replace(/\s+/g, " ").trim();
  return s.length > 240 ? `${s.slice(0, 240)}…` : s;
}

/* 工具状态 / 工具类型的中文化映射；未列入的值保留英文原样 */
const TOOL_STATUS_CN = {
  pending: "进行中",
  in_progress: "进行中",
  completed: "已完成",
  failed: "失败",
  cancelled: "已取消",
};

const TOOL_KIND_CN = {
  read: "读取",
  edit: "编辑",
  execute: "执行",
  search: "搜索",
  fetch: "抓取",
  think: "思考",
  delete: "删除",
  move: "移动",
};

function summarizeRaw(kind, raw) {
  const d = parsePayload(raw);
  if (!d) {
    const text = String(raw || "").trim();
    /* 解析失败且原文像 JSON：不把原始报文抛给用户，用占位短语；纯文本照常展示 */
    if (/^[\[\{]/.test(text)) return "记录";
    return text.slice(0, 160);
  }
  if (kind === "permission_request") {
    const dec = d.decision === "allow" ? "放行" : "拒绝";
    const target = d.command || (d.paths && d.paths.length ? d.paths.join(", ") : d.title || "");
    return `${d.tool || d.kind || "工具"} · ${dec} · ${target}${d.reason ? `（${d.reason}）` : ""}`;
  }
  if (kind === "elicitation_request") {
    const mode = d.mode === "form" ? "表单" : d.mode === "url" ? "链接" : d.mode || "未知";
    const act =
      d.phase === "pending"
        ? "等待回答"
        : d.action === "accept"
          ? "已提交"
          : d.action === "decline"
            ? "已拒绝"
            : d.action === "cancel"
              ? "已取消"
              : "";
    const msg = String(d.message || "").replace(/\s+/g, " ").slice(0, 120);
    return [`提问 · ${mode}`, act, msg].filter(Boolean).join(" · ");
  }
  if (kind === "agent_message" || kind === "agent_thought") {
    const t = d.content?.text ?? d.text ?? "";
    return t.replace(/\s+/g, " ").slice(0, 200) || "（空）";
  }
  if (kind === "user_interject") return String(d.text || "").slice(0, 200);
  if (kind === "connection") {
    return String(d.message || d.reason || d.phase || "连接状态更新").slice(0, 200);
  }
  if (d.sessionUpdate === "available_commands_update") {
    return `可用命令 ${d.availableCommands?.length ?? 0} 个`;
  }
  if (d.sessionUpdate === "current_mode_update") return `模式 → ${d.currentModeId ?? ""}`;
  if (d.sessionUpdate === "config_option_update") return `配置项 ${d.configOptions?.length ?? 0} 项`;
  if (d.sessionUpdate === "plan") {
    const list = Array.isArray(d.entries) ? d.entries : [];
    const done = list.filter((x) => x && x.status === "completed").length;
    return list.length ? `计划 ${list.length} 项 · 已完成 ${done}` : "计划已更新";
  }
  if (d.sessionUpdate === "usage_update" || kind === "usage") {
    const used = d.used ?? d.tokensUsed ?? "";
    const size = d.size ?? d.contextSize ?? "";
    if (used !== "" || size !== "") return `上下文 ${used}/${size}${d.cost ? ` · $${d.cost}` : ""}`;
  }
  /* 未识别的会话状态更新：能带出可识别字段就附上，否则用通用短语；不再落原始 JSON */
  if (d.sessionUpdate) {
    const field = d.title || d.name || d.currentModeId || d.message || "";
    return field ? `会话状态更新 · ${String(field).slice(0, 60)}` : "Agent 更新";
  }
  if (kind === "tool_call" || kind === "tool_call_update") {
    const parts = [
      d.title,
      d.kind ? TOOL_KIND_CN[d.kind] || d.kind : "",
      d.status ? TOOL_STATUS_CN[d.status] || d.status : "",
    ].filter(Boolean);
    if (parts.length) return parts.join(" · ");
  }
  if (d.title) return String(d.title);
  return "Agent 更新";
}

export function summarize(kind, raw) {
  return compactSummary(summarizeRaw(kind, raw));
}
