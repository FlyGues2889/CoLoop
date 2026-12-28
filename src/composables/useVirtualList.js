import { ref, computed, reactive, watch, onMounted, onUnmounted } from "vue";

/* 轻量自实现虚拟列表：按实测行高（含列表段间距）维护前缀和来定位窗口，上下用占位块撑起滚动条。
   - 行高不按固定估值硬算：每行渲染后由 ResizeObserver 回填真实占位高度，没渲染过的行才用 estimate；
     占位总高随实测收敛而不是随滚动位置跳变（固定估值与真实行高不等长会让滚动条来回抖动）。
   - 数据源同序追加（加载更多 / 状态刷新）保持滚动位置；筛选 / 搜索 / 排序换了集合才回到顶部，
     并同时重置 DOM scrollTop，避免状态与真实滚动位置脱节。
   - 多选 / 右键 / 筛选 / 排序仍由外层数据层提供，这里只负责裁剪渲染集合与占位高度。 */
export function useVirtualList({ source, estimate = 84, overscan = 6, initialHeight = 600 }) {
  const containerEl = ref(null);
  const scrollTop = ref(0);
  const viewportHeight = ref(initialHeight);
  /* id -> 该行占位高度（行高 + 段间距）；reactive Map 让 offsets 随实测更新 */
  const steps = reactive(new Map());
  const rowEls = new Map();
  let ro = null;
  let gap = 0;

  const keyOf = (item) => (item && typeof item === "object" ? item.id : item);
  const stepOf = (item) => {
    const step = steps.get(keyOf(item));
    return step > 0 ? step : estimate;
  };

  const offsets = computed(() => {
    const list = source.value || [];
    const out = new Array(list.length + 1);
    let acc = 0;
    out[0] = 0;
    for (let i = 0; i < list.length; i++) {
      acc += stepOf(list[i]);
      out[i + 1] = acc;
    }
    return out;
  });

  /* 二分找 y 落在哪一行（offsets[i] <= y < offsets[i + 1]） */
  function indexAt(y) {
    const off = offsets.value;
    let lo = 0;
    let hi = Math.max(0, off.length - 2);
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (off[mid] <= y) lo = mid;
      else hi = mid - 1;
    }
    return lo;
  }

  const startIndex = computed(() => Math.max(0, indexAt(scrollTop.value) - overscan));
  const endIndex = computed(() =>
    Math.min(source.value.length, indexAt(scrollTop.value + viewportHeight.value) + 1 + overscan)
  );
  const visibleItems = computed(() => source.value.slice(startIndex.value, endIndex.value));
  const topPad = computed(() => offsets.value[startIndex.value] || 0);
  const bottomPad = computed(() => {
    const off = offsets.value;
    return Math.max(0, (off[off.length - 1] || 0) - (off[endIndex.value] || 0));
  });

  function onScroll(e) {
    scrollTop.value = e.target.scrollTop;
  }

  function readGap() {
    const host = containerEl.value;
    if (!host) return;
    const list = host.querySelector(".task-list");
    if (list) gap = parseFloat(getComputedStyle(list).rowGap) || 0;
  }

  function measureContainer() {
    if (containerEl.value && containerEl.value.clientHeight > 0) {
      viewportHeight.value = containerEl.value.clientHeight;
    }
    readGap();
  }

  function measureRow(el) {
    const key = rowEls.get(el);
    if (key === undefined || !el.isConnected) return;
    const h = el.getBoundingClientRect().height;
    if (!h) return;
    const step = Math.round((h + gap) * 100) / 100;
    if (Math.abs((steps.get(key) || 0) - step) > 0.5) steps.set(key, step);
  }

  /* 模板 :ref="(el) => bindRow(el, t.id)"：行挂载后登记并量高；已离开 DOM 的旧引用顺手清掉 */
  function bindRow(el, key) {
    if (!el) return;
    rowEls.set(el, key);
    if (ro) ro.observe(el);
    for (const old of rowEls.keys()) {
      if (!old.isConnected) {
        if (ro) ro.unobserve(old);
        rowEls.delete(old);
      }
    }
    measureRow(el);
  }

  function scrollToTop() {
    scrollTop.value = 0;
    if (containerEl.value) containerEl.value.scrollTop = 0;
  }

  onMounted(() => {
    measureContainer();
    if (typeof ResizeObserver !== "undefined") {
      ro = new ResizeObserver((entries) => {
        for (const entry of entries) {
          if (entry.target === containerEl.value) measureContainer();
          else measureRow(entry.target);
        }
      });
      if (containerEl.value) ro.observe(containerEl.value);
      for (const el of rowEls.keys()) ro.observe(el);
    }
  });

  onUnmounted(() => {
    if (ro) ro.disconnect();
    rowEls.clear();
  });

  /* 数据源变化：同序追加（加载更多 / 刷新同一条）保持滚动；头部变了或集合变短才回到顶部 */
  const ids = computed(() => (source.value || []).map(keyOf));
  watch(ids, (now, prev) => {
    if (prev && prev.length && now.length >= prev.length && now[0] === prev[0]) return;
    scrollToTop();
  });

  return { containerEl, visibleItems, topPad, bottomPad, onScroll, startIndex, endIndex, bindRow, scrollToTop };
}