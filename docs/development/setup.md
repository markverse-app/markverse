# Build and package

Install rustup, Git and native build tools. `rust-toolchain.toml` pins Rust 1.100.1 with rustfmt/Clippy; Cargo.lock pins dependencies.

- macOS: Command Line Tools or licensed Xcode; Metal-capable Mac. The bundle declares macOS 13 minimum; verify actual deployment requirements before distribution.
- Windows: Visual Studio C++ Build Tools, Windows SDK, MSVC Rust toolchain and supported GPU.
- Linux: pinned GPUI platform dependencies for Wayland/X11, graphics and fonts. Core CI runs on Linux; its desktop distribution remains experimental until native acceptance.

```sh
cargo run --locked
cargo run --locked -- --preview
make check
make render-check
cargo build --locked --release
```

Desktop is the default feature. `cargo test --locked --no-default-features` needs no GPU. Render-check needs native graphics services even with hidden windows.

The development profile enables light optimization to keep native view construction within a small stack while retaining debug symbols. Windows executables reserve 8 MiB of stack; pages are committed on demand. `cargo run --locked --features render-check --example render_check -- build/interaction-evidence --events-only` runs isolated UI events without requiring offscreen GPU capture.

## Packaging

macOS: `scripts/bundle-macos.sh` builds `build/MarkVerse.app`, `build/MarkVerse-macos.zip` (preserving `MarkVerse.app` at archive root for portable use and in-app updates), and `build/MarkVerse-macos.dmg` (drag-to-Applications installer with `/Applications` symlink, Retina Paper Light background guide, custom volume icon, and headless-safe Finder `.DS_Store` layout via `scripts/create-macos-dmg.sh`, `scripts/generate-dmg-background.swift`, and `scripts/generate-dmg-dsstore.py`). Bundle `CFBundleShortVersionString` / `CFBundleVersion` sync automatically from `Cargo.toml` (override with `--version <ver>` or `MARKVERSE_VERSION`). Add `--release` for optimization, `--no-dmg` to skip disk image packaging, `--skip-build` to reuse an existing binary, or `--preview` for the isolated `build/MarkVerse GPUI Preview.app` bundle (skips ZIP/DMG). Normal ID: `dev.markverse.app`; isolated preview: `dev.markverse.writing-preview`. Only the normal bundle uses the native binary directly and registers Markdown types (`.md`, `.markdown`, `.mdown`, `.mkd`, `.mdx`) in `Info.plist`; users choose MarkVerse as the default Markdown app through Finder's Get Info / Open With on macOS. Packaging scripts never launch an app or open Finder windows.

Windows: `scripts/bundle-windows.ps1` (optional `-Release`) creates a portable folder/ZIP. Its optional `register-markdown.ps1` adds current-user Open With and Windows Default Apps registration (`HKCU\Software\Classes` + `HKCU\Software\RegisteredApplications`, with `-OpenDefaultApps` and `-Unregister` flags) without forcibly overriding the default editor.

Linux: `scripts/bundle-linux.sh` (optional `--release`) creates a portable directory with desktop-entry/icon assets. Installing that entry is a separate user choice. Scripts build on their native host; no cross-compilation claim.

These are ad-hoc / unsigned development artifacts (the macOS bundle is ad-hoc signed with `codesign --sign -` to seal `Info.plist` and resources for Apple Silicon Launch Services, not Developer ID signed or notarized). Public release still requires native acceptance, target-specific binary notices, Developer ID signing/notarization, provenance and installation testing. Generated output is ignored.

## State and isolation

Settings: `MarkVerse/native/appearance.conf`; recovery: adjacent `session.json`, below macOS Application Support, Windows APPDATA or Linux XDG_CONFIG_HOME (default ~/.config). Unknown/corrupt data is retained. Session schemas 1/2 are readable. If native files do not exist, the previous known MarkVerse/session.json and MarkVerse/appearance.json are read and retained unchanged. New checkpoints/settings use MarkVerse/native. Unknown data blocks migration; development or other application directories are not searched.

`--preview` / `MARKVERSE_EPHEMERAL=1` bypass real documents, preferences, sessions and recent paths. All integration tests use temporary directories.
