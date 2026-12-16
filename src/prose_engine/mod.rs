//! MarkVerse's structured ProseMirror editor engine.
//!
//! Wraps the headless [`crate::rich_editor`] kernel (ProseMirror document tree,
//! invertible transactions, Tiptap StarterKit, TableKit, task lists, input/paste
//! rules, typography and GFM Markdown codec) behind a focused API for the GPUI
//! block-tree canvas and workbench.

mod ai_ops;
mod auto_pairs;
mod baseline;
mod blocks;
mod clipboard;
mod drag;
mod input;
mod preedit;
mod queries;
mod selection;

#[cfg(test)]
mod tests;

pub use preedit::Preedit;

use baseline::{
    Baseline, is_empty_paragraph, is_spacing, normalize_line_endings_with_map, same_blocks,
};
use preedit::PreeditSaved;

use crate::rich_editor::{
    commands::BoxCommand,
    extensions::{ExtensionManager, kit, redo, undo},
    formats::{DocFormat, MarkdownFormat, MarkdownNames},
    model::{Fragment, Node, Schema},
    state::{
        EditorState, EditorStateConfig, Selection, TextSelection, Transaction, TransactionOrigin,
    },
};
use serde_json::{Value, json};
use std::sync::Arc;

/// Live ProseMirror document session shared between a tab and its GPUI canvas.
pub struct ProseEngine {
    manager: Arc<ExtensionManager>,
    markdown: MarkdownFormat,
    state: EditorState,
    revision: u64,
    committed_revision: u64,
    cached_markdown: Option<(u64, String)>,
    preedit: Option<Preedit>,
    preedit_saved: Option<PreeditSaved>,
    last_op_was_delete: bool,
    auto_pairs: bool,
    /// The source the document was last read from, by top-level block.
    baseline: Baseline,
    /// The source used CRLF line endings; written back with them.
    crlf: bool,
    /// The last source could not be read: the document is not its content.
    load_error: Option<String>,
}

impl ProseEngine {
    /// Build a new editor session initialized from GFM Markdown `source`.
    pub fn from_markdown(source: &str) -> Self {
        let extensions = vec![
            kit::core_keymap(),
            kit::starter_kit().configure(json!({ "typography": false })),
            kit::table_kit().configure(json!({
                "table": { "allowCrossCellTextSelection": true }
            })),
        ];
        let manager = Arc::new(
            ExtensionManager::new(extensions).expect("MarkVerse ProseMirror schema is valid"),
        );
        let schema = manager.schema().clone();
        let markdown = MarkdownFormat::new(MarkdownNames::default());
        let config = EditorStateConfig::new(schema).plugins(manager.plugins());
        let state = EditorState::create(config).expect("ProseMirror EditorState creation");
        let mut engine = Self {
            manager,
            markdown,
            state,
            revision: 1,
            committed_revision: 1,
            cached_markdown: None,
            preedit: None,
            preedit_saved: None,
            last_op_was_delete: false,
            auto_pairs: false,
            baseline: Baseline::default(),
            crlf: false,
            load_error: None,
        };
        engine.load(source);
        engine.revision = 1;
        engine.committed_revision = 1;
        engine
    }

    fn load(&mut self, source: &str) {
        self.preedit = None;
        self.preedit_saved = None;
        let (normalized, norm_to_orig, crlf) = normalize_line_endings_with_map(source);
        let schema = self.state.schema().clone();
        let parsed = if normalized.trim().is_empty() {
            Ok(None)
        } else {
            self.markdown
                .parse_blocks(&schema, &normalized)
                .map(Some)
                .map_err(|e| e.to_string())
        };
        let mut config = EditorStateConfig::new(schema).plugins(self.manager.plugins());
        let mut spans = Vec::new();
        let mut load_error = None;
        match parsed {
            Ok(Some((doc, found))) => {
                config = config.doc(doc);
                spans = found;
            }
            Ok(None) => {}
            Err(error) => load_error = Some(error),
        }
        let Ok(state) = EditorState::create(config) else {
            self.load_error = Some("the document could not be opened for visual editing".into());
            return;
        };
        self.state = state;
        self.baseline = Baseline::new(
            &self.markdown,
            self.state.doc(),
            &spans,
            &normalized,
            source.to_owned(),
            &norm_to_orig,
        );
        self.crlf = crlf;
        self.load_error = load_error;
        self.revision += 1;
        self.committed_revision += 1;
        self.cached_markdown = None;
    }

    pub fn load_error(&self) -> Option<&str> {
        self.load_error.as_deref()
    }

    pub fn schema(&self) -> &Schema {
        self.state.schema()
    }

    pub fn state(&self) -> &EditorState {
        &self.state
    }

    pub fn doc(&self) -> &Node {
        self.state.doc()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Monotonic revision that advances only on committed document changes
    /// (never on temporary IME preedit staging/cancellation).
    pub fn committed_revision(&self) -> u64 {
        self.committed_revision
    }

    pub fn selection(&self) -> &Selection {
        self.state.selection()
    }

    pub fn preedit(&self) -> Option<&Preedit> {
        self.preedit.as_ref()
    }

    pub fn to_markdown(&mut self) -> String {
        if let Some((rev, ref text)) = self.cached_markdown
            && rev == self.committed_revision
        {
            return text.clone();
        }
        let text = self.write_markdown();
        self.cached_markdown = Some((self.committed_revision, text.clone()));
        text
    }

    pub fn snapshot_markdown(&self) -> String {
        if let Some((rev, ref text)) = self.cached_markdown
            && rev == self.committed_revision
        {
            return text.clone();
        }
        self.write_markdown()
    }

    fn write_markdown(&self) -> String {
        if self.load_error.is_some() {
            return self.baseline.source.clone();
        }
        let doc = match &self.preedit_saved {
            Some(saved) => &saved.doc_before,
            None => self.state.doc(),
        };
        if Self::is_doc_empty(doc) {
            return String::new();
        }
        let schema = self.state.schema();
        let read = |text: &str| {
            if text.contains("\r\n") {
                self.markdown
                    .parse(schema, &text.replace("\r\n", "\n"))
                    .ok()
            } else {
                self.markdown.parse(schema, text).ok()
            }
        };
        let mut canonical: Option<(String, Option<Node>)> = None;
        for minimal in [true, false] {
            let candidate = self.splice(doc, minimal);
            let Some(back) = read(&candidate) else {
                continue;
            };
            if same_blocks(&back, doc) {
                return candidate;
            }
            let (_, canonical_doc) = canonical.get_or_insert_with(|| {
                let text = self.markdown.serialize(doc).unwrap_or_default();
                let back = read(&text);
                (text, back)
            });
            if canonical_doc.as_ref() == Some(&back) {
                return candidate;
            }
        }
        let text = canonical
            .map(|(text, _)| text)
            .unwrap_or_else(|| self.markdown.serialize(doc).unwrap_or_default());
        self.with_line_endings(text)
    }

    fn with_line_endings(&self, text: String) -> String {
        if self.crlf {
            if text.contains("\r\n") {
                text.replace("\r\n", "\n").replace('\n', "\r\n")
            } else {
                text.replace('\n', "\r\n")
            }
        } else {
            text
        }
    }

    fn splice(&self, doc: &Node, minimal: bool) -> String {
        let base = &self.baseline;
        let src = base.source.as_str();
        let eol = if self.crlf { "\r\n" } else { "\n" };
        let double_eol = if self.crlf { "\r\n\r\n" } else { "\n\n" };
        let mut out = String::new();
        let mut prev: Option<usize> = None;
        let mut expected = 0;
        let mut wrote = false;
        for i in 0..doc.child_count() {
            let node = doc.child(i);
            if is_empty_paragraph(node) {
                continue;
            }
            match base.find(&self.markdown, node, expected) {
                Some(e) => {
                    let entry = &base.entries[e];
                    let gap = &src[entry.gap.clone()];
                    let adjacent = if wrote {
                        prev.is_some_and(|p| p + 1 == e)
                    } else {
                        e == 0
                    };
                    if adjacent && is_spacing(gap) {
                        out.push_str(gap);
                    } else if wrote {
                        out.push_str(double_eol);
                    }
                    out.push_str(&src[entry.range.clone()]);
                    prev = Some(e);
                    expected = e + 1;
                }
                None => {
                    if wrote {
                        out.push_str(double_eol);
                    }
                    out.push_str(
                        &self.with_line_endings(self.markdown.serialize_block(node, minimal)),
                    );
                    prev = None;
                }
            }
            wrote = true;
        }
        if prev.is_some_and(|p| p + 1 == base.entries.len()) {
            out.push_str(&src[base.trailing.clone()]);
        } else if wrote {
            out.push_str(eol);
        }
        out
    }

    pub fn set_crlf(&mut self, crlf: bool) {
        if self.crlf != crlf {
            self.crlf = crlf;
            self.cached_markdown = None;
        }
    }

    /// Re-anchor the block baseline after an explicit new-file line-ending
    /// normalization on save, without disturbing selection or undo history.
    pub fn sync_line_endings_from_source(&mut self, source: &str) {
        let (normalized, norm_to_orig, crlf) = normalize_line_endings_with_map(source);
        if normalized.trim().is_empty() {
            self.baseline = Baseline::new(
                &self.markdown,
                self.state.doc(),
                &[],
                &normalized,
                source.to_owned(),
                &norm_to_orig,
            );
        } else {
            let schema = self.state.schema();
            if let Ok((_, spans)) = self.markdown.parse_blocks(schema, &normalized) {
                self.baseline = Baseline::new(
                    &self.markdown,
                    self.state.doc(),
                    &spans,
                    &normalized,
                    source.to_owned(),
                    &norm_to_orig,
                );
            }
        }
        self.crlf = crlf;
        self.cached_markdown = None;
    }

    pub fn set_markdown(&mut self, source: &str) {
        self.load(source);
    }

    pub fn replace_markdown(&mut self, source: &str) -> bool {
        self.cancel_preedit();
        let (normalized, norm_to_orig, crlf) = normalize_line_endings_with_map(source);
        let schema = self.state.schema().clone();
        let (new_doc, spans) = if normalized.trim().is_empty() {
            let Ok(para) = schema.node("paragraph", None, Fragment::empty(), Vec::new()) else {
                self.load(source);
                return false;
            };
            let Ok(doc) = schema.node(
                schema.top_node_type().name(),
                None,
                Fragment::from(vec![para]),
                Vec::new(),
            ) else {
                self.load(source);
                return false;
            };
            (doc, Vec::new())
        } else {
            match self.markdown.parse_blocks(&schema, &normalized) {
                Ok(parsed) => parsed,
                Err(_) => {
                    self.load(source);
                    return false;
                }
            }
        };
        let prev_sel = self.state.selection();
        let prev_anchor = prev_sel.anchor();
        let prev_head = prev_sel.head();
        let doc_size = self.state.doc().content().size();
        self.close_history();
        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::User);
        if tr
            .replace_with(0, doc_size, new_doc.content().clone())
            .is_err()
        {
            self.load(source);
            return false;
        }
        let new_max = tr.doc().content().size();
        let sel = TextSelection::create(
            tr.doc(),
            prev_anchor.min(new_max),
            Some(prev_head.min(new_max)),
        );
        tr.set_selection(sel);
        let applied = self.apply(tr);
        if applied {
            self.close_history();
            self.baseline = Baseline::new(
                &self.markdown,
                self.state.doc(),
                &spans,
                &normalized,
                source.to_owned(),
                &norm_to_orig,
            );
            self.crlf = crlf;
            self.load_error = None;
            self.cached_markdown = None;
        }
        applied
    }

    /// Apply a ProseMirror transaction through all active plugins (history, table fix, etc.).
    pub fn apply(&mut self, tr: Transaction) -> bool {
        self.apply_internal(tr, true)
    }

    /// Apply a temporary IME preedit transaction without advancing `committed_revision`.
    pub(super) fn apply_preedit(&mut self, tr: Transaction) -> bool {
        self.apply_internal(tr, false)
    }

    fn apply_internal(&mut self, tr: Transaction, is_committed: bool) -> bool {
        let doc_changed = tr.doc_changed();
        match self.state.apply(tr) {
            Ok(next) => {
                self.state = next;
                if doc_changed {
                    self.revision += 1;
                    if is_committed {
                        self.committed_revision += 1;
                        self.cached_markdown = None;
                    }
                }
                true
            }
            Err(_) => false,
        }
    }

    /// Execute a ProseMirror command closure against the current state.
    pub fn exec(&mut self, cmd: &BoxCommand) -> bool {
        self.cancel_preedit();
        let mut produced: Vec<Transaction> = Vec::new();
        let handled = cmd(&self.state, Some(&mut |tr| produced.push(tr)));
        if !produced.is_empty() {
            for tr in produced {
                self.apply(tr);
            }
            return true;
        }
        handled
    }

    /// Run a named Tiptap / ProseMirror / TableKit command (e.g. `"toggleBold"`, `"addRowAfter"`).
    pub fn run_command(&mut self, name: &str, args: Value) -> bool {
        let Ok(cmd) = self
            .manager
            .commands()
            .make(name, &args, self.state.schema())
        else {
            return false;
        };
        self.exec(&cmd)
    }
    /// Remove the link mark from the entire contiguous link around the caret/selection
    /// in one undoable transaction, then restore the caret cleanly.
    pub fn unlink_active_link(&mut self) -> bool {
        let Some((start, end, _, _)) = self.active_link_info() else {
            return false;
        };
        let orig = self.state.selection().head();
        self.set_text_selection(start, end);
        let ok = self.run_command("unsetLink", Value::Null);
        let clamped = orig
            .clamp(start, end)
            .min(self.state.doc().content().size());
        self.set_text_selection(clamped, clamped);
        ok
    }
    /// Close the current undo group so the next edit starts a fresh undo step.
    pub fn close_history(&mut self) {
        let mut tr = self.state.tr();
        tr.set_meta("closeHistory$", Value::Bool(true));
        let _ = self.apply(tr);
    }

    pub fn undo(&mut self) -> bool {
        self.cancel_preedit();
        let mut produced: Option<Transaction> = None;
        let handled = undo(&self.state, Some(&mut |tr| produced = Some(tr)));
        if let Some(tr) = produced {
            self.apply(tr);
            return true;
        }
        handled
    }

    pub fn redo(&mut self) -> bool {
        self.cancel_preedit();
        let mut produced: Option<Transaction> = None;
        let handled = redo(&self.state, Some(&mut |tr| produced = Some(tr)));
        if let Some(tr) = produced {
            self.apply(tr);
            return true;
        }
        handled
    }
    fn is_doc_empty(doc: &Node) -> bool {
        doc.child_count() == 1
            && doc.child(0).ty().name() == "paragraph"
            && doc.child(0).content().size() == 0
    }

    /// Whether the document is visually empty (single empty paragraph).
    pub fn is_empty(&self) -> bool {
        Self::is_doc_empty(self.state.doc())
    }
}
