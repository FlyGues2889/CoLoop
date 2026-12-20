# 主工作区未提交改动与冲突分支处理规格

解决两个现状缺口：合并时主工作区有未提交改动只能报错退出；任务分支或普通分支与主分支冲突后没有解决路径。本文写到可直接照着实现的粒度，落点以 `crates/coloop-core/src/gitops.rs` 与 `src-tauri/src/lib.rs` 为准。

## 现状与前置修正

- `branch_merge` 要求当前在主分支且 `is_clean(root)`；`task_merge` / `branch_merge_run` 只自动提交 `.project-os/**` 状态文件，其余未提交改动由 `dirty_hint` 直接拒绝合并。
- `branch_precheck` 用 `git merge-tree --write-tree --name-only` 预检，有冲突时前端 `mergeBranch` 中止，`branch_merge` 也拒绝，没有后续解决入口。
- 动手前先修三处：
  1. `is_clean` 用的是原始 `git status --porcelain`，没排除 `EPHEMERAL_PATHS`（`.project-os/knowledge.md`），而 `dirty_paths` 排除了；CoLoop 自己写出的临时文件会挡住 `branch_merge`。两者统一到新的 `dirty_entries()`。
  2. `dirty_paths` 缺 `-uall`，未跟踪目录只显示成 `dir/`，无法按文件与分支改动比对。
  3. `branch_merge_run` 后端没有校验关联任务是否 `running`（只有前端 `blockReason` 拦）；补上，否则解决冲突执行中直接调用命令可能合并半成品。

## 一、主工作区有未提交改动

原则：不替用户提交或丢弃手改内容；能被证明安全的合并直接放行，只有真正会撞上的文件才交给用户选。

### 1.1 统一的脏文件清单

```sh
git -c core.quotepath=false status --porcelain=v1 -z -uall
```

- `-z` 下记录以 NUL 分隔；改名的记录格式是 `R  <新路径>\0<旧路径>\0`（旧路径单独占一条记录、没有状态前缀），解析时要按状态码 `R`/`C` 多吃一条。未跟踪目录在 `-uall` 下展开成具体文件。
- 输出 `DirtyEntry { status: String, path: String }`；路径统一 `/` 分隔、Windows 下转小写用于比较。排除 `EPHEMERAL_PATHS`。
- `is_clean` = `dirty_entries` 为空；`dirty_paths` 也从它派生。

### 1.2 合并计划（只读预计算）

新增 `gitops::merge_plan(root, branch) -> MergePlan`，返回给前端的 JSON：

```json
{
  "branch": "task/docs/t-1a2b3c4d",
  "target": "main",
  "ahead": 2,
  "changed": ["docs/a.md", "docs/b.md"],
  "dirty": [{ "status": " M", "path": "docs/b.md" }],
  "overlap": ["docs/b.md"],
  "conflicts": [],
  "conflict_message": ""
}
```

- `changed`：`git diff --name-only <target>...<branch>`（merge-base 到分支末端，改名给出新路径，删除也会列出）。
- `dirty`：`.project-os/**` 已按现状自动提交后剩余的非临时脏文件。
- `overlap`：`changed` 与 `dirty` 路径交集（Windows 不区分大小写）。
- `conflicts`：沿用 `branch_precheck` 的结果。

### 1.3 放行与处理规则

1. `overlap` 为空：直接合并，未涉及的文件留在工作区原样不动。实测 git 会放行不重叠的本地改动；即使判断有漏，git 在 checkout 阶段也会以 `Your local changes ... would be overwritten` 拒绝且不产生 `MERGE_HEAD`，本地改动不丢。
2. `overlap` 非空：合并弹窗列出重叠文件，按 `dirty_action` 选一个：
   - `"commit"`（本地改动已成型时首选）：填提交说明，只提交 `overlap` 列出的文件，用用户仓库 git 身份（新增 `commit_paths_as_user`，不要复用硬编码 `CoLoop` 身份的 `commit_paths`），不混进任务合并提交。
   - `"stash"`（想之后再处理）：`git stash push -u -m "coloop pre-merge <branch>"` 暂存全部非状态文件脏改动，记下 `refs/stash` 的 oid → 合并 → 按 oid 在 `git stash list --format=%gd%x1f%H` 中定位序号后 `git stash pop stash@{n}` 恢复。恢复若冲突，stash 条目会保留（git 行为），返回 `stash: { oid, restored: false, conflict: true }`，界面明确提示「已合并，本地改动保留在 stash@{0}，请在主工作区解决」。
   - `"abort"`：不合并。
   - 不提供「丢弃本地改动」。
3. 合并成功后的 `MergeResult` 增加 `stash: Option<StashOutcome>`，不改现有 `merged / commit / message / already_merged` 字段。

### 1.4 执行顺序与失败回滚

`branch_merge_run(root, branch, opt)` 与 `task_merge(root, id, opt)` 的 `opt = { dirty_action, commit_message }`，缺省 `abort`：

1. 取 `MAIN_GIT_LOCK`。提交 `.project-os/**` 状态文件（保持现状）。
2. 算 `merge_plan`；`overlap` 非空时按 `dirty_action` 处理，`abort` 或没给 `commit_message` 直接返回结构化 `DirtyBlock { overlap, other_dirty }`，不返回纯字符串错误。
3. 合并；失败时若步骤 2 执行过 stash，先恢复 stash 再返回 `合并失败，已回滚：<git 错误>`；恢复也失败则把 stash oid 写进错误。
4. 成功时清理 worktree / 分支、更新任务状态照旧；stash 恢复结果并入 `message`。

### 1.5 前端（BranchesView.vue / TasksView.vue）

- 点「合并」先 `invoke("branch_merge_plan")`，不再等预检失败后才弹错。
- `overlap` 为空照旧直接合并；非空弹 `AppDialog`：重叠文件列表 + 单选（提交这些改动 / 暂存后合并 / 取消）+ 提交说明输入框。
- `task_merge` 与 `branch_merge_run` 都透传选项，toast 展示恢复结果。

## 二、冲突分支

原则：**不在主工作区里制造冲突**。主工作区保持干净，冲突在隔离 worktree 中解决；合并仍走原有预检 → 门禁 → `branch_merge`。

### 2.1 任务分支：交回原任务 Agent 在原 worktree 里解决

入口：分支详情冲突面板列出冲突文件并给「让 Agent 解决冲突」；任务状态限 `review` / `failed` / `terminated`，Agent 自检有效。

后端 `task_resolve_conflict(root, id)`：

1. 前置校验：Git 仓库、任务有 `branch`、状态符合、`state.running` 不含该 id（开始前先占位，避免重复点击并发）；`ensure_agent_ready`；分支与主分支预检确实有冲突（无冲突直接返回「无冲突，可直接合并」）。
2. 取 `MAIN_GIT_LOCK` 做准备工作：
   - `ensure_task_worktree` 取回 worktree，确认分支名与 `t.branch` 一致。
   - worktree 有未提交改动时先 `commit_task_worktree` 落到任务分支。
   - 若已有 `MERGE_HEAD`（上次解决被中断），不重新 merge，直接读当前冲突继续。
   - 否则在 worktree 内 `git merge <target> --no-edit`：退出码 0 说明并已无冲突合并，清 `merge_state` 返回「主分支已并入，无冲突，重新预检即可」；非 0 时用 `git diff --name-only --diff-filter=U` 取冲突文件，为空则 `git merge --abort` 后报 git 原始错误；有冲突则写入任务元数据 `merge_state`：

     ```json
     { "main_head": "<target 当时提交>", "conflicts": ["docs/a.md"], "started_at": 1797700000 }
     ```

3. 释放锁，走 `task_dispatch_impl` 的 resume 分支派发（原会话 `load_session` 失败时按现有逻辑降级新会话）。补充说明：

   ```
   主分支已更新，当前任务分支与主分支存在冲突。冲突文件：
   - docs/a.md

   请先读冲突文件（含 <<<<<<< / ======= / >>>>>>> 标记），结合原任务目标保留双方有效改动并解决冲突；
   不要执行 git merge --abort，不要修改主工作区；完成后运行相关验证并把结果提交到当前任务分支。
   ```

4. 本次运行的 `sector_scopes` 追加冲突文件所在目录（`path` 的父目录，根目录文件用 `.`）：冲突可能落在任务原选板块之外（共享文件、改名），否则权限策略会拦住 Agent 写入。
5. 运行结束后的硬校验（在做状态收尾之前）：
   - `git ls-files -u` 仍有记录：即使 Agent 自称完成也判 `failed`，`last_error` 写「仍有未解决冲突：<文件>」，保留 `merge_state`，不调用盲提交。
   - 无未解决路径但 `MERGE_HEAD` 仍在（Agent 改了没提交）：先 `git add -A` + `git commit --no-edit` 生成合并提交（`commit_task_worktree` 需加保护：检测到未解决路径时直接报错，禁止用 `add -A` 把带冲突标记的文件当已解决提交）。
   - `MERGE_HEAD` 消失：清空 `merge_state`，按现有逻辑落到 `review`。
6. 任务分支 HEAD 因解决冲突前进后，现有 `gate_block_reason` 的 HEAD 比对会自动判门禁过期，必须重跑测试，无需新规则。

配套：

- `task_resolve_state(root, id)` 返回 `{ in_progress, conflicts, unresolved, main_head }`：`unresolved` 实时取 `git diff --name-only --diff-filter=U`，前端显示「解决冲突中（已解决 x / y）」。
- `task_abort_resolve(root, id)`：`MAIN_GIT_LOCK` 内，worktree 有 `MERGE_HEAD` 时 `git merge --abort`，成功才清 `merge_state`；失败（例如工作区已被改得无法还原）返回错误并保留 `merge_state`，不静默成功。

### 2.2 普通分支（无关联任务或 Agent 不可用）

- `branch_resolve_open(root, branch)`：校验不是当前分支、没有现成 worktree；在 `<仓库名>.worktrees/_resolve/<分支名转义>` 建临时 worktree 检出该分支，再 `git merge <target> --no-edit` 留下冲突标记；返回 `{ path, conflicts }`。分支名把 `/ \ :` 等替换为 `-`。
- `branch_resolve_state(root, branch)` 返回同上的冲突 / 未解决列表；界面给出路径，由用户在编辑器里解决并提交。
- `branch_resolve_close(root, branch)`：有 `MERGE_HEAD` 先 `git merge --abort`，再 `git worktree remove --force` + `git worktree prune`。不碰主工作区，不改任务状态。

## 三、代码落点

| 位置 | 改动 |
|---|---|
| `coloop-core/src/gitops.rs` | `DirtyEntry`、`dirty_entries()`、`merge_plan()`、`commit_paths_as_user()`、`stash_dirty()/locate_stash()/restore_stash()`、`worktree_merge_main()`、`unmerged_paths()`、`merge_head_exists()`、`abort_worktree_merge()`；`is_clean` / `dirty_paths` 改走新实现；`commit_task_worktree` 增加未解决冲突保护 |
| `coloop-core/src/models.rs` | `MergePlan`、`StashOutcome`、`DirtyEntry` 等序列化结构 |
| `src-tauri/src/lib.rs` | `branch_merge_plan`、`branch_merge_run` / `task_merge` 增加选项；`branch_merge_run` 校验任务是否执行中；`task_resolve_conflict`、`task_resolve_state`、`task_abort_resolve`、`branch_resolve_open/state/close`；`task_dispatch_impl` 支持追加解决范围并在收尾前做冲突校验 |
| `src-tauri/src/taskmeta.rs` | `merge_state: Option<MergeState>` |
| `src/components/BranchesView.vue` | 合并弹窗、冲突面板按钮、解决进度与放弃入口 |
| `src/components/TasksView.vue` | 任务详情显示「解决冲突中」及放弃按钮 |

## 四、实测依据（git 2.54.0.windows.1）

| 场景 | 实测结果 |
|---|---|
| 主工作区改无关文件后 `merge --no-ff` | 成功（exit 0），本地改动保留 |
| 主工作区改同一文件后 `merge` | 拒绝（exit 2），无 `MERGE_HEAD`，本地改动保留 |
| 重叠改动 stash → merge → `stash pop` | pop 冲突（exit 1），stash 条目保留，工作区该文件为 `UU` |
| `status --porcelain=v1 -z -uall` | `R  c.txt\0b.txt\0?? newdir/sub/x.txt\0`，改名多一条无前缀旧路径记录，未跟踪目录展开到文件 |
| `merge-tree --write-tree --name-only` 冲突 | exit 1，stdout 首行 tree oid、其后冲突文件；成功时 exit 0 仅一行 oid |
| worktree 内 `merge` 冲突 → 改文件 `add` + `commit --no-edit` | 提交成功，重新预检通过 |
| worktree 内 `merge --abort` | exit 0，HEAD 与工作区回到合并前 |

## 五、边界与取舍

- 主工作区不在主分支仍保持「先切回主分支」的拒绝，不扩展为跨分支合并。
- 不用 rebase 改任务分支历史，沿用 `--no-ff` 合并提交，与现有 `branch_merge` 风格一致。
- 暂存用 `-u` 不含 ignored 文件；`.project-os/knowledge.md` 等临时文件本来就不进脏清单。
- 外部手工 git 操作无法被 `MAIN_GIT_LOCK` 约束，依赖上表 git 自身的拒绝与无半合并状态兜底。
- 普通分支解决后不会自动合并，需回到分支详情重新预检、走正常合并。

## 六、分期与验收

**第一期：脏工作区处理**（不涉及 Agent）
- `dirty_entries` / `merge_plan` 落地；`is_clean`、`dirty_paths` 统一；现有 `gitops` 测试通过并新增：无关脏文件可合并、重叠脏文件返回 `DirtyBlock`、commit 选项只提交重叠文件、stash 合并后恢复、stash 恢复冲突保留条目。
- 验收：主工作区只有 `.project-os/knowledge.md` 时可合并；改无关文件可直接合并且改动仍在；改同一文件时弹窗三选一，各路径结果与上表一致。

**第二期：任务分支冲突解决**
- `task_resolve_conflict` / `state` / `abort` + `merge_state` + 收尾校验；测试：worktree 冲突 → 模拟 Agent 解决提交 → 预检通过；不提交时由收尾补合并提交；留有未解决路径判失败；放弃后分支恢复原状且 `merge_state` 清空。
- 验收：冲突任务点「让 Agent 解决冲突」后主工作区全程干净；解决后任务回 `review`，门禁提示需重跑；放弃解决后预检仍显示原冲突。

**第三期：普通分支临时解决 worktree 与体验**
- `branch_resolve_open/state/close`；分支列表显示落后主分支提交数、冲突文件高亮。