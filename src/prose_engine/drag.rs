//! Drag-unit flattening, repacking, reordering, and preview labels for block drag-and-drop.

use super::ProseEngine;
use crate::rich_editor::{
    model::{Attrs, Fragment, Node, Schema},
    state::{Selection, TransactionOrigin},
};
use serde_json::Value;

impl ProseEngine {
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

    /// Move body row `from_row` (`1..row_count`) of the table at `table_pos` to land
    /// right before `drop_before` (`1..=row_count`) in one undoable transaction.
    /// Row `0` (header) stays fixed.
    pub fn move_table_row_to(
        &mut self,
        table_pos: usize,
        from_row: usize,
        drop_before: usize,
    ) -> bool {
        self.cancel_preedit();
        let Some(table) = self.state.doc().node_at(table_pos) else {
            return false;
        };
        if table.ty().name() != "table" {
            return false;
        }
        let row_count = table.child_count();
        if row_count < 3 || from_row < 1 || from_row >= row_count {
            return false;
        }
        if drop_before < 1 || drop_before > row_count {
            return false;
        }
        if drop_before == from_row || drop_before == from_row + 1 {
            return false;
        }
        // Refuse to reorder tables with vertical merges (`rowspan > 1`).
        for r in 0..row_count {
            let row = table.child(r);
            for c in 0..row.child_count() {
                let rowspan = row
                    .child(c)
                    .attrs()
                    .get("rowspan")
                    .and_then(Value::as_u64)
                    .unwrap_or(1);
                if rowspan > 1 {
                    return false;
                }
            }
        }

        let mut rows: Vec<Node> = (0..row_count).map(|i| table.child(i).clone()).collect();
        let moved = rows.remove(from_row);
        let insert_at = if drop_before > from_row {
            drop_before - 1
        } else {
            drop_before
        };
        rows.insert(insert_at, moved);

        let inner_from = table_pos + 1;
        let inner_to = table_pos + table.node_size() - 1;
        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::User);
        if tr
            .replace_with(inner_from, inner_to, Fragment::from(rows.clone()))
            .is_err()
        {
            return false;
        }
        let mut landed_pos = inner_from;
        for row in rows.iter().take(insert_at) {
            landed_pos += row.node_size();
        }
        let target = (landed_pos + 2).min(tr.doc().content().size());
        if let Ok(r) = tr.doc().resolve(target) {
            tr.set_selection(Selection::near(&r, 1));
        }
        self.apply(tr)
    }

    /// Move column `from_col` (`0..col_count`) of the table at `table_pos` to land
    /// right before `drop_before` (`0..=col_count`) in one undoable transaction.
    /// Header, body cells, and per-cell alignment attributes move together.
    pub fn move_table_column_to(
        &mut self,
        table_pos: usize,
        from_col: usize,
        drop_before: usize,
    ) -> bool {
        self.cancel_preedit();
        let Some(table) = self.state.doc().node_at(table_pos) else {
            return false;
        };
        if table.ty().name() != "table" {
            return false;
        }
        let row_count = table.child_count();
        if row_count == 0 {
            return false;
        }
        let col_count = table.child(0).child_count();
        if col_count < 2 || from_col >= col_count || drop_before > col_count {
            return false;
        }
        if drop_before == from_col || drop_before == from_col + 1 {
            return false;
        }
        // Require a regular grid with no merged cells (`colspan > 1` / `rowspan > 1`).
        for r in 0..row_count {
            let row = table.child(r);
            if row.child_count() != col_count {
                return false;
            }
            for c in 0..col_count {
                let attrs = row.child(c).attrs();
                let colspan = attrs.get("colspan").and_then(Value::as_u64).unwrap_or(1);
                let rowspan = attrs.get("rowspan").and_then(Value::as_u64).unwrap_or(1);
                if colspan > 1 || rowspan > 1 {
                    return false;
                }
            }
        }

        let insert_at = if drop_before > from_col {
            drop_before - 1
        } else {
            drop_before
        };

        let mut new_rows = Vec::with_capacity(row_count);
        for r in 0..row_count {
            let row = table.child(r);
            let mut cells: Vec<Node> = (0..col_count).map(|c| row.child(c).clone()).collect();
            let moved = cells.remove(from_col);
            cells.insert(insert_at, moved);
            let attrs = if row.attrs().is_empty() {
                None
            } else {
                Some(row.attrs().clone())
            };
            let Ok(rebuilt) = row
                .ty()
                .create(attrs, Fragment::from(cells), row.marks().to_vec())
            else {
                return false;
            };
            new_rows.push(rebuilt);
        }

        let inner_from = table_pos + 1;
        let inner_to = table_pos + table.node_size() - 1;
        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::User);
        if tr
            .replace_with(inner_from, inner_to, Fragment::from(new_rows.clone()))
            .is_err()
        {
            return false;
        }
        let mut cell_pos = inner_from + 1;
        for c in 0..insert_at {
            cell_pos += new_rows[0].child(c).node_size();
        }
        let target = (cell_pos + 1).min(tr.doc().content().size());
        if let Ok(r) = tr.doc().resolve(target) {
            tr.set_selection(Selection::near(&r, 1));
        }
        self.apply(tr)
    }

    /// Concise single-line label for a table row (shown in the drag ghost pill).
    pub fn table_row_preview(&self, table_pos: usize, row_idx: usize) -> String {
        let Some(table) = self.state.doc().node_at(table_pos) else {
            return format!("第 {} 行", row_idx + 1);
        };
        if table.ty().name() != "table" || row_idx >= table.child_count() {
            return format!("第 {} 行", row_idx + 1);
        }
        let row = table.child(row_idx);
        let parts: Vec<String> = (0..row.child_count())
            .map(|c| row.child(c).text_content().trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect();
        if parts.is_empty() {
            return format!("第 {} 行", row_idx + 1);
        }
        truncate_preview(&parts.join(" · "), 28)
    }

    /// Concise single-line label for a table column (shown in the drag ghost pill).
    pub fn table_col_preview(&self, table_pos: usize, col_idx: usize) -> String {
        let Some(table) = self.state.doc().node_at(table_pos) else {
            return format!("第 {} 列", col_idx + 1);
        };
        if table.ty().name() != "table" || table.child_count() == 0 {
            return format!("第 {} 列", col_idx + 1);
        }
        let header = table.child(0);
        if col_idx >= header.child_count() {
            return format!("第 {} 列", col_idx + 1);
        }
        let text = header.child(col_idx).text_content();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return format!("第 {} 列", col_idx + 1);
        }
        truncate_preview(trimmed, 28)
    }

    /// Concise single-line label for a top-level block (shown in the drag ghost pill).
    pub fn top_block_preview(&self, child_index: usize) -> String {
        let doc = self.state.doc();
        if child_index >= doc.child_count() {
            return "内容块".into();
        }
        preview_label_for_node(doc.child(child_index), None)
    }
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
    truncate_preview(trimmed, 28)
}

fn truncate_preview(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (i, ch) in text.chars().enumerate() {
        if i >= max_chars {
            out.push('…');
            break;
        }
        out.push(if ch == '\n' { ' ' } else { ch });
    }
    out
}
