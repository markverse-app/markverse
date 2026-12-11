# Architecture

The root Cargo package is the only client. The default `desktop` feature uses GPUI Kit 0.13.0 with the upstream GPUI engine, Base behavior and native controls. `--no-default-features` builds the renderer-independent model. No WebView or cross-language bridge.

## Source and presentation

`document` owns UTF-8 source, selection, bounded undo history and composition. `markdown` identifies parser-confirmed ranges; `projection` and `editing` power source mode. Visual editing and preview share `prose_engine` (`rich_editor`), which keeps untouched top-level blocks byte-for-byte via block-level splicing and preserves unsupported constructs (front matter, raw HTML, footnotes, reference links, math) verbatim.

`desktop/writer` owns UTF-16 text-service callbacks, grapheme movement, shaping/wrapping, selection and task/code controls. Remote HTTPS image loading is disabled by default (opt-in in Settings with a bounded local disk cache); local paths resolve against the document. Native input/accessibility still require acceptance because MarkVerse owns the editor model.

Each tab retains Writer state, original disk bytes and an optional guarded disk snapshot. Outline, search and file operations use source offsets. Search reconciles scope against an immutable baseline; cross-boundary changes invalidate scope rather than widening replacement.

## Files and recovery

File reads, writes, directory scans and journal serialization run on workers. Save syncs a sibling temporary file, rechecks original bytes/permissions and renames. Save-as exclusively hard-links the completed temporary file. Filesystems must support these operations. Another process can race the final check/rename: this is conflict detection, not filesystem locking.

Reload validates tab identity, source revision and bytes, then applies one undoable transaction. Dirty state compares current bytes with the saved snapshot. Reads reject symlinks and are bounded to 32 MiB. Directory traversal is bounded to depth 8 and 2,000 entries.

Recovery stores committed source, original bytes, cursor, view/scroll, active tab, folder and recent paths: at most 100 documents, 20 recent paths and 64 MiB. Idle checkpoints run after 750 ms or every five seconds of continuous changes. Ordered generations and a shared writer reject obsolete jobs. Recovery never writes document paths. Clean files reload from disk; missing/conflicting originals retain checkpoint text without overwrite permission.

Normal exit waits for its final keep/save/discard checkpoint. Discard prepares serialized state without destroying live buffers; save-all is sequential and cancellation cancels exit. The OS shutdown callback attempts the latest snapshot through the same ordered writer. GPUI imposes a timeout and cannot cancel OS shutdown. Force-kill/power loss can lose changes since the previous checkpoint. Undo history is not persisted.

Settings/session files remain under `MarkVerse/native` in the platform configuration directory. On first use, absent native files can read the previous known MarkVerse/session.json and MarkVerse/appearance.json locations. Source files remain intact; subsequent writes use MarkVerse/native. Unknown versions block migration instead of creating an empty journal. Other application directories are not searched. Unknown/corrupt journals disable writes. Concurrent instances do not coordinate UI state; external-change guards reject conflicting journals.

## Workbench and verification

`workbench` coordinates tabs, actions, dialogs and preferences; `recovery` coordinates checkpoints; `navigation` handles reload and file dispatch. Theme updates synchronize Kit/Base semantic tokens. Layout does no file I/O.

Preview is strictly in-memory. `render-check` uses hidden actual Metal/WGPU windows and event dispatch, not a host desktop app. It establishes rendered layout/adapter behavior only. See [testing](../testing/strategy.md).

## Module map

Core (`--no-default-features`, renderer-independent):
- `src/document.rs`, `src/markdown.rs`, `src/projection.rs`, `src/editing.rs`: canonical UTF-8 source buffer, parser-confirmed ranges, and source-mode editing transactions.
- `src/rich_editor/`: headless ProseMirror-compatible document schema, transforms, commands, extensions, tables, and Markdown/HTML codecs.
- `src/prose_engine/`: visual editing engine over `rich_editor`:
  - `mod.rs` (lifecycle, roundtrip, history), `baseline.rs` (byte-preserving block splicing), `preedit.rs` (IME staging), `input.rs` (keyboard & deletion), `clipboard.rs` (copy/paste & LaTeX/HTML/TSV normalization), `selection.rs` (navigation, slash trigger, visual search/replace), `blocks.rs` (block & mark mutations), `drag.rs` (drag-unit flattening & reordering), `ai_ops.rs` (AI context & atomic batch edits), `queries.rs` (read-only inspection).
- `src/storage.rs`, `src/session.rs`, `src/preferences.rs`, `src/search.rs`, `src/export.rs`, `src/media/`, `src/ai/`, `src/updater.rs`: guarded I/O, ordered checkpoints, settings, search, export, media, AI protocol/chat, and release updates.

Desktop (`desktop` feature, GPUI Kit):
- `src/desktop/workbench/`: `Workbench` entity and domain controllers (`mod.rs`, `tabs.rs`, `files.rs`, `prefs.rs`, `search.rs`, `commands.rs`, `export.rs`, `updates.rs`).
- `src/desktop/writer/`: `Writer` entity bridging visual editing and virtualized source mode (`mod.rs`, `actions.rs`, `blocks_catalog.rs`, `commands.rs`, `navigation.rs`, `ime.rs`, `inline_ai.rs`, `render.rs`, `source_surface.rs`).
- `src/desktop/prose_view/`: recursive GPUI block-tree renderer (`layout.rs`, `hooks.rs`, `text_element.rs`, `inline.rs`, `canvas.rs`, `blocks.rs`, `images.rs`, `bubble_menu.rs`, `slash_overlays.rs`, `ai_effects.rs`, `inline_ai.rs`, `preview.rs`).
- `src/desktop/views.rs`, `panels.rs`, `settings_view.rs`, `ai_drawer.rs`, `ui/`: top-level chrome, dialogs/overlays, settings, AI companion drawer, and shared native controls.
- `src/desktop/math_preview.rs`, `mermaid_preview.rs`, `html_preview.rs`, `highlight.rs`, `theme.rs`: native diagram/formula/HTML previewers, syntax highlighting, and paired theme palettes.
