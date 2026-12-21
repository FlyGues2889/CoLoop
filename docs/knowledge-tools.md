# 知识库工具指向：本机 MCP 与 Skill 复用

知识库目前只把规范与共识写进 `.project-os/knowledge.md`。各 Agent 的 MCP 与 Skill 配置分散在本机用户目录里，项目内既看不到，也没法直接复用。本文定义一套统一检测与复用规则：检测本机各 Agent 已配置的 MCP 和 Skill，汇总成知识库里的「本机 MCP 与 Skill」段，并按项目配置复制 Skill、把启用的 MCP 带进任务会话。

> 状态：已按本文落地实现，对应代码在 `crates/coloop-core/src/integrations.rs`、`knowledge.rs`、`policy.rs`、`runner.rs`、`gitops.rs` 与 `src-tauri/src/session.rs`。

## 为什么要复制 Skill

现有策略对工作区外的路径一律硬拒绝，`.project-os/**` 里只放行 `.project-os/knowledge.md` 一个文件的只读访问。因此在知识库里只写 Skill 的绝对路径，Agent 读不到；必须把要用的 Skill 复制进工作区，再在知识库里写工作区相对路径。

## 本机检测

按四个 Agent 的用户级配置扫描，只提取名称、类型、命令等元信息。各配置单独解析，某一个损坏只记 warning，不影响其它来源。

| Agent | MCP 配置位置 | MCP 字段 | Skill 目录 |
|---|---|---|---|
| OpenCode | `~/.config/opencode/opencode.json` | `mcp.servers` | `~/.config/opencode/skills` |
| WorkBuddy | `~/.workbuddy/mcp.json` | `mcpServers` | `~/.workbuddy/skills` |
| DSH | `~/.dsh/profiles/desktop/cordis.patch.yml` | `@deepseek-ai/dsh-mcp-client` 块 | `~/.dsh/skills` |
| 豆包 | 本机未发现 MCP 配置 | — | `%LOCALAPPDATA%\doubao_cli\agent_mode\<id>\workspace\.user_skills` |

规则：

- 同名的 MCP 或 Skill 合并为一条，记录它已接入哪些 Agent；Skill 只取名称，正文在复制时读取。
- 只扫描用户级目录；豆包等平台内置 Skill 不复制、不列出，避免刷屏。
- `env`、`header` 等可能携带密钥的值不落盘、不进日志；只有真正建立会话需要时，才当场从原配置读取。
- 某个 Agent 的配置或目录不存在时视为空，不报错。

## 项目配置：`.project-os/integrations.json`

项目级配置文件可选，手工编辑，随任务工作区读取。文件不存在时只生成知识库里的指向说明，不向会话注入任何 MCP。

```json
{
  "version": 1,
  "mcp_enabled": ["m3e"],
  "extra_skill_paths": ["../shared-skills/project-helper"],
  "extra_mcp": {
    "my-mcp": {
      "command": "npx",
      "args": ["-y", "@scope/server"]
    }
  }
}
```

| 字段 | 类型 | 含义 |
|---|---|---|
| `version` | number | 配置版本，当前为 `1` |
| `mcp_enabled` | string[] | 允许注入任务会话的 MCP 名称白名单，名称取自本机检测结果或 `extra_mcp` |
| `extra_skill_paths` | string[] | 额外 Skill 目录，与检测到的用户级 Skill 一并参与复制 |
| `extra_mcp` | object | 项目自定义 MCP，按名称配置命令与参数；不写 `env` 时从本机检测结果同名项取 |

## 知识库段落

渲染 `.project-os/knowledge.md` 时，在「规范」「共识」之后追加「本机 MCP 与 Skill」段；知识库没有任何条目时也要能生成这一段。

- **Skill**：按名称合并成一条，写工作区相对路径 `.project-os/skills/<name>/`，并标注可用 Agent。
- **MCP**：列出名称、传输/类型、可用 Agent 和来源（本机配置或项目 `extra_mcp`）；白名单里启用的项标出「已启用」。

## Skill 复制与权限边界

配置存在时，检测到的用户级 Skill 与 `extra_skill_paths` 一并复制到 `<workspace>/.project-os/skills/<name>/`。逐文件比较，内容一致就跳过，重复渲染幂等；未提供 `.project-os/integrations.json` 时不复制。

- 读取放行：`.project-os/skills/**` 只读放行，与 `.project-os/knowledge.md` 一样不受 `.project-os/**` 拒绝规则影响；混读其它 `.project-os` 文件仍按原策略裁决。
- 板块沙箱同步例外：板块范围校验同样放行 `.project-os/skills/**`，否则选了板块的任务仍读不到 Skill。
- 临时文件：加入临时路径规则（前缀匹配），不进提交、不算任务改动，清理 worktree 时一并移除。

## MCP 注入会话

- 只有 `.project-os/integrations.json` 的 `mcp_enabled` 中列出的 MCP 才会转成 ACP `McpServer`，放进 `NewSessionRequest.mcp_servers`。
- 默认不自动注入：`chrome-devtools`、`windows` 桌面这类 MCP 工具不经过 CoLoop 的权限审批，全量注入等于给所有 Agent 放开权限；需要时由项目显式开启白名单。
- 安全自检模式（全拒绝）不注入。
- 带 MCP 创建会话失败时，退回空列表重试一次，避免任务卡死。
- 续聊路径（`src-tauri/src/session.rs`）也创建 ACP 会话，需要与派发路径使用同一份 MCP 列表；`session/load` 不重建会话时不重复注入。

## 实现落点

| 位置 | 改动 |
|---|---|
| `crates/coloop-core/src/integrations.rs`（新增） | `detect_machine()` 扫描四家配置并按名称合并；`render_section()` 生成知识库段落；`materialize_skills()` 复制启用的 Skill（逐文件比对、幂等）；`session_mcp_servers()` 按白名单生成 ACP `McpServer`，需要 `env` 时现场读取原配置；解析失败记 warning |
| `crates/coloop-core/src/knowledge.rs` | `write_prompt_file_for` / `render_markdown_scoped` 在规范、共识之后追加工具指向段并调用 `materialize_skills`；没有知识条目但存在工具指向时也要写出文件；函数签名不变 |
| `crates/coloop-core/src/runner.rs` | 建会话时把启用的 MCP 放进 `NewSessionRequest.mcp_servers`；自检全拒绝模式跳过；带 MCP 建会话失败退回空列表重试一次 |
| `src-tauri/src/session.rs` | 继续会话新建 ACP 会话时复用同一份 MCP 列表，失败回退与派发路径一致 |
| `crates/coloop-core/src/policy.rs` | 新增 `is_tool_file` 一类的只读判定，放行 `.project-os/skills/**`；与 `knowledge.md` 混读其它 `.project-os` 文件仍拒绝 |
| `crates/coloop-core/src/runner.rs`、`src-tauri/src/session.rs` | 板块沙箱校验对 `.project-os/skills/**` 同步例外 |
| `crates/coloop-core/src/gitops.rs` | `EPHEMERAL_PATHS` / 临时路径规则支持前缀匹配 `.project-os/skills/`，不进提交、不算改动、清理 worktree 时移除 |

复制 Skill 前校验目录名只含常规路径段，拒绝 `..`、绝对路径和符号链接逃逸；源目录缺失只记 warning。

## 验收清单

1. 四家配置各放一份 fixture，缺失或 JSON/YAML 损坏时其余来源仍正常解析，只出现 warning。
2. 同名 MCP 或 Skill 合并为一条，可用 Agent 列表完整；渲染结果不含 `env`、`header` 等密钥值。
3. 未提供 `.project-os/integrations.json` 时只生成指向说明，不复制 Skill、不注入 MCP。
4. 开启白名单后，Skill 出现在 `.project-os/skills/<name>/`，二次渲染不重复写；知识库无规范/共识时仍写出文件。
5. Agent 只读访问 `.project-os/skills/**` 放行，读取 `.project-os/policy.json` 仍拒绝；板块任务同样能读 Skill，但不能写 Skill 目录。
6. `git status` 不把复制的 Skill 和 `knowledge.md` 当成任务改动。
7. 白名单为空或自检模式下 `mcp_servers` 为空；带 MCP 建会话失败时以空列表重试成功。

## 测试要点

配置解析用临时目录 fixture，不依赖真实 home：

- 四家配置各自解析与合并去重；
- 知识库段落渲染，包括仅有工具指向、没有规范/共识的情况；
- Skill 复制幂等，配置缺省不复制；
- 策略放行 `.project-os/skills/**`，混读其它 `.project-os` 文件仍拒绝，板块沙箱例外；
- 临时路径不进 git 改动；
- 白名单为空时不注入 MCP，会话创建失败回退一次。