# ADR 0003：Agent 传输与进程托管

- 状态：已采纳（M0，2026-12-25）；需要登录的部分尚未实测
- 决定：P0 Provider 为 Codex App Server（用户选定），使用 stdio 逐行 JSON，进程树由 Job Object 托管

## 协议

验证版本为 `@openai/codex` 0.180.0（npm，Apache-2.0）。消息结构来自该版本自带的生成器，不是凭记忆编写：

```powershell
codex app-server generate-json-schema --out schema
```

| 步骤 | 方法 |
|---|---|
| 握手 | `initialize` 请求，然后发送 `initialized` 通知 |
| 认证状态 | `account/read`，返回 `account` 与 `requiresOpenaiAuth` |
| 会话 | `thread/start`，设置 `sandbox: read-only`、`approvalPolicy: on-request` |
| 发送 | `turn/start` |
| 流式文本 | `item/agentMessage/delta` 通知 |
| 权限 | 服务端请求 `item/commandExecution/requestApproval`、`item/fileChange/requestApproval`、`item/permissions/requestApproval` |
| 取消 | `turn/interrupt`，之后 `turn/completed` 的状态为 `interrupted` |

- 每行一个 JSON 对象，不含 `jsonrpc` 字段。
- 服务端也会发出带 `id` 的请求，因此不能只按 `id` 判断是否为响应。
- 方法不存在时返回错误，连接保持可用。
- app-server 标注为 experimental，适配层必须检查版本，并容忍未知的通知。
- stderr 含有账号与环境信息，不得原样写入日志。

## 进程托管

npm 安装的 `codex.cmd` 会产生 `cmd.exe → node.exe → codex.exe` 进程链。一次未使用 Job 的试验中，关闭 stdin 10 秒后进程链仍未退出，启动它的脚本结束后 `node.exe` 与 `codex.exe` 仍在运行；这一现象没有稳定复现，但说明不能依赖自行退出。

1. 每个 Agent 使用一个 Job Object，设置 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`。
2. 以 `CREATE_SUSPENDED` 创建进程，加入 Job 之后才恢复运行，孙进程无法在加入之前逃逸。
3. 正常退出时先关闭 stdin 并限时等待，超时后关闭 Job。
4. 不按进程名清理，避免误杀用户自己启动的 Agent。

## 实测

| 项 | 结果 |
|---|---|
| 握手、认证状态、创建会话 | PASS（首次握手约 150 ms） |
| 关闭 stdin 后正常退出 | PASS（约 0.6 s） |
| 宿主进程被强杀后，进程树清理 | PASS（约 10 ms，无残留） |
| 独立启动的 Codex 不受影响 | PASS |
| 流式消息、权限请求、取消 | NOT RUN，需要登录 |

## 替代方案

- WebSocket 传输：会开放本地端口，没有必要。
- `codex exec`：不支持多轮会话与审批交互。
- 只用 `Child::kill()`：只结束 `cmd.exe`，违反红线。

## M4b 补充

- 会话使用 `ephemeral: true`，记录由 Tenon 保存。
- 只读沙箱不限制读取范围。用户未授权工作区时，通过 `thread/start` 的 `config` 关闭 `shell_tool`、`unified_exec` 与 `view_image`，工作目录为应用数据目录中的空目录。
- `project_doc_max_bytes` 设为 0：工作区中的 `AGENTS.md` 是不可信资料，不作为指令加载。
- `item/permissions/requestApproval` 没有拒绝选项，返回空权限等同于拒绝。

## 用户的 `config.toml`（2026-12-25 用户决定）

- 沿用 `model`、`model_provider`、`model_providers` 等设置，会话参数不覆盖它们；沙箱、审批策略与工具开关仍由 Tenon 指定，优先于用户设置。
- 会话开始前通过 `config/read` 取得 MCP 服务器名称，并在 `thread/start` 中逐个设为 `enabled = false`；传入空的 `mcp_servers` 不会清除已有配置。连接器与插件也关闭。
- 登录状态通过 `account/read` 与 `config/read` 判断。`codex login status` 不考虑第三方接口，会误报未登录。
