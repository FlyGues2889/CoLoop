# 多 Agent 轻量模式：对比、接力与组合预设

说明第 5、6 项后端口径：对比模式（N 个候选独立分支 / worktree，择优晋升）、接力模式（同一任务 / 同一 worktree 顺序回合）、Agent 组合预设。协作组（契约 ContractView 流程）保持不变，不在本文范围；本文只描述轻量模式与协作组之间的边界。

## 一、任务新字段

任务基础记录仍由 `coloop-core` 写入 SQLite（`.project-os/coloop.db`）。新增字段全部 `#[serde(default)]`，旧 JSON / 旧数据自动兼容，缺省即为空。

| 字段 | 类型 | 含义 |
|---|---|---|
| `collab_batch_id` | `Option<String>` | 所属对比批次 id，形如 `cb-` + 8hex；普通任务 / 接力任务为空 |
| `collab_role` | `Option<String>` | `candidate`（候选）/ `primary`（已晋升的主任务）；普通任务为空 |
| `candidate_index` | `Option<u32>` | 批次内候选序号，从 1 开始；主任务与普通任务为空 |
| `relay_plan` | `Option<Vec<RelayStep>>` | 接力计划，有序；`RelayStep { agent, model, thought_level, thought_config_id }`，后两项可空 |
| `relay_index` | `Option<u32>` | 当前回合在 `relay_plan` 中的下标（0 起）；已完成到第几步 |

## 二、对比模式（compare）

### 2.1 模型

一次创建一个批次，批次内每个成员是一个**独立候选任务**：

- 共享任务书：`title`、`goal`、`acceptance`、`acceptance_mode`、`sectors` / `sector`、`sector_mode`、`sector_approved`、`proposal`、`refs`、`note`、`contract_id` / `contract_version` / `contract_clause`、权限预设。
- 各自独立：任务 id、`agent`、`model`、`thought_level`、`thought_config_id`、Git 分支、worktree、会话、权限门禁、outbox 与结算记录。
- 候选任务之间互不知道彼此存在；引用 / 级联规则按单任务口径执行。

### 2.2 状态迁移

候选任务本身沿用既有单任务状态机：

```
draft → running → review → merged / completed / terminated / failed
```

批次级状态由候选任务实时聚合得到（不单独落库），聚合规则见 2.4。

- **创建**：`collab_batch` 生成 N 条候选任务，状态 `draft`，`collab_role = "candidate"`，`candidate_index = 1..N`。
- **派发**：`dispatch = true` 时并发派发每条候选，各自走既有单任务派发链路（独立分支 + worktree、会话 / 权限 / 门禁 / outbox 全沿用）；RPC 不阻塞等待批次跑完，立即返回 `{ batchId, tasks }`。`dispatch = false` 只落草稿。
- **晋升**：`collab_promote(taskId)` 将该候选置为 `collab_role = "primary"`，保留其分支 / worktree；同批其余候选终止（运行中会话发 cancel，状态置 `terminated`）并清理 worktree（不删主工作区）。晋升后批次状态为 `promoted`。
- **整批终止**：`collab_batch_cancel(batchId)` 终止同批所有未结束候选并清理 worktree；已终态的候选保持原样。
- **删除任务**：沿用既有删除规则；批次里删掉某条候选不影响其余候选。

### 2.3 校验

- 成员数 ≥ 2，否则报错「对比模式至少需要 2 个候选成员」。
- 每个成员的 `agent` 必须是已登记的 Agent（`AgentId::parse` 通过），否则报错「未知 Agent：…」。
- `model` / `thought_level` / `thought_config_id` 为空表示走平台默认；可用性探测不在创建时阻断，由前端组合 / 成员可用性口径展示。

### 2.4 批次聚合状态（纯函数）

输入：同批候选任务列表 + 每条的结算状态（来自 `settlement::derive`，`complete / partial / interrupted / uncertain`，进行中为 `null`）。判定按优先级：

1. 存在 `collab_role = "primary"` 的任务 → `promoted`；
2. 全部候选为终态（`merged / completed / terminated / failed`）且全部为 `terminated` → `terminated`；
3. 存在进行态（`running / draft / awaiting_approval`）→ `running`；
4. 其余按结算聚合：
   - 任一结算 `uncertain` → `uncertain`；
   - 全部结算 `complete` → `done`；
   - 其余 → `partial`。

`review` 不属于进行态也不属于终态，落入第 4 步按结算聚合。聚合判定为纯函数，与 I/O 解耦，便于单测。

### 2.5 RPC 列表

| 命令 | 参数 | 返回 |
|---|---|---|
| `collab_batch` | `root, task, members, dispatch` | `{ batchId, tasks: [enrichedTask] }` |
| `collab_index` | `root` | `{ batches: [{ batchId, title, createdAt, status, tasks: [enrichedTask] }] }` |
| `collab_promote` | `root, taskId` | `{ batchId, tasks: [enrichedTask] }` |
| `collab_batch_cancel` | `root, batchId` | `{ batchId, tasks: [enrichedTask] }` |

- `task`：任务书字段对象（`category / title / goal / acceptance / acceptance_mode / sectors / refs / contract_id?` 等），`agent` 由成员列表覆盖，任务对象自带的 agent 被忽略。
- `members`：`[{ agent, model?, thought_level?, thought_config_id? }]`。
- `dispatch`：布尔，缺省 false。
- `collab_index` 按批次最新创建时间倒序；`title` / `createdAt` 取批次内最早候选任务的标题与创建时间。

## 三、接力模式（relay）

### 3.1 模型

接力任务是**一个任务**：同一任务 id、同一分支 / worktree，按 `relay_plan` 顺序跑多个回合；后一回合拿到前一回合的最终回复作为交接上下文。

- `task_dispatch` 传入可选 `relay_agents`（有序数组，≥2，成员结构同对比模式）时：写入 `relay_plan`，`relay_index = 0`。
- 第 1 位（下标 0）按正常派发执行，manifest `mode = "relay"`，写 `dispatch_context` 事件。
- 第 k 位（k ≥ 1）在同一 worktree 继续：把第 k-1 位的最终回复作为交接上下文加入 prompt，manifest 条目含 `prev_reply` / relay 交接说明。
- 每回合结束都更新 `relay_index`，沿用既有回合检查点捕获（checkpoint ref）与 journal（`turn_started` / `turn_ended` / `checkpoint_captured`）。
- **中间回合**（计划 ≥2 步、当前不是最后一步）只落回合检查点、回复与会话上下文：任务保持 `running`，不写 `finalized` 事件、不入队收尾 outbox（`sync_main` / `verify_acceptance` / `cascade_refs` / `cleanup_worktree`），不做主分支同步、不做 AI 验收回写、不做引用级联与 worktree 清理，也不出结算汇总；由后台接力驱动进入下一回合。
- **只有最后一个回合结束**才执行完整收尾：最终 outbox 与 `finalized` 事件同事务入队、主分支同步、AI 验收、引用级联、worktree 清理与结算汇总。
- 中间回合报错 / 取消时，按既有失败 / 终止口径走完整收尾（清理与结算），接力链路终止。

### 3.2 回合边界与会话失配

- 同一 Agent 且任务已有可续用会话（`session_id` 非空、Agent 支持 `session/load`、未处于失贴切回退状态）：沿用原会话续聊。
- **跨 Agent 会话失配**：当前步 Agent ≠ 上一步 Agent，或会话 id 不属于当前 Agent，或会话失切状态成立 → 开新会话（不 `session/load`），只带交接 prompt。
- 切换 Agent 时，旧平台的模型 / 思考强度配置不沿用，未显式指定则回退平台默认。
- 交接上下文只带上一回合最终回复；`reuse = "fresh"` 时不带任何历史回复 / 交接说明（旧回复仍保留在回复历史与 journal 中）。

### 3.3 继续会话 / 重新派发

- `task_resume` / `task_redispatch` 对接力任务：从 `relay_index` 继续剩余回合；`overrides` 覆盖当前步 Agent / 模型 / 思考强度。
- `overrides.relay_agents` 显式传入非空成员列表时，重置 `relay_plan` 为新列表并把 `relay_index` 归 0；未传时保留任务原计划。
- `reuse = "fresh"`：不带上一回合回复，也不续用旧会话；旧分支 / worktree 沿用既有规则处理。
- 接力任务跑完一轮后再次继续会话，按普通单任务续聊口径处理（`relay_index` 不再推进）。

### 3.4 取消 / 插话 / 失败 / 崩溃恢复

- **取消**（`task_cancel`）：只停当前回合与后续调度，不撤销已发生动作；cancel token 由既有运行表管理，中间回合已落到共享分支的改动保留。
- **插话**（`task_interject`）：注入当前正在执行的回合；接力等待下一回合期间不接受插话。
- **回合失败**：某回合报错 / 取消时，接力链路终止，任务落 `failed` / `terminated`，按既有口径收尾；已完成回合的检查点保留，可继续会话或重新派发。
- **崩溃 / 重启**：沿用既有孤儿回收口径——停在 `running` 但不在本进程执行的任务标 `failed`；接力任务恢复后从 `relay_index` 对应回合继续（优先继续会话，失配则开新会话）。
- **通知 / 批量归档**：接力任务按单任务规则工作，无额外分支。

### 3.5 RPC 变化

- `task_dispatch(root, id, ask_timeout?, note?, relay_agents?)`：`relay_agents` 为有序数组；缺省 / `null` 走单 Agent 默认路径。
- `task_resume` / `task_redispatch`：沿用既有参数，接力任务自动按 3.3 继续剩余回合。

## 四、Agent 组合预设（combos）

### 4.1 文件格式

`.project-os/agent-combos.json`（随 Git 版本化，不进运行态忽略清单）：

```json
{
  "version": 1,
  "combos": [
    {
      "id": "combo-…",
      "name": "双模型评审",
      "members": [ { "agent": "codex", "model": "…", "thought_level": "high" } ]
    }
  ]
}
```

- 组合只描述执行配置（Agent / 模型 / 思考强度），**不携带任何权限预设字段**。
- 成员结构可带 `thought_config_id`（后端存为 RelayStep / ComboMember 同名字段）。

### 4.2 校验与去重

- 名称去空白后 2–20 字；成员非空；每个成员 Agent 合法。
- 成员集合按 `(agent, model, thought_level)` 规范化，无序；规范化集合与已有组合相同 → 拒绝，报错「已存在相同成员的组合：<name>」。
- 同 id 保存视为更新（仍走重名 / 重复校验）；id 为空由后端生成（`combo-` + 8hex）。

### 4.3 可用性探测

`combo_list` 返回每个成员 `available` / `reason`：Agent CLI 存在性、模型是否在该 Agent 可用列表、思考强度是否有效；不可用成员仍可查看，但派发入口不允许直接填入。探测口径与前端 `combos.js` 一致。

### 4.4 RPC 列表

| 命令 | 参数 | 返回 |
|---|---|---|
| `combo_list` | `root` | `{ combos: [{ id, name, members: [{ agent, model, thought_level, available, reason }] }] }` |
| `combo_save` | `root, combo` | 保存后的组合视图（同结构） |
| `combo_delete` | `root, id` | `{ deleted: true }` |

## 五、与协作组（契约流程）的边界

- 协作组任务由契约流程创建 / 派发，绑定 `contract_id` / `contract_version` / `contract_clause`，有自己的审批、拆分与升版规则；该流程不经过本文的对比 / 接力 RPC。
- 对比批次候选任务可以绑定契约（`contract_id` 等共享字段原样携带），但契约校验、条款阻断口径与单任务一致；候选之间不构成协作组内的互相依赖。
- 接力任务不绑定契约拆分；如需按条款协作，走协作组流程。
- 任务反推执行方式的口径：有 `relay_plan` → relay；有 `collab_batch_id` → compare；有 `contract_id` → collab；其余 single。

## 六、测试口径

- 对比：批次创建（N 候选、字段、`candidate_index`、独立 id）、成员数 ≥2 校验、聚合状态各分支、晋升（其余 terminated + worktree 清理调用路径）、整批终止。
- 接力：`relay_agents` 校验与 `relay_plan` 存储、`relay_index` 推进逻辑、会话失配判定（同 Agent 续用 / 跨 Agent 新会话）。
- 批次聚合判定为纯函数，直接单测；真实 ACP 全链路（派发 → 权限 → 收尾 → 对比 / 接力）集成测试由后续 Mock ACP 夹件覆盖。
