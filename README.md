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

- **Files first.** Open a folder in place. Reading leaves Markdown, attachments and front matter alone. Manual editor saves check for external conflicts and keep undo snapshots. You choose where new captures go and approve moves separately.
- **Rust core + Tauri v2.** Business logic, Markdown semantic analysis, themes, capture jobs, organization rules, and AI process management live in pure Rust (`tenon-core`, `tenon-ai`). The React/TypeScript/Tailwind/CodeMirror 6 frontend renders the typed semantic model inside a locked-down Tauri v2 shell with no direct filesystem or shell access. See [ADR 0011](docs/adr/0011-tauri-stack.md).
- **Skill first, CLI first.** The [bundled skills](skills) teach agents how to produce interactive Markdown and organization rules. The CLI checks their output locally. No MCP server is required.
- **Controlled security boundary.** Strict CSP, minimal Tauri capabilities, zero `dangerouslySetInnerHTML`, scoped local image loading, and Windows Job Object cleanup for external agent child process trees.

## Product tour

### Capture a page and pick up where you left off

Choose an inbox before saving anything. Drop a file, paste text or capture a URL to extract the article as Markdown. Home lists recent notes, workspaces, and captures in modular sections. Enable the tray and **Ctrl+Alt+Space** shortcut to capture from another app while Tenon is running.

### Read, edit, and ask about a passage

Follow wikilinks, search with **Ctrl+F**, or jump to a file with **Ctrl+P**. Up to 12 tabs keep separate reading positions. Switch to the CodeMirror 6 editor with side-by-side semantic preview and save with optimistic conflict checks. A `tenon-ui` fenced block can display a comparison (`compare`), a step-by-step explanation (`stepper`), a parameter chart (`explorer`), a quiz (`quiz`), or a declarative data panel (`panel`). Unsupported blocks remain readable as source.

Select a passage and press **Ctrl+L** to review it before sending. **Ctrl+J** toggles the agent sidebar. Tenon launches a local agent process, which may contact its configured model service. Check the selected text and provider before sending sensitive material. The playground and desktop Agent direct-write UI entry have been removed in the Tauri migration.

| Adapter | Protocol reference | Signed-in end-to-end test |
| --- | --- | --- |
| Codex | Codex CLI 0.180.0 · App Server over stdio | Pending |
| Claude | claude-agent-acp 0.119.2 · ACP v1 over stdio | Pending |

From the extracted portable folder, check which agents Tenon can find and locate the instructions bundled for each task.

```powershell
.\tenon.exe agents list
.\tenon.exe skills path tenon-markdown
.\tenon.exe skills path tenon-organize
```

### Review suggestions before moving notes

Choose source folders and possible destinations. When the inbox is in scope, Home can suggest a destination for a saved Markdown capture. Hover over the confirmation button to see which local rule matched. Local rules can suggest a category or leave the note undecided. You can also preview the fields to send and ask a configured agent for a suggestion. Confirming a category records a local decision. **It does not move the file.**

Only the desktop app can move notes. Enable moves and workspace-wide link checks, review the paths and confirm one note or the batch. Tenon skips unsafe moves, including those that would break links. Moves require local NTFS. A stopped batch can be partially complete. You can undo eligible moves individually or together while the files remain unchanged. [Move safeguards](docs/adr/0008-controlled-moves.md)

Try the same decision workflow offline from the repository root with the [synthetic cases](fixtures/organize/README.md).

```powershell
cargo run --release --locked -p tenon-cli -- rules evaluate fixtures/organize/rules-r2.json --cases fixtures/organize/cases.json
```

## Architecture

```mermaid
flowchart TD
    Frontend["Frontend · React + TypeScript + Tailwind + CodeMirror 6"] -->|"Tauri IPC (commands & throttled events)"| Shell["apps/desktop/src-tauri · Tauri v2 Shell"]
    Shell --> Core["tenon-core · Markdown AST, themes, rules, capture, editor"]
    Shell --> AI["tenon-ai · Sessions and Windows Job Objects"]
    AI --> Codex["Codex App Server"]
    AI --> Claude["Claude ACP"]
    Skills["Bundled skills"] -.-> CLI["tenon CLI · Checks and evaluation"]
    CLI --> Core
    CLI --> AI
    Core --> Files["Local Markdown and attachments"]
    Core --> Index["Local index and decisions"]
```

The [Tauri desktop app](apps/desktop) pairs a React/TypeScript UI with a minimal-capability Rust IPC bridge. The [CLI](apps/cli) shares the same [core](crates/tenon-core) as the reader. [tenon-ai](crates/tenon-ai) manages provider sessions and uses Windows Job Objects to close child process trees. A [decision provider](docs/adr/0009-decision-provider.md) receives approved features and returns a category or abstains. It has no file-moving interface.

## Performance

The previous GPUI P95 measurements (30 MiB empty workspace, 197 ms VM start, 63–65 ms 90 KiB first display, 1.17–1.72% idle CPU) are historical baselines recorded before migrating to Tauri v2 (`docs/performance.md`). WebView2 carries multi-process memory overhead (~100–200 MiB typical) and different cold-start characteristics. Fresh Windows hardware benchmarks for Tauri v2 are **NOT RUN** and will replace the old budget targets once measured.

## Status

| Phase | Delivered | Remaining checks or work |
| --- | --- | --- |
| 01–06 | Core, AI adapters, interactive v1 blocks, organization, inbox/web capture, classification | Authenticated Codex/Claude sessions and hardware validation |
| 07 / 07B | Editor with conflict checks, declarative `panel` block, CLI import | PR #68 (GPUI property editor) suspended pending migration decision |
| Tauri v2 Migration | Removed GPUI (`tenon-ui` & old `desktop`), playground, and Agent write UI; rebuilt shell & frontend on Tauri v2 + React/Tailwind/CodeMirror 6 | Windows hardware measurements, live provider checks, tray/shortcut/drag-drop real-device verification |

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

榫是一款本地优先的 Markdown 知识工作台，采用 Rust 核心（`tenon-core` / `tenon-ai`）+ Tauri v2 桌面壳 + React/TypeScript/Tailwind/CodeMirror 6 前端架构。直接打开笔记目录或 Obsidian 仓库，就能阅读、编辑、收藏网页、就选区提问，或先用本地规则试分笔记。确认归类只保存决定，移动文件需要另行预览和确认。当前为未发布的 Windows x64 测试版。

[使用指南](docs/user-guide.md) · [开发进度](docs/progress.md) · [验收记录](docs/acceptance-report.md) · [ADR 0011](docs/adr/0011-tauri-stack.md)
