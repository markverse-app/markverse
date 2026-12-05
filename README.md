<div align="center">

<img src="resources/icon.png" width="84" height="84" alt="MarkVerse" />

# MarkVerse

<p><strong>Write like poetry. Save as plain text.</strong><br />Pure Rust &amp; GPUI — light as a single sheet of paper.</p>

<p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/design/images/showcase/markverse-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="docs/design/images/showcase/markverse-light.png" />
    <img src="docs/design/images/showcase/markverse-light.png" alt="MarkVerse writing workbench" width="880" />
  </picture>
</p>

<p>
  <a href="https://github.com/markverse-app/markverse/actions/workflows/rust.yml"><img src="https://github.com/markverse-app/markverse/actions/workflows/rust.yml/badge.svg" alt="CI" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-2f6398.svg" alt="Apache-2.0 License" /></a>
  <a href="rust-toolchain.toml"><img src="https://img.shields.io/badge/Rust-1.100-b45309.svg?logo=rust&logoColor=white" alt="Rust 1.100" /></a>
  <img src="https://img.shields.io/badge/macOS%20%7C%20Windows%20%7C%20Linux-555555.svg" alt="Platforms" />
  <a href="https://cnb.cool/xddcode/markverse"><img src="https://img.shields.io/badge/CNB-Mirror-F76945.svg" alt="CNB Mirror" /></a>
</p>

<p>
  <strong>English</strong> | <a href="README.zh-CN.md">简体中文</a>
</p>

</div>

## Why MarkVerse?

<table>
  <tr>
    <td width="50%">
      <h3>Pure Rust &amp; GPUI, light as paper</h3>
      <p>Every frame is rendered natively on the GPU with Rust and <a href="https://github.com/longbridge/gpui-kit">GPUI Kit</a>. Instant startup, quiet memory footprint, smooth scrolling — zero WebView and zero runtime clutter.</p>
    </td>
    <td width="50%">
      <h3>Write like poetry, save as plain text</h3>
      <p>Powered by a native Rust ProseMirror-style document engine. Enjoy live formatting, inline-editable tables, Callouts, and code cards while your files remain 100% clean, standard <code>.md</code> plain text.</p>
    </td>
  </tr>
  <tr>
    <td>
      <h3>8 paired Light &amp; Dark themes</h3>
      <p>Appearance mode (<code>Light</code> / <code>Dark</code> / <code>System</code>) is decoupled from 8 editorial theme families (16 WCAG-verified palettes), paired with independent searchable <strong>Interface / Prose / Code</strong> system font pickers.</p>
    </td>
    <td>
      <h3>Truly native on every OS</h3>
      <p>macOS traffic lights (collapsing cleanly in Full Screen), <code>⌘</code> shortcuts, edited dot, and Dock reopen; Windows embedded app &amp; Markdown document icons, Snap Layouts, and a localized taskbar Jump List; Linux dynamic window controls.</p>
    </td>
  </tr>
</table>

## Screenshots

<table>
  <tr>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-light.png" alt="MarkVerse Paper Light writing workbench" />
      <sub><strong>Paper Light</strong> — Quiet borderless paper with live TOC, Callouts &amp; inline tables</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-dark.png" alt="MarkVerse Graphite Dark writing workbench" />
      <sub><strong>Graphite Dark</strong> — Low-glare elevated dark palette crafted for long sessions</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-settings.png" alt="MarkVerse Settings and 8 paired themes" />
      <sub><strong>Appearance &amp; 8 Paired Themes</strong> — Light / Dark / System × 8 editorial families &amp; 3-slot fonts</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-palette.png" alt="MarkVerse Command Palette" />
      <sub><strong>Command Palette</strong> — Instant document, outline, theme &amp; action navigation (<code>⌘P</code> / <code>Ctrl+P</code>)</sub>
    </td>
  </tr>
</table>

## Features

### Dual-Mode Preview & Immersive Writing
Double-clicking a local `.md` file opens directly in crisp, read-only **Preview** so you never overwrite a file by accident. Toggle into **Writing** on the exact same sheet with zero layout jump, keeping your typography and scroll position intact.

### Rich Visual Editing, Zero Lock-In
- **Structured blocks** — headings, nested lists, interactive task checkboxes, blockquotes, GitHub Callouts (`[!NOTE]` / `[!TIP]` / `[!IMPORTANT]` / `[!WARNING]` / `[!CAUTION]`), horizontal rules, and local images
- **Inline-editable tables** — click any cell to edit in place, navigate cells with `Tab`, and add/remove/align rows and columns in single undoable steps
- **Syntax-highlighted code cards** — `syntect`-powered highlighting with aligned line numbers, language picker, and one-click copy
- **Contextual controls** — floating selection bubble bar, `/` grouped slash menu, smart delimiter wrapping (`*` `` ` `` `~` `=`), paste-URL-to-link, block drag reordering, and full CJK IME composition
- **Instant Markdown source** — toggle between visual editing and exact-byte Markdown source (`Ctrl+Shift+M` / `⇧⌘M`) at any time

### Calm Navigation & Focus
- **Quiet top chrome** — optically centered document breadcrumb for single documents, smoothly expanding into a multi-tab strip only when 2+ files are open
- **3-section file shelf** — collapsible `Open`, `Folder Tree` (auto-pruning non-Markdown directories), and deduplicated `Recent` list
- **In-canvas Table of Contents** — live active-heading tracking with silky ease-out scroll glide and soft arrival glow
- **Spotlight Command Palette** — press `Ctrl+P` / `⌘P` to switch documents, jump to headings, change themes, or run actions
- **Focus & Typewriter modes** — dim surrounding paragraphs (`F8`) or keep the cursor centered on the screen (`F9`)

### Themes, Typography & Export
- **8 paired Light & Dark families** — `Paper`, `Warm`, `Mist`, `Sage`, `Graphite`, `Sakura`, `Lavender`, and `Amber`, each calibrated with crisp light paper and low-glare elevated dark surfaces
- **3-slot searchable system fonts** — configure Interface, Editor Prose, and Code fonts independently, alongside UI scale and reading column width (`640` / `720` / `840`)
- **Search & themed HTML export** — floating search/replace (`Aa`, whole-word, regex, selection scope) and standalone HTML5 export (`Ctrl+Shift+E` / `⇧⌘E`) carrying your active theme and sticky TOC

### Local-First File Safety
Manual saves with external-change guards · exclusive Save As · undoable reload · bounded ordered crash-recovery drafts · explicit exit confirmation · no account, telemetry, or automatic remote image fetching.

## Keyboard Shortcuts

| Action | macOS | Windows / Linux |
| --- | --- | --- |
| Command Palette | `⌘P` / `⇧⌘P` | `Ctrl+P` / `Ctrl+Shift+P` |
| New Document / New Window | `⌘N` / `⇧⌘N` | `Ctrl+N` / `Ctrl+Shift+N` |
| Open File / Open Folder | `⌘O` / `⇧⌘O` | `Ctrl+O` / `Ctrl+Shift+O` |
| Save / Save As | `⌘S` / `⇧⌘S` | `Ctrl+S` / `Ctrl+Shift+S` |
| Toggle File Shelf | `⌘\` | `Ctrl+\` |
| Search & Replace | `⌘F` | `Ctrl+F` |
| Toggle Markdown Source | `⇧⌘M` | `Ctrl+Shift+M` |
| Export Themed HTML | `⇧⌘E` | `Ctrl+Shift+E` |
| Focus / Typewriter Mode | `F8` / `F9` | `F8` / `F9` |
| Settings & Appearance | `⌘,` | `Ctrl+,` |

## Build & Run

Install [rustup](https://rustup.rs/) and your platform's native build tools. The repository pins **Rust 1.100.1** and commits `Cargo.lock`.

```bash
# Clone (China mirror: https://cnb.cool/xddcode/markverse.git)
git clone https://github.com/markverse-app/markverse.git
cd markverse

# Run MarkVerse
cargo run --locked

# Isolated in-memory preview (never touches real files, settings, or recovery)
cargo run --locked -- --preview

# Run formatting, Clippy, and core/contract tests
make check

# Build release binary
cargo build --locked --release
```

Platform prerequisites and packaging scripts (`scripts/bundle-macos.sh`, `scripts/bundle-windows.ps1`, `scripts/bundle-linux.sh`) are documented in [Build & Package](docs/development/setup.md).

## Documentation & Community

[Writing Guide](docs/writing.md) · [Design Contract](DESIGN.md) · [Roadmap](ROADMAP.md) · [Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)

## License

Licensed under [Apache-2.0](LICENSE). See [NOTICE](NOTICE), [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md), and [THIRD_PARTY.md](THIRD_PARTY.md). The MarkVerse name and logo are not licensed under Apache-2.0.
