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
  <strong>English</strong> | <a href="README.zh-CN.md">简体中文</a>
</p>

<br />

<p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/design/images/showcase/markverse-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="docs/design/images/showcase/markverse-light.png" />
    <img src="docs/design/images/showcase/markverse-light.png" alt="MarkVerse writing workbench" width="900" />
  </picture>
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
      <h3>AI Companion &amp; Code-Review Diff Drawer</h3>
      <p>Press <code>Ctrl+J</code> to chat with your active document attached, inspect changes in a dedicated dual-line-number Diff Review Drawer, or rewrite inline with Ghost Ink (<code>Ctrl+Shift+K</code>). Supports OpenAI, Anthropic, Gemini, DeepSeek, Qwen, Kimi, OpenRouter, and local Ollama via OS Keyring.</p>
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
      <sub><strong>Paper Light</strong> — Pure neutral canvas with vermilion accent, Callouts, tables &amp; live TOC</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-dark.png" alt="MarkVerse Paper Dark" />
      <br />
      <sub><strong>Paper Dark</strong> — Low-glare elevated dark workspace crafted for long writing sessions</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-settings.png" alt="MarkVerse Settings & Themes" />
      <br />
      <sub><strong>Settings &amp; 16 Palettes</strong> — Decoupled Light/Dark/System mode, 8 theme families &amp; 3-slot fonts</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/design/images/showcase/markverse-palette.png" alt="MarkVerse Command Palette" />
      <br />
      <sub><strong>Command Palette</strong> — Jump across files, outline headings, themes &amp; actions (<code>Ctrl+P</code> / <code>⌘P</code>)</sub>
    </td>
  </tr>
</table>

## Capabilities

- **Rich Structured Editing** — Headings, nested lists, interactive task checkboxes, blockquotes, GitHub Callouts (`[!NOTE]` / `[!TIP]` / `[!IMPORTANT]` / `[!WARNING]` / `[!CAUTION]`), inline-editable GFM tables (`Tab` navigation), `syntect` syntax-highlighted code cards, **LaTeX 2D math**, **Mermaid diagrams**, and **S3 / Cloudflare R2 / Aliyun OSS** image hosting.
- **Zero-Friction Authoring** — Two-column `/` slash menu with keyboard search & live preview, floating selection bubble bar, paste-URL-to-link, full CJK IME composition, `F8` paragraph focus, and `F9` typewriter mode.
- **AI Companion & Inline Rewrite** — Collapsible model reasoning, structured document proposal cards (`+N / -M` stats), side-by-side Diff Review Drawer with one-click Apply / Reject / single-step Undo, bottom model pill switcher, and `Enter` / `Ctrl+Enter` send-key toggle.
- **Local-First Safety & Export** — External `.md` double-clicks open read-only by default to prevent accidental edits; revision-guarded saves, bounded crash-recovery checkpoints, standalone themed HTML export (`Ctrl+Shift+E`), and dual-source in-app updates.

## Download

Prebuilt packages are published on [GitHub Releases](https://github.com/markverse-app/markverse/releases/latest) and mirrored on [CNB](https://cnb.cool/xddcode/markverse/-/releases):

| Platform | Architecture | Packages |
| :--- | :--- | :--- |
| **macOS** | Apple Silicon (`arm64`) | `.dmg` Installer (recommended — drag `MarkVerse.app` into `Applications`) · `.zip` Portable / In-App Update Archive |
| **Windows** | `x64` | `.exe` Installer · `.zip` Portable |
| **Linux** | `x64` (Wayland / X11) | `.tar.gz` Archive |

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

## Code Signing

Free code signing provided by [SignPath.io](https://signpath.io), certificate by [SignPath Foundation](https://signpath.org).

See our [Code Signing Policy](SECURITY.md#code-signing-policy) and [Privacy Policy](PRIVACY.md) for details on how release binaries are built, verified, and signed.

## License

Licensed under [MIT](LICENSE). See [NOTICE](NOTICE), [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md), and [THIRD_PARTY.md](THIRD_PARTY.md). The MarkVerse name and logo are not licensed under MIT.
