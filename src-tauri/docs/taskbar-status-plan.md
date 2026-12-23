# Coloop 任务栏状态方案（Windows）

结论：首期做「任务栏进度条 + 覆盖图标（数字角标）+ 窗口标题前缀」，并把现有 `FlashWindowEx` 收口到同一个通知入口；托盘提示等确定要不要常驻托盘图标后再做；缩略图工具栏按钮成本高、对状态展示帮助小，暂不做。Windows 没有原生数字角标，数字只能画进覆盖图标。

已验证的代码事实（基于当前工作区，Tauri 2.13.1 / windows 0.62.2）：

- `src-tauri/src/sysnotify.rs` 现在负责 AUMID 登记、Toast、以及主窗口不在前台时 `FlashWindowEx(FLASHW_ALL | FLASHW_TIMERNOFG)`。所有通知都会走 `sysnotify::show`，每次调用都会弹 Toast，后台时每次都会重新闪任务栏。
- 通知来源共 7 处：`notify_status`（`awaiting_approval` / `review` / `failed`）、`notify_cascaded`（关联任务完成）、权限请求、结构化提问、额外修改范围申请。`completed` / `merged` / `terminated` 不发系统通知（`status_notice` 返回 `None`）。
- 执行中状态有两份来源：`AppState.running`（`run_task` 插入，`RunningGuard::drop` 移除，lib.rs:2598、146）和任务 `status == "running"`（lib.rs:2615）。
- 等待确认来源有四类：`PermGate.pending`（工具权限）、`PermGate.elicit_pending`（提问）、`PermGate.scope_pending`（额外修改范围）、任务 `status == "awaiting_approval"`（板块建议待审批，lib.rs:2375）。
- 主窗口 `decorations: false`，没有系统标题栏；没有托盘图标（`tauri = { version = "2", features = [] }`，`tauri.conf.json` 无 tray 配置）；后端没有未读通知存储，未读是本次方案新增的内存态。

## 1. 候选任务栏状态与对应能力

### 1.1 任务栏进度条

- 触发条件：`AppState.running` 非空（至少一个任务在本进程执行）。不区分前台后台，窗口在任务栏上就显示。
- 用户看到的效果：任务栏按钮底部出现绿色滚动条（不确定进度）；所有任务结束后滚动条消失。任务等待确认时仍算运行中，进度条保持滚动，等待确认另由覆盖图标提示。
- API / Tauri 能力：`WebviewWindow::set_progress_bar(ProgressBarState { status: Some(ProgressBarStatus::Indeterminate), progress: None })`；结束时传 `status: Some(ProgressBarStatus::None)`。Tauri 内部由 tao 调 `ITaskbarList::SetProgressState`（`TBPF_INDETERMINATE` / `TBPF_NOPROGRESS`），必要时 `SetProgressValue`。
- 版本与限制：Windows 7+ 支持 `ITaskbarList3`；当前 Tauri 2.13.1 默认特性即可用，不需要额外 Cargo feature。必须是带任务栏按钮的窗口（不能 `skip_taskbar`、不能隐藏）。`status` 必须显式传 `Some(...)`，只改 `progress` 不会清掉状态。一个窗口只有一条进度条，多个任务并行时只能聚合为一条不确定进度；不要伪造百分比。`ProgressBarStatus::Paused`（黄）/ `Error`（红）也会改进度条颜色，但会与覆盖图标语义重叠，首期不用。

### 1.2 覆盖图标（数字角标）

- 触发条件：窗口不在前台且存在需要用户处理或查看的状态，按第 3 节取最高优先级类别；数量取该类别条目数，1–9 直接显示数字，超过 9 显示 `9+`。
- 用户看到的效果：任务栏应用图标右下角出现彩色小角标：琥珀色 `!N` 表等待确认，红色 `×N` 表失败，绿色 `✓N` 表完成待审，蓝色 `•N` 表仅剩未读通知。用户切回主窗口后清除（未解决的等待确认在下次窗口失焦时重新出现）。
- API / Tauri 能力：`WebviewWindow::set_overlay_icon(Some(Image))` / `set_overlay_icon(None)`（`#[cfg(target_os = "windows")]`，无需额外 feature）。tao 内部调 `ITaskbarList::SetOverlayIcon(hwnd, hicon, None)`，`Image` 由 `CreateIconIndirect` 转成 `HICON`。角标用 `Image::new_owned(rgba, w, h)` 在 Rust 里直接栅格化（内置 3×5 点阵数字 + 圆角底色/描边），不新增图片依赖。
- 版本与限制：`SetOverlayIcon` 需要 `ITaskbarList3`，Windows 7+；Win10/Win11 支持。Windows 桌面应用没有原生数字角标接口，必须自绘位图。覆盖图标按系统小图标尺寸显示（100% 缩放为 16×16），高 DPI 下需按当前 DPI 选 16/20/24/32 px 缓冲区，否则会发糊。覆盖图标在 Explorer 重启后丢失，Tauri/tao 没有 `TaskbarCreated` 通知封装，需要在窗口重新获得焦点或下一次状态刷新时重设（必要时轮询或注册消息）。Win11「从不合并」任务栏模式下角标会画在图标上，尺寸更小，需实机核对。

### 1.3 窗口标题前缀

- 触发条件：窗口不在前台且存在任意活动状态时，把摘要写进窗口标题；无状态或回到前台时恢复 `CoLoop`。
- 用户看到的效果：任务栏悬停提示、Alt+Tab、任务视图、任务管理器里看到 `CoLoop · 待确认 2 · 失败 1 · 运行中 1` 这类摘要；应用内自绘标题栏不变。
- API / Tauri 能力：`WebviewWindow::set_title(&str)`（内部 `SetWindowTextW`）。
- 版本与限制：全 Windows 版本可用，零额外依赖。`decorations: false` 下系统标题不可见，只出现在上述系统界面；标题过长会被任务栏截断，控制在约 40 个字符内。这是覆盖图标之外的低成本兜底通道，也用来保证被覆盖图标压住的低优先级状态仍然可见。

### 1.4 托盘提示（托盘图标）

- 触发条件：应用启动后常驻一个托盘图标，悬停提示按状态实时更新（如 `CoLoop · 待确认 1 · 运行中 2 · 未读 3`）；托盘图标本身可叠加小色点（可选）。
- 用户看到的效果：鼠标悬停系统托盘区的 Coloop 图标时看到完整状态摘要；Win11 默认新图标收在 `^` 溢出菜单里，需要用户手动拖出才直接可见。
- API / Tauri 能力：Tauri 2 的 `TrayIconBuilder` / `TrayIcon::set_tooltip`、`set_icon`，底层是 `Shell_NotifyIcon`（`NIM_ADD` / `NIM_MODIFY`）。使用前必须在 `src-tauri/Cargo.toml` 把 `tauri` 特性改为 `features = ["tray-icon"]`。
- 版本与限制：Windows 7+ 的基础提示能力，Win10/Win11 通知区域行为有差异。`NOTIFYICONDATAW.szTip` 上限 128 个宽字符（含结尾空字符），文案需截断到约 120 字符；`tray-icon` crate 已在 Cargo.lock 里但当前未启用编译。加托盘意味着产品形态变化：现在关闭窗口直接退出，有托盘后要决定是否关闭即最小化到托盘、托盘单击/双击行为、右键菜单；不做这些决定，托盘图标就是个只能悬停的孤岛。Explorer 重启后的图标重建需实机验证。

### 1.5 缩略图工具栏按钮

- 触发条件：鼠标悬停在任务栏按钮弹出缩略图预览时显示按钮，例如「打开主窗口」或「查看待确认」；按钮状态可随任务状态启用/禁用或改 tooltip。
- 用户看到的效果：任务栏缩略图预览下方出现一排最多 7 个操作按钮。它本质是快捷操作入口，不是持续可见的状态展示；不悬停任务栏就看不到。
- API 能力：Win32 `ITaskbarList3::ThumbBarAddButtons` / `ThumbBarUpdateButtons` / `ThumbBarSetImageList`、`THUMBBUTTON`（`windows` crate `Win32_UI_Shell`），按钮点击通过 `WM_COMMAND`（`THBN_CLICKED`）回到窗口过程。Tauri 2.13.1 没有封装。
- 版本与限制：Windows 7+；必须在窗口所在线程调用并初始化 COM；要拿到点击事件必须 `SetWindowLongPtrW(GWLP_WNDPROC)` 子类化 wry 的窗口过程，Tauri 升级后容易碎；图标依赖 `HIMAGELIST` 资源，需要新增 GDI/Controls 特性。成本和维护风险最高，对「一眼看到状态」贡献最小。

### 1.6 FlashWindowEx（现有机制，作为瞬时提醒保留）

- 触发条件：主窗口不在前台且有新的高关注通知到达（等待确认、失败、完成待审），且当前不处于闪烁中。
- 用户看到的效果：任务栏按钮闪烁（`FLASHW_ALL | FLASHW_TIMERNOFG`），持续到用户切回窗口；不会因为后续状态刷新反复闪。
- API：`FlashWindowEx` / `FLASHWINFO`，已有实现 `src-tauri/src/sysnotify.rs:103`。Windows 2000+；系统辅助功能里用户关闭动画/闪烁时可能不闪，这是系统级行为。`FLASHW_TIMERNOFG` 在窗口回到前台后自动停止，切回时再显式 `FLASHW_STOP` 兜底。
- 说明：Tauri 的 `request_user_attention(UserAttentionType::Critical / Informational)` 只是对同一组 API 的封装，现有直接调用已够用，不替换。

## 2. Coloop 事件与任务栏状态映射

| Coloop 事件 | 代码来源 | 任务栏状态 | 开始条件 | 清除条件 |
| --- | --- | --- | --- | --- |
| 任务运行中 | `AppState.running` 插入（lib.rs:2598）、`RunningGuard::drop`（lib.rs:146）、`status = "running"`（lib.rs:2615） | P4，进度条 `Indeterminate`；标题/托盘加 `运行中 N` | `running` 集合非空 | 集合为空，进度条恢复 `None` |
| 等待确认：工具权限 / 跨出板块 | `PermGate.pending` 插入（lib.rs:355）、通知（lib.rs:387） | P0，覆盖图标琥珀 `!N`；标题/托盘置顶 | 请求挂起 | 用户允许/拒绝、超时自动拒绝、任务取消 `deny_key` |
| 等待确认：结构化提问 | `PermGate.elicit_pending`（lib.rs:473）、通知（lib.rs:488） | P0，同上 | 提问挂起 | 回答/取消/超时、`ElicitGuard` drop（lib.rs:443） |
| 等待确认：额外修改范围 | `PermGate.scope_pending`（lib.rs:890）、通知（lib.rs:908） | P0，同上 | 申请挂起 | 用户批准/拒绝、超时（lib.rs:962-981） |
| 等待确认：板块建议待审批 | 任务 `status = "awaiting_approval"`（lib.rs:2375），`notify_status`（lib.rs:2379） | P0，同上 | 任务进入 `awaiting_approval` | `task_approve` 等把状态改回 `draft` / 离开该状态（lib.rs:2399、2423） |
| 完成待审 | 任务进入 `review`，`notify_status`（lib.rs:226、3052） | P2，覆盖图标绿色 `✓N`；后台时计入未读 | 任务结束进入 `review` 且窗口在后台 | 窗口获得焦点（标记已看）或任务离开 `review` |
| 关联任务完成 | `notify_cascaded`（lib.rs:193，调用点 3044/3135/3445/3631/4088） | P2，同完成待审 | 级联任务完成且窗口在后台 | 同上 |
| 失败 | 任务进入 `failed`，`notify_status`（lib.rs:213、3052） | P1，覆盖图标红色 `×N`；后台时计入未读 | 任务执行失败通知且窗口在后台 | 窗口获得焦点（标记已看）或任务重新派发/离开 `failed` |
| 未读通知 | 新增：`sysnotify` 统一入口在窗口不在前台时记录 notice id | P3，覆盖图标蓝色 `•N`（仅当没有 P0–P2 时单独展示）；标题/托盘显示未读总数与分类 | 后台产生任意通知且未查看 | 窗口获得焦点；对应请求已解决的通知同时作废 |

补充约定：

- `merged` / `completed` / `terminated` 是用户当场操作或主动终止的结果，现有代码不发通知，本方案也不产生任务栏状态。
- 应用重启时 `recover` 把残留 `running` 改为 `failed`（lib.rs:1650-1655）不走 `notify_status`，不触发失败角标。
- 未读通知只存在内存里，应用退出即清空；Toast 本身也不持久。若以后要重启保留未读，需要给 `taskmeta.rs` 加字段并改前端展示，属于范围外改动。

## 3. 优先级与覆盖规则

状态由唯一的内存状态中心 `TaskbarCenter`（`Mutex<TaskbarSnapshot>`）保存，各渠道都从完整快照重新计算，不做「后写覆盖前写」：

```
running: BTreeSet<task_id>
confirm: BTreeSet<source_id>          // 4 类等待确认
unseen_failed: BTreeSet<task_id>      // 后台失败，未查看
unseen_done: BTreeSet<task_id>        // 后台完成/级联完成，未查看
unread: BTreeSet<notice_id>           // 后台通知未查看
foreground: bool
flashing: bool
```

优先级从高到低：

| 优先级 | 状态 | 覆盖图标（单值渠道） | 标题前缀 / 托盘提示（全量渠道） |
| --- | --- | --- | --- |
| P0 | 等待确认 | 琥珀 `!N` | 第一段 `待确认 N` |
| P1 | 失败 | 红色 `×N` | 第二段 `失败 N` |
| P2 | 完成待审 | 绿色 `✓N` | 第三段 `完成 N` |
| P3 | 未读通知 | 蓝色 `•N`，仅当 P0–P2 都没有时显示 | 第四段 `未读 N` |
| P4 | 运行中 | 不占覆盖图标；独立占进度条 | 最后一段 `运行中 N` |

覆盖规则（保证低优先级不丢）：

1. 覆盖图标是单值渠道：取当前非前台状态下最高优先级且有内容的类别渲染；该类别的条目数作为数字。被压住的类别不从模型删除，标题前缀和托盘提示始终列出所有活动类别。
2. 进度条是独立渠道：只由 `running` 决定，覆盖图标切 P0/P1/P2 或清空都不影响进度条；反过来进度条隐藏也不改覆盖图标。
3. 每个集合只由自己的来源增删：`RunningGuard::drop` 移除 running，`PermGate` 移除/状态离开移除 confirm，`Focused(true)` 清空 `unread` / `unseen_failed` / `unseen_done`；高优先级状态到达绝不清理低优先级集合。
4. 窗口回到前台（`Focused(true)`）：停止闪烁，清空未读类集合（`unread`、`unseen_failed`、`unseen_done`），覆盖图标清空、标题恢复 `CoLoop`、托盘提示恢复空闲文案；`confirm` 和 `running` 保留——用户只是把窗口切下去但没处理审批时，下次失焦覆盖图标会重新显示待确认。
5. 前台期间产生的新通知只弹 Toast，不进入未读/失败/完成集合、不闪任务栏；已在处理的审批/执行仍在模型里，失焦时自然出现在任务栏。
6. 同一时刻只有一个 `refresh()` 在改 UI 渠道；锁内只拷贝快照，释放锁后再调 `set_overlay_icon` / `set_progress_bar` / `set_title` / `set_tooltip`，避免与 `gate` / `running` 锁交叉。渲染结果与上次快照一致时跳过系统调用；短时间多条事件合并到同一个刷新任务（约 50ms）。
7. 组合示例：运行中 + 待确认 → 进度条滚动 + 琥珀 `!1`，标题 `CoLoop · 待确认 1 · 运行中 1`；待确认解决后自动恢复剩余状态。待确认 + 失败 + 运行中 → 显示琥珀 `!2`，标题同时含 `失败 1` 和 `运行中 1`；待确认清空后覆盖图标立即换成红色 `×1`，不会丢。

## 4. 与 FlashWindowEx / Toast 的衔接，避免重复提醒

现状问题：`sysnotify::show` 每次调用都直接 `flash_taskbar_if_background`，而任务栏状态刷新（进度变化、计数变化、标题更新）如果也走这里，会导致每次刷新都重闪、Toast 重复弹。

统一入口：新增 `taskbar::notify(app, kind, title, body)`，`kind ∈ {Confirm, Failed, Done}`。原有 7 处 `sysnotify::show` 改为走它，`sysnotify::show` 不再自己闪任务栏，只负责 AUMID 登记和 Toast。

| 事件 | Toast | FlashWindowEx | 状态中心 |
| --- | --- | --- | --- |
| 新等待确认（权限/提问/范围/待审批） | 照旧弹一次 | 后台且 `flashing == false` 时闪一次 | confirm 加入；后台时 unread 加入 |
| 新失败 | 照旧弹一次 | 同上 | 后台时 unseen_failed / unread 加入 |
| 新完成待审 / 级联完成 | 照旧弹一次（级联仍是每个任务一条） | 同上，一轮后台最多一次 | 后台时 unseen_done / unread 加入 |
| 任务开始运行 / 全部结束 | 不弹 | 不闪 | 只更新 running，触发 refresh |
| 计数变化 / 优先级回退 / 标题、托盘文案更新 | 不弹 | 不闪 | 只触发 refresh |
| 窗口获得焦点 | 无 | `FlashWindowEx(FLASHW_STOP)` 清零 `flashing` | 清未读类集合，refresh |

去重规则：

- `flashing` 布尔位：后台通知首次触发闪烁时置位；`FLASHW_TIMERNOFG` 本身会一直闪到窗口前台，期间后续通知不再调用 `FlashWindowEx`；`Focused(true)` 时置回 false。
- 状态刷新与通知彻底分离：`refresh()` 永不调用 Toast 和闪烁，只做四类状态展示；运行进度、角标数字、标题文本变化不会触发提醒。
- 集合按 id 去重：同一任务重复通知不会增加计数；请求解决时顺手移除对应 notice 的未读，避免角标残留过期请求。
- 窗口回到前台后，未读和「已看失败/完成」清零；之后同一任务再次失败或再次进入待审批属于新事件，正常提醒，不视为重复。

## 5. 成本收益排序与首期建议

| 排名 | 机制 | 收益 | 成本 | 建议 |
| --- | --- | --- | --- | --- |
| 1 | 进度条 | 高：后台跑任务一眼可见正在执行 | 低：Tauri 一次调用 + 复用 `AppState.running` | 首期 |
| 2 | 覆盖图标（角标） | 高：区分待确认/失败/完成，带数量 | 中：新增状态中心、优先级归约、角标位图绘制 | 首期 |
| 3 | 统一 FlashWindowEx + 通知入口 | 中高：保留现有闪烁，消除重复提醒 | 低：7 处调用改走统一入口 | 首期 |
| 4 | 标题前缀 | 中：零依赖兜底，暴露被覆盖图标压住的状态 | 极低：一次 `set_title` | 首期 |
| 5 | 托盘提示 | 中：悬停看到完整摘要 | 中：需启用 `tray-icon`、决定托盘生命周期/交互 | 二期（等托盘产品决策） |
| 6 | 缩略图工具栏按钮 | 低（偏操作而非状态） | 高：COM + 子类化 wndproc + 图标列表 | 不做 |

首期交付就是 1–4：进度条 + 覆盖图标 + 标题前缀，以及一个统一的 `TaskbarCenter` 把现有 `FlashWindowEx` 和 Toast 串起来。不引入托盘图标，不改窗口行为，不动前端。

## 6. 需要改动的模块与文件

| 文件 | 改动 | 阶段 |
| --- | --- | --- |
| `src-tauri/src/taskbar.rs`（新建） | `TaskbarCenter` 状态模型、优先级归约、`refresh()`、`notify(kind, ...)`、覆盖图标 RGBA 栅格化（`Image::new_owned`）、`Focused` 处理、Windows 下调用进度条/覆盖图标/标题，非 Windows 空实现；纯归约逻辑配单元测试 | 首期 |
| `src-tauri/src/sysnotify.rs` | 保留 AUMID 登记和 Toast；把 `flash_taskbar_if_background` 改为供 `taskbar` 调用的 `flash(hwnd)` / `stop_flash(hwnd)`；`show()` 不再隐式闪任务栏 | 首期 |
| `src-tauri/src/lib.rs` | `mod taskbar;`；`AppState` 增加 `taskbar: Arc<TaskbarCenter>`；7 处 `sysnotify::show` 改传 `NoticeKind`；`RunningGuard` 构造/`Drop` 与 `state.running` 插入处同步 running；`PermGate` 增删 `pending` / `elicit_pending` / `scope_pending` 处同步 confirm；`awaiting_approval` 进入/退出处同步 confirm；`on_window_event`（lib.rs:4570）增加 `WindowEvent::Focused` 分支；`app_ready` 后标记前台并首次 refresh | 首期 |
| `src-tauri/Cargo.toml` | 首期不改：`set_progress_bar` / `set_overlay_icon` / `set_title` 均已在 tauri 2.13.1 默认特性内。二期托盘再加 `features = ["tray-icon"]`；若做缩略图工具栏再加 `Win32_UI_Shell`、`Win32_System_Com` | 首期无 / 二期 |
| `src-tauri/capabilities/default.json` | 不改：全部在 Rust 侧调用，不需要给前端开放权限 | — |
| `src-tauri/icons/` | 首期不改：角标运行时生成 RGBA；若改成预渲染 PNG 再放 `icons/overlay/` 并用 `include_image!` | 可选 |
| `src-tauri/tauri.conf.json` | 首期不改；二期若加托盘在这里配 tray 图标与菜单 | 二期 |

范围说明：本方案只改 `src-tauri`。如果后续需要应用内自绘标题栏同步显示状态、或把未读落到 `taskmeta.rs` 并在 `src/` 展示，需要走 `request_extra_scope` 申请前端范围。

## 7. 被排除或暂缓的候选

- 原生数字角标：Windows 任务栏对 Win32 桌面应用没有数字角标 API（那是 macOS `set_badge_label` 一类能力），只能用覆盖图标自绘数字。
- 任务栏按钮整体变色/染色：没有公开 API；`TBPF_ERROR` / `TBPF_PAUSED` 只能改进度条颜色，并且会与进度条渠道打架，不用。
- 用进度条 `Error` 状态表示失败：失败时任务已不在运行，进度条应隐藏；红色失败信息交给覆盖图标，避免同一事件两处重复表达。
- Jump List 任务/最近项目：静态跳转列表，不是实时状态，也不适合展示未读。
- 缩略图实时预览（`DWM RegisterThumbnail` / Live Preview）：是把窗口内容嵌到别处，不是任务栏状态，成本高，不考虑。
- `request_user_attention` 封装：与现有 `FlashWindowEx` 等价，保留现有实现即可。
- Windows 通知中心/Action Center 角标：属于系统通知区域，不是任务栏按钮状态，无法做应用图标上的数字。
- 托盘提示：不是排除，是放二期，等确认 Coloop 是否需要常驻托盘与关闭行为后再启用。

## 8. 验证

- 单元测试（不需要 Windows 桌面）：优先级选择、P0 清空后回退到 P1、count 9+ 截断、标题/托盘文案拼接、后台通知只闪一次、`Focused(true)` 清未读但保留 confirm/running。
- 手工验收（Win11 实机）：最小化后派发任务看进度条；构造权限请求/审批等待看琥珀 `!N`；让任务失败看红色 `×N`；任务进 `review` 看绿色 `✓N`；切回窗口确认闪烁停止、覆盖图标与标题清除；审批未处理直接最小化确认角标重新出现；在 100% / 150% 缩放、任务栏合并/不合并模式下看角标清晰度；Explorer 重启后失焦再触发一次确认角标能恢复。
- 命令：`cargo test --manifest-path src-tauri/Cargo.toml`、`cargo check --manifest-path src-tauri/Cargo.toml`。

## 9. 实现记录（首期已落地）

- `src-tauri/src/taskbar.rs`：新增 `TaskbarCenter`（`running` / `confirm` / `unseen_failed` / `unseen_done` / `unread` 独立集合）、覆盖图标 32×32 RGBA 绘制（琥珀 `!`、红 `×`、绿 `✓`、蓝 `•` + 数字，超过 9 显示 `9+`）、标题 `CoLoop · 待确认 N · 失败 N · 完成 N · 未读 N · 运行中 N`、统一 `notify()`（Toast + 后台状态记录 + 单轮 `FlashWindowEx` 去重）；附 4 条归约与绘制单测。
- `src-tauri/src/sysnotify.rs`：拆为 `show_toast` 与 `flash(hwnd) -> bool` / `stop_flash(hwnd)`，`show()` 不再隐式闪任务栏。
- `src-tauri/src/lib.rs`：`AppState` 接入 `taskbar` 与 `maintained`；`RunningGuard` 托管运行中进度；权限 / 提问 / 额外范围挂起用 `ConfirmGuard` 自动增删待确认；`task_propose` / `task_approve` / `task_upsert` / `task_delete` / `task_mark_complete` / `task_merge` / 分支操作 / 知识候选项等维护待确认；`app_ready` 与 `WindowEvent::Focused` 驱动前台切换、清未读、停闪。
- 延迟修复（后端）：`task_dispatch_impl` 在 Agent 返回后先落盘最终状态并立即 `running_remove` + `task-changed` + 通知，再做主分支同步 / AI 验收 / 知识库收尾；`task-changed` 事件覆盖新建、更新、运行、完成、删除、归档、合并、终止等路径；`tasks_list` / `task_upsert` / `task_delete` / `task_approve` / `task_archive*` / `task_delete_many` / `task_mark_complete` 改 async + `spawn_blocking`，`scan_project` 移出主线程；`project_open` 的回收孤立任务 / 清理 worktree 等重维护每个项目根每进程只做一次。
- 延迟修复（前端）：`src/composables/useProjectScan.js` 监听 `task-changed` 并 60ms 防抖即时 `syncTasks`，轮询降为兜底（15s / 每 8 次整仓扫描）；`src/components/TasksView.vue` 新建任务先落盘草稿并关闭编辑区，再补 AI 验收标准并派发，避免最长 90s 的 AI 生成阻塞任务创建。