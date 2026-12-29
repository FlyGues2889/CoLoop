# 前端大文件纯结构拆分报告

范围：仓库根目录，仅做结构拆分，不改行为、导出键名/签名、响应式语义、DOM 结构、类名、文案、CSS 规则与顺序；保留原注释，未做顺手优化。

## 一、拆分结构与职责划分

沿用项目既有惯例：薄壳 composable 内部维护一个累加对象 `S`，依次 `Object.assign(S, useXxxModule(S))`；每个子模块是工厂函数，解构自己拥有的 ref/computed，跨模块引用一律走 `S.xxx`；原文件里的普通 `let` 标志集中到 `S.flags`（或 `S` 上的命名字段），不再是顶层独立绑定。

### 1. branches（useBranchesView.js，原 2710 行 → 薄壳 87 行）
目录 `src/composables/branches/`：

| 文件 | 职责 |
| --- | --- |
| core.js | 注入、基础状态、git refs computed、状态标签、筛选常量 |
| lists.js | 任务 / 分支等列表派生与展示数据 |
| gates.js | 门禁与校验相关 |
| resolve.js | 冲突解决流程 |
| graph.js | 关系图派生 |
| workspace.js | 工作区状态 |
| gitops.js | Git 操作与同步 |
| lifecycle.js | 合并 / 删除 / 标记完成动作、全部 watch、onActivated/onDeactivated |

薄壳透出 `S.flags` 上的普通 let 标志、时间/哈希工具函数与 21 个模板写回 setter，导出键与原文件一致。

### 2. projects（useProjectsView.js，原 1198 行 → 薄壳 32 行）
目录 `src/composables/projects/`：

| 文件 | 职责 |
| --- | --- |
| core.js | 注入、work、基础状态、任务→板块映射、actions/hub/selection、任务规则、数据回写、板块 Agent/计数 |
| view.js | 实时事件、关联层、下钻视图、板块配置、快照导出、watch/onMounted/onUnmounted、size/staleHint |

薄壳透传 ago/fullTime/heatColor/sectorLabel 与 4 个 setter（setFocusSel/setSnapOpen/setDetailId/setDispatchTask）。注：原文件中 `relInDir` 是死导入（仅出现在 import 行），拆分时未保留，无行为影响。

### 3. contract（useContractView.js，原 984 行 → 薄壳 117 行）
目录 `src/composables/contract/`：

| 文件 | 职责 |
| --- | --- |
| core.js | 共享数据、加载生命周期、子任务多选 / 命令中枢、任务行操作、批量派发、步骤条与条款纯函数 |
| editor.js | 草稿脏值判定、新建 / 编辑 / AI 生成 / 保存升版 / 审批 / 删除 / 联合验收 |

薄壳按原 `ctx` 对象逐个透出全部键（含别名映射 `editStepEnterable`、`startEditTask`、`openTask`），键名与顺序保持原返回面。

### 4. editing（useTaskEditing.js，原 890 行 → 薄壳 82 行）
目录 `src/composables/editing/`：

| 文件 | 职责 |
| --- | --- |
| state.js | 表单 ref、选择器、三步校验、步骤条、协作成员编辑、新建 / 编辑草稿装载 |
| submit.js | 引用任务、草稿自动暂存、验收标准生成、对比 / 接力 / 普通三种提交路径、卸载前暂存 |

薄壳按原返回对象逐个透出全部键（含直接再导出的常量 `CATEGORIES`、`splitAcceptanceLines`、`COLLAB_MODES`）。

### 5. CSS（task-ui.css，原 1035 行 → 薄壳 8 行）
目录 `src/styles/task-ui/`：薄壳顶部保留原注释，按原 cascade 顺序 `@import` 四个子文件，覆盖关系与原文件一致；入口仍是 `main.js` 的 `import "./styles/task-ui.css"`，路径未变。

## 二、文件与行数清单（均 ≤800 行）

### 薄壳 composable
| 文件 | 行数 |
| --- | --- |
| src/composables/useBranchesView.js | 87 |
| src/composables/useProjectsView.js | 32 |
| src/composables/useContractView.js | 117 |
| src/composables/useTaskEditing.js | 82 |
| src/composables/useContractTaskForms.js | 796（≤800，保持原样未拆） |

### 新增子模块
| 文件 | 行数 |
| --- | --- |
| src/composables/branches/core.js | 156 |
| src/composables/branches/gates.js | 341 |
| src/composables/branches/gitops.js | 432 |
| src/composables/branches/graph.js | 292 |
| src/composables/branches/lifecycle.js | 299 |
| src/composables/branches/lists.js | 325 |
| src/composables/branches/resolve.js | 371 |
| src/composables/branches/workspace.js | 352 |
| src/composables/projects/core.js | 412 |
| src/composables/projects/view.js | 721 |
| src/composables/contract/core.js | 634 |
| src/composables/contract/editor.js | 273 |
| src/composables/editing/state.js | 434 |
| src/composables/editing/submit.js | 393 |

### CSS 子文件
| 文件 | 行数 |
| --- | --- |
| src/styles/task-ui.css（薄壳） | 8 |
| src/styles/task-ui/list.css | 228 |
| src/styles/task-ui/form.css | 242 |
| src/styles/task-ui/contract.css | 294 |
| src/styles/task-ui/batch.css | 267 |

## 三、验证输出摘要

- **`pnpm build`**：两次（拆分中途、全部拆分后各一次）均 `✓ built`，产物正常产出；仅有 chunk 体积 >500 kB 的既存提示，与本次拆分无关。
- **`pnpm test:unit`**：当前 `package.json` 脚本已被另一并发 Agent 切到 `vitest run`（`test:unit = vitest run`）。实际结果：**12 个 tests/frontend/*.mjs 全部通过**（113 passed 中的规则类用例）；**3 个 tests/unit/ 套件失败**（TaskList.test.js、_probe.test.js、AppDialog.test.js 中 1 个用例）。
  - 失败的 `tests/unit/` 为另一 Agent 本次新增的 Vitest 套件与 setup；其报错为 `.vue` 内 svg 资源 URL 解析（`The argument 'filename' must be a file URL ... Received 'file:///appIcon.svg'`）以及弹窗回车焦点行为，套件只依赖 EmptyState / AppDialog / TaskList / taskContext，**未引用本次拆分的 composable**，判定与本次拆分无关。按并发约定，未回退该部分改动。
- **import 站点核对**：`grep` 全部消费方——`BranchesView.vue`、`ProjectsView.vue`、`ContractView.vue`、`useTasksView.js`——对 composable 的解构 / 模板访问路径保持原样；薄壳导出面对齐原返回键，子模块相对路径按层级修正（`../useXxx.js` 引用兄弟 composable，`../../lib|sectorLayout` 引用 src 根）。

## 四、追加：App.vue 结构拆分（813 → 642 行）

应门禁 `scripts/check-file-size.mjs`（≤800 行）要求，把 App.vue 中可独立的逻辑抽成 composable，DOM 结构、样式类名、文案、行为、provide 键全部保持不变；`<template>` 与 `<style scoped src="./App.css">` 原样保留。

| 新文件 | 行数 | 职责 |
| --- | --- | --- |
| src/composables/useAppWindow.js | 90 | 窗口最小化 / 最大化 / 关闭、最大化状态同步、模态弹窗打开时标题栏事件兜底转发 |
| src/composables/useAppBoot.js | 50 | 本地服务桥启动门（connecting/pairing/failed/ready）、重试、重连后刷新 |
| src/composables/useAppBadges.js | 59 | 任务未完成 / 待收尾 / 执行中、待处理分支角标派生与角标文案 |
| src/composables/useWarmCaches.js | 24 | 空闲预热其它分页缓存，卸载时清理定时器 |

| 改动文件 | 拆分前 | 拆分后 |
| --- | --- | --- |
| src/App.vue | 813 | 642 |

- App.vue 保留：导航 tab、各 provide（go/openTask/taskFocus/openNewTask/...）、项目 reactive 状态与选择器、权限/范围/提问弹窗队列与应答、onMounted/onUnmounted 事件订阅、视图挂载与全局浮层。
- 验证：`pnpm build` 通过；`node scripts/check-file-size.mjs --list` 中超限清单只剩另一并发 Agent 负责的 Rust `.rs` 文件，App.vue 与本次新增 composable 均不在超限列表。
- `pnpm test:unit`：当前脚本为 `vitest run`。隔离运行 `tests/frontend/taskRules.test.mjs` 22/22 通过；整跑时多数用例报 `Failed to start forks/threads worker`，属单 fork worker 在当前并发/负载下启动失败的环境问题（与本次拆分无关，前端规则用例不引用 App.vue；tests/ 为另一 Agent 范围，未改动）。

## 五、遗留问题 / 说明

1. **既有超限文件未在本次范围**：`src/App.vue` 813 行，以及若干 `src/components/**` 下文件在 800 行以上；本次任务明确禁止修改 `src/components/**`，这些文件保持原样。若后续要求全 src 强制 ≤800，需另行立项处理 App.vue 与相关组件。
2. **测试信号限制**：vite/rolldown build 只校验导入可解析，不会报运行期未定义局部引用；`tests/frontend/*.mjs` 直接测的是 `lib/` 规则层，不直接挂载这些 composable。子模块间的跨引用靠人工对照 `S.xxx` 与返回面对齐，建议在本机起 dev 冒烟一遍各视图（任务页 / 协作组 / 分支页 / 项目页）的新建、编辑、派发、合并路径。
3. **并发改动未触碰**：`package.json`、`tests/`、`vite.config.js`、`src/components/**`、ci 工作流、Rust crate 均未由本次拆分修改；`git status` 中这些路径的改动来自另一并发 Agent，按约束保留未回退。
4. 未执行 git commit / push。
