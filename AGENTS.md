# Tenon（榫）— Coding Agent 执行指南

> 本文件为仓库根目录精简指令。完整设计、验收标准与细节请按需查阅 `docs/phase-01-foundation.md`。

## 阶段执行与交接协议（必读）

1. **执行前先盘点进度**：开始任何编码前，必须先读取 `docs/progress.md` 并检查当前目录结构与 `git status`，确认已完成内容、锁定依赖和遗留问题，禁止在未核实的情况下重复实现或覆盖已有成果。
2. **严格按指定阶段执行**：只执行用户本轮明确指定的里程碑（例如 `P5-0`、`P5-1`），未获用户明确指令前，**禁止擅自提前开发后续里程碑的功能**。
3. **到授权终点停止**：用户授权的范围完成并跑通对应验证后停止，不要继续推进下一阶段。
4. **必须留下交接记录**：停止前更新 `docs/progress.md`，写明：
   - 本阶段已完成项与关键文件改动
   - 实际执行的验证命令与真实结果（PASS / FAIL / NOT RUN）
   - 已知限制、踩坑记录或阻塞点
   - 下一阶段的接手入口与注意事项

## 1. 项目定位与当前阶段
- **项目**：Tenon（榫）— 本地优先、AI 原生的个人知识工作台（Windows x64 首发）。
- **技术栈**：Rust 核心（`tenon-core` + `tenon-ai`）+ Tauri v2 桌面壳 + React/TypeScript/Tailwind 前端 + TOML 主题 + 本地 Agent（Codex App Server / Claude Agent ACP）。见 `docs/adr/0011-tauri-stack.md` 与 `docs/adr/0012-intent-realignment.md`。
- **当前阶段**：已完成 Tauri v2 迁移与回归初衷迭代（M-A 瘦身与严格只读、M-B 项目空间与多 Agent CLI 进度同步、M-C 纯 Rust CJK 增量全文检索）。M-D（高置信自动归档执行器、AI 要点提取流水线、自定义 Agent/API Provider）已获政策授权但本轮暂缓实现。PR #68（GPUI 组件属性编辑）挂起待决定。
- **进度追踪**：每次开始与结束任务前，必须读写 `docs/progress.md`。

## 2. 不可违背的红线（Hard Constraints）
1. **Files First & Read-only Reader**：桌面端回归**严格只读阅读器**，已彻底移除编辑器写盘、试验区与 Agent 写盘 UI 入口（修改已有笔记交给外部编辑器或 Agent）。允许的两类受控写入：① **收藏新建**：用户主动收藏的内容新建到收件箱，未手动指定时默认落到当前工作区 `Inbox/` 或 `<data_dir>/inbox/` 兜底（可在设置中更改）；② **受控移动与撤销**：支持用户确认的笔记移动与撤销，并已授权在后续 M-D 实现**分级自动归类与移动**（高置信自动执行 + 完整可撤销日志与链接检查，低置信/冲突进异常队列）。项目空间仅在项目目录内维护 `.tenon/project.json` 与同步 `PROGRESS.md`。不强制注入 Front Matter，不建正文主数据库（全文检索索引为可丢弃重建缓存）。
2. **受控 WebView 边界（Tauri v2）**：桌面壳使用 Tauri v2（Windows WebView2 / Linux WebKitGTK），但前端**严禁**直接访问文件系统、Shell、任意外部网络或执行不可信 HTML/脚本。一切文件/进程/AI 操作必须经 Tauri command 中介并沿用 `tenon-core` / `tenon-ai` 的边界校验；Markdown 正文由 `tenon-core` 解析为语义模型 JSON 后由 React 组件安全渲染（禁止 `dangerouslySetInnerHTML`）；启用严格 CSP 与最小 capability。
3. **No MCP Required**：Agent 协作走 `Skill First + CLI First`，不搭建 MCP Server。
4. **Windows 进程清理**：`tenon-ai` 启动的外部 Agent 子进程树必须由 **Windows Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`)** 托管，禁止仅靠 `Child::kill()`。
5. **诚实验收**：不得用 Mock 替代真实 Provider 验收，不得通过禁用测试或压制 clippy 警告伪造绿灯。
6. **依赖纪律**：锁定 `tauri` v2 系列与 `Cargo.lock` / `package-lock.json`，不随意升级。

## 3. 工作区结构
- `apps/desktop`：Tauri v2 桌面应用（React/TypeScript/Tailwind 前端 + `src-tauri/` Rust 壳与 command/event 桥）
- `apps/cli`：诊断、校验与项目协作 CLI（`doctor` / `markdown check` / `theme validate` / `rules evaluate` / `project`）
- `crates/tenon-core`：工作区/文件系统、Markdown 语义层与 JSON 模型、项目空间进度模型（`project`）、纯 Rust CJK 增量全文检索缓存（`fulltext`）、TOML 主题加载与校验、整理与移动引擎、收藏任务与收件箱写入
- `crates/tenon-ai`：Provider 抽象、会话管理、Windows Job Object 进程托管、协议适配

## 4. 关键降级与范围边界
- **不做**：桌面端编辑器写盘、试验区（playground）、桌面端 Agent 直接写盘入口、`panel` 声明式数据面板、主页模块管理、富文本编辑、智能 UI 编译器、插件运行时。
- **主题系统**：`[app]` 与 `[markdown]` 合并在单一 TOML 文件中，运行时映射为 CSS 变量并支持热重载；不做设置页可视化主题编辑器。
- **双 Provider 拆分**：首选 Provider 为 P0（M4b），第二 Provider 为 P1（M4c）。

## 5. 常用命令（CI 最低标准）
提交代码前必须本地通过：
```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm --prefix apps/desktop run build
cargo build --release --locked
```

## 6. 工作流要求
1. 架构决策与依赖锁定写入 `docs/adr/`，执行结果与阻塞项记录在 `docs/progress.md`。
2. 遇到底层限制（如 WebView2/WebKitGTK 平台差异、IME 或安全边界问题），先向用户汇报并提出方案，禁止绕过安全边界。

