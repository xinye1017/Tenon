# ADR 0001：原生技术栈与依赖锁定

- 状态：已采纳（M0，2026-12-25）
- 决定：Rust 1.100.0（MSVC）+ GPUI 0.3.0 + GPUI Kit 1.1.0

## 背景

任务书要求 Windows 原生 UI，禁止 WebView，并在 M0 后锁定 GPUI 与 GPUI Kit。

## 决定

| 项 | 锁定值 | 锁定位置 |
|---|---|---|
| Rust | 1.100.0，与 GPUI 上游的 `rust-toolchain.toml` 相同 | `rust-toolchain.toml` |
| `gpui-kit` | `=1.1.0`，关闭默认 feature，只启用 `gpui-pre`、`component`、`assets` | `Cargo.toml` |
| `gpui`、`gpui_platform` | `=0.3.0`，由 `gpui-kit` 精确固定 | `Cargo.lock` |
| 传递依赖 | — | `Cargo.lock`，构建一律使用 `--locked` |

应用只依赖 `gpui-kit`，不直接声明 `gpui`，避免出现两个 GPUI 版本。`cargo tree -i gpui` 目前只有 0.3.0。`gpui-kit` 的 `gpui-pre` feature 名称沿用旧名，1.1.0 中实际启用的是 crates.io 上的官方 `gpui` 0.3.0。

不启用的 feature：`tree-sitter` 与 `syntect`（语法高亮，P1 再评估体积）、`gpui-fast`（非官方后端）、`driver`（自动化控制接口，不得进入发布包）。

## 实测

| 项 | 结果 |
|---|---|
| GPUI 官方示例 `hello_world`、`input`（v0.3.0） | 可编译、可启动 |
| GPUI Kit 示例 `markdown`（v1.1.0） | 可编译、可启动，渲染正常 |
| 渲染后端 | Direct3D 11；虚拟机无 GPU，实际运行在 WARP（`Microsoft Basic Render Driver`） |
| 中文回退 | 系统 UI 字体 + `Microsoft YaHei UI`，中英混排无缺字 |
| DPI | 100%、150%、200%（含运行中切换）缩放正确 |
| 中文输入 | 微软拼音候选框跟随光标，组字下划线与上屏正常 |
| 依赖许可证 | 无 GPL/AGPL；一个 MPL-2.0 依赖，其余为 MIT、Apache-2.0、BSD、Zlib、Unicode 等宽松许可证 |
| WebView 依赖 | 无（依赖树中没有 wry、tao、webview2、cef） |

## 影响

- 升级 GPUI 必须与 GPUI Kit 一起进行，并重跑 `scripts/m0-bench.ps1` 与 `docs/m0-manual-checklist.md`。
- `use gpui_kit::*` 会遮蔽标准的 `#[test]`，测试模块需要显式导入。
- 首次 release 构建约 4–5 分钟（thin LTO、单 codegen unit）。
- 1280×800 的默认窗口在 1600×1200、150% 缩放的屏幕上会超出可视区域；M1 需要按显示器可用区域限制窗口尺寸。
- Unicode 13 之后的 emoji 取决于系统的 Segoe UI Emoji 版本，旧系统会显示方框。

## 替代方案

- 直接使用 GPUI、自建组件：需要自己实现 Markdown 视图、选区和输入框，成本高。
- `gpui-ce`、`gpui-fast`：非官方分支，没有必须使用它们的问题。
- WebView 方案：违反红线，不考虑。
