/* Vitest 全局前置：happy-dom 缺少的浏览器 API 补齐最小桩实现。 */

// IntersectionObserver：TaskList 虚拟列表哨兵用它感知加载更多；happy-dom 不实现。
if (typeof globalThis.IntersectionObserver === "undefined") {
  globalThis.IntersectionObserver = class {
    constructor() {}
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}

// ResizeObserver：弹窗 / 虚拟列表实测高度用；happy-dom 不实现。
if (typeof globalThis.ResizeObserver === "undefined") {
  globalThis.ResizeObserver = class {
    constructor() {}
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}

// matchMedia：部分纯逻辑读 prefers-reduced-motion；happy-dom 可能缺失。
if (typeof globalThis.window !== "undefined" && typeof window.matchMedia !== "function") {
  window.matchMedia = (query) => ({
    matches: false,
    media: query,
    addEventListener() {},
    removeEventListener() {},
    addListener() {},
    removeListener() {},
  });
}
