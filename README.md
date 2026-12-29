<p align="center">
  <img src="assets/brand/png/tenon-app-icon-256.png" alt="Tenon" width="104" height="104">
</p>
<h1 align="center">Tenon · 榫</h1>
<p align="center">
  A local-first Markdown workbench powered by a Rust core and Tauri v2.<br>
  Read your files, ask about a passage, and review where a note belongs.
</p>
<p align="center">
  <a href="https://github.com/xinye1017/Tenon/actions/workflows/ci.yml"><img src="https://github.com/xinye1017/Tenon/actions/workflows/ci.yml/badge.svg?branch=main" alt="Windows CI on main"></a>
  <img src="https://img.shields.io/badge/Rust-1.100.0-93451d" alt="Rust 1.100.0">
  <img src="https://img.shields.io/badge/Tauri-v2-24C8DB" alt="Tauri v2">
  <img src="https://img.shields.io/badge/Windows-x64-186f65" alt="Windows x64">
</p>
<p align="center">
  <a href="#quick-start">Quick start</a> · <a href="#product-tour">Product tour</a> · <a href="#architecture">Architecture</a> · <a href="#status">Roadmap</a> · <a href="docs/user-guide.md">中文指南</a>
</p>

![Tenon reader showing a Markdown outline and an interactive sliding-window example with K set to 2](docs/assets/reader.png)

> Note: Screenshots above are historical GPUI captures; updated Tauri v2 screenshots will replace them after Windows desktop verification.

Change **K** from 1 to 2 and watch the longest matching substring grow from `ccc` to `accc`. The chart, slider and highlighted characters all come from [one Markdown note](fixtures/experience/两条规则.md). You can still open its source in any text editor.

**0.2.0-alpha** · Windows x64 (Linux WebKitGTK buildable) · Chinese interface · Unreleased and unsigned. Reading and local rules work without an AI account.

## Quick start

Install [rustup](https://rustup.rs/), Node.js 22+, and Visual Studio 2022 Build Tools with **Desktop development with C++** and a Windows SDK (on Linux, install `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, and `libxdo-dev`). The [toolchain file](rust-toolchain.toml) pins Rust and the MSVC target.

```powershell
git clone https://github.com/xinye1017/Tenon.git
cd Tenon
npm --prefix apps/desktop install
npm --prefix apps/desktop run build
cargo run --release --locked -p tenon-desktop -- fixtures/experience
```

Open **两条规则.md**, press **Ctrl+Shift+O** for the outline and choose **改变 K** to try the example above. Use **Ctrl+O** to open your own folder or Obsidian vault.

For a portable build on Windows, run `powershell -ExecutionPolicy Bypass -File scripts/package.ps1`. Extract the ZIP under `dist/` and start `tenon-desktop.exe`. Keep `tenon.exe`, the themes and the bundled skills alongside it.

## Why Tenon

- **Files first.** Open a folder in place. The desktop app is a **strictly read-only reader** — reading leaves Markdown, attachments and front matter alone, and edits happen in your preferred external editor or Agent. New captures land in the default inbox (`<workspace>/Inbox/` or `<data_dir>/inbox/`) and can be changed anytime. See [ADR 0012](docs/adr/0012-intent-realignment.md).
- **Rust core + Tauri v2.** Business logic, Markdown semantic analysis, themes, project spaces, pure-Rust CJK full-text search, capture jobs, organization rules, and AI process management live in pure Rust (`tenon-core`, `tenon-ai`). The React/TypeScript/Tailwind frontend renders the typed semantic model inside a locked-down Tauri v2 shell with no direct filesystem or shell access. See [ADR 0011](docs/adr/0011-tauri-stack.md).
- **Skill first, CLI first.** The [bundled skills](skills) teach agents how to produce interactive Markdown, organization rules, and project progress updates (`tenon project`). No MCP server is required.
- **Controlled security boundary.** Strict CSP, minimal Tauri capabilities, zero `dangerouslySetInnerHTML`, scoped local image loading, and Windows Job Object cleanup for external agent child process trees.

## Product tour

### Capture a page and pick up where you left off

Drop a file, paste text or capture a URL right away — no mandatory inbox setup gate. By default, captures go to `<workspace>/Inbox/` (or `<data_dir>/inbox/` if no workspace is open), and you can switch folders anytime from the Home inbox chip. Enable the tray and **Ctrl+Alt+Space** shortcut to capture from another app while Tenon is running.

### Read, search across your vault, and ask about a passage

Follow wikilinks, search inside a note with **Ctrl+F**, or press **Ctrl+P** to jump by filename or run **pure-Rust CJK bigram + Unicode word full-text search** with highlighted snippets (zero SQLite/C dependencies; cache is disposable and rebuildable). Up to 12 tabs keep separate reading positions. A `tenon-ui` fenced block can display a comparison (`compare`), a step-by-step explanation (`stepper`), a parameter chart (`explorer`), or a quiz (`quiz`). Unsupported or retired blocks (such as `panel`) remain readable as raw source.

Select a passage and press **Ctrl+L** to review it before sending, or click **检索库内相关笔记** in the AI sidebar to attach matching snippets or recent notes directly. **Ctrl+J** toggles the agent sidebar. Tenon launches a local agent process, which may contact its configured model service. The playground, desktop editor write-disk UI, and desktop Agent direct-write UI entry are not included.

| Adapter | Protocol reference | Signed-in end-to-end test |
| --- | --- | --- |
| Codex | Codex CLI 0.180.0 · App Server over stdio | Pending |
| Claude | claude-agent-acp 0.119.2 · ACP v1 over stdio | Pending |

From the extracted portable folder, check which agents Tenon can find and locate the instructions bundled for each task.

```powershell
.\tenon.exe agents list
.\tenon.exe skills path tenon-markdown
.\tenon.exe skills path tenon-organize
.\tenon.exe skills path tenon-project
```

### Project spaces & multi-Agent progress sync

Every project is just a plain directory containing `.tenon/project.json` and an auto-synced human-readable `PROGRESS.md` (with only a lightweight path list in `<data_dir>/projects.json`). External agents and the desktop **项目** view share milestones and progress logs via CLI or UI:

```powershell
.\tenon.exe project init <dir> --name "Alpha" --goal "MVP" --json
.\tenon.exe project update <dir> --agent codex --summary "Finished module" --next "Run checks" --json
.\tenon.exe project milestone <dir> --id m1 --title "CLI sync" --state done --json
.\tenon.exe project list --json
```

### Exception queue & review before moving notes

The **整理** view defaults to a calm **异常队列** (exception queue) for low-confidence or conflicting notes, with rules, collections, move plan, and scope tucked behind an expandable advanced toggle. Tiered auto-archiving (high-confidence auto-execute with undoable journal + link checks) is authorized in [ADR 0012](docs/adr/0012-intent-realignment.md) and **deferred to M-D**. Today, confirming a category records a local decision and **does not move files automatically**.

Only the desktop app can move notes. Enable moves and workspace-wide link checks, review the paths and confirm one note or the batch. Moves require local NTFS and can be undone individually or together while files remain unchanged. [Move safeguards](docs/adr/0008-controlled-moves.md)

Try the same decision workflow offline from the repository root with the [synthetic cases](fixtures/organize/README.md).

```powershell
cargo run --release --locked -p tenon-cli -- rules evaluate fixtures/organize/rules-r2.json --cases fixtures/organize/cases.json
```

## Architecture

```mermaid
flowchart TD
    Frontend["Frontend · React + TypeScript + Tailwind"] -->|"Tauri IPC (commands & throttled events)"| Shell["apps/desktop/src-tauri · Tauri v2 Shell"]
    Shell --> Core["tenon-core · Markdown AST, themes, rules, capture, projects, fulltext"]
    Shell --> AI["tenon-ai · Sessions and Windows Job Objects"]
    AI --> Codex["Codex App Server"]
    AI --> Claude["Claude ACP"]
    Skills["Bundled skills"] -.-> CLI["tenon CLI · Checks, rules, projects"]
    CLI --> Core
    CLI --> AI
    Core --> Files["Local Markdown, .tenon/project.json, PROGRESS.md"]
    Core --> Cache["Disposable search cache & local decisions"]
```

The [Tauri desktop app](apps/desktop) pairs a React/TypeScript UI with a minimal-capability Rust IPC bridge. The [CLI](apps/cli) shares the same [core](crates/tenon-core) as the reader. [tenon-ai](crates/tenon-ai) manages provider sessions and uses Windows Job Objects to close child process trees.

## Performance

The previous GPUI P95 measurements (30 MiB empty workspace, 197 ms VM start, 63–65 ms 90 KiB first display, 1.17–1.72% idle CPU) are historical baselines recorded before migrating to Tauri v2 (`docs/performance.md`). Removing CodeMirror 6 in M-A significantly reduces the frontend JS bundle size. Fresh Windows hardware benchmarks for Tauri v2 are **NOT RUN**.

## Status

| Phase | Delivered | Remaining checks or work |
| --- | --- | --- |
| 01–06 | Core, AI adapters, interactive v1 blocks, organization, inbox/web capture, classification | Authenticated Codex/Claude sessions and hardware validation |
| Tauri v2 Migration | Removed GPUI (`tenon-ui` & old `desktop`), playground, and Agent write UI; rebuilt shell & frontend on Tauri v2 + React/Tailwind | Windows hardware measurements, live provider checks, tray/shortcut/drag-drop real-device verification |
| M-A / M-B / M-C (ADR 0012) | Strictly read-only desktop reader (removed CodeMirror 6 & editor IPC, `panel` UI, inbox gate, byte-budget ceremony), project spaces + `tenon project` + `tenon-project` skill, pure-Rust CJK full-text search + AI context retrieval | M-D deferred (live auto-archiving runner, AI key-point extraction, custom Agent/API Provider) |

## Contributing

Start with the [progress log](docs/progress.md), [architecture decisions](docs/adr) and [manual checklist](docs/manual-checklist.md). For bugs, include the Windows build, reproducible steps and a small synthetic note. Keep personal notes and credentials out of reports.

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm --prefix apps/desktop run build
cargo build --release --locked
```

## License

The repository license has yet to be finalized. [Cargo.toml](Cargo.toml) currently lists `Apache-2.0` in its package metadata. The repository has no `LICENSE` file.

## 中文

榫是一款本地优先的 Markdown 知识工作台，采用 Rust 核心（`tenon-core` / `tenon-ai`）+ Tauri v2 桌面壳 + React/TypeScript/Tailwind 前端架构。桌面端已按 [ADR 0012](docs/adr/0012-intent-realignment.md) 回归**严格只读阅读器**（移除 CodeMirror 6 与桌面端编辑写盘、`panel` 渲染、强制先选收件箱门槛与 `8/32 KiB` 二次确认仪式），新增 Files-First **项目空间**（`.tenon/project.json` + 自动同步 `PROGRESS.md` + `tenon project` CLI/Skill）与纯 Rust **CJK bigram 全文检索**。分级自动归档执行器、AI 要点提取与自定义 Provider 留待 **M-D** 实现。

[使用指南](docs/user-guide.md) · [开发进度](docs/progress.md) · [验收记录](docs/acceptance-report.md) · [ADR 0011](docs/adr/0011-tauri-stack.md) · [ADR 0012](docs/adr/0012-intent-realignment.md)
