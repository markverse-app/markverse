# Beta acceptance gates

Rust + GPUI is the sole client. Source/build migration is not release certification. Optional BYOK AI is disabled by default.

| Area | Implemented boundary | Acceptance still required |
| --- | --- | --- |
| Documents | Tabs/folders/outline/recent, Ctrl+P quick open, Ctrl+Shift+F folder search, background external-change sync; guarded files, recovery and exit | Cross-process single-instance IPC, native dialogs, cancellation, external-change failures, crash/restart per OS |
| Editing | Visual ProseMirror canvas with block-level source splicing, inline tables with column align, callouts, code cards, undoable replace/reload | Installed IME, complex nested Markdown, math/mermaid rendering and large-document virtualization |
| Reading/output | Unified visual/preview canvas, local/S3 images (remote HTTPS opt-in), themed HTML export, system-browser headless PDF export (non-overwriting, 30s timeout), copy-as-HTML (plain text) | Native PDF/DOCX export, true `text/html` clipboard flavor for copy/paste |
| Design | Shared scale, vectors, 8 Light/Dark theme families (16 palettes), prose settings | Native keyboard/accessibility, fractional scale, reduced motion and transition refinement |
| Distribution | Cargo builds, native-host bundles, core/desktop CI | Signed packages, installers, auto-update, installation/association, complete binary notices and provenance |

Recovery is not document autosave, encryption or cloud sync. Normal exit waits for a checkpoint; forced termination and OS shutdown timeout can lose the latest interval. External writes can race a final file check. Track release gaps as observable issues; do not claim beta quality from dependency popularity or a passing build.
