# Phase 07 · 原生界面精雕（UI Craft & Polish）

> 第七阶段开发任务书 · v2.0（2026-12-26 重规划）
>
> [执行指南](../AGENTS.md) · [开发进度](progress.md) · [手动验收清单](manual-checklist.md)

用户于 2026-12-26 决定：**跳过功能开发，直接基于 P7-0 将整个 Phase 07 转为纯原生 GPUI 界面精雕**（不合入 `feat/p7-1-documents` 的文档编辑与写盘能力）。Markdown 编辑保存、声明式 v2 组件、ChatGPT 导入等进阶功能延后至后续阶段。

本阶段严格维持**只读默认红线**、**Pure Rust + GPUI（零 WebView、不改依赖）**与**全主题单源 Token（Light / Dark / Paper 及自定义 TOML 无硬编码色值）**。每个工作包一个堆叠 PR，全部写完后统一执行全量测试与 Windows CI；真机目视与真实 Provider 验收留待后续。

## 工作包

| 工作包 | 分支 / 交付 | 验收重点 |
|---|---|---|
| P7-1 | `ui/p7-1-design-system-shell`：设计令牌与共用组件（`surface.rs`）、主题映射补全、Tenon 品牌标志嵌入、单行顶栏与可点击面包屑、多标签栏与文件树精雕 | 三套主题一致、零硬编码色、目录可展开箭头与选中指示条、零渲染期同步磁盘 I/O |
| P7-2 | `ui/p7-2-home-hub-redesign`：主页（Home Hub）品牌英雄区与命令入口栏、收件箱状态卡片、统一拖放画布、最近工作区/最近阅读/收藏建议卡片化与拖放浮层精雕 | 既有 `debug_selector` 全部保留、主页层级清晰、建议确认操作直观 |
| P7-3 | `ui/p7-3-reader-blocks-ai`：阅读器查找栏/目录/悬停目录卡/划词浮条、四类交互组件（Explorer / Compare / Stepper / Quiz）、快速跳转面板、试验区与 AI 侧栏质感精雕 | 虚拟化列表与键盘操作不退化、图表柱顶数值与选中态清晰、试验区分栏清晰 |
| P7-4 | `ui/p7-4-organize-overhaul`：整理页分段导航栏、主动学习提问卡、卡片化笔记行与清晰操作按钮、范围/集合/规则/审阅/预览/回测指标/计划与移动确认卡全面重塑 | `organizer/*` 全部选择器保留、主次按钮清晰、指标网格易读、安全边界醒目 |
| P7-5 | `ui/p7-5-polish-verification-docs`：空态/错误页/通知横幅/同名选择条收口、定向单元测试、文档与真机核对清单更新、全量测试与 Windows CI | fmt / clippy / test / Windows CI 全部如实记录，真机与真实账号标为 NOT RUN |

## 验收矩阵

| 编号 | 场景 | 预期 | 状态 |
|---|---|---|---|
| UI-1 | 主题一致性 | Light / Dark / Paper 与自定义 TOML 下所有新增容器、徽标、边框、悬停态均源自 `cx.theme()` / `ReadingStyle` | 自动项 PASS（硬编码色值审计 0 处；`surface` 与 `builtin_themes` 测试通过）；真机目视 NOT RUN（V10） |
| UI-2 | 壳层与导航 | 顶栏展示 Tenon 品牌标志与 `Ctrl+P` 入口；面包屑文件夹可点击切换同目录文件；文件树含工作区头、折叠箭头与左指示条；标签页激活态清晰 | 自动项 PASS（`brand_mark_asset_is_bundled`、`sibling_files_filters_sorts_and_caps` 等通过）；真机目视 NOT RUN（V10） |
| UI-3 | 主页与收藏 | Home Hub 含命令入口栏、收件箱状态徽标、统一拖放画布与格式标签；最近工作区、最近阅读与收藏建议卡片化 | 自动项 PASS（`home_command_bar_opens_quick_open`、`home_opens_recent_files_and_marks_missing_ones` 等通过）；真机目视 NOT RUN（V10） |
| UI-4 | 阅读、组件与 AI | 四类组件卡片精致且保留全部交互与快捷键；查找/目录/浮条/跳转面板/试验区/AI 侧栏层级清晰 | 自动项 PASS（`tenon-ui` 15/15、`dragging_across_demonstrations` / `quotes` / `selection_bar` 通过）；真机目视 NOT RUN（V10） |
| UI-5 | 整理页与零回归 | 整理页分段导航、提问卡、笔记操作按钮、规则/回测/计划/移动确认清晰易扫读；既有功能与测试不回退 | 自动项 PASS（Windows CI `PR #60–#64` 全部绿灯）；真机目视 NOT RUN（V10） |
