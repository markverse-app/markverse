//! Structured Markdown context extraction and atomic batch edit operations (AI / Ghost Ink).

use super::ProseEngine;
use super::selection::pm_offset_to_text_byte;
use crate::rich_editor::{
    formats::DocFormat,
    model::{Fragment, Node},
    state::{Selection, TransactionOrigin},
};
use serde_json::Value;

impl ProseEngine {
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
}
