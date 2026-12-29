import { warmPageCaches } from "./useInvokeCache.js";

/* 空闲时预热其它分页的数据缓存：不阻塞首屏，首次切页也能直接出内容；卸载时清掉定时器 */
export function useWarmCaches(getRoot) {
  let warmTimer = 0;
  let warmIdle = 0;
  function scheduleWarmCaches() {
    const run = () => {
      warmTimer = 0;
      warmIdle = 0;
      warmPageCaches(getRoot());
    };
    if (typeof window !== "undefined" && typeof window.requestIdleCallback === "function") {
      warmIdle = window.requestIdleCallback(run, { timeout: 2000 });
    } else {
      warmTimer = setTimeout(run, 600);
    }
  }
  function cleanup() {
    if (warmTimer) clearTimeout(warmTimer);
    if (warmIdle && typeof window.cancelIdleCallback === "function") window.cancelIdleCallback(warmIdle);
  }
  return { scheduleWarmCaches, cleanup };
}
