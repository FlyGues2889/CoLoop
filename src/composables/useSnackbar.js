import { reactive } from "vue";

/* 全局单条 Snackbar：同一时间只展示一条，新消息直接替换旧消息（M3 feedback：不要堆叠）。
   状态驱动 App.vue 里的 <m3e-snackbar>——留在主题树内才拿得到 --md-sys-* 令牌，
   自动消失交给组件自己的 duration，关闭后由 toggle 事件把状态清空。 */
export const snackState = reactive({ current: null });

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
  seq += 1;
  snackState.current = {
    id: seq,
    message: text,
    // 无操作按钮的 Snackbar 自动消失；4–10 秒区间内按文本长度取值。
    duration: duration ?? Math.min(10000, Math.max(4600, 4200 + text.length * 18)),
  };
}

export function showError(err, options) {
  showSnackbar(toMessage(err) || "操作失败", options);
}

export function dismissSnackbar() {
  snackState.current = null;
}
