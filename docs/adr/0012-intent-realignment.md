# ADR 0012：回归初衷——严格只读阅读、项目空间、全文检索与分级自动化边界

- 状态：已采纳（2026-12-28）
- 补充 / 修订：[ADR 0006](0006-inbox-writes.md)、[ADR 0008](0008-controlled-moves.md)、[ADR 0009](0009-decision-provider.md)、[ADR 0010](0010-document-editing.md)、[ADR 0011](0011-tauri-stack.md)

## 背景

《Tenon 当前设计与初衷违背分析（2026-12-28）》指出：尽管技术栈已迁移至 Tauri v2 并移除了试验区与 Agent 写盘 UI 入口，但产品重心仍存在四项偏离：
1. 桌面端保留了冗余的编辑器写盘与草稿审查仪式，偏离"阅读为主、改文件交给外部编辑器或 Agent"。
2. 缺乏要素 4（按项目划分空间、多 Agent 读写进度同步）的最小闭环。
3. 缺乏全库全文检索，无法支持"最近收藏了什么 / 某话题有哪些参考"的问答上下文。
4. 分类与捕获链条仍是双倍人工确认 + 强制先选收件箱门槛，与降低心智负担的初衷相反。

## 决定

### 1. 桌面端回归严格只读阅读器（修订 ADR 0010 / ADR 0011）
- 从桌面端（Rust IPC 与 React 前端）**彻底移除** Markdown 编辑器写盘功能（CodeMirror 6、`open_for_edit`、`save_document`、`save_document_as`、`restore_previous_version` 及 `document-history` 入口）。
- 桌面端移除 `panel` 声明式数据面板渲染、主页 `调整主页` 模块管理、收件箱前置卡片与大面积拖放提示框，以及 AI 助手的 `8/32 KiB` 字节预算二次确认仪式。
- 修改已有笔记交给用户偏好的外部编辑器或外部 Agent 工具。

### 2. 项目空间与多 Agent 进度同步（要素 4 最小闭环）
- **Files First**：每个项目空间就是一个普通目录，核心元数据保存在目录内 `.tenon/project.json`（目标、状态、里程碑、最近 Agent 进度日志），并同步生成人类与外部工具直接可读的 `PROGRESS.md`。
- 全局仅在 `<data_dir>/projects.json` 维护已注册项目目录列表，不建正文数据库。
- 提供 `tenon project {list, init, register, status, update, milestone}` CLI（支持 `--json`）及配套 `skills/tenon-project/SKILL.md`，让 Codex、Antigravity、Muse 等外部 Agent 无需 MCP 即可查询和回写进度。

### 3. 全库全文检索（可重建本地缓存）
- 不引入 `rusqlite` / SQLite C 构建依赖（且 SQLite 默认 `unicode61` 分词器难以处理中文二字词查询，如"滑窗""算法"）。
- 在 `tenon-core::fulltext` 实现纯 Rust **CJK bigram + Unicode 词元增量倒排索引**，仅作为可随时丢弃重建的搜索缓存，磁盘 Markdown 始终是唯一真相源。
- 统一服务于顶栏 Quick Open（文件名 + 全文片段）以及 AI 助手上下文检索（支持"最近收藏"与话题片段一键带入）。

### 4. 分级自动归档与默认收件箱兜底（修订 ADR 0006 / ADR 0009 政策，M-D 实现）
- **默认收件箱**：取消"未选收件箱不得写入"的首次配置门槛。未手动指定收件箱时，优先写入当前工作区 `Inbox/`（若未打开工作区则写入 `<data_dir>/inbox/` 兜底）；用户仍可在设置中随时更改。
- **分级自动化策略（授权范围）**：允许在后续 M-D 阶段接入高置信自动归类与移动（附完整可撤销日志与链接检查），低置信度或冲突项进入异常队列等待人工判断。本轮（M-A ~ M-C）**暂不实现** M-D 的自动归档执行器、AI 要点提取流水线与自定义模型/API Provider。

## 影响
- 前端 JS 打包体积因移除 CodeMirror 6 将显著下降。
- `tenon-core::editor` 暂保留以维持核心层历史单测兼容，但桌面壳与前端不再调用任何写盘编辑接口。
- 后续 M-D 启动前只需在此红线框架下直接实现自动流水线与自定义 Provider。
