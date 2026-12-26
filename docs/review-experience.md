# 审查页：评审差异、文件树、内嵌终端与 PR 创建

任务进入待审查（`review`）后，详情页新增「审查」页签，集中完成代码评审：看 diff、翻 worktree 源码、在工作区里开交互式终端、一键推送分支并打开 PR / MR 创建页。对应方案 `docs/plan-t3-code-4-7.md` 第 4 节。

## 评审范围

工具条三段切换，对应后端 `scope`：

- **本回合**：复用回合检查点差异（`checkpoint::diff_turn`）；已有多个回合时旁边下拉选择具体回合，默认最新回合。
- **全部改动**：任务分支相对主分支 merge-base 的整体 diff。主分支取主仓库当前分支，探测回退 `main` / `master`；文件列表带状态（A / M / D）与增删行数。
- **工作区**：worktree 里未提交改动，暂存 / 未暂存分组。

diff 合并文本上限 300k 字符，超出截断并附提示；点选左栏某个文件后只拉该文件的 diff。

## 左栏文件面板

顶部「变更文件 / 文件」两态：

- **变更文件**：列出 diff 涉及的文件行（状态图标、文件名、增删数字），选中态跟随，点选只刷新右栏 diff。
- **文件**：worktree 只读文件树，懒加载目录（跳过 `.git`、`.project-os` 等运行态目录）。点文件在右栏显示只读内容（等宽；超过 512KB 或二进制只回大小与标记），顶部面包屑返回上级。

路径校验在后端做：拒绝 `..`、绝对路径、跨盘符；目标路径经 `canonicalize` 后必须仍在任务 worktree 内，符号链接穿越到目录外一律拒绝。

## 内嵌终端抽屉

「终端」按钮打开抽屉（xterm + FitAddon，`ResizeObserver` 同步列行尺寸）：

- cwd 限定在任务 worktree；Windows 起 `powershell.exe -NoLogo -NoExit`，Unix 起 `$SHELL`（回退 `/bin/bash`）。
- 会话由后端注册表持有；离开页签 / 切换任务后会话保留，回来 `attach` 时回放 200KB 环形缓冲。
- 终端输出不走 RPC 请求：事件 `task-terminal-output`（`{ terminalId, data(base64), seq }`）推字节流，子进程退出发 `task-terminal-exit`（`{ terminalId, code }`）。
- 任务删除、worktree 清理、应用退出时统一 kill 子进程；抽屉工具条展示 shell 名与 worktree 路径。

## 创建 PR / MR 弹窗

「创建 PR」按钮打开弹窗（`AppDialog`）：

- 头部展示「源分支 → 基准分支」、远端名、领先提交数与平台（GitHub / GitLab / 其他）。
- 标题默认任务标题，正文默认生成：任务目标 + 验收清单 + 变更文件摘要 + 最近提交。
- **推送并打开创建页**：推送分支后返回创建页链接，浏览器由前端 `openUrl` 打开。GitHub 走 `…/compare/{base}...{branch}?expand=1&title=&body=`，GitLab 走 `…/-/merge_requests/new?merge_request[source_branch]=…`，其他平台给远端网页地址。
- **gh 直接创建**：仅检测到本机 `gh` 且已登录（`gh auth status`，结果缓存 60 秒）时出现；`gh pr create --base … --head … --title …`，body 走 stdin，60 秒超时；错误区分未安装 / 未登录 / 无权限。成功后链接留在弹窗内可复制。
- 没有可推送远端、或当前分支就是主分支时，`supported=false`，弹窗内联提示并禁用按钮。

## 后端命令

`src-tauri/src/commands/review.rs`，已注册进 handler 并纳入 RPC 契约：

| 命令 | 说明 |
|---|---|
| `task_review_diff(root, id, scope, turn?, path?)` | 返回 `{ scope, base, head, files: [{ path, status, added, deleted, staged? }], diff, note }` |
| `task_review_tree(root, id, path?)` | 只读列目录，`{ path, entries: [{ name, kind, size }], truncated }` |
| `task_review_file(root, id, path)` | `{ path, size, binary, truncated, content }`，≤512KB |
| `task_terminal_open(root, id, cols, rows)` | 复用或新建终端，`{ terminalId, cwd, shell }` |
| `task_terminal_write(terminalId, data)` | 写入 base64 字节 |
| `task_terminal_resize(terminalId, cols, rows)` | 调整尺寸 |
| `task_terminal_close(terminalId)` | 结束进程并清理 |
| `task_terminal_attach(root, id)` | 回页签恢复会话与缓冲回放 |
| `task_pr_prepare(root, id)` | 分支 / 基准 / 远端 / 平台 / 领先数 / gh 可用性 / 创建页链接 / 默认文案 |
| `task_pr_push_open(root, id, title, body)` | 校验非主分支且有远端，推送后返回 `{ url, pushed }` |
| `task_pr_create_gh(root, id, title, body)` | `gh pr create`，返回 `{ url }` 或明确错误 |

核心纯函数在 `coloop-core::gitops`：`branch_diff_range`、`worktree_changes`、`remote_url`、`parse_remote_host`、`compare_url`、`remote_web_base`，配合现有 `file_diff` / `diff_turn` / `git_push` 复用。

## 安全边界（重要）

- 终端由用户手动在工作台打开，**cwd 限定在任务 worktree**，以当前用户身份运行。
- 终端会话**不经过 Agent 权限策略与审计**，不写审计库，也不受 `.project-os/**` 保护路径之外的策略裁决约束；这是给人手动排障用的本地 shell，不等同于 Agent 执行通道。
- 不保存任何托管平台 token；`gh` 凭据沿用本机 `gh` 自身登录状态。
- 远程连接（后续项）调用 `task_terminal_*` 一律拒绝。
- 销毁时机：任务删除、终态 worktree 清理、项目扫描回收残留 worktree、应用退出时统一 kill 对应终端子进程。

## 前端结构

- `src/composables/useTaskReview.js`：scope / 选中文件 / diff / 文件树 / 终端会话引用与事件订阅 / PR 弹窗状态。
- `src/components/tasks/TaskReviewPanel.vue`：工具条 + 双栏 + 抽屉挂载。
- `src/components/tasks/TaskReviewFiles.vue`：变更文件列表 / 文件树两态。
- `src/components/tasks/TaskTerminalDrawer.vue`：xterm 挂载、尺寸同步、attach 回放。
- `src/components/tasks/TaskPrDialog.vue`：创建 PR 弹窗。

页签在 `useTaskDetail` 的 `detailTabs` 中插在「工作」之后、「回合」之前；任务没有分支 / worktree / 改动文件时不展示该页签。

## 测试

- core 单测：`compare_url` 覆盖 SSH / HTTPS 与 GitHub / GitLab / 其他 host；`branch_diff_range` 文件列表与 merge-base；`worktree_changes` 暂存 / 未暂存 / 未跟踪分组；`remote_url` 缺失返回 `None`。
- review 路径校验单测：`..`、绝对路径、跨盘符、符号链接逃逸被拒（Windows 未开开发者模式无法创建符号链接时该断言自动跳过）。
- PR 集成测试（src-tauri）：无远端仓库时 `task_pr_prepare` 返回 `supported=false`、compareUrl 为空；本地 bare 仓库模拟远端（不联网），任务分支提交后 `task_pr_prepare` 返回 `supported=true`、基准与分支正确，`task_pr_push_open` 推送成功（`pushed=true`、链接与 prepare 一致）且远端出现对应分支。
- 契约：`rpc_contract` 测试扫描全部命令生成 `src/lib/rpcContract.generated.js`，未设更新环境变量时校验与源码同步。
