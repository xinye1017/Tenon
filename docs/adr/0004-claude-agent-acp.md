# ADR 0004：Claude Agent ACP

- 状态：已采纳（2026-12-25）
- 依据：`@agentclientprotocol/claude-agent-acp` 0.119.2 的实际输出与随包类型定义

## 决定

- 使用 ACP 协议版本 1（稳定版）。版本 2 仍为预览，不使用。
- 旧包名 `@zed-industries/claude-code-acp` 已弃用，不支持。
- 会话流程：`initialize` → `session/new` → `session/set_mode` → `session/prompt`，取消使用 `session/cancel`。
- 登录状态通过 `claude-agent-acp --cli --setting-sources= auth status` 的退出码判断，并传入与会话相同的环境变量。

## 安全边界

| 设置 | 原因 |
|---|---|
| `session/set_mode` 为 `default`，成功前不发送问题 | 新会话的默认模式是 `auto`，由模型自行批准操作 |
| 未授权工作区时 `tools: []`，授权后只有 `Read`、`Glob`、`Grep` | Windows 上没有可依赖的写入沙箱，因此不提供命令与写入工具 |
| `settingSources: []` | 工作区与用户的设置都可以运行 hooks；用户的 `permissions.allow` 先于审批生效，会让读取工作区外文件不再询问 |
| `strictMcpConfig: true`、`mcpServers: []` | 不加载其他来源的 MCP 服务器 |
| `persistSession: false` | 不在 `~/.claude/projects` 中另存文档内容 |
| `clientCapabilities: {}` | 不向 Agent 提供 Tenon 的文件与终端接口 |

审批只使用 `allow_once` 与 `reject_once`。缺少对应选项时返回 `cancelled`，不改用范围更大的授权。

授权后，读取工作区内的文件不再逐次询问；读取工作区以外的文件会请求批准。

## 用户级连接设置（2026-12-25 用户决定）

用户在 Claude Code 中配置的第三方模型应能直接在 Tenon 中使用。Tenon 只读取 `CLAUDE_CONFIG_DIR`（默认 `~/.claude`）中的 `settings.json`，并仅取：

- `env` 中允许清单内的变量：接口地址、密钥与令牌、自定义请求头、模型与各档映射、代理与证书、Bedrock、Vertex、Foundry。清单见 `crates/tenon-ai/src/providers/claude/user_config.rs`。
- `model` 与 `modelOverrides`，作为会话设置传入。

变量经子进程的环境传递，不进入命令行与协议消息。hooks、permissions、MCP、插件和工作区的 `.claude` 都不加载。没有第三方设置时使用 Claude 自己保存的登录。

不运行 `apiKeyHelper`。它是取得密钥的唯一途径且设置了第三方地址时，拒绝启动会话，否则 Claude 会把官方登录凭据发给该地址。

曾考虑 `settingSources: ["user"]`：实测会运行用户的 hooks，且 `permissions.allow` 含 `Read` 时读取工作区外文件不经审批，因此不采用。
