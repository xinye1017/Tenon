# 进度

| 里程碑 | 状态 | Gate |
|---|---|---|
| M0 依赖与协议 Spike | 完成 | 通过；需要登录和真机的项目见“待用户验证” |
| M1–M6 | 未开始 | — |

用户决定：

- P0 Provider 为 Codex App Server，Claude Agent ACP 为 P1（M4c）。
- 2026-12-25 授权 M0 之后连续推进到 M6，每阶段一个 PR；需要登录的验证留给用户。不合并 PR、不打标签、不发布。
- Phase 01 只做桌面端，Windows x64 首发；Linux 与 macOS 是长期目标。

## 待用户验证

| 编号 | 项目 | 步骤 |
|---|---|---|
| V1 | Codex 流式、两轮会话、取消、拒绝权限 | `docs/m0-manual-checklist.md` A 节 |
| V2 | 真机输入法、DPI、GPU 与帧率 | `docs/m0-manual-checklist.md` B 节 |

## M0（2026-12-25）

### 交付

- `spikes/agent-transport`：Codex stdio 客户端、Job Object 托管、`m0-codex` 验证命令
- `spikes/native-shell`：`m0-native-shell` 交互窗口、`m0-baseline` 性能基线、TOML 主题映射
- `docs/adr/0001`–`0003`、`docs/performance.md`、`docs/m0-manual-checklist.md`、`scripts/m0-bench.ps1`
- `Cargo.lock` 与 `rust-toolchain.toml`：Rust 1.100.0、`gpui-kit` 1.1.0、`gpui` 0.3.0

### 结果

环境：Windows Server 2022 虚拟机，无 GPU。

| 验证项 | 结果 | 说明 |
|---|---|---|
| GPUI 官方示例、GPUI Kit Markdown 示例 | PASS | |
| Codex 握手、认证状态、创建会话 | PASS | codex-cli 0.180.0，未登录状态 |
| Codex 正常退出 | PASS | |
| 进程树清理，且不误杀独立实例 | PASS | 真实 Codex 与自动测试 |
| Codex 流式消息、权限请求、取消 | NOT RUN | 需要登录（V1） |
| 跨块选区、复制、源码映射 | PASS | 不需要降级 |
| 表格、相对图片、中文字体回退 | PASS | |
| TOML 主题覆盖 Kit 默认主题 | PASS | |
| 中文输入法候选框 | PASS（虚拟机） | 微软拼音；真机待确认（V2） |
| DPI 100% / 150% / 200% | PASS（虚拟机） | 单显示器；真机待确认（V2） |
| 启动、内存、空闲 CPU 基线 | PASS | |
| 长文档滚动 P95 ≤ 16.7 ms | FAIL | 17.3 ms，软件渲染；真机待确认（V2） |
| 真实 GPU 渲染与显存 | NOT RUN | 虚拟机无 GPU（V2） |
| `cargo fmt --all -- --check` | PASS | |
| `cargo clippy --workspace --all-targets -- -D warnings` | PASS | |
| `cargo test --workspace` | PASS | 7 项 |
| `cargo build --release --locked` | PASS | |

### 踩坑

- Visual Studio Build Tools 是必需的，仅有 rustup 无法链接。
- `use gpui_kit::*` 会遮蔽 `#[test]`。
- `TextView` 默认会请求远程图片，必须拦截。
- 不能依赖父进程退出来清理 `codex.cmd` 的子进程，见 ADR 0003。

### M1 接手入口

- 在 `apps/`、`crates/` 建立正式工程；`spikes/` 只作参考，对应能力进入正式 crate 后删除。
- 默认窗口尺寸要按显示器可用区域限制，否则 150% 缩放时标题栏会超出屏幕。
