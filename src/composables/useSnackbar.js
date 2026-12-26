import { markRaw, reactive } from "vue";

/* 全局单条 Snackbar：同一时间只展示一条，新消息直接替换旧消息（M3 feedback：不要堆叠）。
   状态驱动 App.vue 里的反馈：普通消息用 <m3e-snackbar>，错误 / 警告锚定在触发控件附近，
   留在主题树内才拿得到 --md-sys-* 令牌。 */
export const snackState = reactive({ current: null });

let seq = 0;

/* 记住最近操作的控件，错误 / 警告默认贴着它展示；异步返回时原控件已卸载则回退更早的可见控件 */
const anchorHistory = [];
const ANCHOR_SELECTOR =
  "button, m3e-button, m3e-icon-button, m3e-fab, m3e-dropdown, m3e-switch, m3e-radio, m3e-checkbox, [role='button'], a, input, textarea, select, label, m3e-list-item";

function rememberAnchor(target) {
  const el = target?.closest?.(ANCHOR_SELECTOR) || target;
  if (!el || el.nodeType !== 1) return;
  const idx = anchorHistory.indexOf(el);
  if (idx >= 0) anchorHistory.splice(idx, 1);
  anchorHistory.push(el);
  if (anchorHistory.length > 8) anchorHistory.shift();
}

if (typeof document !== "undefined") {
  document.addEventListener("pointerdown", (e) => rememberAnchor(e.target), true);
  document.addEventListener("click", (e) => rememberAnchor(e.target), true);
  document.addEventListener(
    "keydown",
    (e) => {
      if (e.key === "Enter" || e.key === " ") rememberAnchor(document.activeElement);
    },
    true
  );
}

function activeAnchor() {
  if (typeof document === "undefined") return null;
  for (let i = anchorHistory.length - 1; i >= 0; i--) {
    const el = anchorHistory[i];
    if (el?.isConnected && el.getClientRects().length) return el;
  }
  const a = document.activeElement;
  if (a && a !== document.body && a.isConnected && a.getClientRects().length) return a;
  return null;
}

function toMessage(err) {
  if (err == null) return "";
  if (typeof err === "string") return err.trim();
  if (typeof err.message === "string") return err.message.trim();
  return String(err).trim();
}

export function showSnackbar(message, { duration, kind = "info", anchor = null } = {}) {
  const text = toMessage(message);
  if (!text) return;
  seq += 1;
  const anchorEl = anchor || (kind === "info" ? null : activeAnchor());
  snackState.current = {
    id: seq,
    message: text,
    kind,
    anchor: anchorEl ? markRaw(anchorEl) : null,
    // 无操作按钮的反馈自动消失；4–10 秒区间内按文本长度取值。
    duration: duration ?? Math.min(10000, Math.max(4600, 4200 + text.length * 18)),
  };
}

export function showError(err, options) {
  showSnackbar(toMessage(err) || "操作失败", {
    ...options,
    kind: "error",
    anchor: options?.anchor || activeAnchor(),
  });
}

export function showWarning(message, options) {
  showSnackbar(message, {
    ...options,
    kind: "warn",
    anchor: options?.anchor || activeAnchor(),
  });
}

export function dismissSnackbar() {
  snackState.current = null;
}
