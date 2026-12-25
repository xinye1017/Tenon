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
- **技术栈**：Pure Rust + GPUI（优先复用 `gpui-kit`）+ TOML 主题 + 本地 Agent（Codex App Server / Claude Agent ACP）。
- **当前阶段**：用户已授权 Phase 07，按 `docs/phase-07-intelligent-documents.md` 实施。上阶段为 Phase 06（归类建议），任务书为 `docs/phase-06-autonomous-organization.md`，用户已授权 P6-0 至 P6-6 连续推进，每个工作包一个堆叠 PR。Phase 01–05 与 P4-5b、P4-5c（单篇与整批移动，2026-12-25 批准）的代码已完成；真实 Provider 与真机体验仍待用户验收，步骤见 `docs/manual-checklist.md`。自动归档、后台外发内容与 Phase 08 及以后未获授权，禁止实现。
- **进度追踪**：每次开始与结束任务前，必须读写 `docs/progress.md`。

## 2. 不可违背的红线（Hard Constraints）
1. **Files First & Read-only by default**：2026-12-26 用户追加授权：允许在编辑器主动保存 Markdown，允许 Agent 在用户明确选定目录内直接新建和修改 Markdown，必须检测外部冲突、保留撤销副本。此授权不含移动、删除或后台发送。除这两种编辑事务外，已有文件一律不修改、不重命名、不覆盖、不删除，也不移动，唯一的例外是用户开启并确认的笔记移动与撤销（单篇或整份计划），以及撤销时非递归删除本批新建且仍为空的文件夹，边界见 `docs/adr/0008-controlled-moves.md`；不强制注入 Front Matter，不建正文数据库。除上述编辑事务外，新建文件的唯一例外：用户主动收藏的内容，可以在用户选定的收件箱中**新建**文件，边界见 `docs/adr/0006-inbox-writes.md`。没有选定收件箱时不得写入任何位置；网页内容、文件事件不能触发写入，模型与 CLI 不可发起移动，Agent 写入仅限上述授权。
2. **No WebView**：严禁引入 Electron、Tauri、WebView、Chromium 或 HTML/CSS 渲染作为核心 UI。
3. **No MCP Required**：Agent 协作走 `Skill First + CLI First`，不搭建 MCP Server。
4. **Windows 进程清理**：`tenon-ai` 启动的外部 Agent 子进程树必须由 **Windows Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`)** 托管，禁止仅靠 `Child::kill()`。
5. **诚实验收**：不得用 Mock 替代真实 Provider 验收，不得通过禁用测试或压制 clippy 警告伪造绿灯。
6. **依赖纪律**：M0 验证通过后锁死 `gpui` / `gpui-kit` 版本与 `Cargo.lock`，不随意升级。

## 3. 工作区结构
- `apps/desktop`：GPUI 主窗口与界面状态组合
- `apps/cli`：诊断与校验 CLI（`doctor` / `markdown check` / `theme validate`）
- `crates/tenon-core`：工作区/文件系统、Markdown 语义层、TOML 主题加载与校验、收藏任务与收件箱写入
- `crates/tenon-ai`：Provider 抽象、会话管理、Windows Job Object 进程托管、协议适配
- `crates/tenon-ui`：GPUI 原生组件、阅读器与 AI 对话视图

## 4. 关键降级与范围边界
- **不做**：富文本编辑、智能 UI 编译器、自动归档、插件运行时。
- **选区降级出口**：若 `gpui-kit` 暂不支持跨块自由选区，允许第一阶段退化为“按块/段落选中 + 局部纯文本复制 + 发送段落给 AI”，不得手写排版引擎导致卡死。
- **主题系统**：`[app]` 与 `[markdown]` 合并在单一 TOML 文件中，支持热重载；不做设置页可视化主题编辑器。
- **双 Provider 拆分**：首选 Provider 为 P0（M4b），第二 Provider 为 P1（M4c）。

## 5. 常用命令（CI 最低标准）
提交代码前必须本地通过：
```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release --locked
```

## 6. 工作流要求
1. 按当前任务书的工作包顺序推进，每个工作包一个 PR。提交前只跑本地检查；全部写完后统一处理 CI。
2. 架构决策与依赖锁定写入 `docs/adr/`，执行结果与阻塞项记录在 `docs/progress.md`。
3. 遇到无法按原计划实现的底层限制（如 GPUI Windows 渲染/IME 问题），先向用户汇报并提出降级方案，禁止擅自切换技术栈。

