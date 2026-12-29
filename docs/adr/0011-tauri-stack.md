# ADR 0011：迁移至 Tauri v2 桌面壳与 React 前端

- 状态：已采纳（2026-12-28）
- 取代：[ADR 0001](0001-native-stack.md)
- 决定：保留 `tenon-core`、`tenon-ai`、`apps/cli` 与 Rust 1.100.0；移除 `crates/tenon-ui` 与原 GPUI `apps/desktop`；以 Tauri v2（`apps/desktop/src-tauri`）+ React/TypeScript/Tailwind/CodeMirror 6（`apps/desktop`）替代桌面前端。

## 背景

GPUI 0.3.0 + GPUI Kit 1.1.0 前端在多轮精雕（Phase 07 / 07B）后仍难以达到预期的视觉质感与排版灵活性，且存在空闲 CPU VSync 持续唤醒、复杂列表与自定义组件迭代成本高等问题。仓库从初期就将界面无关逻辑严格隔离在 `tenon-core` 与 `tenon-ai` 中（对 GPUI 零引用，保留 93% 测试），适合直接更换桌面壳与前端渲染层。

评估依据见《Tenon Tauri 迁移评估（2026-12-28）》。

## 决定

1. **架构分层**：
   - `crates/tenon-core`：原样保留，仅补充 DTO 序列化派生与语义模型导出（`markdown_model`），确保前端渲染与链接/双链/提示块/图片校验/交互块解析完全同源。
   - `crates/tenon-ai`：原样保留，Windows Job Object 进程树托管（`job.rs`）与 Codex/Claude 协议适配不变；补充少量状态序列化派生。
   - `apps/cli`：原样保留。
   - `apps/desktop`：标准 Tauri v2 工程结构。前端使用 React + TypeScript + Vite + Tailwind CSS + Lucide 图标 + CodeMirror 6；Rust 壳位于 `apps/desktop/src-tauri`（package 名仍为 `tenon-desktop`）。
   - `crates/tenon-ui` 与原 GPUI `apps/desktop`：直接移除，不再并行维护。
2. **范围精简**：
   - 不迁移试验区（`playground`）及助手/试验区侧的 Agent 写盘 UI 入口（`playground/writer.rs`）。
   - 保留手动 Markdown 编辑器主动保存（冲突检测 + `document-history` 撤销副本，遵循 ADR 0010 中手动编辑部分）。
   - 其余核心能力全量迁移：主页模块化、文件树、多标签页、Quick Open、阅读器与编辑器（含分栏预览）、五类交互块（`compare`、`explorer`、`stepper`、`quiz`、`panel`）、知识整理全套件（笔记/集合/规则与回测/计划/单篇与整批移动与撤销/范围）、AI 助手流式会话与审批卡片、收藏队列/收件箱/网页提取/拖放与剪贴板、TOML 主题热重载与 CSS 变量映射、托盘/单实例/全局快捷键。
3. **安全边界（替代原 "No WebView" 红线）**：
   - 前端**禁止**直接访问文件系统、Shell 或任意外部网络。一切读写与进程启动必须经 Tauri command 中介，复用 `tenon-core` 与 `tenon-ai` 的既有边界校验与用户确认流。
   - Tauri v2 `capabilities/default.json` 采用最小权限；启用严格 CSP；禁止在阅读器中使用 `dangerouslySetInnerHTML`，Markdown 正文一律由 `tenon-core` 解析为受约束的语义 JSON 后由 React 组件安全渲染；本地图片通过受控 command（仅限当前文档 `Document::images` 校验通过的本地文件路径，经 base64 data URI 或受限协议）加载。
   - AI 流式增量事件做节流/批量转发，避免逐 token 拥塞 IPC；文件树与大列表按需加载或窗口化渲染。
4. **性能预算重置**：
   - WebView2 / WebKitGTK 引入多进程常驻开销，原 GPUI 基线（空工作区 ≤ 80 MiB、启动首帧 197 ms）不再适用。
   - 迁移后需在真机重新实测冷启动首帧、空闲内存、空闲 CPU、1 万文件树与大文档滚动，并回填 `docs/performance.md`。
5. **关联 PR**：
   - PR #68（`feat/07b-4-acceptance`，GPUI 组件属性编辑）挂起，待用户决定是否关闭；若需组件属性编辑能力，将在 Tauri 前端重新设计实现。

## 影响

- 构建链：Windows CI 仍为首发构建目标（WebView2 Evergreen）；Linux 可通过 `libwebkit2gtk-4.1-dev` 完成编译校验。
- 主题系统：`themes/*.toml` 与 `schemas/theme-v1.schema.json` 格式保持完全兼容，运行时转换为 CSS custom properties 并支持热重载。
- 打包体积：安装包不再是单 exe，预计 Windows 安装包/便携包包含 WebView2 引导或依赖系统预装的 WebView2 Runtime。
- 已知待验项：真实 Codex/Claude 登录端到端验收、真机 Windows 性能基线重测、真实浏览器拖放与系统托盘/全局快捷键行为需在真机完成。
