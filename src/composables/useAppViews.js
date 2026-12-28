import { defineAsyncComponent, h, inject } from "vue";
import PageSkeleton from "../components/PageSkeleton.vue";
import TasksView from "../components/TasksView.vue";

/* 非首屏视图按需加载：组件体与各自子树在首次进入对应分页时才拉取，
   加载期间用与页面布局一致的骨架屏占位；模块解析完成后异步组件会被缓存，
   再次切回该分页直接渲染，不会重复请求。
   两层兜底：
   1) 这里只负责「加载」阶段——动态 import 失败时给出错误占位与重试；
   2) 组件加载成功后的 setup / render / 生命周期异常由 App.vue 外层的 ViewErrorBoundary 捕获，
      不让单个分页的运行时异常变成整块内容区白屏。 */
function skeletonView(variant) {
  return {
    name: "AsyncViewSkeleton",
    setup() {
      return () => h(PageSkeleton, { variant });
    },
  };
}
function errorView(title) {
  return {
    name: "AsyncViewError",
    setup() {
      /* 由 ViewErrorBoundary provide：重试会换 key 重启当前分页，异步组件重新拉取模块 */
      const retry = inject("viewBoundaryRetry", null);
      return () =>
        h("div", { class: "async-view-error", role: "alert" }, [
          h("span", { class: "material-symbols-rounded", "aria-hidden": "true" }, "error"),
          h("span", null, `${title}加载失败`),
          retry
            ? h(
                "button",
                { type: "button", class: "async-view-error-retry", onClick: () => retry() },
                "重试"
              )
            : null,
        ]);
    },
  };
}
function asyncView(loader, variant, title) {
  return defineAsyncComponent({
    loader,
    loadingComponent: skeletonView(variant),
    errorComponent: errorView(title || "页面"),
    delay: 0,
  });
}

export function useAppViews() {
  const VIEWS = {
    map: asyncView(() => import("../components/ProjectsView.vue"), "map", "地图"),
    tasks: TasksView,
    contracts: asyncView(() => import("../components/ContractView.vue"), "contracts", "协作组"),
    agents: asyncView(() => import("../components/AgentsView.vue"), "agents", "Agent"),
    branches: asyncView(() => import("../components/BranchesView.vue"), "branches", "分支"),
    knowledge: asyncView(() => import("../components/KnowledgeView.vue"), "knowledge", "知识库"),
    settings: asyncView(() => import("../components/SettingsView.vue"), "settings", "设置"),
  };
  return { VIEWS };
}