import { reactive } from "vue";

/* 全局单条 Snackbar：同一时间只展示一条，新消息直接替换旧消息（M3 feedback：不要堆叠）。
   统一由 App.vue 的 AppSnackbar 底部居中展示；仅表单 / 弹窗内明确指定了内联错误区域的提示
   走各自的 .inline-error，其余成功 / 失败 / 警告都使用 Snackbar。 */
export const snackState = reactive({ current: null });

let seq = 0;

function toMessage(err) {
  if (err == null) return "";
  if (typeof err === "string") return err.trim();
  if (typeof err.message === "string") return err.message.trim();
  return String(err).trim();
}

export function showSnackbar(message, { duration, kind = "info" } = {}) {
  const text = toMessage(message);
  if (!text) return;
  seq += 1;
  snackState.current = {
    id: seq,
    message: text,
    kind,
    // 无操作按钮的反馈自动消失；4–10 秒区间内按文本长度取值。
    duration: duration ?? Math.min(10000, Math.max(4600, 4200 + text.length * 18)),
  };
}

export function showError(err, options) {
  showSnackbar(toMessage(err) || "操作失败", {
    ...options,
    kind: "error",
  });
}

export function showWarning(message, options) {
  showSnackbar(message, {
    ...options,
    kind: "warn",
  });
}

export function dismissSnackbar() {
  snackState.current = null;
}