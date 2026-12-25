# Tenon（榫）— Coding Agent 执行指南

> 本文件为仓库根目录精简指令。完整设计、验收标准与细节请按需查阅 `docs/phase-01-foundation.md`。

## 阶段执行与交接协议（必读）

1. **执行前先盘点进度**：开始任何编码前，必须先读取 `docs/progress.md` 并检查当前目录结构与 `git status`，确认已完成内容、锁定依赖和遗留问题，禁止在未核实的情况下重复实现或覆盖已有成果。
2. **严格按指定阶段执行**：只执行用户本轮明确指定的里程碑（例如 `M0`、`M1`），未获用户明确指令前，**禁止擅自提前开发后续里程碑的功能**。
3. **达到 Gate 立即终止**：完成当前里程碑的交付物并跑通对应验证后，**必须立即停止**，不要继续推进下一阶段。
4. **必须留下交接记录**：停止前更新 `docs/progress.md`，写明：
   - 本阶段已完成项与关键文件改动
   - 实际执行的验证命令与真实结果（PASS / FAIL / NOT RUN）
   - 已知限制、踩坑记录或阻塞点
   - 下一阶段的接手入口与注意事项

## 1. 项目定位与当前阶段
- **项目**：Tenon（榫）— 本地优先、AI 原生的个人知识工作台（Windows x64 首发）。
- **技术栈**：Pure Rust + GPUI（优先复用 `gpui-kit`）+ TOML 主题 + 本地 Agent（Codex App Server / Claude Agent ACP）。
- **当前阶段**：Phase 01–04 的只读交付与自动项已完成，并已合并到 `main`。正在按用户真机报告逐个 PR 修复，顺序见 `docs/progress.md` 的“真机报告与修复”；真实 Provider 与人工体验仍待用户验收，步骤见 `docs/manual-checklist.md`。P4-5b（真实文件移动）未获授权，禁止实现。
- **进度追踪**：每次开始与结束任务前，必须读写 `docs/progress.md`。

## 2. 不可违背的红线（Hard Constraints）
1. **Files First & Read-only by default**：绝不修改、重命名或写入用户工作区内的原始 Markdown/附件，不强制注入 Front Matter，不建正文数据库。
2. **No WebView**：严禁引入 Electron、Tauri、WebView、Chromium 或 HTML/CSS 渲染作为核心 UI。
3. **No MCP Required**：Agent 协作走 `Skill First + CLI First`，不搭建 MCP Server。
4. **Windows 进程清理**：`tenon-ai` 启动的外部 Agent 子进程树必须由 **Windows Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`)** 托管，禁止仅靠 `Child::kill()`。
5. **诚实验收**：不得用 Mock 替代真实 Provider 验收，不得通过禁用测试或压制 clippy 警告伪造绿灯。
6. **依赖纪律**：M0 验证通过后锁死 `gpui` / `gpui-kit` 版本与 `Cargo.lock`，不随意升级。

## 3. 工作区结构
- `apps/desktop`：GPUI 主窗口与界面状态组合
- `apps/cli`：诊断与校验 CLI（`doctor` / `markdown check` / `theme validate`）
- `crates/tenon-core`：工作区/文件系统、Markdown 语义层、TOML 主题加载与校验
- `crates/tenon-ai`：Provider 抽象、会话管理、Windows Job Object 进程托管、协议适配
- `crates/tenon-ui`：GPUI 原生组件、阅读器与 AI 对话视图

## 4. 关键降级与范围边界
- **只做阅读器 + 自定义 TOML 样式 + AI 对话**：不做富文本编辑、不做智能 UI 编译器、不做自动分类、不做插件运行时。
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
1. 严格按 `M0 -> M1 -> M2 -> M3 -> M4a -> M4b -> M4c -> M5 -> M6` 顺序推进，先过当前 Gate 再进下一步。
2. 架构决策与依赖锁定写入 `docs/adr/`，执行结果与阻塞项记录在 `docs/progress.md`。
3. 遇到无法按原计划实现的底层限制（如 GPUI Windows 渲染/IME 问题），先向用户汇报并提出降级方案，禁止擅自切换技术栈。

