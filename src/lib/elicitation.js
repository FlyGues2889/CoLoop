/* 结构化提问（elicitation/create）的前端工具：字段模型、提交前校验、摘要。
   校验规则与后端 crates/coloop-core/src/elicitation.rs 保持一致，前端只做即时提示，后端仍会兜底校验。 */

export const MODE_LABELS = {
  form: "填写表单",
  url: "打开链接",
};

export function modeLabel(mode) {
  return MODE_LABELS[mode] || `未知模式（${mode || "空"}）`;
}

export function kindLabel(kind) {
  switch (kind) {
    case "string":
      return "文本";
    case "number":
      return "数字";
    case "integer":
      return "整数";
    case "boolean":
      return "开关";
    case "single_select":
      return "单选";
    case "multi_select":
      return "多选";
    default:
      return "暂不支持";
  }
}

export function charLen(s) {
  return Array.from(String(s ?? "")).length;
}

/* 按字段 schema 生成初始表单值（带默认值） */
export function initialModel(form) {
  const model = {};
  for (const f of form?.fields || []) {
    const d = f.default;
    if (f.kind === "boolean") {
      model[f.name] = typeof d === "boolean" ? d : false;
    } else if (f.kind === "multi_select") {
      model[f.name] = Array.isArray(d) ? d.filter((x) => typeof x === "string") : [];
    } else if (f.kind === "single_select") {
      model[f.name] = typeof d === "string" ? d : "";
    } else if (f.kind === "number" || f.kind === "integer") {
      model[f.name] = typeof d === "number" && Number.isFinite(d) ? String(d) : "";
    } else {
      model[f.name] = typeof d === "string" ? d : "";
    }
  }
  return model;
}

export function fieldOptions(field) {
  return (field.options || []).map((o) => ({
    value: o.value,
    label: o.title || o.value,
    description: o.description || "",
  }));
}

function labelOf(field) {
  return field.title || field.name;
}

function isBlank(v) {
  return v === undefined || v === null || (typeof v === "string" && v.trim() === "");
}

/* 校验单个字段；返回错误文案或 null */
export function validateField(field, raw) {
  const label = labelOf(field);
  if (field.kind === "unknown") {
    return `字段「${label}」的类型暂不支持填写，可以选择「无法回答」或「取消请求」`;
  }
  if (field.kind === "boolean") {
    return typeof raw === "boolean" ? null : `字段「${label}」必须是布尔值`;
  }
  if (field.kind === "multi_select") {
    const arr = Array.isArray(raw) ? raw : [];
    if (!arr.length) {
      return field.required ? `「${label}」至少选择一项` : null;
    }
    const values = new Set(fieldOptions(field).map((o) => o.value));
    if (arr.some((x) => typeof x !== "string" || !values.has(x))) {
      return `「${label}」包含无效选项`;
    }
    if (field.min_items != null && arr.length < field.min_items) {
      return `「${label}」至少选择 ${field.min_items} 项`;
    }
    if (field.max_items != null && arr.length > field.max_items) {
      return `「${label}」最多选择 ${field.max_items} 项`;
    }
    return null;
  }
  if (field.kind === "single_select") {
    if (isBlank(raw)) return field.required ? `「${label}」为必填` : null;
    if (typeof raw !== "string") return `「${label}」必须是字符串选项`;
    if (!fieldOptions(field).some((o) => o.value === raw)) {
      return `「${label}」的值不在可选范围内`;
    }
    return null;
  }
  if (field.kind === "number" || field.kind === "integer") {
    if (isBlank(raw)) return field.required ? `「${label}」为必填` : null;
    const str = String(raw).trim();
    const n = Number(str);
    if (!Number.isFinite(n)) return `「${label}」请输入数字`;
    if (field.kind === "integer" && !Number.isInteger(n)) return `「${label}」请输入整数`;
    if (field.minimum != null && n < field.minimum) return `「${label}」不能小于 ${field.minimum}`;
    if (field.maximum != null && n > field.maximum) return `「${label}」不能大于 ${field.maximum}`;
    return null;
  }
  // string
  if (isBlank(raw)) return field.required ? `「${label}」为必填` : null;
  if (typeof raw !== "string") return `「${label}」必须是文本`;
  const len = charLen(raw);
  if (field.min_length != null && len < field.min_length) {
    return `「${label}」至少需要 ${field.min_length} 个字`;
  }
  if (field.max_length != null && len > field.max_length) {
    return `「${label}」最多 ${field.max_length} 个字`;
  }
  return null;
}

/* 校验整张表单：返回 { ok, errors, content }，content 为可直接回传后端的 JSON 对象 */
export function validateModel(form, model) {
  const fields = form?.fields || [];
  const errors = {};
  const content = {};
  for (const f of fields) {
    const raw = model?.[f.name];
    const err = validateField(f, raw);
    if (err) {
      errors[f.name] = err;
      continue;
    }
    if (f.kind === "unknown") continue;
    if (f.kind === "boolean") {
      content[f.name] = !!raw;
    } else if (f.kind === "multi_select") {
      const arr = Array.isArray(raw) ? raw : [];
      if (arr.length) content[f.name] = [...arr];
    } else if (f.kind === "number" || f.kind === "integer") {
      if (isBlank(raw)) continue;
      const n = Number(String(raw).trim());
      content[f.name] = f.kind === "integer" ? Math.trunc(n) : n;
    } else if (f.kind === "single_select") {
      if (isBlank(raw)) continue;
      content[f.name] = raw;
    } else {
      if (isBlank(raw)) continue;
      content[f.name] = raw;
    }
  }
  return { ok: Object.keys(errors).length === 0, errors, content };
}

/* 单行摘要：用于弹窗副标题 / 实时面板 / 通知 */
export function summarizePrompt(prompt, max = 90) {
  const raw = String(prompt?.message || "").replace(/\s+/g, " ").trim();
  const chars = Array.from(raw);
  const head = chars.length > max ? `${chars.slice(0, max).join("")}…` : raw;
  return head || "（无说明）";
}

/* 表单控件输入事件取值（textarea / text-field 的 target.value） */
export function inputValueOf(e) {
  return e?.target?.value ?? "";
}