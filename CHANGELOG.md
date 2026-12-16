# Changelog

## v0.1.1 (2026-12-08)

### 中文
- 修复 Windows 应用内「安装并重启」流程：先完成 `session.json` 会话落盘再拉起安装器并退出进程，并通过隐藏 PowerShell helper 等待旧 PID 完全退出后以 `/SILENT` 显示安装进度条完成升级。
- 修复 Windows 自定义安装目录原地升级：自动检测当前运行目录并向 Inno Setup 传入 `/DIR=` 与 `/CURRENTUSER` / `/ALLUSERS`，避免在 `%LOCALAPPDATA%\MarkVerse` 重复安装。
- 修复 `Journal::write` 多余磁盘重读导致的快照过期问题，并支持「重试草稿备份」自动重同步合法 `session.json` 快照（同时保护损坏或未知 schema 文件）。
- 修复 CNB.cool Release 自动同步：`release.yml` 发布后通过 `workflow_call` 直接触发 `sync-to-cnb.yml`。

### English
- Fix Windows in-app **Install & Restart**: flush `session.json` before spawning the installer and quitting, wait for the current PID to exit completely, and run Inno Setup with `/SILENT` so the install progress bar is shown and the new binary launches cleanly.
- Fix Windows in-place upgrades for custom install directories by passing `/DIR=<current_dir>` and `/CURRENTUSER` or `/ALLUSERS` to Inno Setup instead of installing a second copy in `%LOCALAPPDATA%\MarkVerse`.
- Fix `Journal::write` stale snapshot drift by reusing the returned `FileSnapshot` directly and re-syncing valid on-disk sessions on explicit retry while preserving unknown/corrupt journals.
- Fix automated CNB.cool release mirroring by invoking `sync-to-cnb.yml` via `workflow_call` from `release.yml`.

## Unreleased

- Add `Ctrl`+mouse-wheel interface zoom: the whole chrome text scale (`ui_scale`, now 11–17 px) steps per wheel notch from any surface — the capture-phase root listener claims the gesture before content scrollers — with `Ctrl`+`Alt`+`0` restoring the default; the Settings row switches to a numeric stepper so out-of-band values stay visible (closes #84).
- Ship a drag-to-Applications macOS `.dmg` installer with an `/Applications` shortcut, Retina Paper Light background guide and deterministic Finder layout; sync bundle versions from `Cargo.toml`, ad-hoc sign the bundle and keep the `.zip` archive root compatible with in-app updates.
- Fix P0/P1 issues in UTF-8 Markdown parsing, IME preedit lifecycle, table editing, updater asset/URL verification and rollback, multi-window Quit/single-instance IPC, Windows installer defaults and CI release/CNB sync.
- Fix the duplicate hover binding that crashed View → Recent menu rows with tooltips, and open Appearance directly from its button or shortcut instead of reusing the last settings tab.
- Rename the project from MarkGo to **MarkVerse** (*Write like poetry. Save as plain text.* / *落笔如诗，存稿如初。*) with read-only fallback migration for legacy `MarkGo` preferences and recovery drafts.
- Introduce a pure-Rust ProseMirror-style `rich_editor` engine with live visual editing, inline-editable Markdown tables, Callouts, syntax-highlighted code cards (`syntect`), selection bubble menu, block drag handles, Focus/Typewriter modes, command palette and themed HTML export.
- Decouple appearance mode (`Light` / `Dark` / `System`) from 8 paired Light + Dark editorial theme families (16 WCAG-verified palettes) with miniature workbench split-preview cards and backward-compatible legacy theme migration.
- Add independent searchable system font pickers for Interface, Editor Prose and Code fonts with industry-standard typography defaults and unified font settings.
- Build MarkVerse's native GPUI UI component kit (`src/desktop/ui/`: `UiButton`, `UiSwitch`, `UiSegmented`, `UiStepper`, `UiTextField`, floating `UiSelectPopover` with auto-flip, scroll isolation and keyboard navigation) and fix sidebar section alignment.
- Add smooth quartic ease-out TOC scroll glide with soft heading arrival glow, seamless titlebar/sidebar alignment and conditional multi-tab strip.
- Polish native cross-platform shell integration: centralized macOS/Windows/Linux titlebar geometry and `⌘`/`Ctrl+` shortcut formatting, macOS traffic-light centering, fullscreen clearance collapse, `set_window_edited`/`AXDocument` and Dock reopen; Windows embedded app + Markdown document icons (`markverse.rc`), localized Jump List (`crates/win-jumplist`) and verbatim/case-insensitive recent-file deduplication.
- Restore tab selection hierarchy, compact aligned command/document popovers, native UI font choice on Windows and restrained hover/press/popup motion with reduced-motion support.
- Retain canonical file identities through recovery to avoid plain/verbatim Windows path duplicates; keep distinct unsaved buffers and display readable paths.
- Separate document-tab/action hit targets from native titlebar dragging; reduce dialog construction stack usage and set a Windows executable stack reserve.
- Keep incomplete heading markers visible until a separating space; Backspace at a heading's start removes its heading format in one undoable edit.
- Embed window-control vectors alongside the other control icons; add painted-icon checks and cross-platform UI event regressions.
- Rust/GPUI Kit is the sole root application/build package.
- Source-preserving native headings, inline formats/links, lists/tasks, quotes and fenced code, including composition and paired delimiter repair.
- Independent tabs, overflow/context actions, folder filter/collapse/refresh, outline and recent files.
- Guarded asynchronous files, undoable reload, bounded ordered recovery and explicit exit decisions.
- Slash insertion, regex/case/word/scope search, source view and native reading.
- Twelve themes, system appearance, prose preferences and original vectors under DESIGN.md.
- Unified Cargo checks, dependency automation, native-host packaging and actual GPU interaction verification.

Release and platform limits remain explicit in [beta gates](docs/development/beta-delivery.md).
