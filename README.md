<div align="center">

<img src="resources/icon.png" width="88" height="88" alt="MarkVerse" />

# MarkVerse

<p>
  <strong>Write like poetry. Save as plain text.</strong><br />
  A local-first Markdown editor built natively with Rust &amp; GPUI — no Electron, block-level source fidelity, and reviewable Diff AI companion.
</p>

<p>
  <a href="https://markverse.cc"><strong>Website</strong></a> ·
  <a href="https://github.com/markverse-app/markverse/releases/latest"><strong>Download</strong></a> ·
  <a href="https://markverse.cc/docs"><strong>Docs</strong></a> ·
  <a href="https://markverse.cc/changelog"><strong>Changelog</strong></a> ·
  <a href="https://cnb.cool/xddcode/markverse"><strong>CNB Mirror</strong></a>
</p>

<p>
  <a href="https://github.com/markverse-app/markverse/releases/latest"><img src="https://img.shields.io/github/v/release/markverse-app/markverse?color=d16441&label=release" alt="Latest Release" /></a>
  <a href="https://github.com/markverse-app/markverse/actions/workflows/rust.yml"><img src="https://github.com/markverse-app/markverse/actions/workflows/rust.yml/badge.svg" alt="CI" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-52525b.svg" alt="MIT License" /></a>
  <img src="https://img.shields.io/badge/macOS%20%7C%20Windows%20%7C%20Linux-52525b.svg" alt="Platforms" />
  <a href="https://cnb.cool/xddcode/markverse"><img src="https://img.shields.io/badge/CNB-Mirror-d16441.svg" alt="CNB Mirror" /></a>
</p>

<p>
  <a href="https://atomgit.com/markverse-app/markverse"><img src="https://atomgit.com/markverse-app/markverse/star/new_badge.svg" alt="AtomGitStars" /></a>
</p>

<p>
  <strong>English</strong> | <a href="README.zh-CN.md">简体中文</a>
</p>

<br />

<p>
  <img src="docs/design/images/showcase/markverse-dark.png" alt="MarkVerse writing workbench" width="900" />
</p>

</div>

## Highlights

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>Native Rust + GPUI</h3>
      <p>Built directly on Rust and <a href="https://github.com/longbridge/gpui-kit">GPUI Kit</a> using Metal, Direct3D, and Vulkan. Single native executable (~33 MB on Windows x64) with no bundled Chromium or WebView runtime.</p>
    </td>
    <td width="50%" valign="top">
      <h3>WYSIWYG with Block-Level Source Fidelity</h3>
      <p>Write directly in a formatted canvas and toggle raw Markdown source (<code>Ctrl+Shift+M</code>) anytime. Block-level source splicing leaves untouched paragraphs byte-identical, preserving list markers, fence suffixes, and <code>CRLF</code>/<code>LF</code>.</p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>A Smart, Focused Writing Agent</h3>
      <p>Press <code>Ctrl+J</code> for an intent-aware writing collaborator that needs zero mode-switching: it autonomously looks up your open notes and workspace files when context is needed, surgically edits only the paragraphs you asked to change (leaving the rest byte-identical), lets you <strong>cherry-pick or skip individual changes</strong> in the Diff drawer, and remembers your project's voice via <code>.markverse/style.md</code>. BYOK across OpenAI, Anthropic, Gemini, DeepSeek, Qwen, and local Ollama.</p>
    </td>
    <td width="50%" valign="top">
      <h3>16 Themes × 5 Languages × Native Craft</h3>
      <p>8 paired Light &amp; Dark editorial theme families (16 WCAG AA palettes), independent searchable Interface / Prose / Code fonts, 5 built-in languages (<code>简体中文</code>, <code>繁體中文</code>, <code>English</code>, <code>日本語</code>, <code>한국어</code>), and recordable custom shortcuts.</p>
    </td>
  </tr>
</table>

## Interface Preview

<table>
  <tr>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-light.png" alt="MarkVerse Paper Light" />
      <br />
      <sub><strong>Paper Light</strong> — Pure neutral canvas with vermilion accent, Callouts, task lists &amp; live outline</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-dark.png" alt="MarkVerse Paper Dark" />
      <br />
      <sub><strong>Paper Dark</strong> — Low-glare elevated dark workspace crafted for long writing sessions</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-ai-diff.png" alt="MarkVerse AI Studio & Diff Review Drawer" />
      <br />
      <sub><strong>AI Studio &amp; Diff Review Drawer</strong> — Collapsible reasoning, <code>+N / -M</code> proposal cards &amp; dual-line-number Diff</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-settings.png" alt="MarkVerse Settings & 16 Themes" />
      <br />
      <sub><strong>Settings &amp; 16 Palettes</strong> — Decoupled Light/Dark/System mode, 8 theme families &amp; custom <code>.toml</code> themes</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-slash.png" alt="MarkVerse Two-Column Slash Menu" />
      <br />
      <sub><strong>Two-Column Slash Menu</strong> — Type <code>/</code> on an empty line for instant block search with live visual preview</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-shortcuts.png" alt="MarkVerse Keyboard Shortcuts Cheat Sheet" />
      <br />
      <sub><strong>Shortcuts Cheat Sheet</strong> — Press <code>⌘/</code> / <code>Ctrl+/</code> for a single-screen, OS-specific zero-conflict reference</sub>
    </td>
  </tr>
</table>

## Capabilities

- **Rich Structured Editing** — Headings, nested lists, interactive task checkboxes, blockquotes, GitHub Callouts (`[!NOTE]` / `[!TIP]` / `[!IMPORTANT]` / `[!WARNING]` / `[!CAUTION]`), inline-editable GFM tables (`Tab` navigation), `syntect` syntax-highlighted code cards, **LaTeX 2D math**, **Mermaid diagrams**, and **S3 / Cloudflare R2 / Aliyun OSS** image hosting.
- **Zero-Friction Authoring** — Two-column `/` slash menu with keyboard search & live preview, floating selection bubble bar, paste-URL-to-link, full CJK IME composition, `F8` paragraph focus, and `F9` typewriter mode.
- **Smart, Restrained &amp; Transparent Writing Agent** — Understands whether you want feedback or edits without mode toggles, stays focused on writing (no chitchat, no hallucinated filler), autonomously checks your open tabs and workspace files with visible lookup traces, applies surgical edits to long documents with **per-change accept/skip** and one-step undo, remembers your team's style via `.markverse/style.md`, and supports Ghost Ink inline rewrites (`Ctrl+Shift+K`).
- **Local-First Safety, Export & Native Integration** — External `.md` double-clicks open read-only by default to prevent accidental edits; revision-guarded saves, bounded crash-recovery checkpoints, **PDF & standalone themed HTML export**, **macOS Finder Spacebar Quick Look extension**, and dual-source in-app updates.
- **Move documents.** Drag a document in the sidebar tree onto a folder or the root folder heading. Existing files are never replaced. To show empty folders, turn off automatic hiding of folders without Markdown files in Settings.

## Download

Prebuilt packages are published on [GitHub Releases](https://github.com/markverse-app/markverse/releases/latest) and mirrored on [CNB](https://cnb.cool/xddcode/markverse/-/releases):

| Platform | Architecture | Packages |
| :--- | :--- | :--- |
| **macOS** | Apple Silicon (`arm64`) / Intel (`x64`) | `.dmg` Installer (recommended — drag `MarkVerse.app` into `Applications`) · `.zip` Portable / In-App Update Archive |
| **Windows** | `x64` | `.exe` Installer · `.zip` Portable |
| **Linux** | `x64` (Wayland / X11) | `.tar.gz` Archive · [FlatPark (Flatpak)](https://flatpark.org/apps/dev.markverse.app/) |

### Linux (Flatpak via FlatPark)

```bash
flatpak remote-add --if-not-exists --user flatpark https://dl.flatpark.org/flatpark.flatpakrepo
flatpak install --user flatpark dev.markverse.app
```

> [!NOTE]
> The [FlatPark](https://flatpark.org/apps/dev.markverse.app/) package downloads official GitHub Release archives directly and updates via `flatpak update`. If you install MarkVerse through FlatPark and encounter an issue, please report it to FlatPark first.

## Keyboard Shortcuts

| Action | macOS | Windows / Linux |
| :--- | :--- | :--- |
| Command Palette | `⌘P` | `Ctrl+P` |
| AI Companion Drawer | `⌘J` | `Ctrl+J` |
| Inline AI Ghost Ink | `⇧⌘K` | `Ctrl+Shift+K` |
| Toggle Markdown Source | `⇧⌘M` | `Ctrl+Shift+M` |
| Toggle File Shelf | `⌘\` | `Ctrl+\` |
| Search & Replace | `⌘F` | `Ctrl+F` |
| Export Themed HTML | `⇧⌘E` | `Ctrl+Shift+E` |
| Keyboard Shortcuts Cheat Sheet | `⌘/` | `Ctrl+/` |
| Focus / Typewriter Mode | `F8` / `F9` | `F8` / `F9` |
| Settings | `⌘,` | `Ctrl+,` |

All shortcuts can be customized and recorded in **Settings → Shortcuts**.

## Build from Source

Install [rustup](https://rustup.rs/) and your platform's native build tools (Rust toolchain & `Cargo.lock` are pinned in the repository).

```bash
# Clone (China mirror: https://cnb.cool/xddcode/markverse.git)
git clone https://github.com/markverse-app/markverse.git
cd markverse

# Launch isolated preview mode (never touches real local documents or settings)
cargo run --locked -- --preview

# Launch normally
cargo run --locked

# Run formatting, Clippy & unit tests
make check

# Build release binary
cargo build --locked --release --bin markverse
```

See [Development & Contributing](https://markverse.cc/docs/development) and [Setup Guide](docs/development/setup.md) for Linux dependencies and packaging scripts.

## Documentation & Community

[Official Website](https://markverse.cc) · [Docs](https://markverse.cc/docs) · [Markdown Guide](https://markverse.cc/docs/markdown-guide) · [Comparison](https://markverse.cc/docs/comparison) · [Changelog](https://markverse.cc/changelog) · [Roadmap](https://markverse.cc/docs/roadmap) · [Contributing](CONTRIBUTING.md)

### Friends & Community Links

- [LINUX DO](https://linux.do) — A welcoming developer & tech community

## License

Licensed under [MIT](LICENSE). See [NOTICE](NOTICE), [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md), and [THIRD_PARTY.md](THIRD_PARTY.md). The MarkVerse name and logo are not licensed under MIT.
