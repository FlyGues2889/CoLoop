/* 表单必填项定位：平滑滚动到目标字段并短暂强调，配合弹窗内就地校验使用 */

export function fieldStepOf(field) {
  if (field === "agent") return 1;
  if (field === "title" || field === "category" || field === "goal" || field === "acceptance") return 0;
  return 0;
}

export function flashElement(el, className = "field-attention", duration = 1800) {
  if (!el) return;
  el.classList.remove(className);
  /* 强制重排，保证连续触发时动画会重新播放 */
  void el.offsetWidth;
  el.classList.add(className);
  clearTimeout(el.__coloopFlashTimer);
  el.__coloopFlashTimer = setTimeout(() => {
    el.classList.remove(className);
    el.__coloopFlashTimer = null;
  }, duration);
}

export function revealFormField(root, field) {
  if (!root || !field) return false;
  const item = [...root.querySelectorAll("[data-task-field]")].find(
    (el) => el.dataset.taskField === field
  );
  if (!item) return false;
  const reduce = typeof window !== "undefined" &&
    window.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches;
  item.scrollIntoView({
    behavior: reduce ? "auto" : "smooth",
    block: "center",
    inline: "nearest",
  });
  flashElement(item, "field-attention", 1800);
  const control = item.querySelector(".form-ta, .form-input");
  if (control && typeof control.focus === "function") {
    try {
      control.focus({ preventScroll: true });
    } catch (_) {
      /* 旧内核不支持 preventScroll 时忽略，保持滚动结果优先 */
    }
  }
  return true;
}