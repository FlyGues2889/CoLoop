# 任务列表多选批量操作与右键菜单改造方案（已批准）

> 状态：用户已批准，按本文件一次性实现。项目：`E:\demo\tauri\Coloop`（Tauri + Vue3 + Rust，UI 用 @m3e/web，风格 Material 3）。
> 用户偏好：非最小改动、一次性覆盖所有相关入口、质量优先尽快完成、完成后输出功能清单；UI 遵循项目既有 M3E 风格；全局遮罩必须露出标题栏，弹窗主体不滚动。

## 一、目标与范围

所有「任务条目列表」共用同一套组件和命令层：

1. 点「多选」、`Ctrl/⌘ + 单击`、`Shift + 单击` 或右键菜单「多选…」进入选择模式；进入后条目左侧（leading 槽）才出现复选框，退出即消失，常态不占位。
2. 选择模式下通过「批量操作 ▾」菜单对所选条目批量执行。
3. 每条任务支持右键菜单；右键已选中的行（选中数 > 1）直接弹批量菜单；右键未选中的行只对该行弹单条菜单。
4. 菜单项与执行资格共用一份操作规则，和详情页按钮判断一致。

### 覆盖的全部列表

| # | 位置 | 形态 | 改造 |
|---|---|---|---|
| 1 | 任务页主列表 `src/components/tasks/TaskList.vue`（含「显示协作组任务」混排） | 大区域列表，上方 `TaskToolbar` | 筛选行重排（见二.2）：排序下拉移到状态下拉右侧，右端常驻批量操作按钮区；选择模式行首复选框；完整右键 + 批量 |
| 2 | 协作组详情「任务」页签 `src/components/contracts/ContractDetail.vue` + `ContractTaskRow.vue` | 小区域 `m3e-list`（标题 item + 子任务行） | 标题 item 下**新增一个独立 m3e-list-item 存放操作按钮组**；行首复选框；完整右键 + 批量 |
| 3 | 板块详情弹窗「任务」`src/components/SectorDetailDialog.vue`（目前是一排 task chip） | 小区域 | chip 改成行式任务列表：标题 item「任务 N」→ 操作按钮组 item → 任务行（复选框、状态、Agent、点击打开）；完整右键 + 批量 |
| 4 | 项目地图「执行中任务」条 `src/components/ProjectsView.vue`（liveFirst / `+N` 菜单 / writable-bar） | 状态摘要条 | 接精简右键菜单（打开、查看活动、取消执行、复制编号）；不做多选批量 |
| 5 | 分支页侧栏「历史」任务条目 `src/components/BranchesView.vue`（`it.kind === 'history'`） | 混合列表，已有 `more_vert` 菜单 | 接精简右键菜单，并与现有 `more_vert` 菜单共用一份定义；不做多选 |
| 6 | 任务详情「引用任务」「关联任务」`src/components/tasks/TaskDetail.vue` | 只读引用列表 | 接精简右键菜单（打开、执行组动作、归档、复制）；不做多选 |
| 7 | 引用任务选择器 `TaskRefMenu.vue` / `TaskRefPicker.vue` | 已是 `m3e-menu-item-checkbox` 多选菜单 | 保持不动 |
| 8 | 协作组左侧契约列表 `src/components/contracts/ContractList.vue` | 契约列表 | 只加单条右键菜单（编辑 / 审批锁定或升版 / 复制名称 / 删除） |
| 9 | `ActivityView.vue`、`KnowledgeView.vue`、`AgentsView.vue` | 会话/知识/Agent，不是任务 | 不纳入 |

## 二、交互规范

### 1. 选择模式与复选框出现时机

- **常态**：列表项不显示复选框、不占位，点击行行为保持现状（打开详情/打开任务）。
- **进入选择模式**（四选一）：
  - 点操作区的「多选」按钮；
  - `Ctrl/⌘ + 单击` 某行（以该行勾选进入）；
  - `Shift + 单击` 某行（按锚点范围选择，无锚点则选中该行）；
  - 右键菜单里的「多选…」。
- **进入后**：所有任务行 leading 槽（行最左）出现 `m3e-checkbox`。多行任务行复选框与标题行对齐，单行子任务复选框在行左侧垂直居中。整行可点切换勾选，`Shift + 单击` 范围选择，选中行用 M3E selected/tonal 高亮。
- **退出**：点「退出」、`Esc`、打开某条任务详情/跳转、新建任务、切换项目（协作组还包括切换契约、切页签、切详情 tab）、选中集合被裁剪为空时自动退出。
- 筛选/搜索/排序变化时，选中集合与当前可见集合求交集自动裁剪。
- 全选 = 当前列表全部可见条目（任务页是筛选结果全集 `visible`，不受 `shownTasks` 增量渲染 40 条截断；协作组是当前契约的 `selTasks`）。

### 2. 大区域列表（任务页）工具栏重排

现状 `TaskToolbar.vue` 的 `filter-row` 顺序：

```
[全部][待审批][执行中][待审查] [更多状态▾] [☑ 显示协作组任务] [板块/契约 chip…] ← grow → [排序▾]
```

改为：

```
[全部][待审批][执行中][待审查] [更多状态▾] [排序▾] [☑ 显示协作组任务] [板块/契约 chip…] ← grow → [批量操作区]
```

- **排序下拉移到状态（分类）下拉右侧**：`更多状态▾` 与 `排序▾` 紧挨成一组作为筛选行左簇；`显示协作组任务` 复选框、板块/契约筛选 chip 跟在后面。
- **右端常驻批量操作区**（`TaskSelectionControls`）：
  - 常态：只显示 `[多选]` tonal 按钮；
  - 选择模式：`[已选 2 项] [全选] [批量操作 ▾] [退出]`，与左簇用 `.grow` 撑开对齐到最右；
  - 宽度：`更多状态▾`、`排序▾` 保持紧凑尺寸（当前 112px/132px，可按需收紧）。
- **进度/结果反馈**：筛选行只放按钮。批量执行中或刚结束时，在 `filter-row` 下方临时出现一条细状态条（DetailNotice 风格：`正在批量派发 2/5…` / `已派发 4 个，跳过 1 个`，可展开明细、可关闭），执行完关闭后不占位。不要整行常驻的大 BatchActionBar。
- 窄窗口（`@container stage (max-width: 680px)` 断点）下 `filter-row` 已允许换行：左簇与按钮组各自成行，按钮组仍右对齐。
- 搜索行 `list-tools`（搜索框 + 归档已结束 + 清空已归档）保持不动。

### 3. 小区域 list 的操作按钮组 item

适用于协作组子任务列表、板块详情任务列表：

```
<m3e-list variant="segmented">
  <m3e-list-item> 组内任务 · 3/5 已合并 · 1 待审查 </m3e-list-item>   ← 原标题 item
  <m3e-list-item class="task-ops-item">                                ← 新增操作按钮组 item
      常态：[多选]
      选择模式：[已选 2 项] [全选] [批量操作 ▾] [退出]
      执行中：进度文字/进度条；完成：结果摘要 + 明细展开 + 关闭
  </m3e-list-item>
  <ContractTaskRow ... />                                               ← 任务行
</m3e-list>
```

- item 常驻、高度自适应（覆盖 `m3e-list-item` 默认 44px 固定高度），按钮用 `extra-small`，与列表同宽对齐。
- 协作组顶部原有「批量派发（N）」按钮保持原语义（全部可派发草稿）；选择模式批量菜单里的「派发所选」只作用于选中项，两者走同一个批量执行器。

### 4. 右键菜单

- 全局单例 `AppContextMenu`（挂在 `App.vue`），任意页面调用 `openContextMenu(eventOrEl, items)`：在鼠标位置用 0×0 固定定位虚拟锚点触发 `m3e-menu.show(anchor)`，超出视口自动翻转；`Esc`、点外部、滚动、失焦关闭。
- 行上 `@contextmenu.prevent`；支持键盘 `Shift+F10` / 菜单键锚定到该行。
- 菜单项结构：`{ key, icon, label, hint?, disabledReason?, danger?, dividerBefore?, children? }`，图标统一 Material Symbols，分组用 `m3e-menu-gap`，危险项（删除）error 色放最后。
- 批量菜单顶部带「已选 N 项」不可点抬头。
- 选择模式下右键已选行且选中数 > 1 → 批量菜单；右键未选中的行 → 该行单条菜单，不改变现有选中。
- 注意：`m3e-menu` 的嵌套子菜单用 `m3e-menu-trigger` + 另一个 `m3e-menu` id；菜单宽度/高度 CSS 变量参考 `TaskRefMenu.vue` 的写法。

## 三、菜单项矩阵

### 任务（任务页、板块详情任务行、协作组子任务共用同一注册表）

| 操作 | 适用条件（复用现有规则） | 单条右键 | 批量 |
|---|---|---|---|
| 打开详情 | — | 是 | 否 |
| 编辑 | `canEditTask` | 是（TaskEditDialog） | 否 |
| 主派发动作：派发 / 批准开工 / 重新派发 | `canDispatchTask` 且 `dispatchBlockReason` 为空，动作由 `dispatchActionOf` 决定 | 是（TaskDispatchDialog） | 是（按各自应执行动作走 `confirmDispatch`，保留各自 Agent/模型） |
| 继续会话… | `canResume && canResumeAgent` | 是（TaskResumeDialog） | 否（需要填补充说明） |
| 重新派发… | `useRedispatchFallback && canRedispatch` | 是（TaskRedispatchDialog） | 否（同上） |
| 取消执行 | `status === "running"` | 是 | 是 |
| 合并到主分支 | `status === "review" && branch` | 是（useMergeFlow） | 是（串行 + 预检跳过） |
| 提交 | `status === "review" && branch` | 是 | 是（串行） |
| 标记完成 | `canMarkComplete(status)` | 是 | 是 |
| 权限预设 ▸ | 全部（四档子菜单：`PERMISSION_PRESETS`） | 是 | 是 |
| 归档 / 取消归档 | 归档要求 `status !== "running"` | 是 | 是（`task_archive(ids, archived)` 一次完成） |
| 删除 | `!taskBusy` | 是（现有确认弹窗） | 是（危险确认弹窗） |
| 查看活动 | 有 session | 是 | 否 |
| 复制编号 / 标题 / 分支名 | — | 是 | 仅复制编号（多行分隔） |
| 多选… | — | 是（进入选择模式并勾选该行） | — |

### 协作组子任务

| 操作 | 适用条件 | 单条右键 | 批量 |
|---|---|---|---|
| 打开到任务页 | — | 是 | 否 |
| 编辑子任务 | `canEditTask`（useContractTaskForms） | 是（ContractTaskEditDialog） | 否 |
| 派发 | `status === "draft"` 且满足现有 `batchEligible` 条件 | 是（TaskDispatchDialog） | 是 |
| 重新派发 | `status` 为 `failed` / `terminated` | 是（`redispatchRow`） | 是 |
| 合并 | `status === "review"` 且非 rowBusy | 是（`mergeRow`） | 是（串行 + 预检跳过） |
| 提交 | `status === "review" && branch` | 是 | 是 |
| 标记完成 | `canMarkComplete(status)` | 是 | 是 |
| 权限预设 ▸ | 全部 | 是 | 是 |
| 归档 / 取消归档 | 非 running | 是 | 是 |
| 删除 | 非 rowBusy | 是 | 是（危险确认） |
| 复制编号 / 标题 | — | 是 | 仅复制编号 |

协作组目前没有行内入口的提交、标记完成、归档、删除、权限预设，本次通过右键和批量菜单补齐；后端命令均已有（`task_mark_complete`、`task_commit`、`task_archive`、`task_delete`、`task_delete_many`、`task_set_permission_preset` 等），**不改后端命令与 RPC 契约**（`src/lib/rpcContract.generated.js` 不动）。

### 精简菜单（只读/混合位置）

| 位置 | 菜单项 |
|---|---|
| 板块详情「历史」里的任务条 | 打开任务、查看活动、取消执行、复制编号 |
| 项目地图「执行中任务」条 / `+N` 菜单项 | 打开任务、查看活动、取消执行、复制编号 |
| 任务详情「引用任务」「关联任务」 | 打开任务、主派发动作、取消执行、合并、提交、标记完成、归档、复制编号/标题 |
| 分支页侧栏「历史」任务条目 | 打开任务、主派发动作、取消执行、合并、提交、标记完成、归档、复制编号；与现有 `more_vert` 共用同一份定义 |
| 协作组左侧契约列表 | 编辑、审批锁定 / 升版、复制名称、删除 |

## 四、批量执行机制

1. **资格重算**：点批量菜单时按当前 tasks 快照重新计算每条是否满足条件，分「将执行」「将跳过（附原因）」两组。
2. **确认弹窗** `BatchConfirmDialog`（AppDialog，440–520px，主体不滚动、清单区内部滚动、全局遮罩露出标题栏）：
   - 标题如「批量合并」，摘要 `将执行 4 个，跳过 1 个`；
   - 可执行项列表（标题 + Agent/状态），跳过项折叠显示原因；
   - 删除为 alert 危险态 + 红色确认按钮，写明「不可恢复」及已归档/未归档处理方式。
3. **执行策略**：
   - 原生批量优先：归档/取消归档走 `task_archive`；已归档删除走 `task_delete_many`；
   - 串行：合并、提交、标记完成、取消执行、未归档删除；
   - 并发上限 2–3：派发、重新派发、权限预设；
   - 合并前置逐条 `branch_merge_plan` 预检，冲突或与主工作区脏改动重叠的直接跳过记原因；整批都因「未配置测试门禁」被拦时，确认弹窗显示一次门禁警告，确认后整批带 `allow_unconfigured_gate` 执行。
4. **进度与结果**：每条完成即更新状态条 `已处理 x/N`；执行中批量操作区禁止再次触发，行内按钮由现有 `taskBusy` 自然置忙；结束后展示成功/跳过/失败计数与明细（任务页用筛选行下临时细状态条，小区域列表用操作按钮 item 内状态），关闭后不占位。
5. **失效保护**：批量执行带 token（沿用协作组 `batchToken` 思路）；切换项目、切契约、组件失活/卸载后旧回调不写 UI；各 action 内部自带 sync / rescan 继续生效。

## 五、代码改造清单

### 新增

| 文件 | 职责 |
|---|---|
| `src/composables/useTaskSelection.js` | 选择模式：`active`、选中集合、锚点、进入/退出、toggle/范围选/全选可见、按可见集合裁剪、`Esc`、`Ctrl/⌘/Shift` 点击语义 |
| `src/lib/taskCommands.js` | 操作规则：单条/批量动作定义、适用条件（复用 `taskRules` 等判断）、分组、图标、危险级、批量策略（串行/并发/原生批量）、确认文案 |
| `src/composables/useTaskCommandHub.js` | 页面无关操作中枢：封装 `useTaskActions` + `useMergeFlow` + 归档/删除/权限预设/复制，输出 `singleMenu(task)`、`batchMenu(tasks)`、`runBatch(op, targets)`；任务页、协作组、板块详情各挂一份 |
| `src/composables/useBatchRunner.js` | 批量执行状态机：资格重算 → 确认 → 执行 → 进度 → 结果/明细 → token 失效 |
| `src/composables/useContextMenu.js` | `openContextMenu(eventOrEl, items)`，全局单例菜单状态 |
| `src/components/AppContextMenu.vue` | 全局 `m3e-menu` 宿主：虚拟锚点定位、二级子菜单、分组、危险项样式、键盘与视口处理 |
| `src/components/tasks/TaskSelectCheckbox.vue` | 选择模式下行首复选框（只读展示、统一尺寸、点击穿透规则） |
| `src/components/tasks/TaskSelectionControls.vue` | 操作按钮组本体：常态「多选」/ 选择模式「已选 N 项 · 全选 · 批量操作 ▾ · 退出」/ 进度 / 结果与明细；任务页放筛选行右端 |
| `src/components/tasks/TaskBatchItem.vue` | 小列表用：`m3e-list-item` 包裹 `TaskSelectionControls`，放在标题 item 下方 |
| `src/components/tasks/TaskBatchStatusStrip.vue` | 任务页筛选行下方的临时细状态条（仅执行中/有结果时出现） |
| `src/components/tasks/BatchConfirmDialog.vue` | 批量确认弹窗（可执行/跳过清单、门禁警告、危险态） |

### 修改

| 文件 | 改动 |
|---|---|
| `src/App.vue` | 挂载 `AppContextMenu` |
| `src/components/tasks/TaskToolbar.vue` | 筛选行重排：`更多状态▾` 右侧紧跟 `排序▾`，再接「显示协作组任务」与筛选 chip；`.grow` 后右端放 `TaskSelectionControls`；`filter-row` 下方按需渲染 `TaskBatchStatusStrip`；窄容器保持换行且按钮组右对齐 |
| `src/components/tasks/TaskList.vue` | 选择模式 leading 复选框、`m3e-selection-list` 的 `multi` 动态切换、行点击语义、右键菜单、选中高亮 |
| `src/components/TasksView.vue` | 接入 hub + `useTaskSelection`，组装命令上下文，`openTask`/`startNew`/切项目时退出选择；通过 `TASK_PAGE` 下发（选择状态给 TaskToolbar 与 TaskList 共用） |
| `src/composables/useTasksData.js` | 暴露不弹确认的批量删除辅助（已归档走 `task_delete_many`，未归档逐条 `task_delete`），其余复用 `archiveTasks(ids, archived)` |
| `src/components/ContractView.vue` | 接入 hub + `useTaskSelection`（作用域 `selTasks`），复用现有 `runConfirmDispatch`/`redispatchRow`/`mergeWithFlow`/`batchEligible`/`batchToken`；切换契约/项目/页签时退出选择；通过 `CONTRACT_CTX` 下发 |
| `src/components/contracts/ContractDetail.vue` | 「任务」页签标题 item 下插入 `TaskBatchItem`；行接右键 |
| `src/components/contracts/ContractTaskRow.vue` | 选择模式 leading 复选框、点击语义、右键、选中样式 |
| `src/components/SectorDetailDialog.vue` | 「任务」chip 区改成行式任务列表：标题 item → `TaskBatchItem` → 任务行，接右键与批量 |
| `src/components/ProjectsView.vue` | 为板块详情任务列表提供数据集与刷新回调；接项目地图「执行中任务」条精简右键菜单 |
| `src/components/tasks/TaskDetail.vue` | 「引用任务」「关联任务」行接右键菜单 |
| `src/components/BranchesView.vue` | 历史任务条目接统一菜单定义（与现有 `more_vert` 复用一份） |
| `src/components/contracts/ContractList.vue` | 契约条目右键菜单（编辑、审批锁定或升版、复制名称、删除） |
| `src/styles/task-ui.css` | 复选框列、选择模式高亮、`task-ops-item` 高度与排版、筛选行右端按钮组、临时状态条、右键菜单危险项等共享样式 |

## 六、实施顺序

1. 基础层：`useTaskSelection`、`taskCommands`、`useTaskCommandHub`、`useBatchRunner`、`ContextMenu`、共用组件。
2. 任务页：工具栏重排 + 右端批量按钮区 + 复选框 + 右键 + 临时状态条。
3. 协作组子任务：标题 item 下操作按钮组 item + 复选框 + 右键 + 批量。
4. 板块详情任务列表改造 + 项目页执行中任务条右键。
5. 任务详情引用/关联、分支页历史、契约列表右键菜单。
6. 全量构建 + 实机验收，输出功能清单。

## 七、默认决定

1. 复选框只在进入选择模式后出现，常态不占位、不显示；小区域列表的操作按钮组 item 常驻（常态只显示「多选」，选择模式展开完整按钮组）。
2. 任务页批量按钮区固定在筛选行右端常驻（常态「多选」，选择模式展开），进度/结果用筛选行下的临时细状态条；小区域列表用「标题 item 下独立操作 item」。
3. 板块详情任务区由 chip 改成行式列表，以对齐选择/右键体验。
4. 项目地图执行中任务条、任务详情引用区、分支页历史只接精简右键菜单，不做多选；协作组左侧契约列表只加单条右键菜单。
5. 不改后端命令与 RPC 契约，全部复用现有 invoke。

## 八、相关现有代码速查

- 状态/规则：`src/lib/taskRules.js`（`canDispatchTask`、`dispatchBlockReason`、`dispatchActionOf`、`canMarkComplete`、`isUngenerated` 等）、`src/lib/presets.js`（`PERMISSION_PRESETS`）。
- 任务页数据层：`src/composables/useTasksData.js`（`visible`/`shownTasks`/`selectedId`/`archiveTasks`/`purgeArchived`/`confirmDelete`/`confirmRemoveTask`）；操作层：`src/composables/useTaskActions.js`（`confirmDispatch`/`cancel`/`startResume`/`startRedispatch`/`merge`/`commit`/`markComplete`/`taskBusy`/`dispatching`）；弹窗编排：`src/composables/useTaskDialogs.js`（`askDispatch`/`askResume`/`askRedispatch`/`canResume`/`useRedispatchFallback`/`canRedispatch`）；合并流程：`src/composables/useMergeFlow.js`；项目共享数据：`src/composables/useProjectWork.js`（`setTaskPermissionPreset` 等）。
- 任务页入口：`src/components/TasksView.vue`（`provide(TASK_PAGE, page)`，`TaskToolbar`/`TaskList`/`TaskDetail` 通过 inject 取 ctx）。
- 协作组：`src/components/ContractView.vue`（`provide(CONTRACT_CTX, ctx)`，现有 `rowActionOf`/`rowBusy`/`onRowAction`/`batchEligible`/`runBatchDispatch`/`mergeWithFlow`/`redispatchRow`/`confirmDispatchFromDialog`）。
- M3E 组件事实：`m3e-selection-list` 支持 `multi` 属性与 option 的 `selected` 绑定（`src/m3e.js` 全局拦截仅针对 `!list.multi`）；`m3e-list-item` / `m3e-list-action` 均有 `leading` slot；`m3e-menu.show(triggerEl)` 使用 trigger 的 rect 定位（可用 0×0 固定定位虚拟锚点做右键菜单）；`m3e-menu-trigger for="id"` 做子菜单；`m3e-menu-item-checkbox` 见 `TaskRefMenu.vue`。
- 反馈规范：错误/警告尽量内联在指定区域，其余统一底部 Snackbar（`showError`/`showSnackbar`）；全局遮罩露出标题栏。