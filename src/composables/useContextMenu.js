import { reactive } from "vue";

/* 全局单例右键菜单状态：任意组件调用 openContextMenu(eventOrEl, items) 在鼠标位置或元素下方弹出。
   items 为描述数组：{ key, icon, label, disabled, hint, danger, dividerBefore, header, children, onSelect }。
   header 项用于不可点击的分组标题（例如批量菜单「已选 N 项」）。 */
export const contextMenuState = reactive({
  open: false,
  x: 0,
  y: 0,
  items: [],
  seq: 0,
});

function pointOf(eventOrEl) {
  if (!eventOrEl) return { x: 0, y: 0 };
  if (typeof eventOrEl === "object" && "clientX" in eventOrEl) {
    if (eventOrEl.clientX || eventOrEl.clientY) {
      return { x: eventOrEl.clientX, y: eventOrEl.clientY };
    }
    // 键盘触发（Shift+F10 / 右键菜单键）：没有鼠标坐标，锚到目标元素左下角
    const el = eventOrEl.currentTarget || eventOrEl.target;
    const r = el?.getBoundingClientRect?.();
    if (r) return { x: r.left + Math.min(24, (r.width || 0) / 2), y: r.bottom };
    return { x: 0, y: 0 };
  }
  if (eventOrEl.getBoundingClientRect) {
    const r = eventOrEl.getBoundingClientRect();
    return { x: r.left, y: r.bottom };
  }
  return { x: 0, y: 0 };
}

export function openContextMenu(eventOrEl, items) {
  const list = Array.isArray(items) ? items.filter(Boolean) : [];
  if (!list.length) return;
  const { x, y } = pointOf(eventOrEl);
  contextMenuState.items = list;
  contextMenuState.x = x;
  contextMenuState.y = y;
  contextMenuState.seq += 1;
  contextMenuState.open = true;
}

export function closeContextMenu() {
  contextMenuState.open = false;
  contextMenuState.items = [];
  contextMenuState.seq += 1;
}