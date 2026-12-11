//! Keyboard dispatch, text insertion, and deletion commands.

use super::ProseEngine;
use super::selection::{pm_offset_to_text_byte, text_byte_to_pm_offset};
use crate::rich_editor::{
    model::{Fragment, Node},
    state::{KeyEvent, Selection, TextSelection, Transaction, TransactionOrigin},
    tables::CellSelection,
};
use serde_json::Value;

impl ProseEngine {
    /// Dispatch a ProseMirror key event (e.g. `KeyEvent::new("Enter")`, `Shift+Tab`, etc.).
    pub fn handle_key_event(&mut self, event: &KeyEvent) -> bool {
        self.cancel_preedit();
        if event.key == "Enter"
            && !event.shift
            && !event.ctrl
            && !event.alt
            && !event.meta
            && !event.mod_key
            && self.try_enter_horizontal_rule()
        {
            return true;
        }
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

    /// Convert a paragraph containing only a thematic-break marker (`---`, `___`,
    /// `***`, `—-`, or 3+ repeated `-`/`_`/`*`) into a `horizontalRule` followed
    /// by a fresh paragraph when the user presses Enter.
    fn try_enter_horizontal_rule(&mut self) -> bool {
        let sel = self.state.selection();
        if !sel.empty() {
            return false;
        }
        let head = sel.head();
        let Ok(rpos) = self.state.doc().resolve(head) else {
            return false;
        };
        if rpos.depth < 1 || rpos.parent().ty().name() != "paragraph" || head < rpos.end(rpos.depth)
        {
            return false;
        }
        let text = rpos.parent().text_content();
        let trimmed = text.trim();
        let is_rule = trimmed == "\u{2014}-"
            || (trimmed.len() >= 3
                && (trimmed.bytes().all(|b| b == b'-')
                    || trimmed.bytes().all(|b| b == b'_')
                    || trimmed.bytes().all(|b| b == b'*')));
        if !is_rule {
            return false;
        }
        let schema = self.state.schema();
        let (Some(hr_ty), Some(para_ty)) = (
            schema.node_type("horizontalRule"),
            schema.node_type("paragraph"),
        ) else {
            return false;
        };
        let parent_depth = rpos.depth - 1;
        let idx = rpos.index(parent_depth);
        if !rpos
            .node(parent_depth)
            .can_replace_with(idx, idx + 1, &hr_ty, None)
        {
            return false;
        }
        let (Ok(hr), Ok(para)) = (
            hr_ty.create(None, Fragment::empty(), vec![]),
            para_ty.create(None, Fragment::empty(), vec![]),
        ) else {
            return false;
        };
        let from = rpos.before(rpos.depth);
        let to = rpos.after(rpos.depth);
        let hr_size = hr.node_size();
        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::Input);
        if tr
            .replace_with(from, to, Fragment::from(vec![hr, para]))
            .is_err()
        {
            return false;
        }
        let caret = (from + hr_size + 1).min(tr.doc().content().size());
        tr.set_selection(TextSelection::create(tr.doc(), caret, None));
        self.apply(tr)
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

        if self.is_cross_cell_text_selection() {
            return self.delete_cross_cell_text_selection(Some(text));
        }

        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::Input);
        tr.insert_text(text, None, None);
        self.apply(tr)
    }
    /// Delete the current selection (for cut).
    pub fn delete_selection(&mut self) -> bool {
        self.cancel_preedit();
        if self.is_cross_cell_text_selection() {
            return self.delete_cross_cell_text_selection(None);
        }
        if self
            .state
            .selection()
            .as_custom::<CellSelection>()
            .is_some()
        {
            let cmd = crate::rich_editor::tables::delete_cell_selection();
            let mut produced: Option<Transaction> = None;
            if cmd(&self.state, Some(&mut |tr| produced = Some(tr)))
                && let Some(tr) = produced
            {
                return self.apply(tr);
            }
            return false;
        }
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
        // 1. If a `horizontalRule` sits immediately before the start of the current
        //    block (even a heading), Backspace removes the horizontal rule directly
        //    without stripping the heading format first.
        // 2. Otherwise at the start of a heading, peel heading -> paragraph first
        //    instead of touching whatever block (image, codeBlock, etc.) sits above it.
        // 3. Never merge prose into a preceding codeBlock / raw HTML / YAML / Math block.
        if self.state.selection().empty() {
            let head = self.state.selection().head();
            if let Ok(rpos) = self.state.doc().resolve(head)
                && rpos.parent().inline_content()
                && head <= rpos.start(rpos.depth)
            {
                if rpos.depth >= 1 && rpos.index(rpos.depth - 1) > 0 {
                    let container = rpos.node(rpos.depth - 1);
                    let prev_sibling = container.child(rpos.index(rpos.depth - 1) - 1);
                    if prev_sibling.ty().name() == "horizontalRule" {
                        let hr_to = rpos.before(rpos.depth);
                        let hr_from = hr_to.saturating_sub(prev_sibling.node_size());
                        let mut tr = self.state.tr();
                        tr.set_origin(TransactionOrigin::Input);
                        if tr.delete(hr_from, hr_to).is_ok() {
                            return self.apply(tr);
                        }
                    }
                }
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
        if self.is_cross_cell_text_selection() {
            return self.delete_cross_cell_text_selection(None);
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
        if self.is_cross_cell_text_selection() {
            return self.delete_cross_cell_text_selection(None);
        }
        if self.state.selection().empty() {
            let head = self.state.selection().head();
            if let Ok(rpos) = self.state.doc().resolve(head)
                && rpos.parent().inline_content()
                && head >= rpos.end(rpos.depth)
                && rpos.depth >= 1
            {
                let container = rpos.node(rpos.depth - 1);
                let next_idx = rpos.index(rpos.depth - 1) + 1;
                if next_idx < container.child_count() {
                    let next_sibling = container.child(next_idx);
                    if next_sibling.ty().name() == "horizontalRule" {
                        let hr_from = rpos.after(rpos.depth);
                        let hr_to = hr_from + next_sibling.node_size();
                        let mut tr = self.state.tr();
                        tr.set_origin(TransactionOrigin::Input);
                        if tr.delete(hr_from, hr_to).is_ok() {
                            return self.apply(tr);
                        }
                    }
                }
            }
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

    pub(super) fn is_standalone_image_block(node: &Node) -> bool {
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
    /// Delete from the caret to the start (`forward = false`) or end (`forward = true`) of the
    /// current line/textblock in one undoable transaction.
    ///
    /// Inside a code block, stops at the nearest `\n` line boundary instead of clearing the whole
    /// fence. If the caret is already at the line edge, delegates to backward/forward delete.
    pub fn delete_to_line_edge(&mut self, forward: bool) -> bool {
        self.cancel_preedit();
        let sel = self.state.selection();
        if !sel.empty() {
            return self.delete_selection();
        }
        let head = sel.head();
        let Ok(rpos) = self.state.doc().resolve(head) else {
            return false;
        };
        let block_start = rpos.start(rpos.depth);
        let block_end = rpos.end(rpos.depth);

        let (del_from, del_to) = if rpos.parent().ty().name() == "codeBlock" {
            let text = rpos.parent().text_content();
            let offset_utf16 = head.saturating_sub(block_start);
            let mut byte_idx = 0usize;
            let mut seen_u16 = 0usize;
            for (b, ch) in text.char_indices() {
                if seen_u16 >= offset_utf16 {
                    byte_idx = b;
                    break;
                }
                seen_u16 += ch.len_utf16();
                byte_idx = b + ch.len_utf8();
            }
            if !forward {
                let line_start_b = text[..byte_idx].rfind('\n').map_or(0, |i| i + 1);
                let line_start_u16: usize = text[..line_start_b].chars().map(char::len_utf16).sum();
                (block_start + line_start_u16, head)
            } else {
                let line_end_b = text[byte_idx..]
                    .find('\n')
                    .map_or(text.len(), |i| byte_idx + i);
                let line_end_u16: usize = text[..line_end_b].chars().map(char::len_utf16).sum();
                (head, block_start + line_end_u16)
            }
        } else if !forward {
            (block_start, head)
        } else {
            (head, block_end)
        };

        if del_from >= del_to {
            return if forward {
                self.delete_forward()
            } else {
                self.delete_backward()
            };
        }

        self.close_history();
        let mut tr = self.state.tr();
        let _ = tr.delete(del_from, del_to);
        if let Ok(r) = tr.doc().resolve(del_from.min(tr.doc().content().size())) {
            tr.set_selection(Selection::near(&r, -1));
        }
        self.apply(tr)
    }
}
