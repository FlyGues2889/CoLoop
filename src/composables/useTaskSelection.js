import { reactive, ref, computed, watch, unref, onMounted, onUnmounted } from "vue";

/* 任务选择模式（每个列表实例一份）：
   - 进入方式：点击「多选」、Ctrl/Meta+点击行、Shift+点击行、右键「多选…」
   - 选择模式下普通点击切换选中，Shift+点击按锚点范围选择，Ctrl/Meta 同普通点击
   - 集合被裁剪为空（筛选/数据变化）或切范围时自动退出
   - 返回值整体 reactive：selection.active 等可直接在模板与 JS 中读取（已解包） */
export function useTaskSelection({ visible = () => [], scope = null, idOf = (x) => (typeof x === "string" ? x : x?.id) } = {}) {
  const active = ref(false);
  const selected = ref(new Set());
  const anchorId = ref("");

  const visibleIds = computed(() => {
    const list = (typeof visible === "function" ? visible() : unref(visible)) || [];
    const out = [];
    for (const x of list) {
      const id = idOf(x);
      if (id != null && id !== "") out.push(id);
    }
    return out;
  });

  const count = computed(() => selected.value.size);

  const selectedIds = computed(() => [...selected.value]);

  /* 按当前可见顺序排列的已选 id（批量执行与确认弹窗按此顺序） */
  const orderedSelectedIds = computed(() => {
    const set = selected.value;
    const seen = new Set();
    const out = [];
    for (const id of visibleIds.value) {
      if (set.has(id)) { out.push(id); seen.add(id); }
    }
    for (const id of set) if (!seen.has(id)) out.push(id);
    return out;
  });

  const allSelected = computed(() =>
    visibleIds.value.length > 0 && visibleIds.value.every((id) => selected.value.has(id))
  );

  const someSelected = computed(() => count.value > 0 && !allSelected.value);

  function isSelected(id) {
    return selected.value.has(id);
  }

  function enter(ids = [], anchor = "") {
    const list = (Array.isArray(ids) ? ids : [ids]).filter((x) => x != null && x !== "");
    active.value = true;
    selected.value = new Set(list);
    anchorId.value = anchor || list[0] || "";
  }

  function enterAndSelect(id) {
    enter([id], id);
  }

  function exit() {
    active.value = false;
    if (selected.value.size) selected.value = new Set();
    anchorId.value = "";
  }

  function toggle(id, { keepActive = false } = {}) {
    if (id == null || id === "") return;
    const next = new Set(selected.value);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    selected.value = next;
    anchorId.value = id;
    if (!next.size && !keepActive) exit();
  }

  function selectRange(targetId, additive = true) {
    const order = visibleIds.value;
    const b = order.indexOf(targetId);
    if (b < 0) return;
    const a = anchorId.value ? order.indexOf(anchorId.value) : -1;
    const from = a < 0 ? b : Math.min(a, b);
    const to = a < 0 ? b : Math.max(a, b);
    const next = additive ? new Set(selected.value) : new Set();
    for (let i = from; i <= to; i++) next.add(order[i]);
    active.value = true;
    selected.value = next;
    if (!anchorId.value) anchorId.value = targetId;
    if (!next.size) exit();
  }

  function selectAll() {
    if (!visibleIds.value.length) { exit(); return; }
    active.value = true;
    selected.value = new Set(visibleIds.value);
    if (!anchorId.value) anchorId.value = visibleIds.value[0];
  }

  function toggleAll() {
    if (allSelected.value) exit();
    else selectAll();
  }

  function clear() {
    exit();
  }

  function prune() {
    if (!active.value) return;
    const valid = new Set(visibleIds.value);
    const next = new Set();
    let changed = false;
    for (const id of selected.value) {
      if (valid.has(id)) next.add(id);
      else changed = true;
    }
    if (changed) {
      selected.value = next;
      if (!next.size) { exit(); return; }
    }
    if (!anchorId.value || !valid.has(anchorId.value)) {
      anchorId.value = next.size ? [...next][0] : "";
    }
  }

  /* 行点击统一入口：返回 true 表示已按选择语义处理；false 表示应按常态打开/选中该行 */
  function handleClick(id, ev = {}) {
    if (ev.shiftKey) {
      if (!active.value) { enter([id], id); return true; }
      selectRange(id, true);
      return true;
    }
    if (ev.ctrlKey || ev.metaKey) {
      if (!active.value) { enter([id], id); return true; }
      toggle(id);
      return true;
    }
    if (active.value) {
      toggle(id);
      return true;
    }
    return false;
  }

  /* 右键目标：选择模式下右键已选中的行且选中数 > 1 → 批量菜单；否则单条菜单 */
  function contextTarget(id) {
    if (active.value && selected.value.has(id) && selected.value.size > 1) return "batch";
    return "single";
  }

  function onKeydown(e) {
    if (!active.value || e.key !== "Escape" || e.defaultPrevented) return;
    const t = e.target;
    if (t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.isContentEditable)) return;
    // 弹窗或右键菜单打开时让它们优先关闭
    if (document.querySelector("m3e-dialog[open], m3e-menu:popover-open")) return;
    e.preventDefault();
    e.stopPropagation();
    exit();
  }

  onMounted(() => document.addEventListener("keydown", onKeydown, true));
  onUnmounted(() => document.removeEventListener("keydown", onKeydown, true));

  if (scope) {
    watch(
      () => (typeof scope === "function" ? scope() : unref(scope)),
      () => exit()
    );
  }

  watch(visibleIds, () => prune(), { deep: false });

  return reactive({
    active,
    selected,
    anchorId,
    visibleIds,
    count,
    selectedIds,
    orderedSelectedIds,
    allSelected,
    someSelected,
    isSelected,
    enter,
    enterAndSelect,
    exit,
    toggle,
    selectRange,
    selectAll,
    toggleAll,
    clear,
    prune,
    handleClick,
    contextTarget,
  });
}