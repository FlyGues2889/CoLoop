/* 任务的纯规则与展示辅助：任务页、协作组与派发确认弹窗共用，避免多处维护两份判定 */
import { sectorDisplayName } from "../sectorLayout.js";

const CATEGORIES = ["修复", "新增", "删除", "优化", "重构", "文档", "询问"];
/* 询问：只回答问题、给出建议，不修改文件，也不涉及板块 */
const INQUIRY_CATEGORY = "询问";
const LEGACY_CATEGORY_TITLES = [...CATEGORIES, "增加功能"];

function isInquiryCategory(c) {
  return String(c ?? "").trim() === INQUIRY_CATEGORY;
}

function taskCategory(t) {
  const c = String(t?.category || "").trim();
  if (c) return c;
  const title = String(t?.title || "").trim();
  if (title === "增加功能") return "新增";
  return LEGACY_CATEGORY_TITLES.includes(title) ? title : "";
}

/* 引用任务 id 归一化：旧数据里单选引用曾被存成字符串或被展开成字符数组
   （如 ["t","-","8",...]），统一还原成任务 id 数组，避免详情页按字符拆成多条 */
function normRefs(raw) {
  const list = typeof raw === "string" ? [raw] : Array.isArray(raw) ? raw : raw ? [raw] : [];
  const parts = list.map((x) => String(x ?? "")).filter(Boolean);
  if (!parts.length) return [];
  if (parts.every((x) => x.length <= 1)) {
    const joined = parts.join("");
    const ids = joined.split(/(?=t-[0-9a-z])/i).filter(Boolean);
    return ids.length ? ids : [joined];
  }
  return parts;
}

function taskRefs(t) {
  return normRefs(t?.refs);
}

function taskSectors(t) {
  if (t?.sectors && t.sectors.length) return t.sectors;
  return t?.sector ? [t.sector] : [];
}

/* 未执行任务：还没开始派发执行（草稿 / 待审批 / 旧数据空状态），删除协作组时会一并清理 */
function isUnexecutedTask(t) {
  const status = String(t?.status ?? "").trim();
  return status === "" || status === "draft" || status === "awaiting_approval";
}

/* 草稿还没派发过，没有「完成」可言；执行中 / 已合并 / 已完成也不需要手动兜底 */
function canMarkComplete(status) {
  return !["draft", "merged", "completed", "running"].includes(status);
}

function agentDisplayName(agents, id) {
  return (agents || []).find((a) => a.id === id)?.display || id || "—";
}

function isAgentReady(agents, id) {
  const a = (agents || []).find((x) => x.id === id);
  return !!(a && a.exists && a.ok === true);
}

function contractOf(contracts, id) {
  return (contracts || []).find((c) => c.id === id) || null;
}

/* 契约已锁定却被升版：任务仍绑定旧版本，派发 / 合并都会被后端拒绝 */
function isContractStale(t, contracts) {
  const c = contractOf(contracts, t?.contract_id);
  return !!c && c.status === "locked" && t.contract_version !== c.version;
}

/* 任务当前应执行的派发动作：评估 / 批准 / 派发。所有入口（详情按钮、提案卡片、协作组）都经过派发弹窗确认 */
function dispatchActionOf(t) {
  if (!t) return { kind: "dispatch", label: "派发", confirmLabel: "派发", icon: "send" };
  if (isInquiryCategory(taskCategory(t))) {
    return {
      kind: "dispatch",
      label: t.status === "draft" ? "派发" : "重新派发",
      confirmLabel: t.status === "draft" ? "派发" : "重新派发",
      icon: t.status === "draft" ? "send" : "keyboard_double_arrow_right",
    };
  }
  if ((t.sector_mode || "fixed") === "agent" && !t.sector_approved) {
    if (t.proposal) {
      return { kind: "approve", label: "批准开工", confirmLabel: "批准并开工", icon: "play_circle" };
    }
    return { kind: "propose", label: "Agent 评估", confirmLabel: "让 Agent 评估", icon: "psychology" };
  }
  if (t.status === "awaiting_approval" && !t.sector_approved) {
    return { kind: "approve", label: "批准开工", confirmLabel: "批准并开工", icon: "play_circle" };
  }
  return {
    kind: "dispatch",
    label: t.status === "draft" ? "派发" : "重新派发",
    confirmLabel: t.status === "draft" ? "派发" : "重新派发",
    icon: t.status === "draft" ? "send" : "keyboard_double_arrow_right",
  };
}

/* 派发前置条件：Agent 已就绪且任务当前可派发 */
function canDispatchTask(t, { agents = [], busy = false } = {}) {
  if (!t || t.status === "running" || busy || !isAgentReady(agents, t.agent)) return false;
  return !["merged", "completed"].includes(t.status);
}

function dispatchBlockReason(t, { agents = [], contracts = [], busy = false } = {}) {
  if (!t) return "";
  if (t.status === "merged") return "任务已合并，无需重新派发";
  if (t.status === "completed") return "任务已完成，无需重新派发";
  if (t.status === "running") return "任务正在执行中，结束后可重新派发";
  const ag = (agents || []).find((x) => x.id === t.agent);
  if (ag && ag.expired) return "该 Agent 的自检已过期，请到 Agent 页重新自检";
  if (!isAgentReady(agents, t.agent)) return "先让该 Agent 在 Agent 页通过自检";
  if (isContractStale(t, contracts)) return "所属契约已升版，请重新对齐契约版本后再派发";
  if (busy) return "任务正在处理中";
  return "";
}

function dispatchSectorsText(t, sectors = []) {
  if (!t) return "";
  if (isInquiryCategory(taskCategory(t))) return "不涉及板块";
  const names = (ids) => ids.map((id) => sectorDisplayName(sectors, id) || id).join("、");
  if ((t.sector_mode || "fixed") === "agent") {
    if (t.sector_approved) return names(taskSectors(t)) || "整个项目";
    if (t.proposal) return `建议：${names(t.proposal.sectors || []) || "整个项目"}（待确认）`;
    return "由 Agent 评估决定";
  }
  return names(taskSectors(t)) || "整个项目";
}

export {
  CATEGORIES,
  INQUIRY_CATEGORY,
  LEGACY_CATEGORY_TITLES,
  isInquiryCategory,
  taskCategory,
  normRefs,
  taskRefs,
  taskSectors,
  isUnexecutedTask,
  canMarkComplete,
  agentDisplayName,
  isAgentReady,
  contractOf,
  isContractStale,
  dispatchActionOf,
  canDispatchTask,
  dispatchBlockReason,
  dispatchSectorsText,
};