# 知识库工具指向：本机 MCP 与 Skill 复用

知识库目前只把规范与共识写进 `.project-os/knowledge.md`。各 Agent 的 MCP 与 Skill 配置分散在本机用户目录里，项目内既看不到，也没法直接复用。本文定义一套统一检测与复用规则：检测本机各 Agent 已配置的 MCP 和 Skill，汇总成知识库里的「本机 MCP 与 Skill」段，并按项目配置复制 Skill、把启用的 MCP 带进任务会话。

> 状态：本文是规格说明。对应代码改动（`crates/coloop-core/src/integrations.rs`、知识库渲染、策略放行、会话注入等）不在本次任务的 `docs` 可写范围内，尚未落地。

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

启用的 Skill 复制到 `<workspace>/.project-os/skills/<name>/`。逐文件比较，内容一致就跳过，重复渲染幂等。

- 读取放行：`.project-os/skills/**` 只读放行，与 `.project-os/knowledge.md` 一样不受 `.project-os/**` 拒绝规则影响；混读其它 `.project-os` 文件仍按原策略裁决。
- 板块沙箱同步例外：板块范围校验同样放行 `.project-os/skills/**`，否则选了板块的任务仍读不到 Skill。
- 临时文件：加入临时路径规则（前缀匹配），不进提交、不算任务改动，清理 worktree 时一并移除。

## MCP 注入会话

- 只有 `.project-os/integrations.json` 的 `mcp_enabled` 中列出的 MCP 才会转成 ACP `McpServer`，放进 `NewSessionRequest.mcp_servers`。
- 默认不自动注入：`chrome-devtools`、`windows` 桌面这类 MCP 工具不经过 CoLoop 的权限审批，全量注入等于给所有 Agent 放开权限；需要时由项目显式开启白名单。
- 安全自检模式（全拒绝）不注入。
- 带 MCP 创建会话失败时，退回空列表重试一次，避免任务卡死。
- 续聊路径（`src-tauri/src/session.rs`）也创建 ACP 会话，需要与派发路径使用同一份 MCP 列表；`session/load` 不重建会话时不重复注入。

## 测试要点

配置解析用临时目录 fixture，不依赖真实 home：

- 四家配置各自解析与合并去重；
- 知识库段落渲染，包括仅有工具指向、没有规范/共识的情况；
- Skill 复制幂等，配置缺省不复制；
- 策略放行 `.project-os/skills/**`，混读其它 `.project-os` 文件仍拒绝，板块沙箱例外；
- 临时路径不进 git 改动；
- 白名单为空时不注入 MCP，会话创建失败回退一次。