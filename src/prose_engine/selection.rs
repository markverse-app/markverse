//! Selection management, caret navigation, slash triggers, and visual search/replace.

use super::ProseEngine;
use crate::rich_editor::{
    model::{Node, utf16_len},
    state::{AllSelection, Selection, TextSelection, TransactionOrigin},
    tables::{CellSelection, cell_around},
};
use unicode_segmentation::UnicodeSegmentation;

impl ProseEngine {
    /// Set a text selection between two ProseMirror document positions without
    /// triggering leave-commit heuristics (used internally).
    pub(super) fn set_text_selection_raw(&mut self, anchor: usize, head: usize) -> bool {
        let max = self.state.doc().content().size();
        let a = anchor.min(max);
        let h = head.min(max);
        let cur = self.state.selection();
        if cur.as_text().is_some() && cur.anchor() == a && cur.head() == h {
            return true;
        }
        let sel = TextSelection::create(self.state.doc(), a, Some(h));
        let mut tr = self.state.tr();
        tr.set_selection(sel);
        self.apply(tr)
    }

    /// Set a text selection between two ProseMirror document positions.
    /// Keeps character-level [`TextSelection`] even across table cells so
    /// dragging across cells highlights exact text rather than whole cell blocks.
    /// Automatically commits any enclosing non-empty auto-paired inline Markdown
    /// span when the selection leaves it (key- and mouse-independent).
    pub fn set_text_selection(&mut self, anchor: usize, head: usize) -> bool {
        let (a, h) = self
            .try_commit_auto_pair_on_leave(anchor, head)
            .unwrap_or((anchor, head));
        self.set_text_selection_raw(a, h)
    }

    /// Whether the current selection is a non-empty [`TextSelection`] spanning
    /// across two different cells of the same table.
    pub(super) fn is_cross_cell_text_selection(&self) -> bool {
        let sel = self.state.selection();
        if sel.empty() || sel.as_text().is_none() {
            return false;
        }
        let doc = self.state.doc();
        let (Ok(from), Ok(to)) = (doc.resolve(sel.from()), doc.resolve(sel.to())) else {
            return false;
        };
        let (Some(a), Some(b)) = (cell_around(&from), cell_around(&to)) else {
            return false;
        };
        a.pos != b.pos && self.table_pos_at(sel.from()) == self.table_pos_at(sel.to())
    }

    /// Exact selected text for a cross-cell [`TextSelection`] within one table:
    /// cells in the same row are separated by `\t`, rows by `\n`.
    pub(super) fn cross_cell_selected_text(&self) -> Option<String> {
        if !self.is_cross_cell_text_selection() {
            return None;
        }
        let sel = self.state.selection();
        let (from, to) = (sel.from(), sel.to());
        let doc = self.state.doc();
        let table_pos = self.table_pos_at(from)?;
        let table = doc.node_at(table_pos)?;
        let mut rows_out = Vec::new();
        let mut rpos = table_pos + 1;
        for r_idx in 0..table.child_count() {
            let row = table.child(r_idx);
            let r_sz = row.node_size();
            let mut cols_out = Vec::new();
            let mut cpos = rpos + 1;
            for c_idx in 0..row.child_count() {
                let cell = row.child(c_idx);
                let c_sz = cell.node_size();
                let c_start = cpos + 1;
                let c_end = cpos + c_sz - 1;
                let lo = from.max(c_start);
                let hi = to.min(c_end);
                if lo <= hi && from < c_end && to > c_start {
                    cols_out.push(doc.text_between(lo, hi, Some("\n"), None));
                }
                cpos += c_sz;
            }
            if !cols_out.is_empty() {
                rows_out.push(cols_out.join("\t"));
            }
            rpos += r_sz;
        }
        Some(rows_out.join("\n"))
    }

    /// Safely delete (and optionally replace) a cross-cell [`TextSelection`]
    /// inside a table without removing cell/row boundaries.
    pub(super) fn delete_cross_cell_text_selection(&mut self, insert: Option<&str>) -> bool {
        let sel = self.state.selection();
        let (from, to) = (sel.from(), sel.to());
        let doc = self.state.doc();
        let Some(table_pos) = self.table_pos_at(from) else {
            return false;
        };
        let Some(table) = doc.node_at(table_pos) else {
            return false;
        };
        // Collect overlapping character ranges inside each cell textblock.
        let mut ranges: Vec<(usize, usize)> = Vec::new();
        let mut rpos = table_pos + 1;
        for r_idx in 0..table.child_count() {
            let row = table.child(r_idx);
            let r_sz = row.node_size();
            let mut cpos = rpos + 1;
            for c_idx in 0..row.child_count() {
                let cell = row.child(c_idx);
                let c_sz = cell.node_size();
                let mut ipos = cpos + 1;
                for k in 0..cell.child_count() {
                    let sub = cell.child(k);
                    let s_sz = sub.node_size();
                    if sub.is_textblock() {
                        let s_start = ipos + 1;
                        let s_end = ipos + s_sz - 1;
                        let lo = from.max(s_start);
                        let hi = to.min(s_end);
                        if lo < hi {
                            ranges.push((lo, hi));
                        }
                    }
                    ipos += s_sz;
                }
                cpos += c_sz;
            }
            rpos += r_sz;
        }
        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::Input);
        for (lo, hi) in ranges.into_iter().rev() {
            let _ = tr.delete(lo, hi);
        }
        let caret = from.min(tr.doc().content().size());
        if let Some(text) = insert
            && !text.is_empty()
        {
            let _ = tr.insert_text(text, Some(caret), Some(caret));
        } else {
            let collapsed = TextSelection::create(tr.doc(), caret, None);
            tr.set_selection(collapsed);
        }
        self.apply(tr)
    }

    /// Document position of the true selection anchor. For a [`CellSelection`],
    /// returns a position inside the anchor cell rather than the head cell's
    /// start (since `CellSelection::anchor()` points into the head cell).
    pub fn selection_anchor_pos(&self) -> usize {
        let sel = self.state.selection();
        if let Some(cells) = sel.as_custom::<CellSelection>() {
            return cells.anchor_cell().pos + 1;
        }
        sel.anchor()
    }

    pub fn select_all(&mut self) -> bool {
        let mut tr = self.state.tr();
        tr.set_selection(AllSelection::new(self.state.doc()).into());
        self.apply(tr)
    }

    /// Select an entire table row (0-based `row_idx`, including header row 0) as a
    /// [`CellSelection`] so it can be highlighted, copied with formatting, or deleted.
    pub fn select_table_row(&mut self, table_pos: usize, row_idx: usize) -> bool {
        self.select_table_row_range(table_pos, row_idx, row_idx)
    }

    /// Select a contiguous range of table rows (`anchor_row..=head_row` or reversed)
    /// as a [`CellSelection`], preserving `anchor_row` for subsequent Shift+Clicks.
    pub fn select_table_row_range(
        &mut self,
        table_pos: usize,
        anchor_row: usize,
        head_row: usize,
    ) -> bool {
        let doc = self.state.doc().clone();
        let Some(table) = doc.node_at(table_pos) else {
            return false;
        };
        if table.ty().name() != "table" {
            return false;
        }
        let map = crate::rich_editor::tables::TableMap::get(&table);
        if anchor_row >= map.height || head_row >= map.height || map.width == 0 {
            return false;
        }
        let table_start = table_pos + 1;
        let (anchor_pos, head_pos) = if anchor_row <= head_row {
            (
                table_start + map.map[anchor_row * map.width],
                table_start + map.map[(head_row + 1) * map.width - 1],
            )
        } else {
            (
                table_start + map.map[(anchor_row + 1) * map.width - 1],
                table_start + map.map[head_row * map.width],
            )
        };
        let (Ok(anchor), Ok(head)) = (doc.resolve(anchor_pos), doc.resolve(head_pos)) else {
            return false;
        };
        let Some(sel) = CellSelection::row_selection(anchor, head) else {
            return false;
        };
        let mut tr = self.state.tr();
        tr.set_selection(sel.into());
        self.apply(tr)
    }

    /// Select an entire table column (0-based `col_idx`, from header to last row) as a
    /// [`CellSelection`] so it can be highlighted, copied with formatting, or deleted.
    pub fn select_table_col(&mut self, table_pos: usize, col_idx: usize) -> bool {
        self.select_table_col_range(table_pos, col_idx, col_idx)
    }

    /// Select a contiguous range of table columns (`anchor_col..=head_col` or reversed)
    /// as a [`CellSelection`], preserving `anchor_col` for subsequent Shift+Clicks.
    pub fn select_table_col_range(
        &mut self,
        table_pos: usize,
        anchor_col: usize,
        head_col: usize,
    ) -> bool {
        let doc = self.state.doc().clone();
        let Some(table) = doc.node_at(table_pos) else {
            return false;
        };
        if table.ty().name() != "table" {
            return false;
        }
        let map = crate::rich_editor::tables::TableMap::get(&table);
        if anchor_col >= map.width || head_col >= map.width || map.height == 0 {
            return false;
        }
        let table_start = table_pos + 1;
        let anchor_pos = table_start + map.map[anchor_col];
        let head_pos = table_start + map.map[(map.height - 1) * map.width + head_col];
        let (Ok(anchor), Ok(head)) = (doc.resolve(anchor_pos), doc.resolve(head_pos)) else {
            return false;
        };
        let Some(sel) = CellSelection::col_selection(anchor, head) else {
            return false;
        };
        let mut tr = self.state.tr();
        tr.set_selection(sel.into());
        self.apply(tr)
    }

    /// Anchor row index inside `table_pos` for extending a row selection with Shift+Click.
    pub fn table_selection_anchor_row(&self, table_pos: usize) -> Option<usize> {
        let doc = self.state.doc();
        let table = doc.node_at(table_pos)?;
        if table.ty().name() != "table" {
            return None;
        }
        let table_start = table_pos + 1;
        let map = crate::rich_editor::tables::TableMap::get(&table);
        let sel = self.state.selection();
        if let Some(cells) = sel.as_custom::<CellSelection>() {
            let rel = cells.anchor_cell().pos.checked_sub(table_start)?;
            return map.try_find_cell(rel).map(|r| r.top);
        }
        let rpos = doc.resolve(sel.anchor()).ok()?;
        let cell_pos = cell_around(&rpos)?;
        let rel = cell_pos.pos.checked_sub(table_start)?;
        map.try_find_cell(rel).map(|r| r.top)
    }

    /// Anchor column index inside `table_pos` for extending a column selection with Shift+Click.
    pub fn table_selection_anchor_col(&self, table_pos: usize) -> Option<usize> {
        let doc = self.state.doc();
        let table = doc.node_at(table_pos)?;
        if table.ty().name() != "table" {
            return None;
        }
        let table_start = table_pos + 1;
        let map = crate::rich_editor::tables::TableMap::get(&table);
        let sel = self.state.selection();
        if let Some(cells) = sel.as_custom::<CellSelection>() {
            let rel = cells.anchor_cell().pos.checked_sub(table_start)?;
            return map.try_find_cell(rel).map(|r| r.left);
        }
        let rpos = doc.resolve(sel.anchor()).ok()?;
        let cell_pos = cell_around(&rpos)?;
        let rel = cell_pos.pos.checked_sub(table_start)?;
        map.try_find_cell(rel).map(|r| r.left)
    }

    /// Return the currently selected row indices if a row `CellSelection` is active in `table_pos`.
    pub fn table_selected_rows(&self, table_pos: usize) -> Vec<usize> {
        let Some(cells) = self.state.selection().as_custom::<CellSelection>() else {
            return Vec::new();
        };
        let (_, start, rect) = cells.rect();
        if start != table_pos + 1 || !cells.is_row_selection() {
            return Vec::new();
        }
        (rect.top..rect.bottom).collect()
    }

    /// Return the currently selected column indices if a column `CellSelection` is active in `table_pos`.
    pub fn table_selected_cols(&self, table_pos: usize) -> Vec<usize> {
        let Some(cells) = self.state.selection().as_custom::<CellSelection>() else {
            return Vec::new();
        };
        let (_, start, rect) = cells.rect();
        if start != table_pos + 1 || !cells.is_col_selection() {
            return Vec::new();
        }
        (rect.left..rect.right).collect()
    }

    /// Progressive Select All (MarkText / Typora style):
    /// 1. First press selects the current non-empty textblock (heading, paragraph,
    ///    code block, table cell, etc.).
    /// 2. Second press (or when the current block is already fully selected or
    ///    empty) selects the entire document (`AllSelection`).
    pub fn select_all_progressive(&mut self) -> bool {
        let sel = self.state.selection();
        if let Ok(rpos) = self.state.doc().resolve(sel.head()) {
            let parent = rpos.parent();
            if parent.is_textblock() && parent.content().size() > 0 {
                let block_start = rpos.start(rpos.depth);
                let block_end = rpos.end(rpos.depth);
                if sel.from() != block_start || sel.to() != block_end {
                    return self.set_text_selection(block_start, block_end);
                }
            }
        }
        self.select_all()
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
        if forward && !extend && (self.try_commit_auto_pair_on_step_out() || self.try_exit_mark()) {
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

    pub(super) fn next_caret_pos(&self, pos: usize, max: usize) -> usize {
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

    pub(super) fn prev_caret_pos(&self, pos: usize) -> usize {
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
}

pub(super) fn u16_offset_to_byte(text: &str, u16_offset: usize) -> usize {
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
pub(super) fn text_byte_to_pm_offset(block: &Node, target_byte: usize) -> usize {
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
pub(super) fn pm_offset_to_text_byte(block: &Node, target_pm: usize) -> usize {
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
