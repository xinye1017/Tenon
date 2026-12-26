<p align="center">
  <img src="assets/brand/png/tenon-app-icon-256.png" alt="Tenon" width="104" height="104">
</p>
<h1 align="center">Tenon · 榫</h1>
<p align="center">
  A local-first Markdown workbench with native AI agents.<br>
  Read your files, ask about a passage, and review where a note belongs.
</p>
<p align="center">
  <a href="https://github.com/xinye1017/Tenon/actions/workflows/ci.yml"><img src="https://github.com/xinye1017/Tenon/actions/workflows/ci.yml/badge.svg?branch=main" alt="Windows CI on main"></a>
  <img src="https://img.shields.io/badge/Rust-1.100.0-93451d" alt="Rust 1.100.0">
  <img src="https://img.shields.io/badge/GPUI-0.3.0-2659a6" alt="GPUI 0.3.0">
  <img src="https://img.shields.io/badge/Windows-x64-186f65" alt="Windows x64">
</p>
<p align="center">
  <a href="#quick-start">Quick start</a> · <a href="#product-tour">Product tour</a> · <a href="#architecture">Architecture</a> · <a href="#status">Roadmap</a> · <a href="docs/user-guide.md">中文指南</a>
</p>

![Tenon reader showing a Markdown outline and an interactive sliding-window example with K set to 2](docs/assets/reader.png)

Change **K** from 1 to 2 and watch the longest matching substring grow from `ccc` to `accc`. The chart, slider and highlighted characters all come from [one Markdown note](fixtures/experience/两条规则.md). You can still open its source in any text editor.

**0.2.0-alpha** · Windows x64 · Chinese interface · Unreleased and unsigned. The screenshots show the running Windows app with sample notes. Reading and local rules work without an AI account.

## Quick start

Install [rustup](https://rustup.rs/) and Visual Studio 2022 Build Tools with **Desktop development with C++** and a Windows SDK. The [toolchain file](rust-toolchain.toml) pins Rust and the MSVC target.

```powershell
git clone https://github.com/xinye1017/Tenon.git
cd Tenon
cargo run --release --locked -p tenon-desktop -- fixtures/experience
```

Open **两条规则.md**, press **Ctrl+Shift+O** for the outline and choose **改变 K** to try the example above. Use **Ctrl+O** to open your own folder or Obsidian vault.

For a portable build, run `powershell -ExecutionPolicy Bypass -File scripts/package.ps1`. Extract the ZIP under `dist/` and start `tenon-desktop.exe`. Keep `tenon.exe`, the themes and the bundled skills alongside it.

## Why Tenon

- **Files first.** Open a folder in place. Reading leaves Markdown, attachments and front matter alone. You choose where new captures go and approve moves separately.
- **Native UI.** Rust and GPUI render the desktop interface directly, without Electron or a WebView. Edit a [TOML theme](themes) and see it reload while you read.
- **Skill first, CLI first.** The [bundled skills](skills) teach agents how to produce interactive Markdown and organization rules. The CLI checks their output locally. No MCP server is required.
- **Performance you can check.** The project tracks time to first display, frame intervals, memory and idle CPU. [See the measurements and outstanding issues](#performance).

## Product tour

### Capture a page and pick up where you left off

![Home with an inbox picker, drop area, recent workspace and three recently read notes](docs/assets/ui07/home.png)

Choose an inbox before saving anything. Drop a file, paste text or capture a URL to extract the article as Markdown. Home lists recent notes and workspaces. Enable the tray and **Ctrl+Alt+Space** shortcut to capture from another app while Tenon is running.

### Read and ask about a passage

![Two substring rules compared side by side inside a note, with the file tree and outline visible](docs/assets/ui07/reader.png)

Follow wikilinks, search with **Ctrl+F**, or jump to a file with **Ctrl+P**. Up to 12 tabs keep separate reading positions. A `tenon-ui` fenced block can display a comparison, a step-by-step explanation, a parameter chart or a quiz. Unsupported blocks remain readable as source.

Select a passage and press **Ctrl+L** to review it before sending. **Ctrl+J** toggles the agent sidebar. Tenon launches a local agent process, which may contact its configured model service. Check the selected text and provider before sending sensitive material.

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

![Organization view with six sample inbox notes awaiting a choice between algorithms and computer networks](docs/assets/ui07/organize.png)

Choose source folders and possible destinations. When the inbox is in scope, Home can suggest a destination for a saved Markdown capture. Hover over the confirmation button to see which local rule matched. Local rules can suggest a category or leave the note undecided. You can also preview the fields to send and ask a configured agent for a suggestion. Confirming a category records a local decision. **It does not move the file.**

Only the desktop app can move notes. Enable moves and workspace-wide link checks, review the paths and confirm one note or the batch. Tenon skips unsafe moves, including those that would break links. Moves require local NTFS. A stopped batch can be partially complete. You can undo eligible moves individually or together while the files remain unchanged. [Move safeguards](docs/adr/0008-controlled-moves.md)

Try the same decision workflow offline from the repository root with the [synthetic cases](fixtures/organize/README.md).

```powershell
cargo run --release --locked -p tenon-cli -- rules evaluate fixtures/organize/rules-r2.json --cases fixtures/organize/cases.json
```

On the five held-out notes, R2 suggests three correct destinations and leaves two undecided. That is **60% coverage**. This small example demonstrates abstention and how to read the output. It cannot predict accuracy on your vault.

## Architecture

```mermaid
flowchart TD
    Desktop["Desktop · Rust + GPUI"] --> UI["tenon-ui · Reader and sidebar"]
    Desktop --> Core["tenon-core · Markdown, themes and rules"]
    UI --> Core
    UI --> AI["tenon-ai · Sessions and Windows Job Objects"]
    AI --> Codex["Codex App Server"]
    AI --> Claude["Claude ACP"]
    Skills["Bundled skills"] -.-> CLI["tenon CLI · Checks and evaluation"]
    CLI --> Core
    CLI --> AI
    Core --> Files["Local Markdown and attachments"]
    Core --> Index["Local index and decisions"]
```

The [desktop app](apps/desktop) coordinates windows and workspace state. The [CLI](apps/cli) shares the same [core](crates/tenon-core) as the reader. [tenon-ai](crates/tenon-ai) manages provider sessions and uses Windows Job Objects to close child process trees. A [decision provider](docs/adr/0009-decision-provider.md) receives approved features and returns a category or abstains. It has no file-moving interface.

## Performance

Historical P95 measurements on a **ROG G513RM · RTX 3060 Laptop · 165 Hz · Windows 11**, at [`1e31904`](https://github.com/xinye1017/Tenon/commit/1e319045a033cd2641757f879e1c95c7f13b71c7), before the later performance fixes.

| Measurement | Observed P95 |
| --- | ---: |
| Warm start | 457–499 ms |
| First display of a 90 KiB note | 63–65 ms |
| Frame interval while scrolling | 6.86–7.27 ms |

**The Foundation Gate remains open.** Idle CPU reached 1.17–1.72% of one core against a 0.5% target. Empty-workspace private bytes peaked at 80.01 MiB against an 80 MiB target. Later VM runs missed the scrolling target. Updated hardware measurements and hybrid-GPU checks are pending. [Foundation report](docs/foundation-gate.md) · [Benchmark procedure](docs/performance.md)

## Status

| Phase | Delivered | Remaining checks or work |
| --- | --- | --- |
| 01 · Foundation | Native reader, themes, agent adapters, CLI | Hardware targets and authenticated sessions |
| 02 · Reading | Focus mode, reading position, citations and stepper | Manual reading and agent checks |
| 03 · Interactive notes | Comparisons, charts, quizzes and preview | Live generation and usability checks |
| 04 · Organization | Scoped indexing, rules, move plans, batch moves and undo | Real-model and manual validation |
| 05 · Home and capture | Inbox, web capture, tray, tabs and portable build | [Hardware and integration checks](docs/phase-05-home-capture.md) |
| 06 · Classification | Local inbox suggestions, candidate retrieval, guidance review, held-out evaluation and calibration logic | [Phase 06 acceptance](docs/phase-06-acceptance.md) · Live provider checks pending |

[Phase 07](docs/phase-07-intelligent-documents.md) updates the native interface. [Phase 07B](docs/phase-07b-intelligent-documents.md) adds Markdown editing, component properties, optional home notes and a [bound checklist and chart](skills/tenon-markdown/examples/panel.md). Reading stays read-only. Saving an edit checks the original file and keeps a local recovery copy. Agent editing sends the whole draft on request and can write directly within a directory you select for that request. Live agent edits still need verification.

The first decision provider uses local rules. Calibration has only been tested with synthetic probabilities. A custom service URL is a proposal. Phase 08 remains outside the current scope.

## Contributing

Start with the [progress log](docs/progress.md), [architecture decisions](docs/adr) and [manual checklist](docs/manual-checklist.md). For bugs, include the Windows build, reproducible steps and a small synthetic note. Keep personal notes and credentials out of reports.

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy -p tenon-desktop --features bench --locked -- -D warnings
cargo test --workspace --locked
cargo build --release --locked
```

## License

The repository license has yet to be finalized. [Cargo.toml](Cargo.toml) currently lists `Apache-2.0` in its package metadata. The repository has no `LICENSE` file.

## 中文

榫是一款本地优先的 Markdown 知识工作台。直接打开笔记目录或 Obsidian 仓库，就能阅读、收藏网页、就选区提问，或先用本地规则试分笔记。确认归类只保存决定，移动文件需要另行预览和确认。当前为未发布的 Windows x64 测试版。

[使用指南](docs/user-guide.md) · [开发进度](docs/progress.md) · [验收记录](docs/acceptance-report.md)
