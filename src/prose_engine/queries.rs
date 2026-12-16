//! Read-only document and selection inspection queries.

use super::ProseEngine;
use super::selection::pm_offset_to_text_byte;
use crate::rich_editor::{
    formats::DocFormat,
    model::Fragment,
    tables::{CellSelection, TableRole, cell_around, table_role},
};
use serde_json::Value;

impl ProseEngine {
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

    /// Extract plain text of the standalone block at `node_pos` (for Copy as Plain Text).
    pub fn block_plain_text_at(&self, node_pos: usize) -> Option<String> {
        let node = self.state.doc().node_at(node_pos)?;
        let text = node.text_content();
        (!text.is_empty()).then_some(text)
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
    /// Return the document position of the top-level block containing the current caret.
    pub fn active_top_block_pos(&self) -> Option<usize> {
        let rpos = self
            .state
            .doc()
            .resolve(self.state.selection().head())
            .ok()?;
        (rpos.depth >= 1).then(|| rpos.before(1))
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

    /// Whether the caret is inside a collapsible raw/preview block (`html`, `frontmatter`,
    /// `math` code block, `mermaid` diagram block, or a standalone `$...$` math paragraph)
    /// that collapses back to its rendered preview when clicking outside.
    pub fn in_raw_block(&self) -> bool {
        self.state
            .doc()
            .resolve(self.state.selection().head())
            .is_ok_and(|rpos| {
                let p = rpos.parent();
                if p.ty().name() == "codeBlock" {
                    if p.attrs().get("raw").and_then(Value::as_str).is_some() {
                        return true;
                    }
                    if p.attrs()
                        .get("language")
                        .and_then(Value::as_str)
                        .is_some_and(|l| l.eq_ignore_ascii_case("mermaid"))
                    {
                        return true;
                    }
                }
                if p.ty().name() == "paragraph" {
                    let text = p.text_content();
                    let trimmed = text.trim();
                    if trimmed.len() >= 3 && trimmed.starts_with('$') && trimmed.ends_with('$') {
                        return true;
                    }
                }
                false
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

    /// Document position of the enclosing `table` node, if `pos` is inside one.
    pub fn table_pos_at(&self, pos: usize) -> Option<usize> {
        let size = self.state.doc().content().size();
        let rpos = self.state.doc().resolve(pos.min(size)).ok()?;
        for d in (1..=rpos.depth).rev() {
            if table_role(rpos.node(d).ty()) == Some(TableRole::Table) {
                return Some(rpos.before(d));
            }
        }
        None
    }

    /// Document position of the enclosing `table` node, if the caret is inside one.
    pub fn active_table_pos(&self) -> Option<usize> {
        self.table_pos_at(self.state.selection().head())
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
    ///
    /// Scans the selected range when non-empty (so selecting a link from its
    /// very first character—such as a bare URL at the start of a heading or
    /// paragraph where `resolve(from).marks()` is empty because `link` is
    /// non-inclusive—still detects the link and enables "Remove link").
    pub fn active_link_href(&self) -> Option<String> {
        let extract_href = |marks: &[crate::rich_editor::model::Mark]| -> Option<String> {
            marks
                .iter()
                .find(|m| m.ty().name() == "link")
                .and_then(|m| m.attrs().get("href"))
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        let doc = self.state.doc();
        let sel = self.state.selection();
        if !sel.empty() {
            let mut found = None;
            doc.nodes_between(sel.from(), sel.to(), &mut |node, _, _, _| {
                if found.is_some() {
                    return false;
                }
                if let Some(href) = extract_href(node.marks()) {
                    found = Some(href);
                    return false;
                }
                true
            });
            if found.is_some() {
                return found;
            }
        }
        let rpos = doc.resolve(sel.from()).ok()?;
        let marks = rpos.marks();
        if let Some(href) = extract_href(&marks) {
            return Some(href);
        }
        rpos.node_after().and_then(|n| extract_href(n.marks()))
    }

    /// Return `(start, end, text, href)` covering the entire contiguous link run
    /// around the current caret or selection, so editing/unlinking never requires
    /// manually drag-selecting the exact link boundaries.
    pub fn active_link_info(&self) -> Option<(usize, usize, String, String)> {
        let href = self.active_link_href()?;
        let doc = self.state.doc();
        let sel = self.state.selection();
        let rpos = doc.resolve(sel.from()).ok()?;
        if !rpos.parent().inline_content() {
            return None;
        }
        let parent = rpos.parent();
        let block_start = rpos.start(rpos.depth);
        let mut cursor = block_start;
        let mut run_start: Option<usize> = None;
        let mut run_end = block_start;
        let mut run_text = String::new();
        let sel_from = sel.from();
        let sel_to = sel.to();

        for i in 0..parent.child_count() {
            let child = parent.child(i);
            let child_start = cursor;
            let child_end = cursor + child.node_size();
            cursor = child_end;

            let matches_href = child.marks().iter().any(|m| {
                m.ty().name() == "link"
                    && m.attrs()
                        .get("href")
                        .and_then(Value::as_str)
                        .is_some_and(|h| h == href)
            });

            if matches_href {
                if run_start.is_none() {
                    run_start = Some(child_start);
                    run_text.clear();
                }
                run_end = child_end;
                run_text.push_str(&child.text_content());
            } else if let Some(rs) = run_start.take() {
                let touches = if sel_from == sel_to {
                    sel_from >= rs && sel_from <= run_end
                } else {
                    sel_from < run_end && sel_to > rs
                };
                if touches {
                    return Some((rs, run_end, run_text, href));
                }
                run_text.clear();
            }
        }
        if let Some(rs) = run_start {
            let touches = if sel_from == sel_to {
                sel_from >= rs && sel_from <= run_end
            } else {
                sel_from < run_end && sel_to > rs
            };
            if touches {
                return Some((rs, run_end, run_text, href));
            }
        }
        None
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
}
