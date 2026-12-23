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

function summarizeRaw(kind, raw) {
  const d = parsePayload(raw);
  if (!d) return String(raw || "").slice(0, 160);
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
  if (d.sessionUpdate === "usage_update" || kind === "usage") {
    const used = d.used ?? d.tokensUsed ?? "";
    const size = d.size ?? d.contextSize ?? "";
    if (used !== "" || size !== "") return `上下文 ${used}/${size}${d.cost ? ` · $${d.cost}` : ""}`;
  }
  if (kind === "tool_call" || kind === "tool_call_update") {
    const parts = [d.title, d.kind, d.status && d.status !== "pending" ? d.status : ""].filter(Boolean);
    if (parts.length) return parts.join(" · ");
  }
  if (d.title) return String(d.title);
  return JSON.stringify(d).slice(0, 160);
}

export function summarize(kind, raw) {
  return compactSummary(summarizeRaw(kind, raw));
}
