# ADR 0004：Claude Agent ACP

- 状态：已采纳（2026-12-25）
- 依据：`@agentclientprotocol/claude-agent-acp` 0.119.2 的实际输出与随包类型定义

## 决定

- 使用 ACP 协议版本 1（稳定版）。版本 2 仍为预览，不使用。
- 旧包名 `@zed-industries/claude-code-acp` 已弃用，不支持。
- 会话流程：`initialize` → `session/new` → `session/set_mode` → `session/prompt`，取消使用 `session/cancel`。
- 登录状态通过 `claude-agent-acp --cli auth status` 的退出码判断。

## 安全边界

| 设置 | 原因 |
|---|---|
| `session/set_mode` 为 `default`，成功前不发送问题 | 新会话的默认模式是 `auto`，由模型自行批准操作 |
| 未授权工作区时 `tools: []`，授权后只有 `Read`、`Glob`、`Grep` | Windows 上没有可依赖的写入沙箱，因此不提供命令与写入工具 |
| `settingSources: []` | 工作区的 `.claude/settings.json` 可以声明并运行命令 |
| `strictMcpConfig: true`、`mcpServers: []` | 不加载其他来源的 MCP 服务器 |
| `persistSession: false` | 不在 `~/.claude/projects` 中另存文档内容 |
| `clientCapabilities: {}` | 不向 Agent 提供 Tenon 的文件与终端接口 |

审批只使用 `allow_once` 与 `reject_once`。缺少对应选项时返回 `cancelled`，不改用范围更大的授权。

授权后，读取工作区内的文件不再逐次询问；读取工作区以外的文件会请求批准。
