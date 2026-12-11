//! Block-level structural mutations, formatting, tables, images, math, and Mermaid blocks.

use super::ProseEngine;
use crate::rich_editor::{
    model::{Attrs, Fragment, Node},
    state::{Selection, TextSelection, TransactionOrigin},
    tables::selected_rect,
};
use serde_json::{Value, json};

impl ProseEngine {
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
    /// Delete the entire top-level block containing the current caret in one undoable transaction.
    pub fn delete_active_block(&mut self) -> bool {
        self.cancel_preedit();
        self.active_top_block_pos()
            .is_some_and(|pos| self.delete_block_at(pos))
    }

    /// Duplicate the top-level block containing the current caret above (`up = true`) or below.
    pub fn duplicate_active_block(&mut self, up: bool) -> bool {
        self.cancel_preedit();
        let Some(node_pos) = self.active_top_block_pos() else {
            return false;
        };
        let Some(node) = self.state.doc().node_at(node_pos) else {
            return false;
        };
        self.close_history();
        let insert_at = if up {
            node_pos
        } else {
            node_pos + node.node_size()
        };
        let mut tr = self.state.tr();
        let _ = tr.insert(insert_at, Fragment::from(node));
        if let Ok(r) = tr
            .doc()
            .resolve((insert_at + 1).min(tr.doc().content().size()))
        {
            tr.set_selection(Selection::near(&r, 1));
        }
        self.apply(tr)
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

    pub fn insert_mermaid_block(&mut self) -> bool {
        let schema = self.state.schema().clone();
        let Some(code_ty) = schema.node_type("codeBlock") else {
            return false;
        };
        let sel = self.state.selection();
        let mut attrs = Attrs::new();
        attrs.insert("language".into(), Value::String("mermaid".into()));
        let mut tr = self.state.tr();
        if tr
            .set_block_type(sel.from(), sel.to(), &code_ty, Some(attrs))
            .is_err()
        {
            return false;
        }
        self.apply(tr)
    }
}
