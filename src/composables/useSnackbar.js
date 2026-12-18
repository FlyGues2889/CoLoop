import { reactive } from "vue";

/* 全局单条 Snackbar：同一时间只展示一条，新消息直接替换旧消息（M3 feedback：不要堆叠）。 */
export const snackState = reactive({ current: null });

let timer = null;
let seq = 0;

function toMessage(err) {
  if (err == null) return "";
  if (typeof err === "string") return err.trim();
  if (typeof err.message === "string") return err.message.trim();
  return String(err).trim();
}

export function showSnackbar(message, { duration } = {}) {
  const text = toMessage(message);
  if (!text) return;
  clearTimeout(timer);
  seq += 1;
  const id = seq;
  snackState.current = { id, message: text };
  // 无操作按钮的 Snackbar 自动消失；4–10 秒区间内按文本长度取值。
  const ms = duration ?? Math.min(10000, Math.max(4600, 4200 + text.length * 18));
  timer = setTimeout(() => {
    if (snackState.current?.id === id) snackState.current = null;
  }, ms);
}

export function showError(err, options) {
  showSnackbar(toMessage(err) || "操作失败", options);
}

export function dismissSnackbar() {
  clearTimeout(timer);
  timer = null;
  snackState.current = null;
}