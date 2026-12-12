# Writing with MarkVerse

## Documents

Clear a text selection before folding a section that contains part of it. A caret inside the section moves to the heading when you fold it. At a folded boundary the first character, word or line deletion reveals the hidden section without deleting anything.

In visual editing, click the chevron on the right of a heading to fold or expand its section. The section ends at the next heading of the same or a higher level. Nested sections keep their own fold state in each tab. Searching or navigating into hidden text reveals it. Folding leaves the Markdown and undo history unchanged. Source and reading views show the full document.

Cmd/Ctrl+O opens files; the plus creates a document. Tabs retain separate caret, scroll and undo. A dot marks unsaved changes. Hover titles for paths, scroll overflowing tabs or use the chevron to list all documents. Ctrl+Tab / Ctrl+Shift+Tab cycle tabs. Right-click a tab to save, copy its path, reload or close it.

The current tab has a quiet accent rule. The document switcher shows filenames and paths in aligned rows. View, format and document menus open beside their controls; click outside or press Escape to return to writing. Short control and popover transitions follow the system's reduced-motion setting.

Open a folder at the sidebar foot. Folder rows collapse; filtering reveals matching paths and Refresh rereads changes. Traversal stops at depth 8 or 2,000 entries. Outline navigates headings, including in reading view. View → Recent opens remembered paths; clearing history deletes no files or drafts.

The application accepts command-line paths, OS file requests and dropped files/folders. Packaged association and OS dispatch require verification on your platform. Preview ignores real files.

## Writing

Type ordinary Markdown. Headings, bold/italic/strike/highlight/code/links, lists/tasks, quotes/Callouts, syntax-highlighted code cards, inline-editable tables and local images render live while untouched blocks retain their exact bytes and line endings. Unsupported structures (front matter, footnotes, raw HTML, math) stay intact verbatim.

At the start of a paragraph, `#` through `######` remain visible while you type. A following space converts them into a heading; a bare `>` likewise stays literal until a space, unless it continues an adjacent quote. Backspace at the beginning of a heading or a top-level list item returns it to an ordinary paragraph; Undo restores the structure. Hashes inside prose or code remain literal.

With the caret inside a table, the format menu adds row and column operations: insert above/below or left/right, delete the current row or column, and align a column left/center/right. Each is one undoable source change.

Type `/` in an empty paragraph for formats. Chinese/English search, arrows, Enter/Tab and pointer choice are supported. Escape retains literal input; pasted paths/code and unfinished composition do not trigger it.

Enter continues list/task/quote structure; empty entries exit or reduce nesting; inside a table it adds a row below. Tab/Shift+Tab indents/outdents. Backspace at a heading, quote or list-item start peels one level of structure. Task controls or Cmd/Ctrl+Enter toggle completion. Code tools set language, copy body or continue below. Literal closing fences entered into code extend paired delimiters.

Ctrl/Alt+Left/Right moves by word, with Shift selects; Ctrl/Alt+Backspace/Delete removes a word; Chinese text moves and selects as whole runs. Double-click selects a run of its kind: Chinese characters together, letters and digits together.

Use toolbar formatting or Cmd/Ctrl+B/I/E for bold/italic/code, Cmd/Ctrl+Shift+X for strike and Cmd/Ctrl+K for links. Link errors preserve input; Apply/Cancel returns focus. Editing a reference link changes that occurrence only. Undo/redo: Cmd/Ctrl+Z and Cmd/Ctrl+Shift+Z.

View offers source and read-only reading, without a permanent Write/Read switch. Reading renders tables and local images relative to the saved document. Remote images are blocked; HTTP(S) links open only on explicit click. Formulas keep their source and read in the accent mono style; typeset rendering is planned.

## Find and replace

Cmd/Ctrl+F searches canonical Markdown. Options: case, whole words, regex and selection scope. Select a passage before opening Find for scope. Invalid patterns show inline errors. Replace-all is one undo; regex replacements support `$1` captures. Invalidated scope must be selected again and never expands silently. Reading disables replacement.

## Save and recovery

Cmd/Ctrl+S saves; Cmd/Ctrl+Shift+S saves a new copy. Save-as never silently overwrites an existing destination. Changed original bytes/permissions block saving; save a copy or reload from the tab menu. Reload confirms dirty content, rejects stale results and is undoable.

Recovery checkpoints are separate local data. “Draft backed up” differs from “Saved locally”. Dirty drafts restore for review; changed/missing originals require a copy. Exit offers keep drafts, save all, discard or cancel and waits for its checkpoint. Cancelling Save as cancels save-and-exit. Write failure preserves buffers and keeps the app open.

Recovery holds at most 100 documents/64 MiB and 20 recent paths. It is unencrypted local data, not an archive; undo history is not persisted. Force-kill/power loss can lose the latest interval; OS shutdown is best effort within a platform timeout. Save important writing in named files. Locations are in [setup](development/setup.md).

## Appearance

8 paired Light/Dark theme families (16 palettes, including Sakura) with Light/Dark/System appearance modes. Choose independent Interface, Prose and Code fonts, 14–24 DIP size and three column widths. Interface controls retain their own scale. Focus hides the sidebar while preserving window controls. Presentation changes leave Markdown/history intact.
