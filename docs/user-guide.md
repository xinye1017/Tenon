# Tenon 用户指南

Tenon 是本地 Markdown 阅读器，可以就正在阅读的内容向本机的 Codex 或 Claude 提问。它不修改你的笔记。

## 安装

解压便携包，运行 `tenon-desktop.exe`。请保持包内的文件在同一文件夹中；要在终端使用 `tenon` 命令，把该文件夹加入 PATH。

当前版本没有代码签名，Windows 可能显示安全提示。

## 阅读

点击“打开文件夹”选择笔记目录，也可以直接打开 Obsidian Vault。

超过 512 KiB 的文档以只读纯文本显示，没有目录、图片和组件；仍可查找、复制和询问 AI。超过 16 MiB 的文件不能打开。

| 操作 | 快捷键 |
|---|---|
| 查找 | Ctrl+F |
| 下一个、上一个匹配 | F3、Shift+F3 |
| 目录 | Ctrl+Shift+O |
| 复制为 Markdown | Ctrl+Shift+C；选区含自测答案时先提示，再按一次才复制 |
| 就选区询问 AI | Ctrl+L |
| 打开文件夹 | Ctrl+O |
| 显示或隐藏文件树、AI 侧栏 | Ctrl+B、Ctrl+J |
| 进入或退出专注阅读 | F11；Esc 也可退出 |
| 关闭最上层的面板 | Esc |
| 后退、前进，包括文档内的跳转 | Alt+←、Alt+→ |

窗口变窄时，Tenon 会临时收起侧栏，为正文保留至少 560 像素；此时打开的侧栏盖在正文上，按 Esc 返回。放宽窗口后恢复原来的布局。

远程图片不会加载；HTML 按原文显示。

### 笔记本有两块显卡时

Tenon 使用 Windows 列出的第一块显卡，自身没有选择显卡的设置。想省电时，打开 Windows 的“设置 → 系统 → 屏幕 → 显示卡”，点击“浏览”添加 `tenon-desktop.exe`，在“选项”中选“节能”，然后重新启动 Tenon。是否生效可在任务管理器的“详细信息”中查看“GPU 引擎”一列。

### 交互组件

笔记和 AI 回答中的 `tenon-ui` 围栏显示为可以操作的组件：逐步演示、对照、参数图解与自测。点击组件后按方向键切换，自测按 Enter 提交。全部操作在本机完成，不请求模型。格式有误或版本不支持时显示为代码块，并标明原因。

自测的答案保存在源码中。复制为 Markdown 或查看源码会看到答案。

### 试验区

要修改一段内容并立即查看效果时，点击回答下方的“发送到试验区微调”，或点击工具栏的“试验区”后选择“粘贴并预览”。左侧是原文，右侧是预览；窗口较窄时用按钮切换。

- 草稿只在内存中，不保存文件，也不改变笔记或会话。需要保留时点击“复制全文”。
- 原文有误时，预览保持上一次正确的内容并标明“旧预览”。
- 粘贴单个组件的 JSON 后，可以选择“作为交互块预览”。
- 要让 AI 转换一段内容，先在原文中选中它，再点击“询问 AI”，在侧栏确认后发送。

在 `%APPDATA%\Tenon\settings.toml` 中设置 `interactive_blocks = false` 并重新启动，可以全部显示为代码块。

## 整理

点击工具栏的“整理”。Tenon 只读取你选择的范围，决定保存在本机应用数据目录；笔记文件不会被移动或修改。

1. **范围**：选择来源（例如收件箱）与已有的目标文件夹，再点击“开始”。没有选择的文件夹不会读取。
2. **笔记**：回答一个问题，或直接为笔记选择去向。归类只是记录。点击“用于学习”后，它才成为改进规则的示例。
3. **规则**：在本机由示例生成草稿，查看会改变哪些建议，再决定是否启用。与已确认的归类冲突时不能启用。可以停用规则或回退到上一版。
4. **集合**：按文件夹、标签、标题或归类状态查看笔记，同一篇可以出现在多个集合中。
5. **计划**：检查已确认的笔记移动后，哪些链接会失效。本版本不会移动文件。

“请 Codex 判断”和“请 Codex 提炼”会先显示将要发送的全部内容；只有点击“发送”后才会发出。

在“集合”页可以把整理数据复制为 JSON，或清除本工作区的整理数据。

## 主页

启动后先显示主页。读文档时点击顶栏左侧的主页按钮，再按 Esc 就能回到原来的位置。主页列出最近的工作区与文档，“调整主页”可以隐藏或上移其中的部分。

“选择收件箱”用来指定保存收藏内容的文件夹。选定之前，Tenon 不写入任何位置；收件箱不能是符号链接或目录联接。

## 收藏

把文件、文件夹、文字或网址拖到窗口中的任意位置，松手后在收件箱中保存一份副本，原文件不变。同名时保存为“名称 (2)”，不会覆盖。

- 拖入一个 Markdown、文本或图片时，松手在窗口底部可以只读打开，不保存副本。
- 拖入文件夹时，可以作为工作区打开，或把其中的文件复制到收件箱，一次最多 500 个。
- 在主页按 Ctrl+V 可以收藏剪贴板中的文件、图片、文字或网址。

只有提示“已保存到收件箱”之后，文件才真正写入磁盘。

收藏网址时，先保存一个只含链接的文件，再请求该网页，把正文转为 Markdown 另存一篇：

- 只访问公网地址，不发送 Cookie 与登录信息，不执行脚本，不使用系统代理。图片只保留网址，不下载。
- 需要登录或靠脚本显示的网页取不到正文，此时显示“已保存链接，正文未抓取”和原因，可以重试。
- 从网页拖入或粘贴选中的内容时，保留标题、列表、链接、代码与表格，并注明来源。

主页的“收藏”列出每一项的状态。失败的可以重试；程序中途退出时，下次启动会继续，不会保存两份。清空记录不影响收件箱中的文件。

## 主题

工具栏的调色板可以切换主题、选择“跟随系统（浅色 / 深色）”、导入或导出 TOML 文件，以及为当前主题创建可编辑的副本。保存主题文件后立即生效；文件有错误时，界面保留上一个可用的主题并显示错误位置。

## AI

安装并登录至少一个 Agent：

| Agent | 安装 | 登录 |
|---|---|---|
| Codex | `npm install -g @openai/codex@0.180.0` | `codex login` |
| Claude | `npm install -g @agentclientprotocol/claude-agent-acp@0.119.2` | `claude-agent-acp --cli auth login` |

已在 Claude Code 或 Codex 中配置第三方模型时，不需要登录。Tenon 沿用本机的设置，不修改它们：

- **Claude**：读取 `~/.claude/settings.json`（或 `CLAUDE_CONFIG_DIR`）中的接口地址、密钥、模型、代理与云平台设置。hooks、权限规则和 MCP 不生效。不支持 `apiKeyHelper`，请改用 `ANTHROPIC_AUTH_TOKEN` 或 `ANTHROPIC_API_KEY`。
- **Codex**：使用 `config.toml` 中的模型与接口。你配置的 MCP 服务器在 Tenon 中关闭。

`tenon doctor` 和侧栏会显示实际使用的模型与接口主机。45 秒没有收到消息时，侧栏会显示不含密钥的诊断信息。

- 发送前，输入框上方会显示将发送给谁、哪个文件和多少内容。附带全文需要勾选。
- AI 默认不能读取文件。侧栏的文件夹按钮可以授权读取当前工作区；其他位置的文件也可能因此被读取。
- AI 请求执行操作时会显示审批卡片，批准只对这一次有效。
- 会话记录保存在本机应用数据目录的 `sessions` 文件夹，包含你的问题与 AI 的回答。

找不到 Agent 时，在 `%APPDATA%\Tenon\settings.toml` 中指定路径，然后重新启动 Tenon：

```toml
[executables]
codex = 'C:\path\to\codex.cmd'
claude = 'C:\path\to\claude-agent-acp.cmd'
```

## 命令行

```text
tenon doctor
tenon agents list
tenon markdown check <文件> [--workspace <文件夹>]
tenon theme validate <主题.toml>
tenon ui capabilities
tenon skills path [tenon-markdown | tenon-organize]
tenon rules validate <规则.json>
tenon rules evaluate <规则.json> --cases <用例.json>
```

`rules evaluate` 用离线用例评估规则，分别列出示例与独立留出的结果。它只读取这两个文件，不会启用规则。

除 `skills path` 外都支持 `--json`。退出码：0 通过，1 发现问题，2 参数错误或无法读取；使用 `--json` 时，退出码 2 输出 `{"error": "…", "code": 2}`。

## 在其他 Agent 中使用 Skill

Tenon 启动的 Agent 已包含 `tenon-markdown` Skill。要在单独运行的 Codex 或 Claude Code 中使用，请自行复制；Tenon 不会改动它们的配置。编写整理规则的 `tenon-organize` 也可以这样复制，把命令改为 `tenon skills path tenon-organize`：

```powershell
Copy-Item (tenon skills path) "$HOME\.agents\skills\" -Recurse   # Codex
Copy-Item (tenon skills path) "$HOME\.claude\skills\" -Recurse   # Claude Code
```

目标文件夹不存在时先创建。更新 Tenon 后需要重新复制。

## 卸载

删除程序文件夹。设置、自定义主题与会话记录位于 `%APPDATA%\Tenon`，不再需要时一并删除。
