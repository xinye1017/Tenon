# Tenon（榫）

本地优先的 Markdown 阅读器，可以就正在阅读的内容向本机的 Codex 或 Claude 提问。纯 Rust 与 GPUI 原生界面，首发 Windows x64。

- 直接打开本地文件夹或 Obsidian Vault，不导入、不转换、不修改笔记
- 表格、代码、双链、提示块、图片、目录、查找与跨块选择
- Light、Dark、Paper 三个主题，可跟随系统深浅，也可用 TOML 自定义，保存后立即生效
- 拖入、粘贴或用快捷键收藏文件、文字与网页，保存为你选定的收件箱中的普通文件
- Ctrl+P 跳转文件，最多 12 个标签页，各自保留阅读位置
- AI 只收到你确认发送的内容，默认不能读取文件

当前为 `0.2.0-alpha`，未发布、未签名。已知限制与未完成的验收见 [Phase 05 验收矩阵](docs/phase-05-home-capture.md#3-验收矩阵)与 [Phase 01 验收报告](docs/acceptance-report.md)。

## 构建

需要 rustup 与 Visual Studio 2022 Build Tools（“使用 C++ 的桌面开发”）。

```powershell
cargo run --release -p tenon-desktop
powershell -ExecutionPolicy Bypass -File scripts/package.ps1   # 生成 dist/ 下的便携包
```

## 结构

```text
apps/desktop ──┬── crates/tenon-ui ──┬── crates/tenon-core   工作区、Markdown、主题、监听
apps/cli ──────┤                     └── crates/tenon-ai     Agent 协议、会话、Job Object
               └── skills/  themes/                          随程序分发
```

## 文档

- [用户指南](docs/user-guide.md)：安装、快捷键、主题、Agent、命令行
- [架构决策](docs/adr)
- [性能](docs/performance.md)、[进度](docs/progress.md)、[人工验证清单](docs/manual-checklist.md)
- 主题格式：[JSON Schema](schemas)、[内置主题](themes)

## Agent 兼容性

| Agent | 验证版本 | 协议 | 登录后的真实会话 |
|---|---|---|---|
| Codex | codex-cli 0.180.0 | App Server（stdio） | 尚未验收 |
| Claude | claude-agent-acp 0.119.2 | ACP v1（stdio） | 尚未验收 |
