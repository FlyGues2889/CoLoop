# 主工作区未提交改动与冲突分支的处理方案

记录两个现状缺口的处理思路：合并时主工作区有未提交改动只能报错退出；任务分支或普通分支与主分支冲突后没有解决路径。代码落点以 `crates/coloop-core/src/gitops.rs` 与 `src-tauri/src/lib.rs` 为准。

## 现状

- `branch_merge` 要求当前在主分支且 `is_clean(root)`；`task_merge` / `branch_merge_run` 只会自动提交 `.project-os/**` 状态文件，其余未提交改动由 `dirty_hint` 直接拒绝合并。
- `branch_precheck` 用 `git merge-tree --write-tree --name-only` 预检，有冲突时前端 `mergeBranch` 中止合并，`branch_merge` 也拒绝，之后没有任何解决入口。
- 两个现有小问题，做本方案前先修：
  - `is_clean` 用的是原始 `git status --porcelain`，没有排除 `EPHEMERAL_PATHS`（`.project-os/knowledge.md`）；而 `dirty_paths` 排除了。CoLoop 自己写出的临时文件可能让 `branch_merge` 误判主工作区脏。
  - `dirty_paths` 的 `status --porcelain` 不带 `-uall`，未跟踪目录只显示成 `dir/`，无法和分支改动文件按路径比对。

## 一、主工作区有未提交改动

原则：不替用户提交或丢弃手改内容；能被证明安全的合并直接放行，只有真正会撞上的文件才交给用户选。

### 1. 统一的脏文件清单

在 `gitops.rs` 中用同一份实现产出脏文件条目（状态码 + 路径）：

```sh
git -c core.quotepath=false status --porcelain -z -uall
```

- 排除 `EPHEMERAL_PATHS`；`is_clean` 与 `dirty_paths` 都用它，消除误判。
- Windows 路径比较统一转小写、`/` 分隔。

### 2. 按重叠判定放行

合并分支改动文件集合取 `git diff --name-only <target>...<branch>`（含改名后的新路径）；与脏文件集合求交集。

- 交集为空：直接合并。未涉及的文件留在工作区原样不动，git 自己在 checkout 阶段也会做最后一道拒绝，不会留下半合并状态。
- 交集非空：不再返回一段纯文本错误，而是返回结构化信息 `DirtyBlock { overlap: [...], others: [...] }`，由分支详情的合并弹窗列出哪些本地改动会被覆盖，给三个选项：
  1. **暂存本地改动，合并后恢复**（推荐）：`git stash push -u -m "coloop pre-merge <branch>"` 记录 stash oid → 合并 → `git stash pop`。恢复时如与合并结果冲突，**不丢 stash**，明确提示「已合并，本地改动保留在 stash@{0}，请在主工作区解决」。
  2. **提交本地改动**：弹窗填提交说明，只提交列出的文件，使用用户 git 身份，不混进任务合并提交。
  3. **取消合并**。

不提供「丢弃改动」选项；暂存与恢复本身可逆，已覆盖该需求。

### 3. 执行顺序与失败回滚

所有步骤在 `MAIN_GIT_LOCK` 内串行。选暂存时：push stash → 合并；合并失败先 `pop` 恢复再返回错误；`pop` 失败则报错里带上 stash oid。`.project-os/**` 的自动提交保持不变，但不再作为挡合并的理由。

## 二、冲突分支

原则：**不在主工作区里制造冲突**。主工作区始终干净，冲突在隔离 worktree 中解决；合并仍走原有的预检 → 门禁 → `branch_merge`。

### 1. 任务分支：交回原任务 Agent 在原 worktree 里解决

复用「任务 + 独立 worktree + 原会话续聊」的现有模型，Agent 最清楚自己改了什么。

入口：分支详情冲突面板列出冲突文件，增加「让 Agent 解决冲突」按钮；任务状态需为 `review` / `failed` / `terminated`，Agent 自检有效。

后端新增 `task_resolve_conflict(root, id)`：

1. 复用 `ensure_task_worktree` 拿到任务 worktree；worktree 里有未提交改动时先 `commit_task_worktree` 落到任务分支。
2. 在 worktree 内执行 `git merge <main> --no-edit`：
   - 意外无冲突合并成功：直接结束，提示「主分支已并入，无冲突」，之后重新预检即可。
   - 有冲突：停在 `MERGE_HEAD` 状态，用 `git diff --name-only --diff-filter=U` 取冲突文件，写入任务元数据 `merge_state { main_head, conflicts, started_at }`。
3. 走现有的续聊派发（`task_dispatch_impl` 的 resume 分支 + `state.running`）：原会话不存在或 Agent 不支持 `load_session` 时退回新会话，指令包含冲突文件列表与约束——保留双方有效改动、不要 `merge --abort`、不要碰主工作区、完成后提交到当前任务分支。
4. 本次运行的板块写入范围临时加上冲突文件：冲突文件可能落在任务原选板块之外（共享文件、改名），否则权限策略会拦住 Agent。
5. 运行结束做一次校验：`git ls-files -u` 仍有未解决路径则标记失败并保留 `merge_state`；否则若 Agent 漏提交，由 `commit_task_worktree` 补提交。

收尾与状态：

- 解决期间分支详情显示「解决冲突中（已解决 x / y）」，x 用 `git diff --name-only --diff-filter=U` 实时计算。
- 新增「放弃解决」：worktree 有 `MERGE_HEAD` 时 `git merge --abort`，清空 `merge_state`，任务分支回到解决前。
- 任务分支 HEAD 因解决冲突前进后，现有 `gate_block_reason` 的 HEAD 比对会自动判门禁结果过期，必须重跑测试才能合并，不需要额外规则。

### 2. 普通分支（无关联任务，或 Agent 不可用）

在 `<仓库名>.worktrees/_resolve/<分支名转义>` 建临时 worktree 检出该分支，在其中 `git merge <main>` 留下冲突标记，界面给出路径与冲突文件清单，由用户在编辑器里处理后提交。可再次预检；「放弃解决」执行 `git merge --abort` 并用 `git worktree remove --force` 清掉临时目录。该流程不碰主工作区，也不改任务状态。

## 三、代码落点

| 位置 | 改动 |
|---|---|
| `coloop-core/src/gitops.rs` | `dirty_entries()`、`merge_overlap(target, branch)`、`stash_dirty/restore_stash`、`worktree_merge_main(wt, main)`、`unmerged_paths(wt)`、`abort_worktree_merge(wt)`；`is_clean` / `dirty_paths` 统一到新实现 |
| `src-tauri/src/lib.rs` | `branch_merge_run` 增加脏文件处理参数并返回 `DirtyBlock`；新增 `task_resolve_conflict`、`task_abort_resolve`、`branch_resolve_open`、`branch_resolve_close` |
| `src-tauri/src/taskmeta.rs` | `merge_state` 字段 |
| `src/components/BranchesView.vue` | 合并弹窗（重叠文件列表 + 三种处理）、冲突面板按钮与解决进度 |
| `gitops.rs` 测试 | 无关脏文件可合并；重叠脏文件被拦截；stash 合并后恢复及恢复冲突保留 stash；worktree 内冲突 → 解决提交 → 预检通过；放弃解决恢复分支 |

## 四、分期

1. **先修误判与放行**：统一脏文件清单；重叠为空直接合并；重叠时提供暂存恢复 / 提交 / 取消。改动集中在 `gitops.rs` 与合并入口，不涉及 Agent，收益最大。
2. **任务分支冲突解决**：`task_resolve_conflict` + 放弃解决 + 前端入口，复用续聊与门禁。
3. **普通分支临时解决 worktree**，以及并行任务同时改同一文件时的体验补充（分支列表显示落后主分支提交数、冲突文件高亮）。