import { isInquiryCategory, normRefs, taskCategory } from "./taskRules.js";

/* 任务表单共用规则：普通任务弹窗、协作组拆分与契约任务编辑必须保持同一套校验、验收解析与落盘字段 */

export const CATEGORY_ICONS = {
  修复: "build",
  新增: "add",
  删除: "delete",
  优化: "speed",
  重构: "autorenew",
  文档: "description",
  询问: "question_answer",
};

export function taskDisplayTitle(t) {
  const title = String(t?.title || "").trim();
  if (title && title !== "未命名任务") return title;
  const id = String(t?.id || "").trim();
  if (id) return `${taskCategory(t) || "任务"}#${id}`;
  return "未命名任务";
}

function splitAcceptanceLines(raw) {
  const text = String(raw ?? "").replace(/\r\n?/g, "\n");
  const items = [];
  for (const line0 of text.split("\n")) {
    let line = line0.trim();
    if (!line || /^```/.test(line)) continue;
    line = line
      .replace(/^[-*•·—]+\s*/, "")
      .replace(/^[（(]\d{1,2}[)）]\s*/, "")
      .replace(/^\d{1,2}\s*[.、)）]\s*/, "")
      .replace(/^[一二三四五六七八九十]+\s*[、.]\s*/, "")
      .replace(/^["“'「]+/, "")
      .replace(/[,，]+$/, "")
      .replace(/["”'」]+$/, "")
      .trim();
    if (line) items.push(line);
  }
  return items;
}

function parseAcceptance(text, prev = []) {
  const prevMap = new Map((prev || []).map((a) => [a.text, a]));
  return splitAcceptanceLines(text).map((t) => {
    const old = prevMap.get(t);
    const item = { text: t, done: old?.done ?? false };
    if (old?.note) item.note = old.note;
    return item;
  });
}

function taskStepsFor(inquiry) {
  const steps = [
    { id: "content", label: "内容", icon: "edit_note" },
    { id: "exec", label: "执行配置", icon: "smart_toy" },
  ];
  if (!inquiry) steps.push({ id: "sector", label: "板块", icon: "view_module" });
  return steps;
}

function taskStepValidOf(e, idx) {
  if (!e) return false;
  if (idx === 0) {
    return (
      (String(e.category || "").trim().length > 0 || String(e.title || "").trim().length > 0) &&
      String(e.goal || "").trim().length > 0
    );
  }
  if (idx === 1) return !!String(e.agent || "").trim();
  return true;
}

function taskStepMissingOf(e, idx) {
  if (!e) return "";
  if (idx === 0) {
    const miss = [];
    if (!String(e.category || "").trim() && !String(e.title || "").trim()) miss.push("分类或标题");
    if (!String(e.goal || "").trim()) miss.push("任务说明");
    return miss.length ? `还差：${miss.join("、")}` : "";
  }
  if (idx === 1 && !String(e.agent || "").trim()) return "请先选择 Agent";
  return "";
}

function buildDraftTask(e, { thoughtInfo, prevAcceptance } = {}) {
  const title = String(e.title || "").trim();
  const category = String(e.category || "").trim();
  const isEdit = e._mode === "edit" && e._base;
  const base = isEdit ? { ...e._base } : {};
  const inquiry = isInquiryCategory(category);
  const fixed = !inquiry && (e.sectorMode || "fixed") === "fixed";
  const prev = prevAcceptance ?? base.acceptance ?? [];
  return {
    ...base,
    id: e.id || "",
    category,
    title,
    goal: String(e.goal || "").trim(),
    acceptance: parseAcceptance(e.acceptanceText, prev),
    acceptance_mode: e.acceptanceMode === "manual" ? "manual" : "ai",
    agent: e.agent || "",
    model: e.model || null,
    thought_config_id: e.thoughtLevel
      ? thoughtInfo?.(e.agent)?.id || e.thoughtConfigId || null
      : null,
    thought_level: e.thoughtLevel || null,
    sector_mode: inquiry ? "fixed" : e.sectorMode || "fixed",
    sectors: fixed ? [...(e.sectors || [])] : [],
    sector: fixed ? e.sectors?.[0] || null : null,
    refs: normRefs(e.refs),
    contract_id: e.contract_id || null,
    contract_version: e.contract_version || 0,
    contract_clause: e.contract_clause || null,
    status: base.status || "draft",
  };
}

export {
  splitAcceptanceLines,
  parseAcceptance,
  taskStepsFor,
  taskStepValidOf,
  taskStepMissingOf,
  buildDraftTask,
};