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

macOS: `scripts/bundle-macos.sh` creates `build/MarkVerse.app`; add `--preview` for `build/MarkVerse GPUI Preview.app`, or `--release` for optimization. Normal ID: `dev.markverse.app`; isolated preview: `dev.markverse.writing-preview`. Only the normal bundle uses the native binary directly and registers Markdown types (`.md`, `.markdown`, `.mdown`, `.mkd`, `.mdx`) in `Info.plist`; users can also set MarkVerse as default from Settings -> Files & Shortcuts. The script never launches an app.

Windows: `scripts/bundle-windows.ps1` (optional `-Release`) creates a portable folder/ZIP. Its optional `register-markdown.ps1` (and the Windows Settings -> Files & Shortcuts entry) adds current-user Open With and Windows Default Apps registration (`HKCU\Software\Classes` + `HKCU\Software\RegisteredApplications`, with `-OpenDefaultApps` and `-Unregister` flags) without forcibly overriding the default editor.

Linux: `scripts/bundle-linux.sh` (optional `--release`) creates a portable directory with desktop-entry/icon assets. Installing that entry is a separate user choice. Scripts build on their native host; no cross-compilation claim.

These are unsigned development artifacts. Release requires native acceptance, target-specific binary notices, signing/provenance and installation testing. Generated output is ignored.

## State and isolation

Settings: `MarkVerse/native/appearance.conf`; recovery: adjacent `session.json`, below macOS Application Support, Windows APPDATA or Linux XDG_CONFIG_HOME (default ~/.config). Unknown/corrupt data is retained. Session schemas 1/2 are readable. If native files do not exist, the previous known MarkVerse/session.json and MarkVerse/appearance.json are read and retained unchanged. New checkpoints/settings use MarkVerse/native. Unknown data blocks migration; development or other application directories are not searched.

`--preview` / `MARKVERSE_EPHEMERAL=1` bypass real documents, preferences, sessions and recent paths. All integration tests use temporary directories.
