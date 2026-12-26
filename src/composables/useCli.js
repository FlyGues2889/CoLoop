import { showSnackbar, showWarning } from "./useSnackbar.js";

/* CLI 状态中心的前端共用映射与小工具 */

export const SOURCE_LABEL = {
  env: "环境变量指定",
  custom: "手动指定",
  detected: "自动发现",
  default: "默认路径",
};

export const AUTH_LABEL = {
  ok: "已登录",
  missing: "未登录",
  unknown: "由 CLI 管理",
  error: "查询失败",
};

export const AUTH_TONE = {
  ok: "ok",
  missing: "warn",
  unknown: "neutral",
  error: "warn",
};

export const CHECK_LABEL = {
  ok: "可控",
  failed: "未通过",
  expired: "已过期",
  unchecked: "未自检",
};

export const CHECK_TONE = {
  ok: "ok",
  failed: "bad",
  expired: "warn",
  unchecked: "neutral",
};

/* Agent 卡片右上角的状态：自检进行中优先，其次按安装/自检/认证综合 */
export function primaryState(s, busy = false) {
  if (busy) return { tone: "accent", text: "自检中" };
  if (!s.exists) return { tone: "neutral", text: "未安装" };
  if (s.check_state === "failed") return { tone: "bad", text: "未通过" };
  if (s.check_state === "expired") return { tone: "warn", text: "已过期" };
  if (s.check_state === "ok") {
    return s.auth_state === "missing"
      ? { tone: "warn", text: "待登录" }
      : { tone: "ok", text: "可控" };
  }
  return { tone: "neutral", text: "未自检" };
}

export function versionText(s) {
  if (!s) return "";
  if (s.version) return s.version;
  if (!s.exists) return "未安装";
  return s.version_error || "版本未知";
}

export function sourceText(s) {
  if (!s) return "";
  if (s.source === "env" && s.bin !== s.default_bin) return SOURCE_LABEL.env;
  if (s.custom_bin) return SOURCE_LABEL.custom;
  if (s.source === "detected") return SOURCE_LABEL.detected;
  return SOURCE_LABEL.default;
}

export function modelText(s) {
  return s?.model || "";
}

export async function copyText(text) {
  if (!text) return false;
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch (_) {}
  try {
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand("copy");
    ta.remove();
    return ok;
  } catch (_) {
    return false;
  }
}

/* 重置结果提示：按 logout_state（done / partial / none / failed / unsupported）生成统一的文案 */
export function resetOutcome(display, rep) {
  const st = rep?.logout_state;
  const details = (rep?.logout || []).filter(Boolean).join("；");
  if (st === "done") {
    return { ok: true, text: `${display} 已退出并重置，请重新登录后自检` };
  }
  if (st === "none") {
    return { ok: true, text: `${display} 已重置，请重新自检` };
  }
  if (st === "unsupported") {
    return { ok: true, text: `${display} 已重置，请重新自检` };
  }
  if (st === "partial") {
    return {
      ok: false,
      text: `${display} 已重置，但部分登录凭据退出失败：${details || "请手动检查登录状态"}`,
    };
  }
  return {
    ok: false,
    text: `${display} 已重置，但退出登录未完成：${details || "请手动退出登录"}`,
  };
}

export async function copyWithToast(text, okMsg = "已复制") {
  const ok = await copyText(text);
  if (ok) showSnackbar(okMsg);
  else showWarning("复制失败，请手动选择文本复制");
  return ok;
}
