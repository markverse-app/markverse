//! MarkVerse's structured ProseMirror editor engine.
//!
//! Wraps the headless [`crate::rich_editor`] kernel (ProseMirror document tree,
//! invertible transactions, Tiptap StarterKit, TableKit, task lists, input/paste
//! rules, typography and GFM Markdown codec) behind a focused API for the GPUI
//! block-tree canvas and workbench.

use crate::rich_editor::{
    commands::BoxCommand,
    extensions::{ExtensionManager, kit, redo, undo},
    formats::{
        BlockSpan, DocFormat, DomParser, MarkdownFormat, MarkdownNames, ParseOptions,
        fragment_to_html,
    },
    model::{Attrs, Fragment, Node, Schema, Slice, utf16_len},
    state::{
        AllSelection, EditorState, EditorStateConfig, KeyEvent, Selection, TextSelection,
        Transaction, TransactionOrigin,
    },
    tables::{CellSelection, TableRole, cell_around, selected_rect, table_role},
};
use serde_json::{Value, json};
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

/// Live ProseMirror document session shared between a tab and its GPUI canvas.
pub struct ProseEngine {
    manager: Arc<ExtensionManager>,
    markdown: MarkdownFormat,
    state: EditorState,
    revision: u64,
    cached_markdown: Option<(u64, String)>,
    preedit: Option<Preedit>,
    preedit_saved: Option<PreeditSaved>,
    last_op_was_delete: bool,
    /// The source the document was last read from, by top-level block.
    baseline: Baseline,
    /// The source used CRLF line endings; written back with them.
    crlf: bool,
    /// The last source could not be read: the document is not its content.
    load_error: Option<String>,
}

/// The source the document was read from, block by block, so writing the
/// document back keeps the exact bytes of every block left untouched.
#[derive(Default)]
struct Baseline {
    source: String,
    entries: Vec<BaselineEntry>,
    by_key: std::collections::HashMap<String, Vec<usize>>,
    trailing: std::ops::Range<usize>,
}

struct BaselineEntry {
    node: Option<Node>,
    range: std::ops::Range<usize>,
    gap: std::ops::Range<usize>,
}

impl Baseline {
    fn new(markdown: &MarkdownFormat, doc: &Node, spans: &[BlockSpan], source: String) -> Self {
        let mut entries = Vec::with_capacity(spans.len());
        let mut by_key: std::collections::HashMap<String, Vec<usize>> = Default::default();
        let mut index = 0;
        let mut prev_end = 0;
        for span in spans {
            let start = span.range.start.max(prev_end);
            let mut end = span.range.end.clamp(start, source.len());
            while end > start && source.as_bytes()[end - 1] == b'\n' {
                end -= 1;
            }
            let node =
                (span.nodes == 1 && index < doc.child_count()).then(|| doc.child(index).clone());
            if let Some(node) = &node {
                by_key
                    .entry(markdown.serialize_block(node, false))
                    .or_default()
                    .push(entries.len());
            }
            entries.push(BaselineEntry {
                node,
                range: start..end,
                gap: prev_end..start,
            });
            index += span.nodes;
            prev_end = end;
        }
        let trailing = prev_end.min(source.len())..source.len();
        Self {
            source,
            entries,
            by_key,
            trailing,
        }
    }

    fn find(&self, markdown: &MarkdownFormat, node: &Node, expected: usize) -> Option<usize> {
        for e in [expected, expected + 1] {
            if self.entries.get(e).and_then(|x| x.node.as_ref()) == Some(node) {
                return Some(e);
            }
        }
        let candidates = self.by_key.get(&markdown.serialize_block(node, false))?;
        candidates
            .iter()
            .copied()
            .find(|&e| e >= expected)
            .or_else(|| candidates.first().copied())
    }
}

fn is_spacing(gap: &str) -> bool {
    gap.chars().all(|c| c.is_whitespace() || c == '\u{feff}')
}

fn is_empty_paragraph(node: &Node) -> bool {
    node.ty().name() == "paragraph" && node.content().size() == 0
}

fn same_blocks(a: &Node, b: &Node) -> bool {
    let blocks = |doc: &Node| -> Vec<Node> {
        (0..doc.child_count())
            .map(|i| doc.child(i).clone())
            .filter(|n| !is_empty_paragraph(n))
            .collect()
    };
    blocks(a) == blocks(b)
}

fn normalize_line_endings(source: &str) -> (String, bool) {
    let crlf_count = source.matches("\r\n").count();
    if crlf_count == 0 {
        return (source.to_owned(), false);
    }
    let lf_count = source.matches('\n').count();
    (source.replace("\r\n", "\n"), crlf_count * 2 >= lf_count)
}

#[derive(Clone, Debug)]
pub struct Preedit {
    pub from: usize,
    pub to: usize,
    pub text: String,
}

struct PreeditSaved {
    anchor: usize,
    head: usize,
    is_all: bool,
    replaced: Option<Slice>,
    doc_before: Node,
}

impl ProseEngine {
    /// Build a new editor session initialized from GFM Markdown `source`.
    pub fn from_markdown(source: &str) -> Self {
        let extensions = vec![
            kit::core_keymap(),
            kit::starter_kit().configure(json!({ "typography": false })),
            kit::table_kit(),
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
            cached_markdown: None,
            preedit: None,
            preedit_saved: None,
            last_op_was_delete: false,
            baseline: Baseline::default(),
            crlf: false,
            load_error: None,
        };
        engine.load(source);
        engine.revision = 1;
        engine
    }

    fn load(&mut self, source: &str) {
        self.preedit = None;
        self.preedit_saved = None;
        let (normalized, crlf) = normalize_line_endings(source);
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
        self.baseline = Baseline::new(&self.markdown, self.state.doc(), &spans, normalized);
        self.crlf = crlf;
        self.load_error = load_error;
        self.revision += 1;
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

    pub fn selection(&self) -> &Selection {
        self.state.selection()
    }

    pub fn preedit(&self) -> Option<&Preedit> {
        self.preedit.as_ref()
    }

    pub fn to_markdown(&mut self) -> String {
        if let Some((rev, ref text)) = self.cached_markdown
            && rev == self.revision
        {
            return text.clone();
        }
        let text = self.write_markdown();
        self.cached_markdown = Some((self.revision, text.clone()));
        text
    }

    pub fn snapshot_markdown(&self) -> String {
        if let Some((rev, ref text)) = self.cached_markdown
            && rev == self.revision
        {
            return text.clone();
        }
        self.write_markdown()
    }

    fn write_markdown(&self) -> String {
        if self.load_error.is_some() {
            return self.with_line_endings(self.baseline.source.clone());
        }
        let doc = match &self.preedit_saved {
            Some(saved) => &saved.doc_before,
            None => self.state.doc(),
        };
        if Self::is_doc_empty(doc) {
            return String::new();
        }
        let schema = self.state.schema();
        let read = |text: &str| self.markdown.parse(schema, text).ok();
        let mut canonical: Option<(String, Option<Node>)> = None;
        for minimal in [true, false] {
            let candidate = self.splice(doc, minimal);
            let Some(back) = read(&candidate) else {
                continue;
            };
            if same_blocks(&back, doc) {
                return self.with_line_endings(candidate);
            }
            let (_, canonical_doc) = canonical.get_or_insert_with(|| {
                let text = self.markdown.serialize(doc).unwrap_or_default();
                let back = read(&text);
                (text, back)
            });
            if canonical_doc.as_ref() == Some(&back) {
                return self.with_line_endings(candidate);
            }
        }
        let text = canonical
            .map(|(text, _)| text)
            .unwrap_or_else(|| self.markdown.serialize(doc).unwrap_or_default());
        self.with_line_endings(text)
    }

    fn with_line_endings(&self, text: String) -> String {
        if self.crlf {
            text.replace('\n', "\r\n")
        } else {
            text
        }
    }

    fn splice(&self, doc: &Node, minimal: bool) -> String {
        let base = &self.baseline;
        let src = base.source.as_str();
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
                        out.push_str("\n\n");
                    }
                    out.push_str(&src[entry.range.clone()]);
                    prev = Some(e);
                    expected = e + 1;
                }
                None => {
                    if wrote {
                        out.push_str("\n\n");
                    }
                    out.push_str(&self.markdown.serialize_block(node, minimal));
                    prev = None;
                }
            }
            wrote = true;
        }
        if prev.is_some_and(|p| p + 1 == base.entries.len()) {
            out.push_str(&src[base.trailing.clone()]);
        } else if wrote {
            out.push('\n');
        }
        out
    }

    pub fn set_crlf(&mut self, crlf: bool) {
        if self.crlf != crlf {
            self.crlf = crlf;
            self.cached_markdown = None;
        }
    }

    pub fn set_markdown(&mut self, source: &str) {
        self.load(source);
    }

    pub fn replace_markdown(&mut self, source: &str) -> bool {
        self.cancel_preedit();
        let (normalized, crlf) = normalize_line_endings(source);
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
        let applied = self.apply(tr);
        if applied {
            self.close_history();
            self.baseline = Baseline::new(&self.markdown, self.state.doc(), &spans, normalized);
            self.crlf = crlf;
            self.load_error = None;
            self.cached_markdown = None;
        }
        applied
    }

    /// Apply a ProseMirror transaction through all active plugins (history, table fix, etc.).
    pub fn apply(&mut self, tr: Transaction) -> bool {
        let doc_changed = tr.doc_changed();
        match self.state.apply(tr) {
            Ok(next) => {
                self.state = next;
                if doc_changed {
                    self.revision += 1;
                    self.cached_markdown = None;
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

    /// Dispatch a ProseMirror key event (e.g. `KeyEvent::new("Enter")`, `Shift+Tab`, etc.).
    pub fn handle_key_event(&mut self, event: &KeyEvent) -> bool {
        self.cancel_preedit();
        for plugin in self.state.plugins() {
            let mut produced: Vec<Transaction> = Vec::new();
            let handled = plugin.handle_key_down(&self.state, event, &mut |tr| {
                produced.push(tr);
            });
            if !produced.is_empty() {
                for tr in produced {
                    self.apply(tr);
                }
                return true;
            }
            if handled {
                return true;
            }
        }
        false
    }

    /// Convenience key dispatcher parsing strings like `"Enter"`, `"Tab"`, `"Shift-Tab"`, `"Backspace"`.
    pub fn handle_key(&mut self, spec: &str) -> bool {
        let mut event = KeyEvent::default();
        let parts: Vec<&str> = spec.split('-').collect();
        for &part in &parts[..parts.len().saturating_sub(1)] {
            match part {
                "Shift" => event.shift = true,
                "Mod" => event.mod_key = true,
                "Ctrl" => event.ctrl = true,
                "Alt" => event.alt = true,
                "Meta" => event.meta = true,
                _ => {}
            }
        }
        event.key = parts.last().copied().unwrap_or(spec).to_owned();
        self.handle_key_event(&event)
    }

    /// Insert typed text, firing ProseMirror InputRules (`# `, `- `, `[ ] `, `**x**`, `` `x` ``, `---`, typography...)
    /// and smart selection auto-wrap (`*`, `` ` ``, `~`, `=`).
    pub fn insert_text(&mut self, text: &str) -> bool {
        if text.is_empty() {
            return false;
        }
        self.cancel_preedit();
        if self.last_op_was_delete {
            self.close_history();
            self.last_op_was_delete = false;
        }
        let sel = self.state.selection();
        let (from, to) = (sel.from(), sel.to());

        // Smart auto-wrap on non-empty text selection
        if from < to && !self.in_code_block() {
            match text {
                "*" => return self.run_command("toggleItalic", Value::Null),
                "`" => return self.run_command("toggleCode", Value::Null),
                "~" => return self.run_command("toggleStrike", Value::Null),
                "=" => return self.run_command("toggleHighlight", Value::Null),
                _ => {}
            }
        }

        // Let plugins' InputRules intercept first!
        for plugin in self.state.plugins() {
            let mut produced: Vec<Transaction> = Vec::new();
            let handled = plugin.handle_text_input(&self.state, from, to, text, &mut |tr| {
                produced.push(tr);
            });
            if !produced.is_empty() {
                for tr in produced {
                    self.apply(tr);
                }
                self.close_history();
                return true;
            }
            if handled {
                return true;
            }
        }

        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::Input);
        tr.insert_text(text, None, None);
        self.apply(tr)
    }

    /// Smart paste: URL over selection becomes a link; Markdown (from another tab or
    /// external `.md` file, including Windows `\r\n`) parses into full ProseMirror blocks/marks.
    pub fn paste_text(&mut self, text: &str) -> bool {
        if text.is_empty() {
            return false;
        }
        self.cancel_preedit();
        if self.last_op_was_delete {
            self.close_history();
            self.last_op_was_delete = false;
        }
        let normalized = if text.contains('\r') {
            text.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            text.to_owned()
        };
        let sel_empty = self.state.selection().empty();
        let sel_head = self.state.selection().head();
        let trimmed = normalized.trim();
        if !sel_empty
            && !self.in_code_block()
            && (trimmed.starts_with("https://") || trimmed.starts_with("http://"))
            && !trimmed.contains(char::is_whitespace)
        {
            return self.run_command("setLink", json!({ "href": trimmed }));
        }
        if self.in_code_block() {
            let mut tr = self.state.tr();
            tr.set_origin(TransactionOrigin::Paste);
            tr.insert_text(&normalized, None, None);
            return self.apply(tr);
        }

        let looks_html = looks_like_html_fragment(trimmed);
        let md_candidate = if !looks_html {
            normalize_latex_math_delimiters(&normalized)
        } else {
            normalized.clone()
        };
        let md_trimmed = md_candidate.trim();
        let tsv_table_md = if !looks_html {
            tsv_to_markdown_table(&normalized)
        } else {
            None
        };
        let looks_markdown = !looks_html
            && tsv_table_md.is_none()
            && (md_candidate.contains('\n')
                || md_candidate.contains("**")
                || md_candidate.contains("~~")
                || md_candidate.contains("==")
                || md_candidate.contains('`')
                || contains_math_delimiters(&md_candidate)
                || (md_candidate.contains('[') && md_candidate.contains("]("))
                || md_candidate.contains("<u>")
                || md_candidate.contains("<span ")
                || md_trimmed == "---"
                || md_trimmed == "***"
                || md_trimmed == "___"
                || md_trimmed.starts_with("# ")
                || md_trimmed.starts_with("## ")
                || md_trimmed.starts_with("### ")
                || md_trimmed.starts_with("> ")
                || md_trimmed.starts_with("- ")
                || md_trimmed.starts_with("+ ")
                || md_trimmed
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_digit)
                    && md_trimmed.contains(". "));

        let parsed_doc = if looks_html {
            let doc = DomParser::from_schema(self.state.schema())
                .parse(&normalized, &ParseOptions::default());
            (doc.child_count() > 0).then_some(doc)
        } else if let Some(ref table_md) = tsv_table_md {
            self.markdown
                .parse(self.state.schema(), table_md)
                .ok()
                .filter(|d| d.child_count() > 0)
        } else if looks_markdown {
            self.markdown
                .parse(self.state.schema(), &md_candidate)
                .ok()
                .filter(|d| d.child_count() > 0)
        } else {
            None
        };

        if let Some(parsed) = parsed_doc {
            let doc_size = self.state.doc().content().size();
            let all_selected =
                self.state.selection().from() == 0 && self.state.selection().to() >= doc_size;

            // Case 1: Empty document or full-document selection (Ctrl+A) — replace whole doc cleanly
            if self.is_empty() || all_selected {
                let mut tr = self.state.tr();
                tr.set_origin(TransactionOrigin::Paste);
                if tr
                    .replace_with(0, doc_size, parsed.content().clone())
                    .is_ok()
                {
                    let doc_end = tr.doc().content().size();
                    if let Ok(r) = tr
                        .doc()
                        .resolve(doc_end.saturating_sub(1).max(1).min(doc_end))
                    {
                        tr.set_selection(Selection::near(&r, -1));
                    }
                    if self.apply(tr) {
                        return true;
                    }
                }
            }

            // Case 1b: Single standalone image block — insert cleanly via `insert_image`
            if parsed.child_count() == 1 && Self::is_standalone_image_block(parsed.child(0)) {
                let img = if parsed.child(0).ty().name() == "image" {
                    parsed.child(0)
                } else {
                    parsed.child(0).child(0)
                };
                let src = img.attrs().get("src").and_then(Value::as_str).unwrap_or("");
                let alt = img.attrs().get("alt").and_then(Value::as_str).unwrap_or("");
                if !src.is_empty() && self.insert_image(src, alt) {
                    return true;
                }
            }

            // Case 2: Single paragraph with inline text/marks — merge inline into current block
            let is_single_para =
                parsed.child_count() == 1 && parsed.child(0).ty().name() == "paragraph";
            if is_single_para {
                let mut tr = self.state.tr();
                tr.set_origin(TransactionOrigin::Paste);
                let slice = Slice::new(parsed.content().clone(), 1, 1);
                tr.replace_selection(slice);
                if self.apply(tr) {
                    return true;
                }
            }

            // Case 3: Multi-block or non-paragraph block pasted into an empty paragraph
            if sel_empty
                && let Ok(rpos) = self.state.doc().resolve(sel_head)
                && rpos.depth >= 1
                && rpos.parent().ty().name() == "paragraph"
                && rpos.parent().content().size() == 0
            {
                let before = rpos.before(rpos.depth);
                let after = rpos.after(rpos.depth);
                let mut tr = self.state.tr();
                tr.set_origin(TransactionOrigin::Paste);
                if tr
                    .replace_with(before, after, parsed.content().clone())
                    .is_ok()
                {
                    let target = (before + parsed.content().size())
                        .saturating_sub(1)
                        .min(tr.doc().content().size());
                    if let Ok(r) = tr.doc().resolve(target) {
                        tr.set_selection(Selection::near(&r, -1));
                    }
                    if self.apply(tr) {
                        return true;
                    }
                }
            }

            // Case 4: General multi-block paste into non-empty selection or middle of block
            let mut tr = self.state.tr();
            tr.set_origin(TransactionOrigin::Paste);
            let slice = Slice::new(parsed.content().clone(), 0, 0);
            tr.replace_selection(slice);
            if self.apply(tr) {
                return true;
            }
        }

        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::Paste);
        tr.insert_text(&normalized, None, None);
        self.apply(tr)
    }

    /// Stage IME composition text without polluting undo history until committed.
    pub fn set_preedit(&mut self, text: &str) {
        if text.is_empty() {
            self.cancel_preedit();
            return;
        }
        if let Some(prev) = self.preedit.take() {
            let mut tr = self.state.tr();
            tr.set_add_to_history(false);
            let doc_size = tr.doc().content().size();
            let from = prev.from.min(doc_size);
            let to = prev.to.min(doc_size);
            tr.insert_text(text, Some(from), Some(to));
            let new_to = (from + utf16_len(text)).min(tr.doc().content().size());
            let sel = TextSelection::create(tr.doc(), new_to, Some(new_to));
            tr.set_selection(sel);
            if self.apply(tr) {
                self.preedit = Some(Preedit {
                    from,
                    to: new_to,
                    text: text.to_owned(),
                });
            } else {
                self.preedit = Some(prev);
            }
            return;
        }
        let doc_before = self.state.doc().clone();
        let sel = self.state.selection();
        let anchor = sel.anchor();
        let head = sel.head();
        let sel_from = sel.from();
        let sel_to = sel.to();
        let is_all = sel_from == 0 && sel_to == doc_before.content().size() && sel_to > 0;
        let replaced = if sel_from < sel_to {
            doc_before.slice(sel_from, sel_to, false).ok()
        } else {
            None
        };
        let mut tr = self.state.tr();
        tr.set_add_to_history(false);
        tr.insert_text(text, None, None);
        let new_to = tr.selection().to();
        let from = new_to.saturating_sub(utf16_len(text));
        if self.apply(tr) {
            self.preedit = Some(Preedit {
                from,
                to: new_to,
                text: text.to_owned(),
            });
            self.preedit_saved = Some(PreeditSaved {
                anchor,
                head,
                is_all,
                replaced,
                doc_before,
            });
        }
    }

    /// Commit IME composition text as a single undoable input transaction.
    pub fn commit_preedit(&mut self, text: &str) -> bool {
        if self.preedit.is_some() {
            self.cancel_preedit();
            self.close_history();
        }
        if text.is_empty() {
            return true;
        }
        self.insert_text(text)
    }

    pub fn cancel_preedit(&mut self) {
        let prev = self.preedit.take();
        let saved = self.preedit_saved.take();
        let Some(prev) = prev else {
            return;
        };
        let mut tr = self.state.tr();
        tr.set_add_to_history(false);
        let doc_size = tr.doc().content().size();
        let from = prev.from.min(doc_size);
        let to = prev.to.min(doc_size);
        if let Some(saved) = saved {
            if let Some(slice) = saved.replaced {
                let same_shape = !saved.is_all
                    && slice.open_start == 0
                    && slice.open_end == 0
                    && (0..slice.content.child_count()).all(|i| slice.content.child(i).is_inline())
                    && tr.doc().child_count() == saved.doc_before.child_count();
                if !same_shape || tr.replace(from, to, slice).is_err() {
                    let _ = tr.replace_with(0, doc_size, saved.doc_before.content().clone());
                }
            } else if from < to {
                let _ = tr.delete(from, to);
            }
            let max = tr.doc().content().size();
            let sel = if saved.is_all {
                AllSelection::new(tr.doc()).into()
            } else {
                TextSelection::create(tr.doc(), saved.anchor.min(max), Some(saved.head.min(max)))
            };
            tr.set_selection(sel);
        } else if from < to {
            let _ = tr.delete(from, to);
        }
        let _ = self.apply(tr);
    }

    /// Set a text selection between two ProseMirror document positions.
    pub fn set_text_selection(&mut self, anchor: usize, head: usize) -> bool {
        let max = self.state.doc().content().size();
        let a = anchor.min(max);
        let h = head.min(max);
        let sel = TextSelection::create(self.state.doc(), a, Some(h));
        let mut tr = self.state.tr();
        tr.set_selection(sel);
        self.apply(tr)
    }

    pub fn select_all(&mut self) -> bool {
        let mut tr = self.state.tr();
        tr.set_selection(AllSelection::new(self.state.doc()).into());
        self.apply(tr)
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

    /// Plain text inside the current selection (for link label / search).
    pub fn selected_text(&self) -> String {
        let sel = self.state.selection();
        if sel.empty() {
            return String::new();
        }
        self.state
            .doc()
            .text_between(sel.from(), sel.to(), Some("\n"), None)
    }

    /// Paste literal plain text without Markdown parsing (for Ctrl+Shift+V).
    pub fn paste_plain_text(&mut self, text: &str) -> bool {
        if text.is_empty() {
            return false;
        }
        self.cancel_preedit();
        if self.last_op_was_delete {
            self.close_history();
            self.last_op_was_delete = false;
        }
        let normalized = if text.contains('\r') {
            text.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            text.to_owned()
        };
        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::Paste);
        tr.insert_text(&normalized, None, None);
        self.apply(tr)
    }

    /// Rich GFM Markdown for the current selection (for Copy / Cut so headings,
    /// bold/italic/code/links, tables, lists and code blocks survive copy-paste!).
    pub fn selected_markdown(&self) -> String {
        let sel = self.state.selection();
        if sel.empty() {
            return String::new();
        }
        let doc = self.state.doc();
        let doc_size = doc.content().size();
        // Whole document selected (Ctrl+A or spanning entire doc) -> exact lossless Markdown.
        // Checked BEFORE `in_code_block` so a document ending in a code/math/mermaid block
        // still copies full Markdown on Ctrl+A -> Ctrl+C.
        if sel.from() <= 1 && sel.to() >= doc_size.saturating_sub(1) {
            return self.snapshot_markdown();
        }
        // Selection entirely inside a single `codeBlock` (code, math, mermaid, html, etc.).
        if let (Ok(from_r), Ok(to_r)) = (doc.resolve(sel.from()), doc.resolve(sel.to()))
            && from_r.parent().ty().name() == "codeBlock"
            && to_r.parent().ty().name() == "codeBlock"
            && from_r.depth > 0
            && to_r.depth > 0
            && from_r.before(from_r.depth) == to_r.before(to_r.depth)
        {
            let raw_kind = from_r.parent().attrs().get("raw").and_then(Value::as_str);
            let block_start = from_r.start(from_r.depth);
            let block_end = from_r.end(from_r.depth);
            let inner = self.selected_text();
            if raw_kind == Some("math") && sel.from() <= block_start && sel.to() >= block_end {
                let trimmed = inner.trim();
                if !trimmed.is_empty() && !trimmed.starts_with('$') {
                    return format!("$$\n{trimmed}\n$$");
                }
            }
            return inner;
        }
        let Ok(slice) = doc.slice(sel.from(), sel.to(), false) else {
            return self.selected_text();
        };
        if slice.content.child_count() == 0 {
            return self.selected_text();
        }
        // Plain unmarked inline text -> copy literally without backslash escapes.
        let all_plain_text = (0..slice.content.child_count()).all(|i| {
            let c = slice.content.child(i);
            c.is_text() && c.marks().is_empty()
        });
        if all_plain_text {
            return self.selected_text();
        }
        let schema = self.state.schema();
        // Wrap partial slices whose top children require a container node
        // (inline text -> paragraph, listItem -> bulletList/orderedList,
        // taskItem -> taskList, tableRow -> table) so Markdown serialization
        // never silently falls back to plain text.
        let first_child = slice.content.first_child();
        let first_is_inline = first_child.is_some_and(|c| c.is_inline());
        let first_name = first_child.map(|c| c.ty().name()).unwrap_or("");
        let fragment = if first_is_inline {
            let Some(para) = schema
                .node_type("paragraph")
                .and_then(|ty| ty.create_checked(None, slice.content.clone(), vec![]).ok())
            else {
                return self.selected_text();
            };
            Fragment::from(para)
        } else if first_name == "listItem" {
            let parent_list_type: &'static str = doc
                .resolve(sel.from())
                .ok()
                .and_then(|r| {
                    (1..=r.depth)
                        .rev()
                        .find_map(|d| match r.node(d).ty().name() {
                            "orderedList" => Some("orderedList"),
                            "bulletList" => Some("bulletList"),
                            _ => None,
                        })
                })
                .unwrap_or("bulletList");
            let Some(list_node) = schema
                .node_type(parent_list_type)
                .and_then(|ty| ty.create_checked(None, slice.content.clone(), vec![]).ok())
            else {
                return self.selected_text();
            };
            Fragment::from(list_node)
        } else if first_name == "taskItem" {
            let Some(list_node) = schema
                .node_type("taskList")
                .and_then(|ty| ty.create_checked(None, slice.content.clone(), vec![]).ok())
            else {
                return self.selected_text();
            };
            Fragment::from(list_node)
        } else if first_name == "tableRow" {
            let Some(table_node) = schema
                .node_type("table")
                .and_then(|ty| ty.create_checked(None, slice.content.clone(), vec![]).ok())
            else {
                return self.selected_text();
            };
            Fragment::from(table_node)
        } else {
            slice.content.clone()
        };
        let Ok(temp_doc) = schema
            .top_node_type()
            .create_checked(None, fragment, vec![])
        else {
            return self.selected_text();
        };
        let md = self.markdown.serialize(&temp_doc).unwrap_or_default();
        if first_is_inline {
            md.trim_end_matches('\n').to_owned()
        } else {
            md
        }
    }

    /// Clean semantic HTML for the current selection, or the full document when
    /// no selection is active (for "Copy as HTML").
    ///
    /// Raw HTML passthrough blocks (`raw == "html"`) are emitted directly as HTML
    /// rather than escaped `<pre><code class="language-html">` blocks, and YAML
    /// frontmatter / link definitions are omitted from HTML output.
    pub fn selected_html(&self) -> String {
        let sel = self.state.selection();
        let doc = self.state.doc();
        let doc_size = doc.content().size();
        let fragment = if sel.empty() || (sel.from() <= 1 && sel.to() >= doc_size.saturating_sub(1))
        {
            doc.content().clone()
        } else {
            match doc.slice(sel.from(), sel.to(), false) {
                Ok(slice) => slice.content,
                Err(_) => doc.content().clone(),
            }
        };
        if fragment.child_count() == 0 {
            return String::new();
        }
        let schema = self.state.schema();
        let mut out = String::new();
        let mut batch: Vec<Node> = Vec::new();
        let flush = |batch: &mut Vec<Node>, out: &mut String| {
            if !batch.is_empty() {
                let frag = Fragment::from(std::mem::take(batch));
                out.push_str(&fragment_to_html(&frag, schema));
            }
        };
        for i in 0..fragment.child_count() {
            let child = fragment.child(i);
            if child.ty().name() == "codeBlock"
                && let Some(raw_kind) = child.attrs().get("raw").and_then(Value::as_str)
            {
                flush(&mut batch, &mut out);
                match raw_kind {
                    "html" => {
                        if !out.is_empty() && !out.ends_with('\n') {
                            out.push('\n');
                        }
                        out.push_str(&child.text_content());
                        if !out.ends_with('\n') {
                            out.push('\n');
                        }
                    }
                    "frontmatter" | "definition" => {}
                    _ => batch.push(child.clone()),
                }
                continue;
            }
            batch.push(child.clone());
        }
        flush(&mut batch, &mut out);
        out
    }

    /// Delete the current selection (for cut).
    pub fn delete_selection(&mut self) -> bool {
        self.cancel_preedit();
        if self.state.selection().empty() {
            return false;
        }
        let mut tr = self.state.tr();
        tr.delete_selection();
        self.apply(tr)
    }

    /// Outdent the current line in a paragraph or code block by removing up to
    /// `max_spaces` leading spaces (or a single leading `\t`).
    pub fn outdent_line(&mut self, max_spaces: usize) -> bool {
        self.cancel_preedit();
        let sel = self.state.selection();
        if !sel.empty() {
            return false;
        }
        let head = sel.head();
        let Ok(rpos) = self.state.doc().resolve(head) else {
            return false;
        };
        if !rpos.parent().inline_content() {
            return false;
        }
        let parent = rpos.parent();
        let block_start = rpos.start(rpos.depth);
        let text = parent.text_content();
        let head_byte = pm_offset_to_text_byte(parent, rpos.parent_offset).min(text.len());
        let line_start_byte = text[..head_byte].rfind('\n').map_or(0, |i| i + 1);
        let line_rest = &text[line_start_byte..];
        let remove_chars = if line_rest.starts_with('\t') {
            1
        } else {
            line_rest
                .chars()
                .take(max_spaces)
                .take_while(|&c| c == ' ')
                .count()
        };
        if remove_chars == 0 {
            return false;
        }
        let from = block_start + text_byte_to_pm_offset(parent, line_start_byte);
        let to = block_start + text_byte_to_pm_offset(parent, line_start_byte + remove_chars);
        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::Input);
        if tr.delete(from, to).is_ok() {
            return self.apply(tr);
        }
        false
    }

    /// Backspace handler matching NSH's `RichEditor` controller:
    /// 1. Delete an immediately preceding standalone image block (or inline image atom)
    ///    so pressing Backspace on the line right below an image removes it cleanly instead
    ///    of skipping over it.
    /// 2. Run ProseMirror plugins & base keymap (selection delete, join_backward,
    ///    exit empty heading/list/blockquote/codeBlock, clear table cell selection).
    /// 3. If unhandled inside a textblock (`parent_offset > 0`), delete one full
    ///    Unicode grapheme cluster backward (ProseMirror leaves intra-textblock
    ///    character deletion to the host view).
    pub fn delete_backward(&mut self) -> bool {
        self.cancel_preedit();
        if !self.last_op_was_delete {
            self.close_history();
            self.last_op_was_delete = true;
        }
        // Guard block-start Backspace BEFORE image deletion and ProseMirror's `join_backward`:
        // 1. At the start of a heading, ALWAYS peel heading -> paragraph first instead of
        //    touching whatever block (image, codeBlock, etc.) sits above it.
        // 2. Never merge prose into a preceding codeBlock / raw HTML / YAML / Math block.
        if self.state.selection().empty() {
            let head = self.state.selection().head();
            if let Ok(rpos) = self.state.doc().resolve(head)
                && rpos.parent().inline_content()
                && head <= rpos.start(rpos.depth)
            {
                let parent_name = rpos.parent().ty().name();
                if parent_name == "heading" {
                    return self.run_command("setParagraph", Value::Null);
                }
                if rpos.depth == 1 && rpos.index(0) > 0 {
                    let prev_sibling = self.state.doc().child(rpos.index(0) - 1);
                    if prev_sibling.ty().name() == "codeBlock" {
                        if rpos.parent().content().size() == 0 {
                            let block_from = rpos.before(1);
                            let block_to = rpos.after(1);
                            let mut tr = self.state.tr();
                            tr.set_origin(TransactionOrigin::Input);
                            if tr.delete(block_from, block_to).is_ok() {
                                return self.apply(tr);
                            }
                        }
                        return false;
                    }
                }
            }
        }
        if self.state.selection().empty() && self.try_delete_adjacent_image(false) {
            return true;
        }
        if self.handle_key("Backspace") {
            return true;
        }
        let sel = self.state.selection();
        if !sel.empty() {
            return self.delete_selection();
        }
        let head = sel.head();
        let Ok(rpos) = self.state.doc().resolve(head) else {
            return false;
        };
        if !rpos.parent().inline_content() {
            return false;
        }
        let block_start = rpos.start(rpos.depth);
        if head <= block_start {
            // At start of a non-paragraph textblock (e.g. heading/codeBlock): convert to paragraph
            let name = rpos.parent().ty().name();
            if name == "heading" || name == "codeBlock" {
                return self.run_command("setParagraph", Value::Null);
            }
            return false;
        }
        let prev = self.prev_caret_pos(head).max(block_start);
        if prev >= head {
            return false;
        }
        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::Input);
        if tr.delete(prev, head).is_err() {
            return false;
        }
        self.apply(tr)
    }

    /// Forward Delete handler matching NSH's `RichEditor` controller:
    /// 1. Delete an immediately following standalone image block (or inline image atom).
    /// 2. Run ProseMirror plugins & base keymap (selection delete, join_forward, etc.).
    /// 3. If unhandled inside a textblock (`head < block_end`), delete one full
    ///    Unicode grapheme cluster forward.
    pub fn delete_forward(&mut self) -> bool {
        self.cancel_preedit();
        if !self.last_op_was_delete {
            self.close_history();
            self.last_op_was_delete = true;
        }
        if self.state.selection().empty() && self.try_delete_adjacent_image(true) {
            return true;
        }
        if self.handle_key("Delete") {
            return true;
        }
        let sel = self.state.selection();
        if !sel.empty() {
            return self.delete_selection();
        }
        let head = sel.head();
        let Ok(rpos) = self.state.doc().resolve(head) else {
            return false;
        };
        if !rpos.parent().inline_content() {
            return false;
        }
        let block_end = rpos.end(rpos.depth);
        if head >= block_end {
            return false;
        }
        let max = self.state.doc().content().size();
        let next = self.next_caret_pos(head, max).min(block_end);
        if next <= head {
            return false;
        }
        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::Input);
        if tr.delete(head, next).is_err() {
            return false;
        }
        self.apply(tr)
    }

    fn is_standalone_image_block(node: &Node) -> bool {
        node.ty().name() == "image"
            || (node.ty().name() == "paragraph"
                && node.child_count() == 1
                && node.child(0).ty().name() == "image")
    }

    /// If the collapsed caret sits directly after (`forward == false`) or directly before
    /// (`forward == true`) a standalone image block, return that block's position so the
    /// UI can select it on the first Backspace/Delete press before deleting on the second.
    pub fn adjacent_image_block(&self, forward: bool) -> Option<usize> {
        let sel = self.state.selection();
        if !sel.empty() {
            return None;
        }
        let head = sel.head();
        let rpos = self.state.doc().resolve(head).ok()?;

        // Inside a standalone image paragraph directly beside the image atom
        if rpos.depth >= 1 && Self::is_standalone_image_block(rpos.parent()) {
            let beside = if forward {
                rpos.node_after()
            } else {
                rpos.node_before()
            };
            if beside.is_some_and(|n| n.ty().name() == "image") {
                return Some(rpos.before(rpos.depth));
            }
        }

        if rpos.depth < 1 || !rpos.parent().inline_content() {
            return None;
        }
        let parent_depth = rpos.depth - 1;
        let container = rpos.node(parent_depth);
        let child_index = rpos.index(parent_depth);

        if !forward
            && head == rpos.start(rpos.depth)
            && child_index > 0
            && rpos.depth == 1
            && rpos.parent().ty().name() == "paragraph"
        {
            let prev = container.child(child_index - 1);
            if Self::is_standalone_image_block(prev) {
                return Some(rpos.before(rpos.depth).saturating_sub(prev.node_size()));
            }
        } else if forward
            && head == rpos.end(rpos.depth)
            && child_index + 1 < container.child_count()
        {
            let next = container.child(child_index + 1);
            if Self::is_standalone_image_block(next) {
                return Some(rpos.after(rpos.depth));
            }
        }
        None
    }

    /// Delete an adjacent inline image atom or standalone image block before (`forward == false`)
    /// or after (`forward == true`) the collapsed caret in one undoable transaction.
    fn try_delete_adjacent_image(&mut self, forward: bool) -> bool {
        let head = self.state.selection().head();
        let Ok(rpos) = self.state.doc().resolve(head) else {
            return false;
        };

        // Case 1: Inline image atom directly beside the caret inside the same textblock
        if forward {
            if let Some(after_node) = rpos.node_after()
                && after_node.ty().name() == "image"
            {
                if rpos.depth >= 1 && Self::is_standalone_image_block(rpos.parent()) {
                    return self.delete_block_at(rpos.before(rpos.depth));
                }
                let mut tr = self.state.tr();
                tr.set_origin(TransactionOrigin::Input);
                if tr.delete(head, head + after_node.node_size()).is_ok() {
                    return self.apply(tr);
                }
            }
        } else if let Some(before_node) = rpos.node_before()
            && before_node.ty().name() == "image"
        {
            if rpos.depth >= 1 && Self::is_standalone_image_block(rpos.parent()) {
                return self.delete_block_at(rpos.before(rpos.depth));
            }
            let mut tr = self.state.tr();
            tr.set_origin(TransactionOrigin::Input);
            if tr.delete(head - before_node.node_size(), head).is_ok() {
                return self.apply(tr);
            }
        }

        // Case 2: Caret at the very start/end of a textblock adjacent to a standalone image block
        if rpos.depth < 1 || !rpos.parent().inline_content() {
            return false;
        }
        let parent_depth = rpos.depth - 1;
        let container = rpos.node(parent_depth);
        let child_index = rpos.index(parent_depth);

        if !forward
            && head == rpos.start(rpos.depth)
            && child_index > 0
            && rpos.depth == 1
            && rpos.parent().ty().name() == "paragraph"
        {
            let prev = container.child(child_index - 1);
            if Self::is_standalone_image_block(prev) {
                let block_end = rpos.before(rpos.depth);
                let block_start = block_end.saturating_sub(prev.node_size());
                let mut tr = self.state.tr();
                tr.set_origin(TransactionOrigin::Input);
                if tr.delete(block_start, block_end).is_ok() {
                    let target = (block_start + 1).min(tr.doc().content().size());
                    if let Ok(r) = tr.doc().resolve(target) {
                        tr.set_selection(Selection::near(&r, 1));
                    }
                    return self.apply(tr);
                }
            }
        } else if forward
            && head == rpos.end(rpos.depth)
            && child_index + 1 < container.child_count()
        {
            let next = container.child(child_index + 1);
            if Self::is_standalone_image_block(next) {
                let block_start = rpos.after(rpos.depth);
                let block_end = block_start + next.node_size();
                let mut tr = self.state.tr();
                tr.set_origin(TransactionOrigin::Input);
                if tr.delete(block_start, block_end).is_ok() {
                    return self.apply(tr);
                }
            }
        }

        false
    }

    /// Serialize the standalone block at `node_pos` to Markdown (for copying a selected image block).
    pub fn block_markdown_at(&self, node_pos: usize) -> Option<String> {
        let node = self.state.doc().node_at(node_pos)?;
        let temp = self
            .state
            .schema()
            .top_node_type()
            .create_checked(None, Fragment::from(node), vec![])
            .ok()?;
        let md = self.markdown.serialize(&temp).ok()?;
        Some(md.trim().to_owned())
    }

    /// Leave an exitable inline mark (`code`, `bold`, `italic`, `strike`, `highlight`, `link`)
    /// when pressing Right at the end of a textblock (Tiptap/NSH `Mark.handleExit`).
    fn try_exit_mark(&mut self) -> bool {
        let sel = self.state.selection();
        if !sel.empty() {
            return false;
        }
        let head = sel.head();
        let Ok(rpos) = self.state.doc().resolve(head) else {
            return false;
        };
        if head != rpos.end(rpos.depth) || !rpos.parent().inline_content() {
            return false;
        }
        let active_marks = self
            .state
            .stored_marks()
            .map(<[_]>::to_vec)
            .unwrap_or_else(|| rpos.marks());
        if active_marks.is_empty() {
            return false;
        }
        let mut tr = self.state.tr();
        tr.set_stored_marks(Some(Vec::new()));
        self.apply(tr)
    }

    /// Move caret one Unicode grapheme left or right across textblocks.
    pub fn move_horizontal(&mut self, forward: bool, extend: bool) -> bool {
        self.cancel_preedit();
        if forward && !extend && self.try_exit_mark() {
            return true;
        }
        let doc = self.state.doc();
        let sel = self.state.selection();
        let max = doc.content().size();
        if !extend && !sel.empty() {
            let edge = if forward { sel.to() } else { sel.from() };
            return self.set_text_selection(edge, edge);
        }
        let head = sel.head();
        let anchor = sel.anchor();
        let next = if forward {
            self.next_caret_pos(head, max)
        } else {
            self.prev_caret_pos(head)
        };
        if extend {
            self.set_text_selection(anchor, next)
        } else {
            self.set_text_selection(next, next)
        }
    }

    fn next_caret_pos(&self, pos: usize, max: usize) -> usize {
        let doc = self.state.doc();
        if pos >= max {
            return max;
        }
        if let Ok(rpos) = doc.resolve(pos)
            && rpos.parent().is_textblock()
            && rpos.parent_offset < rpos.parent().content().size()
        {
            let parent = rpos.parent();
            let block_start = rpos.start(rpos.depth);
            let target_u16 = rpos.parent_offset;
            let mut pm_off = 0usize;
            for i in 0..parent.child_count() {
                let child = parent.child(i);
                let child_end = pm_off + child.node_size();
                if target_u16 < child_end {
                    if let Some(s) = child.text() {
                        let local_target = target_u16 - pm_off;
                        let mut u16_acc = 0usize;
                        for g in s.graphemes(true) {
                            let step = utf16_len(g);
                            if u16_acc + step > local_target {
                                return (block_start + pm_off + u16_acc + step).min(max);
                            }
                            u16_acc += step;
                        }
                    }
                    return (block_start + child_end).min(max);
                }
                pm_off = child_end;
            }
        }
        let mut probe = pos + 1;
        while probe <= max {
            if let Ok(rp) = doc.resolve(probe)
                && rp.parent().is_textblock()
            {
                return probe;
            }
            probe += 1;
        }
        pos
    }

    fn prev_caret_pos(&self, pos: usize) -> usize {
        if pos == 0 {
            return 0;
        }
        let doc = self.state.doc();
        if let Ok(rpos) = doc.resolve(pos)
            && rpos.parent().is_textblock()
            && rpos.parent_offset > 0
        {
            let parent = rpos.parent();
            let block_start = rpos.start(rpos.depth);
            let target_u16 = rpos.parent_offset;
            let mut pm_off = 0usize;
            for i in 0..parent.child_count() {
                let child = parent.child(i);
                let child_end = pm_off + child.node_size();
                if target_u16 <= child_end {
                    if let Some(s) = child.text() {
                        let local_target = target_u16 - pm_off;
                        let mut u16_acc = 0usize;
                        let mut prev_u16 = 0usize;
                        for g in s.graphemes(true) {
                            let step = utf16_len(g);
                            prev_u16 = u16_acc;
                            if u16_acc + step >= local_target {
                                break;
                            }
                            u16_acc += step;
                        }
                        return block_start + pm_off + prev_u16;
                    }
                    return block_start + pm_off;
                }
                pm_off = child_end;
            }
            return block_start + pm_off;
        }
        let mut probe = pos.saturating_sub(1);
        while probe > 0 {
            if let Ok(rp) = doc.resolve(probe)
                && rp.parent().is_textblock()
            {
                return probe;
            }
            probe = probe.saturating_sub(1);
        }
        pos
    }

    /// Move to start or end of current textblock (Home / End).
    pub fn move_line_edge(&mut self, end: bool, extend: bool) -> bool {
        self.cancel_preedit();
        let sel = self.state.selection();
        let Ok(rpos) = self.state.doc().resolve(sel.head()) else {
            return false;
        };
        let target = if end {
            rpos.end(rpos.depth)
        } else {
            rpos.start(rpos.depth)
        };
        if extend {
            self.set_text_selection(sel.anchor(), target)
        } else {
            self.set_text_selection(target, target)
        }
    }

    /// Toggle a `taskItem`'s checked attribute at ProseMirror node position `node_pos`.
    pub fn toggle_task_at(&mut self, node_pos: usize) -> bool {
        let Some(node) = self.state.doc().node_at(node_pos) else {
            return false;
        };
        if node.ty().name() != "taskItem" {
            return false;
        }
        let checked = node
            .attrs()
            .get("checked")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut tr = self.state.tr();
        let _ = tr.set_node_attribute(node_pos, "checked", Value::Bool(!checked));
        self.apply(tr)
    }

    /// Toggle the `taskItem` ancestor enclosing the current selection (for `Ctrl+Enter`).
    pub fn toggle_current_task(&mut self) -> bool {
        let head = self.state.selection().head();
        let Ok(rpos) = self.state.doc().resolve(head) else {
            return false;
        };
        for depth in (1..=rpos.depth).rev() {
            if rpos.node(depth).ty().name() == "taskItem" {
                return self.toggle_task_at(rpos.before(depth));
            }
        }
        false
    }

    /// True when typing `/` should open MarkVerse's slash block menu (empty ordinary paragraph).
    pub fn can_open_slash(&self) -> bool {
        let sel = self.state.selection();
        if !sel.empty() || self.preedit.is_some() {
            return false;
        }
        let Ok(rpos) = self.state.doc().resolve(sel.head()) else {
            return false;
        };
        rpos.depth == 1
            && rpos.parent().ty().name() == "paragraph"
            && rpos.parent().content().size() == 0
    }

    /// Extract active `/query` from the current paragraph up to the caret.
    pub fn current_slash_query(&self) -> Option<String> {
        let sel = self.state.selection();
        if !sel.empty() {
            return None;
        }
        let rpos = self.state.doc().resolve(sel.head()).ok()?;
        if rpos.parent().ty().name() != "paragraph" {
            return None;
        }
        let text = rpos.parent().text_content();
        let byte_head = pm_offset_to_text_byte(rpos.parent(), rpos.parent_offset);
        text[..byte_head]
            .strip_prefix('/')
            .filter(|q| q.len() < 48 && !q.contains(' '))
            .map(str::to_lowercase)
    }

    /// Delete the leading `/query` inside the current paragraph before applying a slash block command.
    pub fn delete_slash_prefix(&mut self) -> bool {
        let sel = self.state.selection();
        if !sel.empty() {
            return false;
        }
        let Ok(rpos) = self.state.doc().resolve(sel.head()) else {
            return false;
        };
        if rpos.parent().ty().name() != "paragraph" {
            return false;
        }
        let start = rpos.start(rpos.depth);
        let head = sel.head();
        if head <= start {
            return false;
        }
        let mut tr = self.state.tr();
        let _ = tr.delete(start, head);
        self.apply(tr)
    }

    /// Move caret by one word left or right inside the current textblock (or step across blocks).
    pub fn word_move(&mut self, forward: bool, extend: bool) -> bool {
        self.cancel_preedit();
        let sel = self.state.selection();
        let head = sel.head();
        let anchor = sel.anchor();
        let Ok(rpos) = self.state.doc().resolve(head) else {
            return false;
        };
        if !rpos.parent().is_textblock() {
            return self.move_horizontal(forward, extend);
        }
        let block_start = rpos.start(rpos.depth);
        let parent = rpos.parent();
        let text = parent.text_content();
        let byte_pos = pm_offset_to_text_byte(parent, rpos.parent_offset);
        let next_byte = if forward {
            if byte_pos >= text.len() {
                return self.move_horizontal(true, extend);
            }
            let mut cur = byte_pos;
            while cur < text.len() {
                let ch = text[cur..].chars().next().unwrap();
                if !ch.is_whitespace() {
                    break;
                }
                cur += ch.len_utf8();
            }
            if cur < text.len() {
                let cls = crate::editing::char_class(text[cur..].chars().next().unwrap());
                while cur < text.len() {
                    let ch = text[cur..].chars().next().unwrap();
                    if crate::editing::char_class(ch) != cls {
                        break;
                    }
                    cur += ch.len_utf8();
                }
            }
            cur
        } else {
            if byte_pos == 0 {
                return self.move_horizontal(false, extend);
            }
            let mut cur = byte_pos;
            while cur > 0 {
                let (prev, ch) = text[..cur].char_indices().next_back().unwrap();
                if !ch.is_whitespace() {
                    break;
                }
                cur = prev;
            }
            if cur > 0 {
                let (_, ch0) = text[..cur].char_indices().next_back().unwrap();
                let cls = crate::editing::char_class(ch0);
                while cur > 0 {
                    let (prev, ch) = text[..cur].char_indices().next_back().unwrap();
                    if crate::editing::char_class(ch) != cls {
                        break;
                    }
                    cur = prev;
                }
            }
            cur
        };
        let target = block_start + text_byte_to_pm_offset(parent, next_byte);
        if extend {
            self.set_text_selection(anchor, target)
        } else {
            self.set_text_selection(target, target)
        }
    }

    /// Delete one word backward or forward (for Ctrl+Backspace / Ctrl+Delete).
    pub fn delete_word(&mut self, forward: bool) -> bool {
        if !self.state.selection().empty() {
            return self.delete_selection();
        }
        let from = self.state.selection().head();
        self.word_move(forward, true);
        if self.state.selection().empty() || self.state.selection().head() == from {
            return self.handle_key(if forward { "Delete" } else { "Backspace" });
        }
        self.delete_selection()
    }

    /// Select the word surrounding `pos` (for double-click).
    pub fn select_word_at(&mut self, pos: usize) -> bool {
        let Ok(rpos) = self.state.doc().resolve(pos) else {
            return false;
        };
        if !rpos.parent().is_textblock() {
            return false;
        }
        let block_start = rpos.start(rpos.depth);
        let parent = rpos.parent();
        let text = parent.text_content();
        if text.is_empty() {
            return self.set_text_selection(block_start, block_start);
        }
        let byte_idx = pm_offset_to_text_byte(parent, rpos.parent_offset).min(text.len());
        let Some(range) = crate::editing::word_range_at(&text, byte_idx) else {
            return false;
        };
        self.set_text_selection(
            block_start + text_byte_to_pm_offset(parent, range.start),
            block_start + text_byte_to_pm_offset(parent, range.end),
        )
    }

    /// Select the entire textblock surrounding `pos` (for triple-click).
    pub fn select_block_at(&mut self, pos: usize) -> bool {
        let Ok(rpos) = self.state.doc().resolve(pos) else {
            return false;
        };
        if !rpos.parent().is_textblock() {
            return false;
        }
        self.set_text_selection(rpos.start(rpos.depth), rpos.end(rpos.depth))
    }

    /// Select the first occurrence of `needle` inside the document (used by search jump).
    pub fn select_text_match(&mut self, needle: &str, occurrence: usize) -> bool {
        if needle.is_empty() {
            return false;
        }
        let doc = self.state.doc().clone();
        let mut seen = 0usize;
        let mut found: Option<(usize, usize)> = None;
        fn scan(
            node: &Node,
            base: usize,
            needle: &str,
            occurrence: usize,
            seen: &mut usize,
            found: &mut Option<(usize, usize)>,
        ) {
            if found.is_some() {
                return;
            }
            if node.is_textblock() {
                let text = node.text_content();
                let mut offset = 0usize;
                while let Some(rel) = text[offset..].find(needle) {
                    let b_start = offset + rel;
                    let b_end = b_start + needle.len();
                    if *seen == occurrence {
                        *found = Some((
                            base + text_byte_to_pm_offset(node, b_start),
                            base + text_byte_to_pm_offset(node, b_end),
                        ));
                        return;
                    }
                    *seen += 1;
                    offset = b_start + needle.chars().next().map_or(1, char::len_utf8);
                }
                return;
            }
            let mut pos = base;
            for i in 0..node.child_count() {
                let child = node.child(i);
                scan(child, pos + 1, needle, occurrence, seen, found);
                if found.is_some() {
                    return;
                }
                pos += child.node_size();
            }
        }
        scan(&doc, 0, needle, occurrence, &mut seen, &mut found);
        if let Some((from, to)) = found {
            self.set_text_selection(from, to)
        } else {
            false
        }
    }

    /// Get the language attribute of the `codeBlock` node at `node_pos`.
    pub fn code_language_at(&self, node_pos: usize) -> Option<String> {
        let node = self.state.doc().node_at(node_pos)?;
        if node.ty().name() != "codeBlock" {
            return None;
        }
        Some(
            node.attrs()
                .get("language")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
        )
    }

    /// Return the current textblock's plain text and caret's UTF-16 offset within it (for IME).
    pub fn active_textblock_snapshot(&self) -> Option<(usize, usize, String)> {
        let sel = self.state.selection();
        let rpos = self.state.doc().resolve(sel.head()).ok()?;
        if !rpos.parent().is_textblock() {
            return None;
        }
        let start = rpos.start(rpos.depth);
        let end = rpos.end(rpos.depth);
        Some((start, end, rpos.parent().text_content()))
    }

    /// Update an `image` node's alignment (`None` / `"left"` | `"center"` | `"right"`) in one undo step.
    pub fn set_image_align(&mut self, img_pos: usize, align: Option<&str>) -> bool {
        let Some(node) = self.state.doc().node_at(img_pos) else {
            return false;
        };
        if node.ty().name() != "image" {
            return false;
        }
        let val = match align {
            Some("center") => Value::String("center".into()),
            Some("right") => Value::String("right".into()),
            _ => Value::Null,
        };
        self.close_history();
        let mut tr = self.state.tr();
        let _ = tr.set_node_attribute(img_pos, "align", val);
        self.apply(tr)
    }

    /// Update an `image` node's display width in DIP (`None` = natural/auto fit) in one undo step.
    pub fn set_image_width(&mut self, img_pos: usize, width: Option<u32>) -> bool {
        let Some(node) = self.state.doc().node_at(img_pos) else {
            return false;
        };
        if node.ty().name() != "image" {
            return false;
        }
        let val = width.map_or(Value::Null, |w| Value::from(u64::from(w.clamp(80, 1200))));
        self.close_history();
        let mut tr = self.state.tr();
        let _ = tr.set_node_attribute(img_pos, "width", val);
        self.apply(tr)
    }

    /// Update a `codeBlock`'s language attribute at ProseMirror node position `node_pos`.
    pub fn set_code_language(&mut self, node_pos: usize, language: &str) -> bool {
        let Some(node) = self.state.doc().node_at(node_pos) else {
            return false;
        };
        if node.ty().name() != "codeBlock" {
            return false;
        }
        let value = if language.trim().is_empty() {
            Value::Null
        } else {
            Value::String(language.trim().to_owned())
        };
        let mut tr = self.state.tr();
        let _ = tr.set_node_attribute(node_pos, "language", value);
        self.apply(tr)
    }

    /// Insert a fresh paragraph directly after the block at `node_pos` and focus it.
    /// Document position of the top-level block containing the current caret/selection.
    pub fn active_top_level_block_pos(&self) -> Option<usize> {
        let head = self.state.selection().head();
        let resolved = self.state.doc().resolve(head).ok()?;
        if resolved.depth >= 1 {
            Some(resolved.before(1))
        } else if self.state.doc().child_count() > 0 {
            Some(0)
        } else {
            None
        }
    }

    /// Insert an empty paragraph (or sibling list/task item when inside a list)
    /// directly above the current caret block in a single undoable transaction.
    pub fn insert_paragraph_before_active(&mut self) -> bool {
        let head = self.state.selection().head();
        let Ok(resolved) = self.state.doc().resolve(head) else {
            return false;
        };
        // Inside a list item / task item -> insert a sibling item right above it
        // instead of jumping to the very top of the whole list.
        for d in (1..=resolved.depth).rev() {
            let name = resolved.node(d).ty().name();
            if name == "listItem" || name == "taskItem" {
                let item_pos = resolved.before(d);
                let Some(new_item) = self
                    .state
                    .schema()
                    .node_type(name)
                    .and_then(|ty| ty.create_and_fill(None, Fragment::empty(), vec![]))
                else {
                    return false;
                };
                let mut tr = self.state.tr();
                let _ = tr.insert(item_pos, Fragment::from(new_item));
                if let Ok(r) = tr
                    .doc()
                    .resolve((item_pos + 2).min(tr.doc().content().size()))
                {
                    tr.set_selection(Selection::near(&r, 1));
                }
                return self.apply(tr);
            }
        }
        let Some(pos) = self.active_top_level_block_pos() else {
            return false;
        };
        self.insert_paragraph_before_block(pos)
    }

    /// Insert an empty paragraph (or sibling list/task item when inside a list)
    /// directly below the current caret block in a single undoable transaction.
    pub fn insert_paragraph_after_active(&mut self) -> bool {
        let head = self.state.selection().head();
        let Ok(resolved) = self.state.doc().resolve(head) else {
            return false;
        };
        for d in (1..=resolved.depth).rev() {
            let name = resolved.node(d).ty().name();
            if name == "listItem" || name == "taskItem" {
                let item_after = resolved.after(d);
                let Some(new_item) = self
                    .state
                    .schema()
                    .node_type(name)
                    .and_then(|ty| ty.create_and_fill(None, Fragment::empty(), vec![]))
                else {
                    return false;
                };
                let mut tr = self.state.tr();
                let _ = tr.insert(item_after, Fragment::from(new_item));
                if let Ok(r) = tr
                    .doc()
                    .resolve((item_after + 2).min(tr.doc().content().size()))
                {
                    tr.set_selection(Selection::near(&r, 1));
                }
                return self.apply(tr);
            }
        }
        let Some(pos) = self.active_top_level_block_pos() else {
            return false;
        };
        self.continue_after_block(pos)
    }

    /// Insert a fresh empty paragraph directly before the block at `node_pos`
    /// and move the caret into it in a single undoable transaction.
    pub fn insert_paragraph_before_block(&mut self, node_pos: usize) -> bool {
        if self.state.doc().node_at(node_pos).is_none() {
            return false;
        }
        let Some(para) = self
            .state
            .schema()
            .node_type("paragraph")
            .and_then(|ty| ty.create_and_fill(None, Fragment::empty(), vec![]))
        else {
            return false;
        };
        let mut tr = self.state.tr();
        let _ = tr.insert(node_pos, Fragment::from(para));
        if let Ok(r) = tr
            .doc()
            .resolve((node_pos + 1).min(tr.doc().content().size()))
        {
            tr.set_selection(Selection::near(&r, 1));
        }
        self.apply(tr)
    }

    pub fn continue_after_block(&mut self, node_pos: usize) -> bool {
        let Some(node) = self.state.doc().node_at(node_pos) else {
            return false;
        };
        let after = node_pos + node.node_size();
        let Some(para) = self
            .state
            .schema()
            .node_type("paragraph")
            .and_then(|ty| ty.create_and_fill(None, Fragment::empty(), vec![]))
        else {
            return false;
        };
        let mut tr = self.state.tr();
        let _ = tr.insert(after, Fragment::from(para));
        if let Ok(r) = tr.doc().resolve((after + 1).min(tr.doc().content().size())) {
            tr.set_selection(Selection::near(&r, 1));
        }
        self.apply(tr)
    }

    /// Place the caret inside the first textblock of the block starting at `node_pos`.
    pub fn focus_block(&mut self, node_pos: usize) -> bool {
        let doc = self.state.doc();
        let max = doc.content().size();
        let mut probe = (node_pos + 1).min(max);
        while probe <= max {
            if let Ok(rp) = doc.resolve(probe)
                && rp.parent().is_textblock()
            {
                return self.set_text_selection(probe, probe);
            }
            probe += 1;
        }
        false
    }

    /// Align the current table column(s) (`"left"`, `"center"`, `"right"`) in
    /// one undoable transaction by updating `textAlign` on each cell's paragraph.
    pub fn set_table_column_align(&mut self, align: &str) -> bool {
        if !matches!(align, "left" | "center" | "right") {
            return false;
        }
        let Some(rect) = selected_rect(&self.state) else {
            return false;
        };
        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::User);
        let mut seen_cells = std::collections::HashSet::new();
        let mut changed = false;
        for row in 0..rect.map.height {
            for col in rect.rect.left..rect.rect.right {
                let cell_offset = rect.map.map[row * rect.map.width + col];
                if !seen_cells.insert(cell_offset) {
                    continue;
                }
                let cell_pos = rect.table_start + cell_offset;
                let Some(cell) = self.state.doc().node_at(cell_pos) else {
                    continue;
                };
                let mut child_pos = cell_pos + 1;
                for i in 0..cell.child_count() {
                    let child = cell.child(i);
                    if child.ty().name() == "paragraph"
                        && child.attrs().get("textAlign").and_then(Value::as_str) != Some(align)
                    {
                        let mut attrs = child.attrs().clone();
                        attrs.insert("textAlign".into(), Value::from(align));
                        if tr
                            .set_node_markup(child_pos, None, Some(attrs), None)
                            .is_ok()
                        {
                            changed = true;
                        }
                    }
                    child_pos += child.node_size();
                }
            }
        }
        if changed { self.apply(tr) } else { false }
    }

    /// Delete the top-level block at `node_pos`.
    pub fn delete_block_at(&mut self, node_pos: usize) -> bool {
        let Some(node) = self.state.doc().node_at(node_pos) else {
            return false;
        };
        self.close_history();
        let end = node_pos + node.node_size();
        let mut tr = self.state.tr();
        let _ = tr.delete(node_pos, end);
        if tr.doc().child_count() == 0
            && let Some(para) = self
                .state
                .schema()
                .node_type("paragraph")
                .and_then(|ty| ty.create_and_fill(None, Fragment::empty(), vec![]))
        {
            let _ = tr.insert(0, Fragment::from(para));
        }
        let target = node_pos.min(tr.doc().content().size());
        if let Ok(r) = tr.doc().resolve(target) {
            tr.set_selection(Selection::near(&r, 1));
        }
        self.apply(tr)
    }

    /// Duplicate the top-level block at `node_pos` right below it.
    pub fn duplicate_block_at(&mut self, node_pos: usize) -> bool {
        let Some(node) = self.state.doc().node_at(node_pos) else {
            return false;
        };
        let after = node_pos + node.node_size();
        let mut tr = self.state.tr();
        let _ = tr.insert(after, Fragment::from(node));
        if let Ok(r) = tr.doc().resolve((after + 1).min(tr.doc().content().size())) {
            tr.set_selection(Selection::near(&r, 1));
        }
        self.apply(tr)
    }

    /// Move top-level child `child_index` up or down by one slot.
    pub fn move_top_block(&mut self, child_index: usize, up: bool) -> bool {
        let doc = self.state.doc();
        let count = doc.child_count();
        if count < 2 || child_index >= count {
            return false;
        }
        let target_index = if up {
            if child_index == 0 {
                return false;
            }
            child_index - 1
        } else {
            if child_index + 1 >= count {
                return false;
            }
            child_index + 1
        };
        let mut children: Vec<Node> = (0..count).map(|i| doc.child(i).clone()).collect();
        children.swap(child_index, target_index);
        let mut new_pos = 0usize;
        for node in children.iter().take(target_index) {
            new_pos += node.node_size();
        }
        let mut tr = self.state.tr();
        let _ = tr.replace_with(0, doc.content().size(), Fragment::from(children));
        if let Ok(r) = tr
            .doc()
            .resolve((new_pos + 1).min(tr.doc().content().size()))
        {
            tr.set_selection(Selection::near(&r, 1));
        }
        self.apply(tr)
    }

    /// Move top-level block `from_index` to land right before slot `drop_before` (`0..=count`).
    /// Used by left-margin `⋮⋮` drag-and-drop block reordering.
    pub fn move_top_block_to(&mut self, from_index: usize, drop_before: usize) -> bool {
        let doc = self.state.doc();
        let count = doc.child_count();
        if count < 2 || from_index >= count || drop_before > count {
            return false;
        }
        // Dropping directly before itself or right after itself is a no-op
        if drop_before == from_index || drop_before == from_index + 1 {
            return false;
        }
        let mut children: Vec<Node> = (0..count).map(|i| doc.child(i).clone()).collect();
        let moved = children.remove(from_index);
        let insert_at = if drop_before > from_index {
            drop_before - 1
        } else {
            drop_before
        };
        children.insert(insert_at, moved);
        let mut new_pos = 0usize;
        for node in children.iter().take(insert_at) {
            new_pos += node.node_size();
        }
        let mut tr = self.state.tr();
        let _ = tr.replace_with(0, doc.content().size(), Fragment::from(children));
        if let Ok(r) = tr
            .doc()
            .resolve((new_pos + 1).min(tr.doc().content().size()))
        {
            tr.set_selection(Selection::near(&r, 1));
        }
        self.apply(tr)
    }

    /// Insert a new sibling unit directly after the draggable unit at `unit_pos`:
    /// - After a `listItem`: inserts an empty `listItem` in the same list.
    /// - After a `taskItem`: inserts an unchecked empty `taskItem` in the same task list.
    /// - After any other top-level block: inserts an empty `paragraph` directly below it.
    pub fn insert_after_unit(&mut self, unit_pos: usize) -> bool {
        let Some(node) = self.state.doc().node_at(unit_pos) else {
            return false;
        };
        let name = node.ty().name();
        if name == "listItem" || name == "taskItem" {
            let after = unit_pos + node.node_size();
            let schema = self.state.schema();
            let Some(para) = schema
                .node_type("paragraph")
                .and_then(|ty| ty.create_and_fill(None, Fragment::empty(), vec![]))
            else {
                return false;
            };
            let attrs = if name == "taskItem" {
                let mut a = Attrs::new();
                a.insert("checked".into(), Value::Bool(false));
                Some(a)
            } else {
                None
            };
            let Some(item) = schema
                .node_type(name)
                .and_then(|ty| ty.create(attrs, Fragment::from(para), vec![]).ok())
            else {
                return false;
            };
            let mut tr = self.state.tr();
            let _ = tr.insert(after, Fragment::from(item));
            // `after + 2` lands inside the new item's opening paragraph.
            let caret = (after + 2).min(tr.doc().content().size());
            if let Ok(r) = tr.doc().resolve(caret) {
                tr.set_selection(Selection::near(&r, 1));
            }
            return self.apply(tr);
        }
        self.continue_after_block(unit_pos)
    }

    /// Lift the current selection out of any enclosing list (`listItem` / `taskItem`),
    /// used before converting a slash-inserted line into a heading, quote, code block, or table.
    pub fn lift_out_of_list(&mut self) {
        for _ in 0..4 {
            let head = self.state.selection().head();
            let Ok(rpos) = self.state.doc().resolve(head) else {
                break;
            };
            let mut item_name: Option<&str> = None;
            for depth in (1..=rpos.depth).rev() {
                let n = rpos.node(depth).ty().name();
                if n == "taskItem" || n == "listItem" {
                    item_name = Some(n);
                    break;
                }
            }
            let Some(name) = item_name else {
                break;
            };
            if !self.run_command("liftListItem", json!(name)) {
                break;
            }
        }
    }

    /// Number of draggable visual units in the document (top-level non-list blocks +
    /// each direct item of every top-level `bulletList`, `orderedList`, and `taskList`).
    pub fn drag_unit_count(&self) -> usize {
        let doc = self.state.doc();
        let mut count = 0usize;
        for i in 0..doc.child_count() {
            let child = doc.child(i);
            if matches!(child.ty().name(), "bulletList" | "orderedList" | "taskList") {
                count += child.child_count();
            } else {
                count += 1;
            }
        }
        count
    }

    /// Move draggable unit `from_unit` to land right before slot `drop_before` (`0..=drag_unit_count()`).
    ///
    /// Supports all multi-scenario Notion/NSH drag operations in one undoable transaction:
    /// 1. Reorder top-level blocks (merging newly adjacent lists of the same kind).
    /// 2. Reorder individual `listItem` / `taskItem` rows inside a list (carrying nested sub-lists).
    /// 3. Move a list item into another list (auto-adapting `listItem` <-> `taskItem`).
    /// 4. Drag a list item out into the document (preserving its list kind in a standalone list).
    /// 5. Drop a top-level block between two items of a list (splitting the list cleanly at the drop line).
    pub fn move_drag_unit_to(&mut self, from_unit: usize, drop_before: usize) -> bool {
        let doc = self.state.doc();
        let schema = self.state.schema().clone();
        let mut units = flatten_drag_units(doc);
        let total = units.len();
        if total < 2 || from_unit >= total || drop_before > total {
            return false;
        }
        if drop_before == from_unit || drop_before == from_unit + 1 {
            return false;
        }

        let mut moved = units.remove(from_unit);
        let insert_at = if drop_before > from_unit {
            drop_before - 1
        } else {
            drop_before
        };

        // Scenario 3: If dragging a list item directly BETWEEN two items of a different list kind,
        // seamlessly adapt `listItem` <-> `taskItem` so it joins that list instead of fragmenting it.
        if let FlatUnit::ListItem {
            list_type,
            list_attrs,
            item,
        } = &mut moved
            && insert_at > 0
            && insert_at < units.len()
            && let (
                FlatUnit::ListItem {
                    list_type: prev_lt,
                    list_attrs: prev_attrs,
                    ..
                },
                FlatUnit::ListItem {
                    list_type: next_lt, ..
                },
            ) = (&units[insert_at - 1], &units[insert_at])
            && prev_lt == next_lt
            && prev_lt != list_type
            && let Some(converted) = adapt_list_item(&schema, item, prev_lt)
        {
            *list_type = *prev_lt;
            *list_attrs = prev_attrs.clone();
            *item = converted;
        }

        units.insert(insert_at, moved);
        let Some((repacked, moved_caret_pos)) = repack_drag_units(&schema, &units, insert_at)
        else {
            return false;
        };

        let mut tr = self.state.tr();
        if tr
            .replace_with(0, doc.content().size(), Fragment::from(repacked))
            .is_err()
        {
            return false;
        }
        let target = moved_caret_pos.min(tr.doc().content().size());
        if let Ok(r) = tr.doc().resolve(target) {
            tr.set_selection(Selection::near(&r, -1));
        }
        self.apply(tr)
    }

    /// Concise single-line label for draggable unit `unit_index` (shown in the drag ghost pill).
    pub fn drag_unit_preview(&self, unit_index: usize) -> String {
        let doc = self.state.doc();
        let mut cursor = 0usize;
        for i in 0..doc.child_count() {
            let child = doc.child(i);
            let name = child.ty().name();
            if matches!(name, "bulletList" | "orderedList" | "taskList") {
                for j in 0..child.child_count() {
                    if cursor == unit_index {
                        return preview_label_for_node(child.child(j), Some(name));
                    }
                    cursor += 1;
                }
            } else {
                if cursor == unit_index {
                    return preview_label_for_node(child, None);
                }
                cursor += 1;
            }
        }
        "内容块".into()
    }

    /// Concise single-line label for a top-level block (shown in the drag ghost pill).
    pub fn top_block_preview(&self, child_index: usize) -> String {
        let doc = self.state.doc();
        if child_index >= doc.child_count() {
            return "内容块".into();
        }
        preview_label_for_node(doc.child(child_index), None)
    }

    /// Top-level child index (`0..doc.child_count()`) enclosing document position `pos`.
    pub fn top_block_index_at(&self, pos: usize) -> Option<usize> {
        let doc = self.state.doc();
        let clamped = pos.min(doc.content().size());
        let mut cursor = 0usize;
        for idx in 0..doc.child_count() {
            let size = doc.child(idx).node_size();
            if clamped <= cursor + size {
                return Some(idx);
            }
            cursor += size;
        }
        doc.child_count().checked_sub(1)
    }

    /// Start/end document positions of top-level block `block_index`.
    pub fn top_block_bounds(&self, block_index: usize) -> Option<(usize, usize)> {
        let doc = self.state.doc();
        if block_index >= doc.child_count() {
            return None;
        }
        let mut pos = 0usize;
        for i in 0..block_index {
            pos += doc.child(i).node_size();
        }
        let size = doc.child(block_index).node_size();
        Some((pos, pos + size))
    }

    /// Serialize a single top-level block cleanly to Markdown (for AI context/rewriting).
    pub fn top_block_markdown(&self, block_index: usize) -> Option<String> {
        let doc = self.state.doc();
        if block_index >= doc.child_count() {
            return None;
        }
        let schema = self.state.schema();
        let wrapper = schema
            .top_node_type()
            .create(None, Fragment::from(doc.child(block_index).clone()), vec![])
            .ok()?;
        let serialized = self.markdown.serialize(&wrapper).ok()?;
        Some(serialized.trim().to_owned())
    }

    /// Gather up to 2 neighbor blocks before and after `block_index` as local AI context.
    pub fn surrounding_context(&self, block_index: usize) -> (String, String) {
        self.surrounding_context_range(block_index, block_index)
    }

    /// Return the first top-level H1 heading text, if any, as the document title.
    pub fn document_title(&self) -> Option<String> {
        let doc = self.state.doc();
        for i in 0..doc.child_count() {
            let child = doc.child(i);
            if child.ty().name() == "heading"
                && child.attrs().get("level").and_then(Value::as_u64) == Some(1)
            {
                let text = child.text_content().trim().to_owned();
                if !text.is_empty() {
                    return Some(text);
                }
            }
        }
        None
    }

    /// Build the active heading breadcrumb (`H1 > H2 > H3`) leading up to `block_index`.
    pub fn heading_breadcrumb(&self, block_index: usize) -> Vec<String> {
        let doc = self.state.doc();
        let limit = block_index.min(doc.child_count().saturating_sub(1));
        let mut stack: Vec<(u64, String)> = Vec::new();
        for i in 0..=limit {
            let child = doc.child(i);
            if child.ty().name() == "heading" {
                let level = child
                    .attrs()
                    .get("level")
                    .and_then(Value::as_u64)
                    .unwrap_or(1);
                let title = child.text_content().trim().to_owned();
                if !title.is_empty() {
                    while stack.last().is_some_and(|(lvl, _)| *lvl >= level) {
                        stack.pop();
                    }
                    stack.push((level, title));
                }
            }
        }
        stack.into_iter().map(|(_, t)| t).collect()
    }

    /// Classify the structural [`crate::ai::TargetKind`] for an Inline AI session.
    pub fn target_kind_for(
        &self,
        start_block: usize,
        end_block: usize,
        selection_range: Option<(usize, usize)>,
        original_text: &str,
    ) -> crate::ai::TargetKind {
        use crate::ai::TargetKind;
        if original_text.trim().is_empty() {
            return TargetKind::EmptyDraft;
        }
        let doc = self.state.doc();
        let lo = start_block.min(end_block);
        let hi = start_block.max(end_block);
        if hi > lo {
            return TargetKind::MultiBlock;
        }
        if let Some((from, to)) = selection_range
            && let Ok(r_from) = doc.resolve(from)
            && let Ok(r_to) = doc.resolve(to)
            && r_from.parent().is_textblock()
            && r_from.same_parent(&r_to)
            && self.selection_prefix_suffix(from, to).is_some()
        {
            return TargetKind::InlineSelection;
        }
        if lo >= doc.child_count() {
            return TargetKind::Paragraph;
        }
        let node = doc.child(lo);
        match node.ty().name() {
            "heading" => TargetKind::Heading,
            "bulletList" | "orderedList" | "taskList" => TargetKind::List,
            "table" => TargetKind::Table,
            "codeBlock" => TargetKind::CodeBlock,
            "blockquote" => {
                let first = node.text_content();
                let trimmed = first.trim_start();
                if trimmed.starts_with("[!NOTE]")
                    || trimmed.starts_with("[!TIP]")
                    || trimmed.starts_with("[!IMPORTANT]")
                    || trimmed.starts_with("[!WARNING]")
                    || trimmed.starts_with("[!CAUTION]")
                {
                    TargetKind::Callout
                } else {
                    TargetKind::Blockquote
                }
            }
            _ => TargetKind::Paragraph,
        }
    }

    /// Split the textblock containing `caret_pos` into `(before_caret, after_caret)`
    /// for accurate Fill-In-The-Middle Ghost Ink continuation.
    pub fn cursor_split_in_block(&self, caret_pos: usize) -> (String, String) {
        let Ok(rpos) = self.state.doc().resolve(caret_pos) else {
            return (String::new(), String::new());
        };
        if !rpos.parent().is_textblock() {
            return (String::new(), String::new());
        }
        let text = rpos.parent().text_content();
        let split = pm_offset_to_text_byte(rpos.parent(), rpos.parent_offset).min(text.len());
        (text[..split].to_owned(), text[split..].to_owned())
    }

    /// Return the unchanged `(prefix, suffix)` surrounding an inline selection
    /// inside a single textblock so in-place AI preview can transform only the
    /// selected span while keeping the rest of the sentence intact on paper.
    ///
    /// Returns `None` when the selection covers the entire meaningful content of
    /// the block (only whitespace / full-width indent spaces outside the selection),
    /// so AI rewrites the whole clean block and strips dirty leading indentation.
    pub fn selection_prefix_suffix(&self, from: usize, to: usize) -> Option<(String, String)> {
        let doc = self.state.doc();
        let r_from = doc.resolve(from).ok()?;
        let r_to = doc.resolve(to).ok()?;
        if !r_from.parent().is_textblock() || !r_from.same_parent(&r_to) {
            return None;
        }
        let text = r_from.parent().text_content();
        let b0 = pm_offset_to_text_byte(r_from.parent(), r_from.parent_offset).min(text.len());
        let b1 = pm_offset_to_text_byte(r_to.parent(), r_to.parent_offset)
            .min(text.len())
            .max(b0);
        let prefix = &text[..b0];
        let suffix = &text[b1..];
        if prefix.trim().is_empty() && suffix.trim().is_empty() {
            return None;
        }
        Some((prefix.to_owned(), suffix.to_owned()))
    }

    /// Gather up to 2 neighbor blocks before `start_block` and after `end_block` as local AI context.
    pub fn surrounding_context_range(
        &self,
        start_block: usize,
        end_block: usize,
    ) -> (String, String) {
        let count = self.state.doc().child_count();
        let lo = start_block.min(end_block);
        let hi = start_block.max(end_block);
        let before_start = lo.saturating_sub(2);
        let mut before = Vec::new();
        for i in before_start..lo {
            if let Some(md) = self.top_block_markdown(i)
                && !md.is_empty()
            {
                before.push(md);
            }
        }
        let after_end = (hi + 3).min(count);
        let mut after = Vec::new();
        for i in (hi + 1)..after_end {
            if let Some(md) = self.top_block_markdown(i)
                && !md.is_empty()
            {
                after.push(md);
            }
        }
        (before.join("\n\n"), after.join("\n\n"))
    }

    /// Parse streaming AI Markdown into a detached AST `Node` for live rich-block preview
    /// without ever touching `self.state.doc()`.
    pub fn parse_markdown_preview(&self, md: &str) -> Option<Node> {
        let normalized = if md.contains('\r') {
            md.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            md.to_owned()
        };
        let parsed = self.markdown.parse(self.state.schema(), &normalized).ok()?;
        (parsed.child_count() > 0).then_some(parsed)
    }

    /// Atomically replace top-level block `block_index` with parsed Markdown in ONE
    /// isolated undoable transaction (`Ctrl+Z` restores the exact original block).
    pub fn replace_top_block_with_markdown(
        &mut self,
        block_index: usize,
        md: &str,
    ) -> Option<usize> {
        self.replace_top_block_range_with_markdown(block_index, block_index, md)
    }

    /// Atomically replace the inclusive top-level block range `start_block..=end_block`
    /// with parsed Markdown in ONE undoable transaction, leaving zero empty ghost shells.
    pub fn replace_top_block_range_with_markdown(
        &mut self,
        start_block: usize,
        end_block: usize,
        md: &str,
    ) -> Option<usize> {
        self.cancel_preedit();
        let lo_b = start_block.min(end_block);
        let hi_b = start_block.max(end_block);
        let (from, _) = self.top_block_bounds(lo_b)?;
        let (_, to) = self.top_block_bounds(hi_b)?;
        let parsed = self.parse_markdown_preview(md)?;
        self.close_history();
        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::Paste);
        tr.replace_with(from, to, parsed.content().clone()).ok()?;
        let target = (from + parsed.content().size())
            .saturating_sub(1)
            .min(tr.doc().content().size());
        if let Ok(r) = tr.doc().resolve(target) {
            tr.set_selection(Selection::near(&r, -1));
        }
        if !self.apply(tr) {
            return None;
        }
        self.close_history();
        Some(lo_b)
    }

    /// Atomically insert parsed Markdown immediately after top-level block `block_index`
    /// in ONE isolated undoable transaction.
    pub fn insert_markdown_after_block(&mut self, block_index: usize, md: &str) -> Option<usize> {
        self.cancel_preedit();
        let (_, after) = self.top_block_bounds(block_index)?;
        let parsed = self.parse_markdown_preview(md)?;
        self.close_history();
        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::Paste);
        tr.insert(after, parsed.content().clone()).ok()?;
        let target = (after + parsed.content().size())
            .saturating_sub(1)
            .min(tr.doc().content().size());
        if let Ok(r) = tr.doc().resolve(target) {
            tr.set_selection(Selection::near(&r, -1));
        }
        if !self.apply(tr) {
            return None;
        }
        self.close_history();
        Some(block_index + 1)
    }

    /// Return the `(from, to)` ProseMirror positions of direct item `item_index`
    /// inside a top-level list block (`bulletList` / `orderedList` / `taskList`).
    pub fn list_item_bounds(
        &self,
        block_index: usize,
        item_index: usize,
    ) -> Option<(usize, usize)> {
        let doc = self.state.doc();
        if block_index >= doc.child_count() {
            return None;
        }
        let list = doc.child(block_index);
        if !matches!(list.ty().name(), "bulletList" | "orderedList" | "taskList")
            || item_index >= list.child_count()
        {
            return None;
        }
        let (list_from, _) = self.top_block_bounds(block_index)?;
        let mut pos = list_from + 1;
        for i in 0..item_index {
            pos += list.child(i).node_size();
        }
        let sz = list.child(item_index).node_size();
        Some((pos, pos + sz))
    }

    /// Serialize ONLY the inner blocks of a single direct list item (`block_index`, `item_index`).
    pub fn list_item_markdown(&self, block_index: usize, item_index: usize) -> Option<String> {
        let doc = self.state.doc();
        if block_index >= doc.child_count() {
            return None;
        }
        let list = doc.child(block_index);
        if !matches!(list.ty().name(), "bulletList" | "orderedList" | "taskList")
            || item_index >= list.child_count()
        {
            return None;
        }
        let item = list.child(item_index);
        let temp_doc = self
            .state
            .schema()
            .node("doc", None, item.content().clone(), Vec::new())
            .ok()?;
        let md = self.markdown.serialize(&temp_doc).ok()?;
        Some(md.trim_end().to_owned())
    }

    /// Atomically replace the inner content of a single direct list item (`block_index`, `item_index`)
    /// in ONE undoable transaction, preserving the list structure and all sibling items.
    pub fn replace_list_item_with_markdown(
        &mut self,
        block_index: usize,
        item_index: usize,
        md: &str,
    ) -> Option<usize> {
        self.cancel_preedit();
        let (item_from, item_to) = self.list_item_bounds(block_index, item_index)?;
        let parsed = self.parse_markdown_preview(md)?;
        // If the AI wrapped its response in a single-item list (e.g. `- ...`), unwrap the
        // inner blocks so we don't nest an extra list inside this list item.
        let replacement = if parsed.child_count() == 1
            && matches!(
                parsed.child(0).ty().name(),
                "bulletList" | "orderedList" | "taskList"
            )
            && parsed.child(0).child_count() == 1
        {
            parsed.child(0).child(0).content().clone()
        } else {
            parsed.content().clone()
        };
        let inner_from = item_from + 1;
        let inner_to = item_to.saturating_sub(1).max(inner_from);
        self.close_history();
        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::Paste);
        tr.replace_with(inner_from, inner_to, replacement).ok()?;
        let target = (inner_from + 1).min(tr.doc().content().size());
        if let Ok(r) = tr.doc().resolve(target) {
            tr.set_selection(Selection::near(&r, 1));
        }
        if !self.apply(tr) {
            return None;
        }
        self.close_history();
        Some(block_index)
    }

    /// Atomically replace an inline UTF-16 range `[from..to]` with parsed Markdown
    /// in ONE isolated undoable transaction. When `[from..to]` covers full top-level
    /// block boundaries (ignoring outer whitespace), upgrades to
    /// [`Self::replace_top_block_range_with_markdown`] so replacing a heading +
    /// paragraphs never leaves an empty ghost heading behind.
    pub fn replace_range_with_markdown(&mut self, from: usize, to: usize, md: &str) -> bool {
        self.cancel_preedit();
        let doc_size = self.state.doc().content().size();
        let (lo, hi) = (from.min(to).min(doc_size), from.max(to).min(doc_size));
        if let (Some(lo_b), Some(hi_b)) = (self.top_block_index_at(lo), self.top_block_index_at(hi))
        {
            let doc = self.state.doc();
            let starts_clean = doc.resolve(lo).ok().is_some_and(|r| {
                r.parent().is_textblock() && {
                    let t = r.parent().text_content();
                    let b = pm_offset_to_text_byte(r.parent(), r.parent_offset).min(t.len());
                    t[..b].trim().is_empty()
                }
            });
            let ends_clean = doc.resolve(hi).ok().is_some_and(|r| {
                r.parent().is_textblock() && {
                    let t = r.parent().text_content();
                    let b = pm_offset_to_text_byte(r.parent(), r.parent_offset).min(t.len());
                    t[b..].trim().is_empty()
                }
            });
            if starts_clean && ends_clean {
                return self
                    .replace_top_block_range_with_markdown(lo_b, hi_b, md)
                    .is_some();
            }
        }
        self.close_history();
        let _ = self.set_text_selection(lo, hi);
        let ok = self.paste_text(md);
        if ok {
            self.close_history();
        }
        ok
    }

    /// Build structured MVE-1 [`crate::ai::BlockSpec`]s for the target range
    /// `start_block..=end_block` plus up to 2 read-only neighbor blocks on each side.
    pub fn build_block_specs(
        &self,
        start_block: usize,
        end_block: usize,
    ) -> Vec<crate::ai::BlockSpec> {
        let doc = self.state.doc();
        let count = doc.child_count();
        if count == 0 {
            return Vec::new();
        }
        let lo = start_block.min(end_block).min(count - 1);
        let hi = start_block.max(end_block).min(count - 1);
        let win_start = lo.saturating_sub(2);
        let win_end = (hi + 2).min(count - 1);
        let mut specs = Vec::with_capacity(win_end - win_start + 1);
        for idx in win_start..=win_end {
            let child = doc.child(idx);
            let kind = match child.ty().name() {
                "heading" => "heading",
                "bulletList" | "orderedList" | "taskList" => "list",
                "table" => "table",
                "codeBlock" => "code_block",
                "blockquote" => {
                    let t = child.text_content();
                    let tr = t.trim_start();
                    if tr.starts_with("[!NOTE]")
                        || tr.starts_with("[!TIP]")
                        || tr.starts_with("[!IMPORTANT]")
                        || tr.starts_with("[!WARNING]")
                        || tr.starts_with("[!CAUTION]")
                    {
                        "callout"
                    } else {
                        "blockquote"
                    }
                }
                _ => "paragraph",
            };
            let heading_level = if child.ty().name() == "heading" {
                child
                    .attrs()
                    .get("level")
                    .and_then(Value::as_u64)
                    .map(|l| l as u8)
            } else {
                None
            };
            let markdown = self.top_block_markdown(idx).unwrap_or_default();
            specs.push(crate::ai::BlockSpec {
                index: idx,
                kind,
                heading_level,
                is_target: idx >= lo && idx <= hi,
                markdown,
            });
        }
        specs
    }

    /// Execute one or more MVE-1 [`crate::ai::EditOp`]s atomically inside ONE
    /// single-undo ProseMirror transaction, applying block-level operations from
    /// bottom to top so earlier edits never shift later block indices.
    ///
    /// Returns the first affected top-level block index on success.
    pub fn apply_edit_ops(
        &mut self,
        ops: &[crate::ai::EditOp],
        fallback_selection: Option<(usize, usize)>,
    ) -> Option<usize> {
        use crate::ai::EditOp;
        if ops.is_empty() {
            return None;
        }
        self.cancel_preedit();
        // Single inline-span replacement uses the inline range helper directly.
        if ops.len() == 1
            && let EditOp::ReplaceSpan { markdown } = &ops[0]
        {
            if let Some((from, to)) = fallback_selection {
                if self.replace_range_with_markdown(from, to, markdown) {
                    return self.top_block_index_at(from).or(Some(0));
                }
                return None;
            }
            return None;
        }

        let doc_count = self.state.doc().child_count();
        if doc_count == 0 {
            return None;
        }

        // Pre-compute byte/PM bounds for every valid block op against the immutable
        // pre-transaction document, then sort strictly descending (bottom-to-top).
        // Order key: `(anchor_block, op_priority)` where InsertAfter (priority 1)
        // executes BEFORE Replace/Delete (priority 0) at the same `anchor_block`.
        enum ResolvedOp {
            Insert {
                at_pos: usize,
                anchor: usize,
                content: crate::rich_editor::model::Fragment,
            },
            Replace {
                from: usize,
                to: usize,
                start_b: usize,
                end_b: usize,
                content: crate::rich_editor::model::Fragment,
            },
            Delete {
                from: usize,
                to: usize,
                start_b: usize,
                end_b: usize,
            },
        }

        let mut staged: Vec<((usize, u8), ResolvedOp)> = Vec::new();
        for op in ops {
            match op {
                EditOp::InsertAfter {
                    after_block,
                    markdown,
                } => {
                    if *after_block >= doc_count {
                        continue;
                    }
                    let Some((_, after_pos)) = self.top_block_bounds(*after_block) else {
                        continue;
                    };
                    let Some(parsed) = self.parse_markdown_preview(markdown) else {
                        continue;
                    };
                    staged.push((
                        (*after_block, 1),
                        ResolvedOp::Insert {
                            at_pos: after_pos,
                            anchor: *after_block,
                            content: parsed.content().clone(),
                        },
                    ));
                }
                EditOp::ReplaceBlocks {
                    start,
                    end,
                    markdown,
                } => {
                    let lo = (*start).min(*end);
                    let hi = (*start).max(*end);
                    if hi >= doc_count {
                        continue;
                    }
                    let (Some((from, _)), Some((_, to))) =
                        (self.top_block_bounds(lo), self.top_block_bounds(hi))
                    else {
                        continue;
                    };
                    let Some(parsed) = self.parse_markdown_preview(markdown) else {
                        continue;
                    };
                    staged.push((
                        (hi, 0),
                        ResolvedOp::Replace {
                            from,
                            to,
                            start_b: lo,
                            end_b: hi,
                            content: parsed.content().clone(),
                        },
                    ));
                }
                EditOp::DeleteBlocks { start, end } => {
                    let lo = (*start).min(*end);
                    let hi = (*start).max(*end);
                    if hi >= doc_count {
                        continue;
                    }
                    let (Some((from, _)), Some((_, to))) =
                        (self.top_block_bounds(lo), self.top_block_bounds(hi))
                    else {
                        continue;
                    };
                    staged.push((
                        (hi, 0),
                        ResolvedOp::Delete {
                            from,
                            to,
                            start_b: lo,
                            end_b: hi,
                        },
                    ));
                }
                EditOp::ReplaceSpan { markdown } => {
                    // Fallback if a span op was mixed with block ops.
                    if let Some((from, to)) = fallback_selection
                        && let Some(lo_b) = self.top_block_index_at(from)
                        && let Some(hi_b) = self.top_block_index_at(to)
                        && let (Some((bf, _)), Some((_, bt))) =
                            (self.top_block_bounds(lo_b), self.top_block_bounds(hi_b))
                        && let Some(parsed) = self.parse_markdown_preview(markdown)
                    {
                        staged.push((
                            (hi_b, 0),
                            ResolvedOp::Replace {
                                from: bf,
                                to: bt,
                                start_b: lo_b,
                                end_b: hi_b,
                                content: parsed.content().clone(),
                            },
                        ));
                    }
                }
            }
        }

        if staged.is_empty() {
            return None;
        }
        staged.sort_by_key(|item| std::cmp::Reverse(item.0));

        self.close_history();
        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::Paste);

        // Guard against overlapping replace/delete ranges (bottom-to-top monotonic check).
        let mut lowest_touched_block = usize::MAX;
        let mut first_block_affected = usize::MAX;
        let mut applied_any = false;

        for (_, op) in staged {
            match op {
                ResolvedOp::Insert {
                    at_pos,
                    anchor,
                    content,
                } => {
                    if tr.insert(at_pos, content).is_ok() {
                        first_block_affected = first_block_affected.min(anchor + 1);
                        applied_any = true;
                    }
                }
                ResolvedOp::Replace {
                    from,
                    to,
                    start_b,
                    end_b,
                    content,
                } => {
                    if end_b >= lowest_touched_block {
                        continue;
                    }
                    if tr.replace_with(from, to, content).is_ok() {
                        lowest_touched_block = start_b;
                        first_block_affected = first_block_affected.min(start_b);
                        applied_any = true;
                    }
                }
                ResolvedOp::Delete {
                    from,
                    to,
                    start_b,
                    end_b,
                } => {
                    if end_b >= lowest_touched_block {
                        continue;
                    }
                    if tr.delete(from, to).is_ok() {
                        lowest_touched_block = start_b;
                        first_block_affected = first_block_affected.min(start_b);
                        applied_any = true;
                    }
                }
            }
        }

        if !applied_any {
            return None;
        }
        let target_block = first_block_affected.min(tr.doc().child_count().saturating_sub(1));
        if let Some((_, end_pos)) = {
            let doc = tr.doc();
            let mut p = 0usize;
            let mut found = None;
            for i in 0..doc.child_count() {
                let sz = doc.child(i).node_size();
                if i == target_block {
                    found = Some((p, p + sz));
                    break;
                }
                p += sz;
            }
            found
        } {
            let caret = end_pos.saturating_sub(1).min(tr.doc().content().size());
            if let Ok(r) = tr.doc().resolve(caret) {
                tr.set_selection(Selection::near(&r, -1));
            }
        }
        if !self.apply(tr) {
            return None;
        }
        self.close_history();
        Some(target_block)
    }

    /// Visual WYSIWYG search across every rendered textblock in the ProseMirror tree.
    /// Matches against visible text (never hidden link URLs or Markdown escape backslashes)
    /// and returns exact ProseMirror UTF-16 document ranges.
    pub fn find_visual_matches(
        &self,
        search: &crate::search::Search,
        query: &str,
    ) -> Result<Vec<std::ops::Range<usize>>, String> {
        let sel_scope = search.scoped.then(|| {
            let s = self.selection();
            s.from()..s.to()
        });
        self.find_visual_matches_in_scope(search, query, sel_scope)
    }

    pub fn find_visual_matches_in_scope(
        &self,
        search: &crate::search::Search,
        query: &str,
        sel_scope: Option<std::ops::Range<usize>>,
    ) -> Result<Vec<std::ops::Range<usize>>, String> {
        if query.is_empty() {
            return Ok(Vec::new());
        }
        if search.scoped && sel_scope.as_ref().is_none_or(|r| r.is_empty()) {
            return Ok(Vec::new());
        }
        // Build a block-local Search preserving case/words/regex flags without raw-source scope.
        let mut local_search = crate::search::Search::default();
        local_search.case = search.case;
        local_search.words = search.words;
        local_search.regex = search.regex;

        let mut results = Vec::new();
        fn walk(
            node: &Node,
            content_start: usize,
            search: &crate::search::Search,
            query: &str,
            sel_scope: Option<&std::ops::Range<usize>>,
            out: &mut Vec<std::ops::Range<usize>>,
        ) -> Result<(), String> {
            if node.is_textblock() {
                let mut text = String::new();
                let mut byte_to_pm: Vec<(usize, usize)> = Vec::new();
                let mut pm_pos = content_start;
                for i in 0..node.child_count() {
                    let child = node.child(i);
                    if let Some(s) = child.text() {
                        let b_start = text.len();
                        text.push_str(s);
                        let mut u16_off = 0usize;
                        for (rel_b, ch) in s.char_indices() {
                            byte_to_pm.push((b_start + rel_b, pm_pos + u16_off));
                            u16_off += ch.len_utf16();
                        }
                        byte_to_pm.push((text.len(), pm_pos + u16_off));
                        pm_pos += child.node_size();
                    } else if child.ty().name() == "hardBreak" {
                        let b_start = text.len();
                        text.push('\n');
                        byte_to_pm.push((b_start, pm_pos));
                        byte_to_pm.push((text.len(), pm_pos + child.node_size()));
                        pm_pos += child.node_size();
                    } else {
                        pm_pos += child.node_size();
                    }
                }
                if !text.is_empty() {
                    let matches = search.matches(&text, query)?;
                    let map_byte = |b: usize| -> Option<usize> {
                        byte_to_pm
                            .binary_search_by_key(&b, |(k, _)| *k)
                            .ok()
                            .map(|idx| byte_to_pm[idx].1)
                    };
                    for r in matches {
                        if let (Some(from), Some(to)) = (map_byte(r.start), map_byte(r.end))
                            && from < to
                        {
                            if let Some(scope) = sel_scope
                                && (from < scope.start || to > scope.end)
                            {
                                continue;
                            }
                            out.push(from..to);
                        }
                    }
                }
                return Ok(());
            }
            let mut pos = content_start;
            for i in 0..node.child_count() {
                let child = node.child(i);
                let sz = child.node_size();
                walk(child, pos + 1, search, query, sel_scope, out)?;
                pos += sz;
            }
            Ok(())
        }

        walk(
            self.state.doc(),
            0,
            &local_search,
            query,
            sel_scope.as_ref(),
            &mut results,
        )?;
        Ok(results)
    }

    /// Atomically replace one or more ProseMirror UTF-16 ranges with `replacement` in ONE
    /// single undoable transaction (preserving formatting marks and untouched blocks).
    pub fn replace_visual_matches(
        &mut self,
        ranges: &[std::ops::Range<usize>],
        replacement: &str,
    ) -> bool {
        if ranges.is_empty() {
            return false;
        }
        self.cancel_preedit();
        self.close_history();
        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::Paste);
        let mut last_end = None;
        for range in ranges.iter().rev() {
            let doc_size = tr.doc().content().size();
            let lo = range.start.min(doc_size);
            let hi = range.end.min(doc_size);
            if lo < hi {
                let _ = tr.insert_text(replacement, Some(lo), Some(hi));
                last_end = Some(lo + replacement.encode_utf16().count());
            }
        }
        if let Some(pos) = last_end {
            let clamped = pos.min(tr.doc().content().size());
            if let Ok(r) = tr.doc().resolve(clamped) {
                tr.set_selection(Selection::near(&r, -1));
            }
        }
        let ok = self.apply(tr);
        if ok {
            self.close_history();
        }
        ok
    }

    /// Atomically insert plain continuation text at `caret_pos` (Ghost Ink acceptance)
    /// in ONE isolated undoable transaction.
    pub fn insert_ghost_ink_at(&mut self, caret_pos: usize, text: &str) -> bool {
        if text.is_empty() {
            return false;
        }
        self.cancel_preedit();
        let doc_size = self.state.doc().content().size();
        let pos = caret_pos.min(doc_size);
        self.close_history();
        let _ = self.set_text_selection(pos, pos);
        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::Paste);
        let _ = tr.insert_text(text, Some(pos), Some(pos));
        let ok = self.apply(tr);
        if ok {
            self.close_history();
        }
        ok
    }

    /// Insert a standalone Markdown image block at the current selection (in one
    /// undoable transaction) and place the caret ready to continue writing below it.
    pub fn insert_image(&mut self, src: &str, alt: &str) -> bool {
        self.cancel_preedit();
        let schema = self.state.schema();
        let Some(img_ty) = schema.node_type("image") else {
            return false;
        };
        let Some(para_ty) = schema.node_type("paragraph") else {
            return false;
        };
        let mut attrs = Attrs::new();
        attrs.insert("src".into(), Value::String(src.to_owned()));
        attrs.insert("alt".into(), Value::String(alt.to_owned()));
        let Ok(img_node) = img_ty.create(Some(attrs), Fragment::empty(), vec![]) else {
            return false;
        };
        let Ok(img_para) = para_ty.create(None, Fragment::from(img_node), vec![]) else {
            return false;
        };
        let Some(trailing_para) = para_ty.create_and_fill(None, Fragment::empty(), vec![]) else {
            return false;
        };

        let sel = self.state.selection();
        let head = sel.head();
        let Ok(rpos) = self.state.doc().resolve(head) else {
            return false;
        };

        self.close_history();
        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::Paste);
        if rpos.depth >= 1
            && rpos.parent().ty().name() == "paragraph"
            && rpos.parent().content().size() == 0
        {
            let before = rpos.before(rpos.depth);
            let after = rpos.after(rpos.depth);
            let frag = Fragment::from(vec![img_para.clone(), trailing_para]);
            if tr.replace_with(before, after, frag).is_err() {
                return false;
            }
            let caret = (before + img_para.node_size() + 1).min(tr.doc().content().size());
            if let Ok(r) = tr.doc().resolve(caret) {
                tr.set_selection(Selection::near(&r, 1));
            }
        } else if rpos.depth >= 1 {
            let insert_at = rpos.after(1);
            let frag = Fragment::from(vec![img_para.clone(), trailing_para]);
            if tr.insert(insert_at, frag).is_err() {
                return false;
            }
            let caret = (insert_at + img_para.node_size() + 1).min(tr.doc().content().size());
            if let Ok(r) = tr.doc().resolve(caret) {
                tr.set_selection(Selection::near(&r, 1));
            }
        } else {
            tr.replace_selection_with(img_para, true);
        }
        self.apply(tr)
    }

    /// Read an attribute (`"color"` or `"backgroundColor"`) from the active `textStyle` mark.
    pub fn active_text_style_attr(&self, attr: &str) -> Option<String> {
        let sel = self.state.selection();
        let mut found: Option<String> = None;
        if sel.empty() {
            if let Some(stored) = self.state.stored_marks() {
                return stored
                    .iter()
                    .find(|m| m.ty().name() == "textStyle")
                    .and_then(|m| m.attrs().get(attr))
                    .and_then(Value::as_str)
                    .map(str::to_owned);
            }
            if let Ok(rpos) = self.state.doc().resolve(sel.from()) {
                return rpos
                    .marks()
                    .iter()
                    .find(|m| m.ty().name() == "textStyle")
                    .and_then(|m| m.attrs().get(attr))
                    .and_then(Value::as_str)
                    .map(str::to_owned);
            }
            return None;
        }
        self.state
            .doc()
            .nodes_between(sel.from(), sel.to(), &mut |node: &Node, _, _, _| {
                if found.is_some() {
                    return false;
                }
                if node.is_text()
                    && let Some(val) = node
                        .marks()
                        .iter()
                        .find(|m| m.ty().name() == "textStyle")
                        .and_then(|m| m.attrs().get(attr))
                        .and_then(Value::as_str)
                {
                    found = Some(val.to_owned());
                    return false;
                }
                true
            });
        found
    }

    /// Set or clear the foreground text color (`color`) or background color (`backgroundColor`)
    /// on the current selection via the `textStyle` mark.
    pub fn set_text_style_color(&mut self, attr: &str, hex: Option<&str>) -> bool {
        let other_attr = if attr == "color" {
            "backgroundColor"
        } else {
            "color"
        };
        let other_val = self.active_text_style_attr(other_attr);
        let mut map = serde_json::Map::new();
        map.insert(
            attr.to_owned(),
            hex.map_or(Value::Null, |h| Value::String(h.to_owned())),
        );
        if let Some(other) = other_val {
            map.insert(other_attr.to_owned(), Value::String(other));
        }
        let ok = self.run_command("setTextStyle", Value::Object(map));
        if hex.is_none() {
            let _ = self.run_command("removeEmptyTextStyle", Value::Null);
        }
        ok
    }

    /// Whether the current selection is inside an inline math span (`raw` with `kind == "math"`).
    pub fn is_inline_math_active(&self) -> bool {
        let sel = self.state.selection();
        let mut found = false;
        if sel.empty() {
            if let Ok(rpos) = self.state.doc().resolve(sel.from()) {
                return rpos.marks().iter().any(|m| {
                    m.ty().name() == "raw"
                        && m.attrs().get("kind").and_then(Value::as_str) == Some("math")
                });
            }
            return false;
        }
        self.state
            .doc()
            .nodes_between(sel.from(), sel.to(), &mut |node: &Node, _, _, _| {
                if node.is_text()
                    && node.marks().iter().any(|m| {
                        m.ty().name() == "raw"
                            && m.attrs().get("kind").and_then(Value::as_str) == Some("math")
                    })
                {
                    found = true;
                    return false;
                }
                true
            });
        found
    }

    /// Toggle inline math (`$formula$`) around the current non-empty selection.
    pub fn toggle_inline_math(&mut self) -> bool {
        let sel = self.state.selection();
        if sel.empty() {
            return false;
        }
        let from = sel.from();
        let to = sel.to();
        let selected = self.state.doc().text_between(from, to, Some(""), None);
        let trimmed = selected.trim();
        if trimmed.is_empty() {
            return false;
        }
        let schema = self.state.schema().clone();
        let Some(raw_ty) = schema.mark_type("raw") else {
            return false;
        };
        let is_math = self.is_inline_math_active()
            || (trimmed.starts_with('$') && trimmed.ends_with('$') && trimmed.len() >= 3);
        let mut tr = self.state.tr();
        if is_math {
            let inner = trimmed
                .strip_prefix('$')
                .and_then(|s| s.strip_suffix('$'))
                .unwrap_or(trimmed);
            let node = schema.text(inner, Vec::new());
            if tr.replace_with(from, to, vec![node].into()).is_err() {
                return false;
            }
            let new_to = from + inner.chars().count();
            let next_sel = TextSelection::create(tr.doc(), from, Some(new_to));
            tr.set_selection(next_sel);
        } else {
            let mut attrs = Attrs::new();
            attrs.insert("kind".into(), Value::String("math".into()));
            let Ok(mark) = raw_ty.create(Some(attrs)) else {
                return false;
            };
            let wrapped = format!("${trimmed}$");
            let node = schema.text(&wrapped, vec![mark]);
            if tr.replace_with(from, to, vec![node].into()).is_err() {
                return false;
            }
            let new_to = from + wrapped.chars().count();
            let next_sel = TextSelection::create(tr.doc(), from, Some(new_to));
            tr.set_selection(next_sel);
        }
        self.apply(tr)
    }

    /// Convert the current block into a display math (`$$ ... $$`) raw LaTeX block.
    pub fn insert_math_block(&mut self) -> bool {
        let schema = self.state.schema().clone();
        let Some(code_ty) = schema.node_type("codeBlock") else {
            return false;
        };
        let sel = self.state.selection();
        let mut attrs = Attrs::new();
        attrs.insert("language".into(), Value::String("latex".into()));
        attrs.insert("raw".into(), Value::String("math".into()));
        let mut tr = self.state.tr();
        if tr
            .set_block_type(sel.from(), sel.to(), &code_ty, Some(attrs))
            .is_err()
        {
            return false;
        }
        self.apply(tr)
    }

    /// Whether a mark (`"bold"`, `"italic"`, `"strike"`, `"code"`, `"highlight"`, `"link"`) is active.
    pub fn is_mark_active(&self, mark_name: &str) -> bool {
        let Some(ty) = self.state.schema().mark_type(mark_name) else {
            return false;
        };
        let sel = self.state.selection();
        if sel.empty() {
            if let Some(stored) = self.state.stored_marks() {
                return stored.iter().any(|m| m.ty().name() == ty.name());
            }
            if let Ok(rpos) = self.state.doc().resolve(sel.from()) {
                return rpos.marks().iter().any(|m| m.ty().name() == ty.name());
            }
            return false;
        }
        self.state.doc().range_has_mark(sel.from(), sel.to(), &ty)
    }

    pub fn active_heading_level(&self) -> Option<u8> {
        let rpos = self
            .state
            .doc()
            .resolve(self.state.selection().head())
            .ok()?;
        for d in (1..=rpos.depth).rev() {
            let n = rpos.node(d);
            if n.ty().name() == "heading" {
                return n
                    .attrs()
                    .get("level")
                    .and_then(Value::as_u64)
                    .map(|l| l as u8);
            }
        }
        None
    }

    pub fn in_code_block(&self) -> bool {
        self.state
            .doc()
            .resolve(self.state.selection().head())
            .is_ok_and(|rpos| rpos.parent().ty().name() == "codeBlock")
    }

    /// Whether the current non-empty selection overlaps the block at `node_pos`
    /// (used to highlight non-text preview cards like math, mermaid, images, HTML,
    /// frontmatter, footnotes, and horizontal rules on Ctrl+A or drag selection).
    pub fn is_block_selected(&self, node_pos: usize) -> bool {
        let sel = self.state.selection();
        if sel.empty() {
            return false;
        }
        let doc = self.state.doc();
        let Some(node) = doc.node_at(node_pos) else {
            return false;
        };
        let end = node_pos + node.node_size();
        sel.from() < end && sel.to() > node_pos
    }

    /// Whether the caret is inside a raw passthrough block (`html`, `frontmatter`, `math`, etc.).
    pub fn in_raw_block(&self) -> bool {
        self.state
            .doc()
            .resolve(self.state.selection().head())
            .is_ok_and(|rpos| {
                let p = rpos.parent();
                p.ty().name() == "codeBlock"
                    && p.attrs().get("raw").and_then(Value::as_str).is_some()
            })
    }

    pub fn in_table(&self) -> bool {
        if self
            .state
            .selection()
            .as_custom::<CellSelection>()
            .is_some()
        {
            return true;
        }
        self.state
            .doc()
            .resolve(self.state.selection().head())
            .ok()
            .and_then(|rpos| cell_around(&rpos))
            .is_some()
    }

    /// Document position of the enclosing `table` node, if the caret is inside one.
    pub fn active_table_pos(&self) -> Option<usize> {
        let rpos = self
            .state
            .doc()
            .resolve(self.state.selection().head())
            .ok()?;
        for d in (1..=rpos.depth).rev() {
            if table_role(rpos.node(d).ty()) == Some(TableRole::Table) {
                return Some(rpos.before(d));
            }
        }
        None
    }

    /// Top-level child index containing the current caret (used for Paragraph Focus Mode).
    pub fn active_top_block_index(&self) -> usize {
        self.state
            .doc()
            .resolve(self.state.selection().head())
            .ok()
            .filter(|rpos| rpos.depth >= 1)
            .map_or(0, |rpos| rpos.index(0))
    }

    /// Headings list `(doc_pos, level, text)` for Outline & Command Palette.
    pub fn headings(&self) -> Vec<(usize, u8, String)> {
        let mut out = Vec::new();
        let doc = self.state.doc();
        let mut pos = 0usize;
        for i in 0..doc.child_count() {
            let child = doc.child(i);
            if child.ty().name() == "heading" {
                let level = child
                    .attrs()
                    .get("level")
                    .and_then(Value::as_u64)
                    .unwrap_or(1) as u8;
                out.push((pos + 1, level, child.text_content()));
            }
            pos += child.node_size();
        }
        out
    }

    /// End-of-text position for the textblock containing `pos` (for example a
    /// heading returned by [`Self::headings`]), so TOC jumps place the caret
    /// naturally at the end of the heading (`标题|`) rather than before its
    /// first character (`|标题`).
    pub fn textblock_end(&self, pos: usize) -> usize {
        let clamped = pos.min(self.state.doc().content().size());
        self.state
            .doc()
            .resolve(clamped)
            .ok()
            .filter(|r| r.parent().is_textblock())
            .map(|r| r.end(r.depth))
            .unwrap_or(clamped)
    }

    /// Active link href at current selection, if any.
    pub fn active_link_href(&self) -> Option<String> {
        let rpos = self
            .state
            .doc()
            .resolve(self.state.selection().from())
            .ok()?;
        rpos.marks()
            .into_iter()
            .find(|m| m.ty().name() == "link")
            .and_then(|m| m.attrs().get("href").cloned())
            .and_then(|v| v.as_str().map(str::to_owned))
    }

    /// If `pos` sits inside an Obsidian-style `[[target]]` or `[[target|alias]]`
    /// wikilink token within the current textblock, return the resolved target
    /// (without alias or brackets).
    pub fn wikilink_at(&self, pos: usize) -> Option<String> {
        let rpos = self.state.doc().resolve(pos).ok()?;
        if !rpos.parent().inline_content() || rpos.parent().ty().name() == "codeBlock" {
            return None;
        }
        let parent = rpos.parent();
        let text = parent.text_content();
        let byte_idx = pm_offset_to_text_byte(parent, rpos.parent_offset).min(text.len());
        let before = &text[..byte_idx];
        let open = before.rfind("[[")?;
        if before[open + 2..].contains("]]") {
            return None;
        }
        let after = &text[open + 2..];
        let close = after.find("]]")?;
        if byte_idx > open + 2 + close + 2 {
            return None;
        }
        let inner = after[..close].trim();
        if inner.is_empty() {
            return None;
        }
        let target = inner.split('|').next().unwrap_or(inner).trim();
        (!target.is_empty()).then(|| target.to_owned())
    }

    /// If `pos` sits inside a GFM footnote reference `[^id]` within a prose
    /// textblock, return `id` (without brackets or caret).
    pub fn footnote_at(&self, pos: usize) -> Option<String> {
        let rpos = self.state.doc().resolve(pos).ok()?;
        if !rpos.parent().inline_content() || rpos.parent().ty().name() == "codeBlock" {
            return None;
        }
        let parent = rpos.parent();
        let text = parent.text_content();
        let byte_idx = pm_offset_to_text_byte(parent, rpos.parent_offset).min(text.len());
        let before = &text[..byte_idx];
        let open = before.rfind("[^")?;
        if before[open + 2..].contains(']') {
            return None;
        }
        let after = &text[open + 2..];
        let close = after.find(']')?;
        if byte_idx > open + 2 + close + 1 {
            return None;
        }
        let id = after[..close].trim();
        (!id.is_empty() && !id.contains(char::is_whitespace)).then(|| id.to_owned())
    }

    /// Locate the document position of a footnote definition block `[^id]: ...`.
    pub fn find_footnote_definition(&self, id: &str) -> Option<usize> {
        let prefix = format!("[^{id}]:");
        let doc = self.state.doc();
        let mut pos = 0usize;
        for i in 0..doc.child_count() {
            let child = doc.child(i);
            if child.ty().name() == "codeBlock"
                && child.attrs().get("raw").and_then(Value::as_str) == Some("footnote")
                && child.text_content().trim_start().starts_with(&prefix)
            {
                return Some(pos + 1);
            }
            pos += child.node_size();
        }
        None
    }

    /// Character count across all text nodes (for footer statistics).
    pub fn char_count(&self) -> usize {
        self.state.doc().text_content().chars().count()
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

fn u16_offset_to_byte(text: &str, u16_offset: usize) -> usize {
    let mut acc = 0usize;
    for (idx, ch) in text.char_indices() {
        if acc >= u16_offset {
            return idx;
        }
        acc += ch.len_utf16();
    }
    text.len()
}

/// Convert a UTF-8 byte offset within `block.text_content()` into the exact
/// ProseMirror position offset inside `block`, accounting for inline leaf/atom
/// nodes (e.g., `image`, `hardBreak`) that occupy 1 PM position even when their
/// `text_content()` length is 0.
fn text_byte_to_pm_offset(block: &Node, target_byte: usize) -> usize {
    let mut seen_bytes = 0usize;
    let mut pm_off = 0usize;
    for i in 0..block.child_count() {
        let child = block.child(i);
        if let Some(t) = child.text() {
            let next_bytes = seen_bytes + t.len();
            if target_byte <= next_bytes {
                let rel = (target_byte - seen_bytes).min(t.len());
                // Snap safely to a char boundary if needed.
                let mut safe = rel;
                while safe > 0 && !t.is_char_boundary(safe) {
                    safe -= 1;
                }
                return pm_off + utf16_len(&t[..safe]);
            }
            seen_bytes = next_bytes;
            pm_off += child.node_size();
        } else {
            let lt = child.text_content();
            let next_bytes = seen_bytes + lt.len();
            if target_byte < next_bytes {
                return pm_off;
            }
            seen_bytes = next_bytes;
            pm_off += child.node_size();
        }
    }
    pm_off
}

/// Convert a ProseMirror `parent_offset` inside `block` into the corresponding
/// UTF-8 byte offset within `block.text_content()`.
fn pm_offset_to_text_byte(block: &Node, target_pm: usize) -> usize {
    let mut seen_bytes = 0usize;
    let mut pm_off = 0usize;
    for i in 0..block.child_count() {
        let child = block.child(i);
        let size = child.node_size();
        if let Some(t) = child.text() {
            if target_pm <= pm_off + size {
                return seen_bytes + u16_offset_to_byte(t, target_pm - pm_off);
            }
            seen_bytes += t.len();
            pm_off += size;
        } else {
            if target_pm <= pm_off {
                return seen_bytes;
            }
            seen_bytes += child.text_content().len();
            pm_off += size;
        }
    }
    seen_bytes
}

#[derive(Clone)]
enum FlatUnit {
    Block(Node),
    ListItem {
        list_type: &'static str,
        list_attrs: Attrs,
        item: Node,
    },
}

fn canonical_list_kind(name: &str) -> Option<&'static str> {
    match name {
        "bulletList" => Some("bulletList"),
        "orderedList" => Some("orderedList"),
        "taskList" => Some("taskList"),
        _ => None,
    }
}

fn flatten_drag_units(doc: &Node) -> Vec<FlatUnit> {
    let mut out = Vec::new();
    for i in 0..doc.child_count() {
        let child = doc.child(i);
        if let Some(lt) = canonical_list_kind(child.ty().name()) {
            let list_attrs = child.attrs().clone();
            for j in 0..child.child_count() {
                out.push(FlatUnit::ListItem {
                    list_type: lt,
                    list_attrs: list_attrs.clone(),
                    item: child.child(j).clone(),
                });
            }
        } else {
            out.push(FlatUnit::Block(child.clone()));
        }
    }
    out
}

fn adapt_list_item(schema: &Schema, item: &Node, target_list_type: &str) -> Option<Node> {
    let target_item_name = if target_list_type == "taskList" {
        "taskItem"
    } else {
        "listItem"
    };
    if item.ty().name() == target_item_name {
        return Some(item.clone());
    }
    let ty = schema.node_type(target_item_name)?;
    let attrs = if target_item_name == "taskItem" {
        let mut a = Attrs::new();
        a.insert("checked".into(), Value::Bool(false));
        Some(a)
    } else {
        None
    };
    ty.create(attrs, item.content().clone(), item.marks().to_vec())
        .ok()
}

fn repack_drag_units(
    schema: &Schema,
    units: &[FlatUnit],
    moved_unit_idx: usize,
) -> Option<(Vec<Node>, usize)> {
    let mut blocks: Vec<Node> = Vec::new();
    let mut doc_pos = 0usize;
    let mut moved_caret = 1usize;
    let mut i = 0usize;
    while i < units.len() {
        match &units[i] {
            FlatUnit::Block(node) => {
                if i == moved_unit_idx {
                    // Land caret at the end of the moved block's content (`内容|`)
                    // rather than before the first character (`|内容`).
                    moved_caret = if node.is_leaf() {
                        doc_pos + node.node_size()
                    } else {
                        doc_pos + node.node_size().saturating_sub(1)
                    };
                }
                doc_pos += node.node_size();
                blocks.push(node.clone());
                i += 1;
            }
            FlatUnit::ListItem {
                list_type,
                list_attrs,
                ..
            } => {
                let lt = *list_type;
                let attrs = if list_attrs.is_empty() {
                    None
                } else {
                    Some(list_attrs.clone())
                };
                let mut items: Vec<Node> = Vec::new();
                let mut item_offset = 1usize; // +1 for opening the list container
                while i < units.len() {
                    let FlatUnit::ListItem {
                        list_type: cur_lt,
                        item,
                        ..
                    } = &units[i]
                    else {
                        break;
                    };
                    if *cur_lt != lt {
                        break;
                    }
                    if i == moved_unit_idx {
                        // Land caret at the end of the moved list item's content.
                        moved_caret = doc_pos + item_offset + item.node_size().saturating_sub(1);
                    }
                    item_offset += item.node_size();
                    items.push(item.clone());
                    i += 1;
                }
                let list_ty = schema.node_type(lt)?;
                let list_node = list_ty.create(attrs, Fragment::from(items), vec![]).ok()?;
                doc_pos += list_node.node_size();
                blocks.push(list_node);
            }
        }
    }
    Some((blocks, moved_caret))
}

fn preview_label_for_node(node: &Node, list_kind: Option<&str>) -> String {
    let text = node.text_content();
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return match list_kind.unwrap_or_else(|| node.ty().name()) {
            "heading" => "标题",
            "table" => "表格",
            "codeBlock" => "代码块",
            "horizontalRule" => "分割线",
            "blockquote" => "引用块",
            "bulletList" => "无序列表项",
            "orderedList" => "有序列表项",
            "taskList" => "待办任务",
            "image" => "图片",
            _ => "空段落",
        }
        .into();
    }
    let mut out = String::new();
    for (i, ch) in trimmed.chars().enumerate() {
        if i >= 28 {
            out.push('…');
            break;
        }
        out.push(if ch == '\n' { ' ' } else { ch });
    }
    out
}

/// Normalize LaTeX `\[ ... \]` (display math) and `\( ... \)` (inline math)
/// delimiters commonly copied from ChatGPT, DeepSeek, Kimi, and academic pages
/// into Markdown `$$ ... $$` / `$ ... $`, while leaving fenced and inline code
/// spans untouched.
fn normalize_latex_math_delimiters(input: &str) -> String {
    if !input.contains("\\[") && !input.contains("\\(") {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len() + 16);
    let bytes = input.as_bytes();
    let mut i = 0usize;
    let mut in_fence = false;
    let mut fence_char = b'`';
    let mut in_inline_code = false;

    while i < bytes.len() {
        let at_line_start = i == 0 || bytes[i - 1] == b'\n';
        if !in_inline_code && at_line_start {
            let mut j = i;
            while j < bytes.len() && bytes[j] == b' ' {
                j += 1;
            }
            if j + 3 <= bytes.len()
                && ((bytes[j] == b'`' && bytes[j + 1] == b'`' && bytes[j + 2] == b'`')
                    || (bytes[j] == b'~' && bytes[j + 1] == b'~' && bytes[j + 2] == b'~'))
            {
                let fc = bytes[j];
                if !in_fence {
                    in_fence = true;
                    fence_char = fc;
                } else if fc == fence_char {
                    in_fence = false;
                }
                let line_end = input[i..].find('\n').map_or(bytes.len(), |off| i + off + 1);
                out.push_str(&input[i..line_end]);
                i = line_end;
                continue;
            }
        }
        if !in_fence && bytes[i] == b'`' {
            in_inline_code = !in_inline_code;
            out.push('`');
            i += 1;
            continue;
        }
        if !in_fence && !in_inline_code && bytes[i] == b'\\' && i + 1 < bytes.len() {
            if bytes[i + 1] == b'['
                && let Some(rel_end) = input[i + 2..].find("\\]")
            {
                let inner = input[i + 2..i + 2 + rel_end].trim();
                if !inner.is_empty() {
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                    out.push_str("$$\n");
                    out.push_str(inner);
                    out.push_str("\n$$");
                    let after = i + 2 + rel_end + 2;
                    if after < bytes.len() && bytes[after] != b'\n' {
                        out.push('\n');
                    }
                    i = after;
                    continue;
                }
            } else if bytes[i + 1] == b'('
                && let Some(rel_end) = input[i + 2..].find("\\)")
            {
                let inner = input[i + 2..i + 2 + rel_end].trim();
                if !inner.is_empty() && !inner.contains('\n') {
                    out.push('$');
                    out.push_str(inner);
                    out.push('$');
                    i = i + 2 + rel_end + 2;
                    continue;
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// True when `input` appears to contain paired `$ ... $` or `$$ ... $$` math
/// delimiters (excluding currency amounts like `$5 and $10`).
fn contains_math_delimiters(input: &str) -> bool {
    if input.contains("$$") {
        let mut parts = input.split("$$");
        let _ = parts.next();
        if let Some(mid) = parts.next()
            && parts.next().is_some()
            && !mid.trim().is_empty()
        {
            return true;
        }
    }
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'$' && (i == 0 || bytes[i - 1] != b'\\') {
            let start = i + 1;
            if let Some(rel_end) = input[start..].find('$') {
                let inner = &input[start..start + rel_end];
                let after_idx = start + rel_end + 1;
                let next_digit = input
                    .get(after_idx..)
                    .and_then(|s| s.chars().next())
                    .is_some_and(|c| c.is_ascii_digit());
                let has_tex = inner.contains('\\') || inner.contains('^') || inner.contains('_');
                if !inner.trim().is_empty()
                    && !next_digit
                    && ((!inner.starts_with(char::is_whitespace)
                        && !inner.ends_with(char::is_whitespace))
                        || has_tex)
                {
                    return true;
                }
                i = after_idx;
                continue;
            }
            break;
        }
        i += 1;
    }
    false
}

/// Heuristic: does pasted clipboard text look like structured HTML markup
/// (e.g. copied from a browser, rich editor or HTML snippet) rather than plain
/// prose containing angle brackets like `Vec<String>`?
fn looks_like_html_fragment(trimmed: &str) -> bool {
    if !trimmed.starts_with('<') || !trimmed.ends_with('>') {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    const TAGS: &[&str] = &[
        "</p>",
        "</h1>",
        "</h2>",
        "</h3>",
        "</h4>",
        "</h5>",
        "</h6>",
        "</strong>",
        "</b>",
        "</em>",
        "</i>",
        "</a>",
        "</ul>",
        "</ol>",
        "</li>",
        "</table>",
        "</blockquote>",
        "</pre>",
        "</code>",
        "</div>",
        "</span>",
    ];
    TAGS.iter().any(|tag| lower.contains(tag))
}

/// Detect spreadsheet / TSV clipboard data (Excel, Numbers, Google Sheets) and
/// convert it to a clean GFM Markdown table.
fn tsv_to_markdown_table(text: &str) -> Option<String> {
    let rows: Vec<Vec<&str>> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.split('\t').collect())
        .collect();
    if rows.len() < 2 || rows.len() > 200 {
        return None;
    }
    let cols = rows[0].len();
    if !(2..=20).contains(&cols) {
        return None;
    }
    if !rows.iter().all(|r| r.len() == cols) {
        return None;
    }
    let mut out = String::new();
    for (r_idx, row) in rows.iter().enumerate() {
        out.push('|');
        for cell in row {
            let clean = cell.trim().replace('|', "\\|");
            out.push(' ');
            out.push_str(&clean);
            out.push_str(" |");
        }
        out.push('\n');
        if r_idx == 0 {
            out.push('|');
            for _ in 0..cols {
                out.push_str(" --- |");
            }
            out.push('\n');
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_roundtrip_preserves_tables_tasks_code_and_headings() {
        let src = "# MarkVerse\n\n**bold** and `code`\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n\n- [x] done\n- [ ] todo\n\n```rust\nlet x = 1;\n```\n";
        let mut engine = ProseEngine::from_markdown(src);
        assert_eq!(engine.headings().len(), 1);
        assert_eq!(engine.headings()[0].2, "MarkVerse");
        let md = engine.to_markdown();
        assert!(md.contains("# MarkVerse"));
        assert!(md.contains("**bold**"));
        assert!(md.contains("| A | B |"));
        assert!(md.contains("let x = 1;"));
    }

    #[test]
    fn input_rules_convert_heading_and_bold_and_undo() {
        let mut engine = ProseEngine::from_markdown("");
        assert!(engine.insert_text("#"));
        assert!(engine.insert_text(" "));
        assert_eq!(engine.active_heading_level(), Some(1));
        assert!(engine.insert_text("Hello"));
        assert!(engine.to_markdown().starts_with("# Hello"));
        assert!(engine.undo());
    }

    #[test]
    fn table_cell_tab_and_row_commands_work_in_prosemirror() {
        let mut engine = ProseEngine::from_markdown("| H1 | H2 |\n| --- | --- |\n| C1 | C2 |\n");
        let first_cell_pos = 4;
        engine.set_text_selection(first_cell_pos, first_cell_pos);
        assert!(engine.in_table());
        assert!(engine.handle_key("Tab"));
        assert!(engine.run_command("addRowAfter", Value::Null));
        let md = engine.to_markdown();
        assert!(md.contains("| H1 | H2 |"));
        assert!(md.contains("| C1 | C2 |"));
    }

    #[test]
    fn smart_wrap_and_url_paste_work() {
        let mut engine = ProseEngine::from_markdown("hello world");
        engine.set_text_selection(1, 6);
        assert_eq!(engine.selected_text(), "hello");
        assert!(engine.insert_text("*"));
        assert!(engine.is_mark_active("italic"));
        assert!(engine.paste_text("https://markverse.dev"));
        assert!(engine.is_mark_active("link"));
        assert!(engine.to_markdown().contains("https://markverse.dev"));
    }

    #[test]
    fn backspace_and_delete_remove_graphemes_inside_textblocks_and_join_blocks() {
        let mut engine = ProseEngine::from_markdown("你好👩‍💻ab");
        // Put caret at end of paragraph
        let end = engine.doc().child(0).content().size() + 1;
        engine.set_text_selection(end, end);
        assert!(engine.delete_backward());
        assert_eq!(engine.doc().text_content(), "你好👩‍💻a");
        assert!(engine.delete_backward());
        assert_eq!(engine.doc().text_content(), "你好👩‍💻");
        // Deletes the entire multi-codepoint emoji grapheme in one press!
        assert!(engine.delete_backward());
        assert_eq!(engine.doc().text_content(), "你好");
        // Move to start and forward-delete one Chinese character
        engine.set_text_selection(1, 1);
        assert!(engine.delete_forward());
        assert_eq!(engine.doc().text_content(), "好");
    }

    #[test]
    fn right_arrow_at_end_exits_inline_code_mark() {
        let mut engine = ProseEngine::from_markdown("`code`");
        let end = engine.doc().child(0).content().size() + 1;
        engine.set_text_selection(end, end);
        assert!(engine.is_mark_active("code"));
        assert!(engine.move_horizontal(true, false));
        assert!(!engine.is_mark_active("code"));
        assert!(engine.insert_text(" plain"));
        assert!(engine.to_markdown().contains("`code` plain"));
    }

    #[test]
    fn move_top_block_to_reorders_blocks_and_undoes_cleanly() {
        let mut engine = ProseEngine::from_markdown("111\n\n222\n\n333\n");
        assert_eq!(engine.top_block_preview(0), "111");
        assert!(engine.move_top_block_to(0, 2));
        assert_eq!(engine.doc().child(0).text_content(), "222");
        assert_eq!(engine.doc().child(1).text_content(), "111");
        assert_eq!(engine.doc().child(2).text_content(), "333");
        assert!(engine.undo());
        assert_eq!(engine.doc().child(0).text_content(), "111");
    }

    #[test]
    fn copy_and_paste_preserve_full_markdown_formatting_and_crlf() {
        let src = "# 主标题\r\n\r\n包含**加粗**、*斜体*、`行内代码` 与 [链接](https://markverse.dev)。\r\n\r\n- [x] 已完成\r\n- [ ] 待办\r\n\r\n| 列A | 列B |\r\n| --- | --- |\r\n| 一 | 二 |\r\n\r\n```rust\r\nlet x = 1;\r\n```\r\n";
        let mut src_doc = ProseEngine::from_markdown(src);
        src_doc.select_all();
        let copied = src_doc.selected_markdown();
        assert!(copied.contains("# 主标题"), "copied={copied:?}");
        assert!(copied.contains("**加粗**"), "copied={copied:?}");
        assert!(copied.contains("| 列A | 列B |"), "copied={copied:?}");
        assert!(copied.contains("```rust"), "copied={copied:?}");

        // Paste into a brand-new empty document
        let mut dst = ProseEngine::from_markdown("");
        assert!(dst.paste_text(&copied));
        let out = dst.to_markdown();
        assert!(out.contains("# 主标题"), "out={out:?}");
        assert!(out.contains("**加粗**"), "out={out:?}");
        assert!(out.contains("`行内代码`"), "out={out:?}");
        assert!(out.contains("[链接](https://markverse.dev)"), "out={out:?}");
        assert!(out.contains("- [x] 已完成"), "out={out:?}");
        assert!(out.contains("| 列A | 列B |"), "out={out:?}");
        assert!(out.contains("```rust"), "out={out:?}");

        // Also test pasting raw Windows CRLF Markdown directly into an empty document
        let mut dst_crlf = ProseEngine::from_markdown("");
        assert!(dst_crlf.paste_text(src));
        assert_eq!(dst_crlf.headings().len(), 1);
        assert!(dst_crlf.to_markdown().contains("**加粗**"));

        // Partial inline selection copy -> paste into another paragraph preserves marks
        let mut partial = ProseEngine::from_markdown("前缀 **重要** 后缀");
        partial.set_text_selection(4, 6); // "重要"
        let inline_copied = partial.selected_markdown();
        assert_eq!(inline_copied, "**重要**");
        let mut target = ProseEngine::from_markdown("你好");
        let end = target.doc().child(0).content().size() + 1;
        target.set_text_selection(end, end);
        assert!(target.insert_text(" "));
        assert!(target.paste_text(&inline_copied));
        let merged = target.to_markdown();
        assert!(merged.contains("你好 **重要**"), "merged={merged:?}");
    }

    #[test]
    fn move_drag_unit_handles_lists_cross_lists_and_splits() {
        // Units: 0="Intro", 1="- A", 2="- B", 3="- C", 4="- [x] T1", 5="- [ ] T2"
        let src = "Intro\n\n- A\n- B\n- C\n\n- [x] T1\n- [ ] T2\n";
        let mut engine = ProseEngine::from_markdown(src);
        assert_eq!(engine.drag_unit_count(), 6);
        assert_eq!(engine.drag_unit_preview(1), "A");
        assert_eq!(engine.drag_unit_preview(4), "T1");

        // Scenario 2: Reorder individual bullet item `- C` (unit 3) before `- A` (unit 1)
        assert!(engine.move_drag_unit_to(3, 1));
        assert_eq!(engine.drag_unit_preview(1), "C");
        assert_eq!(engine.drag_unit_preview(2), "A");
        assert_eq!(engine.drag_unit_preview(3), "B");
        assert!(engine.undo());
        assert_eq!(engine.drag_unit_preview(1), "A");

        // Scenario 3: Drag bullet `- B` (unit 2) directly between task items T1 (4) and T2 (5)
        // -> adapts seamlessly into an unchecked taskItem inside the taskList!
        assert!(engine.move_drag_unit_to(2, 5));
        let md_cross = engine.to_markdown();
        assert!(
            md_cross.contains("- [x] T1\n- [ ] B\n- [ ] T2"),
            "cross-list adapt failed: {md_cross:?}"
        );
        assert!(engine.undo());

        // Scenario 4: Drag bullet `- B` (unit 2) out to very top (before "Intro", unit 0)
        assert!(engine.move_drag_unit_to(2, 0));
        let md_out = engine.to_markdown();
        assert!(md_out.starts_with("- B\n\nIntro"), "md_out={md_out:?}");
        assert!(engine.undo());

        // Scenario 5: Drag paragraph "Intro" (unit 0) between `- A` (1) and `- B` (2) -> splits list!
        assert!(engine.move_drag_unit_to(0, 2));
        let md_split = engine.to_markdown();
        assert!(
            md_split.contains("- A\n\nIntro\n\n- B"),
            "split failed: {md_split:?}"
        );
        assert!(engine.undo());
        assert!(engine.to_markdown().starts_with("Intro"));
    }

    #[test]
    fn drag_and_heading_jump_place_caret_at_target_end() {
        // 1. Heading TOC jump lands at the end of the heading text (`标题|`)
        let mut engine =
            ProseEngine::from_markdown("# 主标题\n\n正文段落\n\n## 二级标题\n\n尾部\n");
        let headings = engine.headings();
        assert_eq!(headings.len(), 2);
        let h2_pos = headings[1].0;
        let h2_end = engine.textblock_end(h2_pos);
        assert!(h2_end > h2_pos);
        engine.set_text_selection(h2_end, h2_end);
        assert!(engine.insert_text("（续）"));
        assert!(
            engine.to_markdown().contains("## 二级标题（续）"),
            "heading jump should append at end: {:?}",
            engine.to_markdown()
        );

        // 2. Dragging a paragraph lands caret at the end of the moved paragraph
        let mut drag_doc = ProseEngine::from_markdown("第一段\n\n第二段\n\n- 列表甲\n- 列表乙\n");
        assert!(drag_doc.move_drag_unit_to(0, 2));
        assert!(drag_doc.insert_text("！"));
        assert!(
            drag_doc.to_markdown().contains("第二段\n\n第一段！"),
            "dragged paragraph caret should land at end: {:?}",
            drag_doc.to_markdown()
        );

        // 3. Dragging a list item lands caret at the end of the moved list item
        assert!(drag_doc.move_drag_unit_to(3, 2));
        assert!(drag_doc.insert_text("✓"));
        assert!(
            drag_doc.to_markdown().contains("- 列表乙✓\n- 列表甲"),
            "dragged list item caret should land at end: {:?}",
            drag_doc.to_markdown()
        );
    }

    #[test]
    fn insert_image_creates_standalone_block_and_undoes_cleanly() {
        // 1. Inserting into an empty document places the image block + writable paragraph below
        let mut empty = ProseEngine::from_markdown("");
        assert!(empty.insert_image("./assets/demo.png", "封面图"));
        assert!(empty.insert_text("图片说明"));
        let md = empty.to_markdown();
        assert!(
            md.contains("![封面图](./assets/demo.png)") && md.contains("图片说明"),
            "md={md:?}"
        );

        // 2. Inserting from a non-empty paragraph creates a standalone image block below & undoes in one step
        let mut doc = ProseEngine::from_markdown("第一段文字\n");
        let end = doc.textblock_end(1);
        doc.set_text_selection(end, end);
        assert!(doc.insert_image("https://img.example.com/a.webp", "架构图"));
        let after = doc.to_markdown();
        assert!(
            after.contains("第一段文字")
                && after.contains("![架构图](https://img.example.com/a.webp)"),
            "after={after:?}"
        );
        assert!(doc.undo());
        assert_eq!(doc.to_markdown().trim(), "第一段文字");

        // 3. Two-step protective deletion: caret below image detects adjacent image block
        //    (1st Backspace selects it in Writer; 2nd Backspace deletes it via delete_block_at)
        assert!(doc.insert_image("./assets/pic.png", "示例"));
        assert!(doc.to_markdown().contains("![示例](./assets/pic.png)"));
        let img_block = doc.adjacent_image_block(false);
        assert!(
            img_block.is_some(),
            "caret below image should detect image block"
        );
        assert!(doc.delete_block_at(img_block.unwrap()));
        assert!(
            !doc.to_markdown().contains("pic.png"),
            "deleting selected image block should remove it: {:?}",
            doc.to_markdown()
        );
        assert!(doc.undo());
        assert!(doc.to_markdown().contains("![示例](./assets/pic.png)"));

        // 4. Caret at end of paragraph above image detects adjacent image block for Delete too
        let p1_end = doc.textblock_end(1);
        doc.set_text_selection(p1_end, p1_end);
        let next_img = doc.adjacent_image_block(true);
        assert!(
            next_img.is_some(),
            "caret above image should detect image block"
        );
        assert!(doc.delete_forward());
        assert!(
            !doc.to_markdown().contains("pic.png"),
            "delete before image should delete it: {:?}",
            doc.to_markdown()
        );

        // 5. Select All (Ctrl+A) + Copy (Ctrl+C) + Paste (Ctrl+V) preserves images cleanly
        let mut img_doc = ProseEngine::from_markdown("# 封面\n");
        assert!(img_doc.insert_image("C:/Users/demo/images/test.png", "示例图"));
        assert!(img_doc.select_all());
        let copied = img_doc.selected_markdown();
        assert!(
            copied.contains("![示例图](C:/Users/demo/images/test.png)"),
            "Ctrl+A copy must include image markdown: {copied:?}"
        );
        // Paste into an empty document
        let mut target_empty = ProseEngine::from_markdown("");
        assert!(target_empty.paste_text(&copied));
        assert!(
            target_empty
                .to_markdown()
                .contains("![示例图](C:/Users/demo/images/test.png)"),
            "paste into empty doc lost image: {:?}",
            target_empty.to_markdown()
        );
        // Paste over an AllSelection in a non-empty document
        let mut target_all = ProseEngine::from_markdown("旧内容\n");
        assert!(target_all.select_all());
        assert!(target_all.paste_text(&copied));
        assert!(
            target_all
                .to_markdown()
                .contains("![示例图](C:/Users/demo/images/test.png)"),
            "paste over Ctrl+A lost image: {:?}",
            target_all.to_markdown()
        );
        // Copy & paste a document containing ONLY an image
        let mut solo = ProseEngine::from_markdown("");
        assert!(solo.insert_image("./assets/only.png", ""));
        assert!(solo.select_all());
        let solo_md = solo.selected_markdown();
        assert!(
            solo_md.contains("![](./assets/only.png)"),
            "solo image Ctrl+A copy failed: {solo_md:?}"
        );
        let mut solo_dest = ProseEngine::from_markdown("段落文字\n");
        let end = solo_dest.textblock_end(1);
        solo_dest.set_text_selection(end, end);
        assert!(solo_dest.paste_text(&solo_md));
        assert!(
            solo_dest.to_markdown().contains("![](./assets/only.png)"),
            "pasting solo image markdown into text doc failed: {:?}",
            solo_dest.to_markdown()
        );

        // 6. Image alignment & width round-trip cleanly through GFM HTML and revert to pure Markdown
        let mut aligned = ProseEngine::from_markdown("");
        assert!(aligned.insert_image("./assets/fig.png", "结构图"));
        assert!(aligned.set_image_align(1, Some("center")));
        assert!(aligned.set_image_width(1, Some(480)));
        let md_html = aligned.to_markdown();
        assert!(
            md_html.contains("<p align=\"center\"><img src=\"./assets/fig.png\" alt=\"结构图\" width=\"480\" /></p>"),
            "aligned/resized image markdown={md_html:?}"
        );
        let reparsed = ProseEngine::from_markdown(&md_html);
        let img_node = reparsed.doc().child(0).child(0);
        assert_eq!(img_node.ty().name(), "image");
        assert_eq!(
            img_node.attrs().get("align").and_then(Value::as_str),
            Some("center")
        );
        assert_eq!(
            img_node.attrs().get("width").and_then(Value::as_u64),
            Some(480)
        );
        // Resetting back to default left + auto width returns to pure Markdown `![...](...)`
        assert!(aligned.set_image_align(1, None));
        assert!(aligned.set_image_width(1, None));
        assert!(
            aligned
                .to_markdown()
                .contains("![结构图](./assets/fig.png)"),
            "default align/width should stay pure markdown: {:?}",
            aligned.to_markdown()
        );
    }

    #[test]
    fn inline_ai_commit_and_ghost_ink_are_isolated_single_undo() {
        let original = "第一段原始文字。\n\n第二段保留内容。\n";
        let mut eng = ProseEngine::from_markdown(original);
        assert_eq!(eng.top_block_index_at(2), Some(0));

        // Detached preview parsing never mutates the live document
        let preview = eng.parse_markdown_preview("- 要点一\n- 要点二").unwrap();
        assert_eq!(preview.child_count(), 1);
        assert_eq!(eng.to_markdown().trim(), original.trim());

        // Atomic block replacement commits cleanly and rolls back in ONE undo
        assert_eq!(
            eng.replace_top_block_with_markdown(0, "**优化后的第一段。**"),
            Some(0)
        );
        assert!(eng.to_markdown().contains("**优化后的第一段。**"));
        assert!(eng.undo());
        assert_eq!(eng.to_markdown().trim(), original.trim());

        // Atomic insert after block + Ghost Ink single-undo
        assert_eq!(eng.insert_markdown_after_block(0, "> 补充引用"), Some(1));
        assert!(eng.to_markdown().contains("> 补充引用"));
        assert!(eng.undo());
        assert_eq!(eng.to_markdown().trim(), original.trim());

        let end0 = eng.textblock_end(1);
        assert!(eng.insert_ghost_ink_at(end0, "这是续写的句子。"));
        assert!(
            eng.to_markdown()
                .contains("第一段原始文字。这是续写的句子。")
        );
        assert!(eng.undo());
        assert_eq!(eng.to_markdown().trim(), original.trim());
    }

    #[test]
    fn visual_search_ignores_hidden_urls_matches_unescaped_text_and_undoes_once() {
        let md = "访问 [官网链接](https://secret-url.example) 并查看 a\\_b 和 **本地**优先。\n";
        let mut eng = ProseEngine::from_markdown(md);
        let search = crate::search::Search::default();

        // Hidden link URL is NOT matched in visual mode.
        assert!(
            eng.find_visual_matches(&search, "secret-url")
                .unwrap()
                .is_empty()
        );
        // Escaped underscore `a\_b` IS matched as visible `a_b`.
        let u_matches = eng.find_visual_matches(&search, "a_b").unwrap();
        assert_eq!(u_matches.len(), 1);
        // Cross-mark bold text `**本地**优先` IS matched as visible `本地优先`.
        let bold_matches = eng.find_visual_matches(&search, "本地优先").unwrap();
        assert_eq!(bold_matches.len(), 1);

        // Visual replace commits in ONE undoable step and preserves link URL untouched.
        assert!(eng.replace_visual_matches(&bold_matches, "原生极速"));
        let after = eng.to_markdown();
        assert!(after.contains("https://secret-url.example"));
        assert!(after.contains("原生极速"));
        assert!(eng.undo());
        assert!(eng.to_markdown().contains("本地"));
    }

    #[test]
    fn backspace_and_caret_step_cleanly_in_paragraph_with_hard_break_and_inline_image() {
        let mut eng = ProseEngine::from_markdown("Line 1\\\nLine 2");
        let end = eng.doc().child(0).content().size() + 1;
        eng.set_text_selection(end, end);
        // Backspace at the end must delete only '2', never the entire paragraph!
        assert!(eng.delete_backward());
        assert_eq!(eng.doc().text_content(), "Line 1\nLine ");
        assert_eq!(eng.doc().child(0).child_count(), 3);

        let before_hb = 1 + "Line 1".len();
        eng.set_text_selection(before_hb, before_hb);
        assert!(eng.move_horizontal(true, false));
        assert_eq!(eng.selection().head(), before_hb + 1);
        assert!(eng.move_horizontal(false, false));
        assert_eq!(eng.selection().head(), before_hb);

        let mut with_img = ProseEngine::from_markdown("See ![a](x.png) [[NoteOne]] and[^fn1]!");
        let end_img = with_img.doc().child(0).content().size() + 1;
        with_img.set_text_selection(end_img, end_img);
        assert!(with_img.delete_backward());
        assert!(with_img.doc().text_content().contains("NoteOne"));
        let wiki_pos = 1 + "See ".len() + 1 + " [[No".len();
        assert_eq!(with_img.wikilink_at(wiki_pos).as_deref(), Some("NoteOne"));
        let fn_pos = 1 + "See ".len() + 1 + " [[NoteOne]] and[^f".len();
        assert_eq!(with_img.footnote_at(fn_pos).as_deref(), Some("fn1"));

        // Non-ASCII inline HTML comment inside styled span parses safely with textStyle active.
        let styled = ProseEngine::from_markdown("<span style=\"color:red\">前 <!--注--> 后</span>");
        assert!(styled.doc().text_content().contains("前"));
        assert!(styled.doc().text_content().contains("后"));
    }

    #[test]
    fn preedit_cancel_restores_selection_paste_cancels_preedit_and_snapshots_exclude_preedit() {
        let mut eng = ProseEngine::from_markdown("hello world");
        eng.set_text_selection(1, 6); // "hello"
        eng.set_preedit("ni");
        assert_eq!(eng.snapshot_markdown().trim(), "hello world");
        eng.set_preedit("nihao");
        assert_eq!(eng.snapshot_markdown().trim(), "hello world");
        eng.cancel_preedit();
        assert_eq!(eng.doc().text_content(), "hello world");
        assert_eq!(eng.selection().from(), 1);
        assert_eq!(eng.selection().to(), 6);

        eng.set_preedit("ni");
        assert!(eng.commit_preedit("你好"));
        assert_eq!(eng.doc().text_content(), "你好 world");
        assert!(eng.undo());
        assert_eq!(eng.doc().text_content(), "hello world");

        let end = eng.doc().child(0).content().size() + 1;
        eng.set_text_selection(end, end);
        eng.set_preedit("pinyin");
        assert_eq!(eng.snapshot_markdown().trim(), "hello world");
        assert!(eng.paste_text("!"));
        assert_eq!(eng.doc().text_content(), "hello world!");
        assert!(!eng.to_markdown().contains("pinyin"));

        // Single-paragraph AllSelection + preedit cancel / commit / undo must not corrupt blocks.
        let mut all_eng = ProseEngine::from_markdown("hello world");
        assert!(all_eng.select_all());
        all_eng.set_preedit("ni");
        assert_eq!(all_eng.snapshot_markdown().trim(), "hello world");
        all_eng.cancel_preedit();
        assert_eq!(all_eng.doc().child_count(), 1);
        assert_eq!(all_eng.doc().text_content(), "hello world");
        all_eng.set_preedit("ni");
        assert!(all_eng.commit_preedit("你好"));
        assert_eq!(all_eng.doc().text_content(), "你好");
        assert!(all_eng.undo());
        assert_eq!(all_eng.doc().text_content(), "hello world");

        // Commands during active preedit cancel preedit and do not freeze write_markdown().
        let mut cmd_eng = ProseEngine::from_markdown("abc");
        cmd_eng.set_text_selection(4, 4);
        cmd_eng.set_preedit("xyz");
        assert!(cmd_eng.insert_image("./a.png", "a"));
        assert!(cmd_eng.to_markdown().contains("![a](./a.png)"));
        assert!(!cmd_eng.to_markdown().contains("xyz"));
    }
}
