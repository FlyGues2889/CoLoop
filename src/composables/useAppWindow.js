import { ref } from "vue";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { hasOpenModalDialog } from "../components/AppDialog.vue";

/* 自制标题栏：窗口最小化 / 最大化 / 关闭，以及模态弹窗打开时标题栏事件的兜底转发。
   浏览器环境（inTauri=false）不渲染窗口按钮，也不调用窗口 API。 */
export function useAppWindow(inTauri) {
  const appWindow = (() => {
    try {
      return getCurrentWindow();
    } catch (_) {
      return null;
    }
  })();
  const maximized = ref(false);

  async function syncMaximized() {
    if (!appWindow) return;
    try {
      maximized.value = await appWindow.isMaximized();
    } catch (_) { }
  }

  async function minimizeWin() {
    try {
      await appWindow?.minimize();
    } catch (e) {
      console.error(e);
    }
  }

  async function toggleMaxWin() {
    try {
      await appWindow?.toggleMaximize();
      await syncMaximized();
    } catch (e) {
      console.error(e);
    }
  }

  async function closeWin() {
    try {
      await appWindow?.close();
    } catch (e) {
      console.error(e);
    }
  }

  /* ---- 模态弹窗打开时标题栏仍可拖动 / 操作 ----
     m3e-dialog 走 <dialog>.showModal()，打开期间对话框以外的文档内容全部 inert：
     标题栏虽然可见（scrim 从标题栏下沿开始），但 DOM 事件到不了它的按钮与拖动区。
     这里在 document 捕获阶段兜底：模态弹窗打开且按在标题栏区域内时，按坐标转成
     拖动窗口 / 最小化 / 最大化 / 关闭。弹窗未打开时完全不介入。 */
  const titlebarEl = ref(null);
  const WIN_BTN_W = 46; // 与 .win-btn 宽度一致
  function onTitlebarPointerDownWhenModal(e) {
    if (e.button !== 0 || !hasOpenModalDialog()) return;
    const bar = titlebarEl.value;
    if (!bar) return;
    const rect = bar.getBoundingClientRect();
    if (
      e.clientY < rect.top ||
      e.clientY >= rect.bottom ||
      e.clientX < rect.left ||
      e.clientX > rect.right
    ) {
      return;
    }
    const path = typeof e.composedPath === "function" ? e.composedPath() : [];
    /* 事件本来就落在标题栏或弹窗内（非 inert 情况）：交给正常路径，不重复处理 */
    if (path.includes(bar) || path.some((n) => n && n.tagName === "DIALOG")) return;
    e.preventDefault();
    e.stopPropagation();
    const fromRight = rect.right - e.clientX;
    if (inTauri && fromRight <= WIN_BTN_W * 3) {
      if (fromRight <= WIN_BTN_W) closeWin();
      else if (fromRight <= WIN_BTN_W * 2) toggleMaxWin();
      else minimizeWin();
      return;
    }
    try {
      appWindow?.startDragging?.();
    } catch (_) { }
  }

  return {
    appWindow, maximized, syncMaximized, minimizeWin, toggleMaxWin, closeWin,
    titlebarEl, onTitlebarPointerDownWhenModal,
  };
}
