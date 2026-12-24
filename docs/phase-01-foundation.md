# Tenon（榫）｜Phase 01 — Foundation

> 第一阶段工程任务规划书 · v1.1（工程优化版）  
> 目标版本：v0.1.0-alpha  
> 首发验证平台：Windows x64  
> 技术路线：Rust + GPUI · Files First · Skill First · CLI First

**产品定位：** 本地优先、AI 原生、可扩展的个人知识工作台。Tenon 不拥有用户的知识文件，而是为普通文件与 Agent 提供统一的阅读、交互和组织环境。

## 1. 阶段目标与完成定义

第一阶段只建立两个完整的可运行闭环，以及它们共同依赖的原生底座：

1. **Markdown 阅读闭环**：打开任意本地文件夹 → 浏览真实文件树 → 选择 Markdown → 原生渲染 → 切换或手动编辑样式 TOML → 热重载刷新；外部修改后自动更新，且不改变正文。
2. **AI 交互闭环**：检测本地 Agent → 用户选择提供方 → 创建会话 → 发送问题或文档选区 → 流式显示回答 → 多轮对话 → 停止、失败恢复及可靠清理进程树。

阶段交付必须是可在 Windows 安装、启动、实际阅读文档并使用真实 Agent 的应用，而不是纯 UI Demo。代码、测试、文档、安装产物与性能报告均为交付物。不得以模拟接口通过真实 AI 验收。

### 1.1 本阶段范围

| 优先级 | 范围 |
|---|---|
| P0 | Rust/GPUI 工程、Windows 原生窗口、文件夹工作区、文件树、Markdown 阅读、统一 TOML 主题系统与热重载、AI Provider 抽象、**首选真实 Provider（Codex 或 Claude Code 二选一，由用户在 M0 确认）**端到端接入、基本安全与性能测试 |
| P1 | **第二真实 Provider 接入**、文内选词提问与选区上下文预览、会话持久化、当前文档搜索、常见 Markdown 扩展（双链/Callout/Front Matter 折叠）、内置基础 Skill 与 CLI、安装与使用说明 |
| P2（资源允许） | 通用 OpenAI-compatible API 适配器、额外适配器、数学公式增强、简单媒体预览、设置页样式可视化微调、macOS/Linux 编译检查 |

### 1.2 明确不做

- 不实现完整 Markdown 富文本编辑器、Live Preview 编辑或 AI 自动改写原文；阅读态允许选择/复制文本，样式文件通过外部编辑器或普通文本方式编辑。
- 不实现完整 Intelligent UI（未来 Tenon UI）编译器、交互运行时、ChatGPT 智能 UI 无损导入；只保留 Markdown 扩展块接口，未知块正常显示源码。
- 不实现 Decision Model 自动分类、自适应规则学习、自动文件移动、向量检索、云同步、插件市场、可编程主页、网页剪藏和全格式处理流水线。
- 不使用 Electron、Tauri、WebView、嵌入 Chromium、HTML/CSS 浏览器式渲染作为核心 UI。第三方 Agent 可作为外部进程存在，不等于 Tenon 的 UI 使用 Web 技术。
- 不要求 MCP Server，不读取其他软件私有登录令牌，不将安装 ChatGPT 客户端等同于拥有可调用的模型 API。

## 2. 不可违反的架构约束

- **Files First**：工作区为用户选择的普通目录；Markdown、图片和附件保持原名和原路径，无私有包装、不强制导入、不强制 Front Matter、不把正文搬入数据库。
- **Native First**：Tenon 自身为 Rust + GPUI；Markdown、AI 消息和主题均由 GPUI 原生绘制。
- **Read-only by default**：打开文件夹不扫描重组、不改动原文、不生成批量元数据。若需写入 `.tenon/`，明确告知用户并按其选择执行；默认设置与缓存放 OS 应用数据目录。
- **Skill First + CLI First**：Agent 直接读取普通文档及内置技能文件；校验能力通过 CLI 提供，MCP 不是前置条件。
- **Performance First**：单主窗口、按需启动 Agent、增量刷新、有界缓存、不常驻模型、无无意义的后台轮询。
- **Security First**：用户明确授权 Agent 工作目录和上下文；不默认允许修改文件或执行任意工具。实际能力取决于提供方支持的沙箱、审批与权限机制，不能把应用提示词当安全边界。
- **Dependency discipline**：在 M0 跑通后立即锁定兼容的 GPUI/GPUI Kit 版本（具体版本号或 commit hash）及 `Cargo.lock`；只启用需要的 feature，不同时引入多个不兼容 GPUI 版本。

## 3. 技术选型与前置验证

| 层级 | 方案 |
|---|---|
| 应用 | Rust stable，Cargo Workspace；MSVC Windows 工具链 |
| UI | GPUI，优先评估 Longbridge GPUI Kit 的原生组件与 Markdown TextView；必要时直接扩展 GPUI |
| Markdown | 优先复用 Kit 已有解析与渲染能力；若不足再评估 `pulldown-cmark` / `comrak`，不维护两套互相冲突的解析模型 |
| 主题 | `serde` + `toml`，单一主题文件内分 `[app]` 与 `[markdown]` 节，映射至 GPUI Kit 主题体系 |
| 文件 | `std::fs` / `tokio::fs`，`notify` 文件监听，按需读取 |
| 任务与通信 | GPUI executor + 有界通道；需要异步 I/O 时使用一个共享 Tokio runtime，UI 状态更新统一返回 GPUI 主线程 |
| Agent | Codex App Server（stdio JSON-RPC）；Claude Code 通过 Claude Agent ACP adapter（稳定 ACP 版本）；Windows 进程树使用 Job Object 托管 |
| 存储 | 普通 Markdown 文件；应用设置 TOML/JSON；会话 JSONL 或 JSON 原子保存；本阶段不强制 SQLite |
| 错误与日志 | `thiserror` / `anyhow`、`tracing`；日志脱敏且有大小上限 |
| CLI | `clap`（按需），与桌面共享解析、主题校验和 Agent 探测逻辑 |

### 3.1 首要技术 Spike（M0，必须先完成）

- 在 Windows 编译并启动 GPUI 官方示例及 GPUI Kit Markdown 示例，确认实际可用版本、许可证、依赖树、GPU 后端、中文字体回退与 DPI 缩放。
- **重点验证高风险项**：中文输入法（AI 输入框候选框跟随）、Markdown 跨块选区复制、表格、相对图片、长文档滚动、以及自定义 TOML 主题如何映射覆盖 GPUI Kit 默认主题。
- **明确降级出口**：若实测发现 `gpui-kit` 原生 Markdown 视图暂不支持跨块自由选区或精确源码位置映射，不得耗费数周手写排版选区引擎，应在 ADR 中记录并启用第一阶段降级方案（见 6.1 节）。
- 实测首选真实 Provider（Codex App Server 或 Claude Agent ACP）的握手、流式消息、权限请求、取消、正常退出及 Windows Job Object 子进程树清理。不凭记忆编造协议 API。
- 对干净的 native Release 示例测量启动与内存，作为后续预算基线。
- 输出 `docs/adr/0001-native-stack.md`、`0002-markdown-renderer.md`、`0003-agent-transport.md`，记录锁定的依赖版本、选型理由、降级策略与替代方案。
- 若 Kit 无法支持关键能力，先评估上游支持、扩展组件或受控 fork；不得未经用户同意切回 WebView 方案。

官方参考：
- GPUI：https://github.com/zed-industries/gpui
- GPUI Kit：https://github.com/longbridge/gpui-kit
- GPUI Kit 文档：https://gpui-kit.com/
- Codex App Server：https://learn.chatgpt.com/docs/app-server
- Codex 源码：https://github.com/openai/codex/tree/main/codex-rs/app-server
- ACP：https://agentclientprotocol.com/
- Claude Agent ACP：https://github.com/agentclientprotocol/claude-agent-acp

## 4. 工程结构

第一阶段采用**适度精简的 Cargo Workspace**，减少跨 crate 重复定义 trait 和编译开销；待后续阶段代码量增长后再按模块边界拆分。

```text
Tenon/
├── Cargo.toml
├── Cargo.lock
├── rust-toolchain.toml
├── AGENTS.md                 # 精简版 Agent 执行指南（≤ 100 行）
├── apps/
│   ├── desktop/              # GPUI 主窗口、状态组合、路由
│   └── cli/                  # doctor、主题/文档检查
├── crates/
│   ├── tenon-core/           # 模块化拆分：workspace/fs, markdown, theme, error
│   ├── tenon-ai/             # Provider 接口、会话、Windows Job Object 进程管理、协议适配
│   │   └── src/providers/    # codex, claude_acp, mock
│   └── tenon-ui/             # GPUI 可复用组件及阅读/对话视图
├── assets/
├── themes/                   # 内置主题 TOML（Paper / Light / Dark）
├── skills/
│   └── tenon-markdown/       # SKILL.md + references + examples
├── schemas/
│   └── theme-v1.schema.json
├── fixtures/                 # Markdown / 主题 / 协议录制样例
├── tests/
├── benchmarks/
└── docs/
    ├── phase-01-foundation.md
    ├── progress.md           # Agent 维护的进度与验证记录
    ├── adr/
    ├── architecture.md
    ├── user-guide.md
    ├── agent-integration.md
    └── performance.md
```

依赖原则：`tenon-core` 不依赖 UI 或 Agent；`tenon-ai` 不依赖桌面 UI；`tenon-ui` 组合 core 与 ai 的接口。Agent 不直接拥有窗口状态。第一阶段不引入通用 ECS、复杂事件总线或全量插件运行时。

## 5. 原生工作台（M1）

### 5.1 基础 Shell

- Windows 原生窗口，遵守系统最小化、最大化、关闭、DPI 与键盘行为。
- 三栏布局：左侧真实文件树，中间 Markdown 阅读器，右侧可折叠 AI 侧栏；分隔线可拖动并保存宽度。
- 顶部面包屑、当前文件、主题选择、AI 提供方状态；空工作区提示打开本地文件夹。
- 快捷键：打开文件夹、搜索当前文档、切换文件树、切换 AI 侧栏、复制选区；与系统快捷键不冲突。
- 不默认实现完整多标签系统；支持历史返回/前进和最近文件（若影响工期则移到 P1）。
- 路径含中文、空格、长文件名；适配 100%/150%/200% DPI、窗口最小尺寸与键盘焦点。

### 5.2 文件系统工作区

- 文件夹选择、最近工作区、目录展开/折叠、Markdown 文件打开。
- 文件树按需枚举并虚拟化；默认隐藏系统/隐藏目录和已配置排除目录，不主动遍历符号链接、junction 等循环路径。
- 文档以路径标识，本阶段不要求为每份笔记写 UUID；外部重命名时尽可能追踪，无法确认则提示用户重新打开。
- 检测 UTF-8/UTF-8 BOM；其他编码明确提示，不能无声替换或覆盖原始数据。
- 文件监听对事件合并、去抖；处理创建、修改、原子替换、重命名、删除以及监听溢出后重扫受影响目录。
- 不支持的文件可以在系统中打开；本阶段不承诺所有附件预览。外部路径和 URL 需要明确用户操作，拒绝危险 URI scheme。
- 工作区缓存和打开记录不包含完整文档副本；关闭工作区后释放相应 watcher、缓存及文档状态。

**验收：** 直接打开已有 Obsidian Vault，原目录结构可浏览；在外部编辑器修改 Markdown 后阅读区刷新；对打开前后所有原始笔记及附件做哈希比对，阅读操作不改动任何原文件。

## 6. Markdown 阅读引擎（M2）

### 6.1 阅读功能

| 级别 | 功能 |
|---|---|
| P0 | 标题 H1–H6、段落、粗体/斜体、删除线、引用、有序/无序列表、嵌套列表、分隔线、代码块、行内代码、GFM 表格、任务列表、链接、本地相对图片 |
| P1 | 文档目录、标题锚点、选区复制（纯文本/Markdown）、当前文档查找、YAML Front Matter 折叠展示、Obsidian `[[双链]]`、Callout、脚注、语法高亮 |
| P2 | 数学公式（原生文本/矢量渲染可行性验证）、更多嵌入类型、远程图片显式加载 |

- 普通任务列表仅显示状态；阅读阶段不默认修改其勾选状态。
- 相对路径以当前文件为基准，兼容空格和编码路径。Obsidian 双链歧义提示用户选择，不擅自跳转错误文档。
- 正文中的 HTML 不执行脚本；不实现浏览器 DOM。未知或不安全的内容保留为文本或提示。
- 大文档不每次滚动、主题变化或 AI token 到达就完整重新解析；按内容修订缓存 AST/渲染结构，必要时分块及视口渲染。
- **选区与降级策略**：优先支持原生自由选区并维护选区到原文范围的映射；若底层组件暂不支持跨块选区，第一阶段允许退化为**“按块/段落选中 + 局部纯文本复制 + 一键发送当前段落/文档给 AI”**，并在 UI 中明确标识发送的是纯文本而非精确源码区间，不伪造源码位置。
- 图片解码按需、有尺寸限制；默认不自动访问远程图片，避免第三方追踪。

### 6.2 为未来智能 UI 保留一个最小扩展点

定义文档块与原生渲染器之间的接口，允许根据 fenced code block 的语言标识查找已注册 renderer。默认只有标准代码块渲染器；对于 `tenon-ui` 等未支持的块，显示原始文本。预留源码范围、稳定块 ID 与主题上下文；不提前实现表达式解释器、脚本执行或专有协议。

**验收：** `fixtures/markdown/` 至少包括中英混排、代码、表格、图片、空文件、错误链接、长文档、未知扩展块等用例；逐项核对无崩溃、无乱码、无越界、可选区复制、未知语法可读；所有样例保留原始 Markdown。

## 7. 自定义 Markdown 样式（M3）

### 7.1 视觉原则

参考 kaku 的克制、精致排版和 Obsidian 的主题可定制性，不直接复制其 UI 或源码。默认主题以舒适阅读为目标，强调中文字体回退、行高、段落留白、代码块层次和适度对比度，而不是大量卡片、装饰与阴影。

### 7.2 统一主题体系

- **单一 TOML 主题文件**：第一阶段将应用外壳样式与文档排版样式合并在同一份 `.toml` 文件中（通过 `[app]` 与 `[markdown]` 分节），统一映射至 GPUI Kit 主题体系，避免维护两套独立切换的主题状态。
- AI 消息使用相同 Markdown 渲染器与主题系统，保持阅读一致性。
- 至少预置 `Paper`（暖色纸面）、`Light`（中性浅色）、`Dark`（低眩光深色）三个主题。
- **精简自定义流程**：支持主题切换、打开当前主题 TOML 文件手动编辑、导入/导出，以及保存后**热重载即时生效**；设置页不开发可视化主题编辑器（可视化微调延后至 P2）。
- 无效字段有具体错误位置或字段路径，保留最近可用主题，不能导致崩溃。
- 样式不得写进用户每一份 Markdown，不依赖 CSS 或私有 HTML；主题字段有版本、默认值和范围校验。

示例（提议 schema，需根据 M0 Spike 调整）：

```toml
schema_version = 1
name = "Paper"

[app]
background = "#F8F6F0"
panel = "#F2EFE7"
foreground = "#34332F"
muted = "#77736A"
accent = "#8A6540"
border = "#E3DFD4"

[markdown.body]
font_family = "system"
cjk_fallback = ["Microsoft YaHei UI", "Noto Sans CJK SC"]
font_size = 16
line_height = 1.8
max_width = 820
paragraph_spacing = 14

[markdown.heading.h1]
font_size = 30
font_weight = 600
spacing_before = 26
spacing_after = 14

[markdown.code]
font_family = "Cascadia Code"
font_size = 14
background = "#EEECE5"
radius = 6
```

**验收：** 相同笔记可在三个主题中阅读；切换主题无原文写入、尽量保持滚动位置；手工修改 TOML 后无需重启即可生效；错误配置保留旧样式；针对标题、引用、表格、代码、中文内容建立视觉回归样例。

## 8. AI 原生接入（M4）

### 8.1 连接架构

```text
GPUI AI Panel / Selection Action
              │
       Conversation Manager
              │
       AgentProvider 接口
       ┌──────┴─────────┐
 Codex Provider    Claude Provider
 App Server        ACP Adapter
 stdio JSON-RPC    stdio ACP
       └──────┬─────────┘
   Windows Job Object 托管进程树
```

Tenon 自身无需 Node.js/WebView。若外部适配器需要额外运行时或可执行文件，由用户选择安装已验证的版本；不得悄悄安装或启动。优先使用用户已有的 CLI/官方认证状态，必要时引导用户走提供方官方认证流程。

### 8.2 Provider 抽象与分阶段落地

以下是逻辑契约，不是声明第三方接口的真实 Rust 签名：

```rust
// 设计示意；实际 trait、错误和事件类型由实现确定。
trait AgentProvider {
    // detect() -> Availability + version + capabilities
    // start_session(config) -> SessionHandle
    // send_message(session, prompt, context) -> EventStream
    // cancel(session, turn_id)
    // respond_to_approval(session, request_id, decision)
    // close_session(session)
}
```

统一事件：`SessionReady`、`TextDelta`、`TextCompleted`、`ToolStarted`、`ToolCompleted`、`ApprovalRequested`、`UsageUpdated`（可用时）、`TurnCompleted`、`Cancelled`、`Error`、`Disconnected`。提供方不支持的能力通过 capability 显式禁用，不能伪造模型列表、Token 用量或权限状态。

- **M4b（P0 首选 Provider）**：在 M0 阶段由用户选定 Codex App Server 或 Claude Agent ACP 之一作为首发 P0，完成完整端到端验收。
- **M4c（P1 第二 Provider）**：复用同一套 `AgentProvider` 抽象与会话 UI，接入另一家 Provider，验证多提供方切换。
- **Mock Provider**：用于单元测试、流式 UI、失败测试；不得替代真实验收。

### 8.3 Agent 探测与设置

- 按需检查 PATH、已知安装位置与用户手动指定的 executable；Windows 处理 `.exe` / `.cmd` 等实际入口，安全构造参数，不拼接来自文档的 shell 命令。
- 区分未安装、已安装未认证、版本不兼容、可连接、忙碌、断开、失败；认证状态若不能检测则显示未知。
- 默认不在启动时连接所有 Agent；用户第一次选择发送消息才启动子进程。
- 设置中可选择默认 Provider、实际支持的模型/选项、工作目录、权限模式；错误信息给出可执行解决步骤。

### 8.4 会话 UI 与进程生命周期

- 右侧可折叠面板，支持新建会话、选择提供方、输入（中文 IME）、发送、停止生成、复制回复、多轮对话。
- 流式 Markdown：合并高频增量，限制 UI 刷新频率；代码块未闭合等中间状态安全显示，完成后最终渲染。
- 显示当前会话上下文（当前文件/选区/无文件）；工具事件和审批可查看，不默认显示敏感原始协议日志。
- 会话与提供方绑定；切换提供方创建新会话或明确复制上下文，不假装不同 Agent 共享会话 ID。
- 会话历史可持久化为普通 JSONL/JSON（应用数据目录）；恢复失败可新建会话，不重复发送上轮请求。
- **Windows 进程树清理（强制要求）**：Windows 平台必须使用 **Job Object（配置 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`）** 托管自建 Agent 子进程树，避免 `.cmd` 包装脚本在 `Child::kill()` 后留下 `node.exe` 等孤儿进程；同时确保不误杀用户独立启动的 Agent。

### 8.5 选词询问

阅读器选中文字（或降级模式选中段落）后提供“询问 AI”。发送前显示选区、文件路径、是否携带额外正文及目标 Provider；默认只发送选区和必要上下文。当前文档全文、其他文件或工作区工具访问需要显式允许。

### 8.6 安全与隐私

- 默认为只读问答，Agent 工具/文件权限采用提供方实际支持的最小权限或沙箱；若无法可靠限制，不启用该模式的工作区工具访问，或要求用户明确选择并说明风险。
- 文档作为不可信输入，不能以其正文覆盖 Skill、权限规则或系统操作；网页/文档内指令不自动执行。
- 任何 Agent 写入、命令执行、网络访问按提供方权限审批与 Tenon 策略管理。第一阶段不提供自动批准或 bypass 模式。
- 不导入 ChatGPT 客户端私有账号、cookie 或 token；日志不记录密钥、完整文档及认证头。

**验收：** 首选 Provider（P0）及第二 Provider（P1）分别完成真实流式回答、至少两轮会话、一次停止生成、一次选区提问；模拟崩溃或断网，应用仍可用且无孤儿进程残留；验证拒绝权限后 Agent 不执行该请求。

## 9. 内置 Skill 与 CLI（M5）

本阶段只发布基础 `tenon-markdown` Skill，不假装已支持未来 Intelligent UI。内容包括标准 Markdown 规范、Tenon 支持的扩展、主题字段、文件路径、安全约束、CLI 检查方法以及示例。

```text
skills/tenon-markdown/
├── SKILL.md
├── references/
│   ├── markdown-support.md
│   ├── theme-schema.md
│   └── workspace-safety.md
└── examples/
    ├── research-note.md
    └── paper.toml
```

- 安装包携带官方技能资源，与程序版本同步，路径不依赖源码仓库。
- Tenon 自己启动的 Agent：通过原生技能注册或启动上下文提供 Skill 入口与文件路径。
- 独立启动的 Agent：根据其实际支持的 Skills 发现目录，提供用户确认后的链接/同步或工作区指令；不无提示改写 `AGENTS.md` / `CLAUDE.md`。
- CLI 输出稳定、可机器解析（`--json`），明确退出码。

拟定 CLI（保持克制）：

```text
tenon --version
tenon doctor --json
tenon agents list --json
tenon markdown check <file> --json
tenon theme validate <theme.toml> --json
tenon skills path
```

**验收：** 从安装后的软件位置运行 CLI，无须源码目录；真实 Agent 能读到随安装分发的 Skill 与示例、生成受支持的 Markdown 和合法主题并通过 CLI 校验。

## 10. 性能与稳定性（M6）

以下是设计预算而非已有实测承诺。首发 Windows x64 Release，在目标机器建立基线。测量 Tenon 主进程及其自建辅助进程，外部 Agent 单列；同时单独记录 GPU 显存、工作集和 private bytes。

| 指标 | 初期目标 |
|---|---|
| 空工作区稳定空闲内存 | Private bytes ≤ 80 MiB（挑战目标）；超过需解释并记录优化路径 |
| 打开 10,000 项文件工作区，阅读普通文档 | Private bytes ≤ 150 MiB，记录真实文件树大小和缓存规模 |
| 冷启动到可交互窗口 | P95 ≤ 1.5 s，至少 10 次，注明缓存状态 |
| 本地普通 Markdown 打开 | P95 ≤ 150 ms（≤100 KiB、不含远程资源，暖文件缓存） |
| 空闲 CPU | 60 s 平均 ≤ 0.5% |
| 阅读滚动 | 60 Hz 目标，典型文档帧耗时 P95 ≤ 16.7 ms |
| Agent 流式渲染 | 从本地收到事件到可见更新 P95 ≤ 100 ms，不计网络推理 |
| 进程清理 | 关闭/停止后的自建进程树无僵留（通过任务管理器/进程枚举验证） |
| 内存趋势 | 反复打开/关闭文档、切换主题和会话后不持续单调增长 |

稳定性场景：文件被删除、锁定、损坏、移动；Agent 输出畸形 JSON、长行、Unicode 增量、超时、进程退出；无 GPU/不兼容驱动时明确报错；主题损坏；大图片和长代码块；退出期间仍有任务运行。

## 11. 执行顺序与里程碑

| ID | 工作包 | 依赖 | 估计 | Gate |
|---|---|---|---|---|
| M0 | 依赖与协议 Spike（含中文 IME/选区/Job Object 验证）、ADR、性能基线 | 无 | 1–3 人日 | Windows 示例、首选 Agent 握手可运行，锁死依赖 |
| M1 | Cargo Workspace、应用 Shell、真实文件树、文件监听 | M0 | 3–5 人日 | 打开 Obsidian Vault，文件树与外部修改一致 |
| M2 | Markdown 阅读、选区复制（或降级方案）、链接/图片、兼容测试 | M1 | 4–7 人日 | fixture 覆盖 P0，原文哈希不变 |
| M3 | 统一主题 schema、三种主题、TOML 热更新与视觉测试 | M2 | 2–4 人日 | 手改 TOML 即时生效，无效主题可恢复 |
| M4a | Provider 抽象、Mock、会话 UI 与 Job Object 进程生命周期 | M0/M1 | 3–5 人日 | Mock 流式/取消/错误通过，进程树清理无残留 |
| M4b | 首选真实 Provider（P0）适配、选区上下文、审批 | M4a/M2 | 3–5 人日 | 首选 Provider 真实端到端验收 |
| M4c | 第二真实 Provider（P1）适配与切换验证 | M4b | 2–4 人日 | 双 Provider 切换与端到端验收 |
| M5 | 内置 Skill、CLI、安装资源与用户指南 | M2/M3/M4b | 2–4 人日 | 安装环境中 Skill/CLI 可用 |
| M6 | 性能分析、稳定性、CI、打包与发布报告 | M1–M5 | 3–6 人日 | Windows Release 安装、功能和性能报告 |

## 12. 测试、CI 与交付

### 12.1 测试矩阵

- 单元测试：路径边界、主题字段、Markdown 扩展选择、协议解析、状态机、权限映射、取消。
- 集成测试：临时 Vault 外部变更、文件树重命名/删除、主题热载入、模拟 Agent 分块输出与 Windows Job Object 进程树回收。
- GUI / 人工测试：GPUI 组件布局、焦点、选区、键盘、主题切换；中文 IME 和 100%/150%/200% DPI 提供人工测试清单及结果。
- 真实验收：用户认证环境运行真实 Agent；CI 不上传个人凭证或真实知识库，不假装 Mock 等于在线能力。
- 安全测试：越权路径/链接、恶意文档、权限拒绝、失效主题、日志脱敏及原文件哈希检查。

### 12.2 CI 最低标准

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release --locked
```

### 12.3 发布交付物

- 源码、`Cargo.lock`、版本标签 `v0.1.0-alpha`（验收通过后标记）。
- Windows x64 安装包或便携发布包（含官方主题、Skill 和 CLI）。
- README、架构图/ADR、主题 schema 与样例、Agent 兼容矩阵、用户指南、`docs/acceptance-report.md`、`docs/performance.md`。

## 13. 最终验收清单

- [ ] A01：Windows Release 原生启动，无浏览器渲染引擎参与核心 UI。
- [ ] A02：打开已有 Obsidian Vault，无导入与转换，文件与附件哈希保持不变。
- [ ] A03：浏览真实文件树，打开 Markdown，外部修改/删除/重命名行为正确。
- [ ] A04：所有 P0 Markdown 语法通过 fixture 验收，长文档可流畅阅读。
- [ ] A05：三个主题可切换，自定义 TOML 实时生效，错误主题可恢复。
- [ ] A06：首选真实 Provider（P0）流式对话、多轮、取消与权限行为验证。
- [ ] A07（P1）：第二真实 Provider 流式对话、多轮、取消与权限行为验证。
- [ ] A08：选词询问发送明确的上下文；AI 消息复用阅读器渲染能力。
- [ ] A09：缺失 Agent、断网、崩溃不影响本地阅读，退出后无僵留自建子进程。
- [ ] A10：内置 Skill 与参考文件随安装分发，CLI 可校验主题与文档兼容性。
- [ ] A11：原文件哈希保护、日志脱敏、审批及路径安全测试通过。
- [ ] A12：Release 性能实测报告完成，未达预算的项明确列出原因和计划。
- [ ] A13：CI、安装包、README、架构文档、已知限制均已交付。

## 14. 对 Coding Agent 的执行要求

1. 每次新会话先读根目录 `AGENTS.md` 与 `docs/progress.md`，再按当前里程碑查阅本任务书对应章节。
2. 从 M0 开始逐个里程碑实施，每次提交包含可运行代码与测试，不生成大量空壳。
3. 持续维护 `docs/progress.md`：记录任务 ID、已完成、失败、阻塞、验证命令与真实结果。
4. 不可逆操作、改变安全边界、切换技术栈须先获得用户明确许可。
5. 严禁引入 WebView 或用 Mock 掩盖真实 Provider 未接通。

## 15. 下一阶段预留

保持可演进而不过度设计：Markdown 扩展 renderer 供未来智能 UI 使用；Theme schema 可增加组件 tokens；`AgentProvider` 可添加更多适配；普通文件工作区供未来 Decision Model、主动学习及安全移动事务使用；内置 Skill 目录供未来智能 Markdown、分类学习、主页和插件开发技能扩展。

**Phase 01 的成功标准：不靠未来功能证明当前价值。Tenon 必须已经是一个轻量、漂亮、可靠的本地 Markdown 阅读器，同时可以自然地与用户已有的 AI Agent 协作。**