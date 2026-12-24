//! Clipboard copy/paste, HTML/Markdown/TSV serialization, and LaTeX delimiter normalization.

use super::ProseEngine;
use crate::rich_editor::{
    formats::{DocFormat, DomParser, ParseOptions, fragment_to_html},
    model::{Fragment, Node, Slice},
    state::{Selection, TransactionOrigin},
    tables::CellSelection,
};
use serde_json::{Value, json};

impl ProseEngine {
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
        let is_bare_url = (trimmed.starts_with("https://") || trimmed.starts_with("http://"))
            && !trimmed.contains(char::is_whitespace);
        if is_bare_url && !self.in_code_block() {
            if !sel_empty {
                return self.run_command("setLink", json!({ "href": trimmed }));
            }
            if !self.is_mark_active("code")
                && let Some(link_ty) = self.state.schema().mark_type("link")
                && let Ok(link_mark) = link_ty.create(Some(
                    [("href".to_owned(), Value::String(trimmed.to_owned()))]
                        .into_iter()
                        .collect(),
                ))
            {
                let from = self.state.selection().from();
                let mut tr = self.state.tr();
                tr.set_origin(TransactionOrigin::Paste);
                tr.set_meta(
                    crate::rich_editor::extensions::link::PREVENT_AUTOLINK,
                    Value::Bool(true),
                );
                tr.insert_text(trimmed, Some(from), Some(from));
                let to = from + trimmed.encode_utf16().count();
                let _ = tr.add_mark(from, to, link_mark);
                // Keep typing right after the pasted URL outside the link mark.
                tr.set_stored_marks(Some(Vec::new()));
                return self.apply(tr);
            }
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
    /// Plain text inside the current selection (for link label / search).
    pub fn selected_text(&self) -> String {
        let sel = self.state.selection();
        if let Some(cells) = sel.as_custom::<CellSelection>() {
            let table = cells.table();
            let (map, _, rect) = cells.rect();
            let mut seen = std::collections::HashSet::new();
            let mut rows = Vec::new();
            for row in rect.top..rect.bottom {
                let mut cols = Vec::new();
                for col in rect.left..rect.right {
                    let pos = map.map[row * map.width + col];
                    if !seen.insert(pos) {
                        continue;
                    }
                    if let Some(cell) = table.node_at(pos) {
                        cols.push(cell.text_content());
                    }
                }
                rows.push(cols.join("\t"));
            }
            return rows.join("\n");
        }
        if let Some(cross) = self.cross_cell_selected_text() {
            return cross;
        }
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
        if self.is_cross_cell_text_selection() {
            return self.delete_cross_cell_text_selection(Some(&normalized));
        }
        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::Paste);
        tr.set_meta(
            crate::rich_editor::extensions::link::PREVENT_AUTOLINK,
            Value::Bool(true),
        );
        if !self.in_code_block()
            && normalized.contains('\n')
            && let Some(para_ty) = self.state.schema().node_type("paragraph")
        {
            let schema = self.state.schema();
            let mut paragraphs = Vec::new();
            for line in normalized.split('\n') {
                let content = if line.is_empty() {
                    Fragment::empty()
                } else {
                    Fragment::from(schema.text(line, vec![]))
                };
                if let Ok(p) = para_ty.create_checked(None, content, vec![]) {
                    paragraphs.push(p);
                }
            }
            if !paragraphs.is_empty() {
                let slice = Slice::new(Fragment::from(paragraphs), 1, 1);
                tr.replace_selection(slice);
                return self.apply(tr);
            }
        }
        tr.insert_text(&normalized, None, None);
        self.apply(tr)
    }

    /// Serialize a single table cell's inner content as inline Markdown for pipe-table rows,
    /// preserving inline formatting (`**bold**`, `*italic*`, `` `code` ``, links, math, etc.).
    fn serialize_cell_inline_markdown(&self, cell: &Node) -> String {
        let schema = self.state.schema();
        let mut parts = Vec::new();
        for i in 0..cell.child_count() {
            let child = cell.child(i).clone();
            let rendered = schema
                .top_node_type()
                .create_checked(None, Fragment::from(child.clone()), vec![])
                .ok()
                .and_then(|tmp| self.markdown.serialize(&tmp).ok())
                .unwrap_or_else(|| child.text_content());
            let trimmed = rendered.trim_matches(['\r', '\n']);
            if !trimmed.is_empty() {
                parts.push(trimmed.replace("\r\n", "<br>").replace('\n', "<br>"));
            }
        }
        let joined = parts.join("<br>");
        // Escape unescaped `|` so pipe-table cells stay structurally valid in GFM.
        let mut out = String::with_capacity(joined.len());
        let mut prev_backslash = false;
        for ch in joined.chars() {
            if ch == '|' && !prev_backslash {
                out.push_str("\\|");
            } else {
                out.push(ch);
            }
            prev_backslash = ch == '\\' && !prev_backslash;
        }
        out
    }

    /// Rich GFM Markdown for the current selection (for Copy / Cut so headings,
    /// bold/italic/code/links, tables, lists and code blocks survive copy-paste!).
    pub fn selected_markdown(&self) -> String {
        let sel = self.state.selection();
        if let Some(cells) = sel.as_custom::<CellSelection>() {
            let (map, _, rect) = cells.rect();
            if rect.top == 0 {
                let slice = cells.cells_content();
                let schema = self.state.schema();
                let first_name = slice
                    .content
                    .first_child()
                    .map(|c| c.ty().name())
                    .unwrap_or("");
                let fragment = if first_name == "tableRow" {
                    schema
                        .node_type("table")
                        .and_then(|ty| ty.create_checked(None, slice.content.clone(), vec![]).ok())
                        .map(Fragment::from)
                } else {
                    Some(slice.content.clone())
                };
                if let Some(fragment) = fragment
                    && let Ok(temp_doc) =
                        schema
                            .top_node_type()
                            .create_checked(None, fragment, vec![])
                    && let Ok(md) = self.markdown.serialize(&temp_doc)
                    && !md.trim_start().starts_with("<table")
                {
                    return md;
                }
            }
            // Body-row or partial CellSelection: emit formatted Markdown pipe rows
            // preserving all inline formatting (`**bold**`, `` `code` ``, links, etc.).
            let table = cells.table();
            let mut seen = std::collections::HashSet::new();
            let mut lines = Vec::new();
            for row in rect.top..rect.bottom {
                let mut cols = Vec::new();
                for col in rect.left..rect.right {
                    let pos = map.map[row * map.width + col];
                    if !seen.insert(pos) {
                        continue;
                    }
                    if let Some(cell) = table.node_at(pos) {
                        cols.push(self.serialize_cell_inline_markdown(&cell));
                    }
                }
                if !cols.is_empty() {
                    lines.push(format!("| {} |", cols.join(" | ")));
                }
            }
            if !lines.is_empty() {
                return lines.join("\n");
            }
            return self.selected_text();
        }
        if let Some(cross) = self.cross_cell_selected_text() {
            return cross;
        }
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
        let fragment = if let Some(cells) = sel.as_custom::<CellSelection>() {
            let slice = cells.cells_content();
            let first_name = slice
                .content
                .first_child()
                .map(|c| c.ty().name())
                .unwrap_or("");
            if first_name == "tableRow" {
                self.state
                    .schema()
                    .node_type("table")
                    .and_then(|ty| ty.create_checked(None, slice.content.clone(), vec![]).ok())
                    .map(Fragment::from)
                    .unwrap_or(slice.content)
            } else {
                slice.content
            }
        } else if sel.empty() || (sel.from() <= 1 && sel.to() >= doc_size.saturating_sub(1)) {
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

    /// Collect `(rows_indices, cols_indices)` for a non-contiguous row or column selection.
    fn table_multi_grid(
        &self,
        table_pos: usize,
        is_row: bool,
        indices: &[usize],
    ) -> Option<(Node, Vec<usize>, Vec<usize>)> {
        let table = self.state.doc().node_at(table_pos)?;
        if table.ty().name() != "table" || table.child_count() == 0 {
            return None;
        }
        let row_count = table.child_count();
        let col_count = table.child(0).child_count();
        if col_count == 0 {
            return None;
        }
        let mut sorted: Vec<usize> = indices.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        let (rows, cols) = if is_row {
            let rows: Vec<usize> = sorted.into_iter().filter(|&r| r < row_count).collect();
            let cols: Vec<usize> = (0..col_count).collect();
            (rows, cols)
        } else {
            let rows: Vec<usize> = (0..row_count).collect();
            let cols: Vec<usize> = sorted.into_iter().filter(|&c| c < col_count).collect();
            (rows, cols)
        };
        if rows.is_empty() || cols.is_empty() {
            return None;
        }
        Some((table, rows, cols))
    }

    /// Formatted GFM Markdown for a non-contiguous multi-row or multi-column table selection.
    pub fn table_multi_markdown(
        &self,
        table_pos: usize,
        is_row: bool,
        indices: &[usize],
    ) -> String {
        let Some((table, rows, cols)) = self.table_multi_grid(table_pos, is_row, indices) else {
            return String::new();
        };
        let mut lines = Vec::new();
        let includes_header = rows.first() == Some(&0);
        for (i, &r_idx) in rows.iter().enumerate() {
            let row = table.child(r_idx);
            let mut cells = Vec::with_capacity(cols.len());
            for &c_idx in &cols {
                if c_idx < row.child_count() {
                    cells.push(self.serialize_cell_inline_markdown(row.child(c_idx)));
                } else {
                    cells.push(String::new());
                }
            }
            lines.push(format!("| {} |", cells.join(" | ")));
            if i == 0 && includes_header {
                let mut seps = Vec::with_capacity(cols.len());
                for &c_idx in &cols {
                    let align = (c_idx < row.child_count())
                        .then(|| {
                            let cell = row.child(c_idx);
                            cell.attrs()
                                .get("align")
                                .and_then(Value::as_str)
                                .or_else(|| {
                                    (cell.child_count() > 0)
                                        .then(|| {
                                            cell.child(0)
                                                .attrs()
                                                .get("textAlign")
                                                .and_then(Value::as_str)
                                        })
                                        .flatten()
                                })
                        })
                        .flatten();
                    seps.push(match align {
                        Some("left") => ":---",
                        Some("center") => ":---:",
                        Some("right") => "---:",
                        _ => "---",
                    });
                }
                lines.push(format!("| {} |", seps.join(" | ")));
            }
        }
        lines.join("\n")
    }

    /// Semantic HTML `<table>` for a non-contiguous multi-row or multi-column table selection.
    pub fn table_multi_html(&self, table_pos: usize, is_row: bool, indices: &[usize]) -> String {
        let Some((table, rows, cols)) = self.table_multi_grid(table_pos, is_row, indices) else {
            return String::new();
        };
        let schema = self.state.schema();
        let (Some(table_ty), Some(row_ty)) =
            (schema.node_type("table"), schema.node_type("tableRow"))
        else {
            return String::new();
        };
        let mut row_nodes = Vec::with_capacity(rows.len());
        for &r_idx in &rows {
            let row = table.child(r_idx);
            let mut cell_nodes = Vec::with_capacity(cols.len());
            for &c_idx in &cols {
                if c_idx < row.child_count() {
                    cell_nodes.push(row.child(c_idx).clone());
                }
            }
            if let Ok(r_node) = row_ty.create_checked(None, Fragment::from(cell_nodes), vec![]) {
                row_nodes.push(r_node);
            }
        }
        if row_nodes.is_empty() {
            return String::new();
        }
        let Ok(sub_table) = table_ty.create_checked(None, Fragment::from(row_nodes), vec![]) else {
            return String::new();
        };
        fragment_to_html(&Fragment::from(sub_table), schema)
    }

    /// Plain TSV text for a non-contiguous multi-row or multi-column table selection.
    pub fn table_multi_text(&self, table_pos: usize, is_row: bool, indices: &[usize]) -> String {
        let Some((table, rows, cols)) = self.table_multi_grid(table_pos, is_row, indices) else {
            return String::new();
        };
        let mut lines = Vec::with_capacity(rows.len());
        for &r_idx in &rows {
            let row = table.child(r_idx);
            let mut cells = Vec::with_capacity(cols.len());
            for &c_idx in &cols {
                if c_idx < row.child_count() {
                    cells.push(row.child(c_idx).text_content());
                } else {
                    cells.push(String::new());
                }
            }
            lines.push(cells.join("\t"));
        }
        lines.join("\n")
    }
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
