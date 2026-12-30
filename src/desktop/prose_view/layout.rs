//! Unified layout geometry, hit-testing, caret bounds, selection rects, and vertical navigation.

use crate::rich_editor::model::utf16_len;
use gpui_kit::*;
use std::{ops::Range, rc::Rc};

/// Measured layout entry for one rendered ProseMirror textblock (paragraph,
/// heading, code block, or paragraph inside a table cell / list item).
#[derive(Clone)]
pub(in crate::desktop) struct TextBlockLayout {
    /// ProseMirror document position of the first character inside this textblock.
    pub content_start: usize,
    /// ProseMirror document position just after the last character inside this textblock.
    pub content_end: usize,
    /// Rendered plain UTF-8 text of this textblock.
    pub text: String,
    /// Shaped wrapped lines from GPUI's text system (one entry per `\n`-separated line).
    pub lines: Vec<ShapedSegment>,
    pub bounds: Bounds<Pixels>,
    pub font_size: Pixels,
    pub line_height: Pixels,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::desktop) enum PillKind {
    Code,
    Highlight,
    Math,
    BgColor(u32),
}

#[derive(Clone)]
pub(in crate::desktop) struct ShapedSegment {
    /// Byte range inside `TextBlockLayout::text`.
    pub byte_range: Range<usize>,
    /// UTF-16 offset range relative to `content_start`.
    pub u16_range: Range<usize>,
    /// Inline code / highlight pill byte ranges relative to this segment's text.
    pub pills: Vec<(Range<usize>, PillKind)>,
    pub shape: Rc<WrappedLine>,
    pub origin: Point<Pixels>,
    pub height: Pixels,
}

/// Active drag-and-drop state for reordering top-level blocks via the `⋮⋮` grip.
#[derive(Clone, Debug)]
pub(in crate::desktop) struct BlockDrag {
    pub from_index: usize,
    pub start_pos: Point<Pixels>,
    pub current_pos: Point<Pixels>,
    pub dragging: bool,
    pub preview: String,
    pub drop_before: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum TableDragAxis {
    Row,
    Column,
}

/// Active drag-and-drop state for reordering a table row or column via its edge grip.
#[derive(Clone, Debug)]
pub(in crate::desktop) struct TableDrag {
    pub table_pos: usize,
    pub axis: TableDragAxis,
    pub from_index: usize,
    pub total: usize,
    pub can_reorder: bool,
    pub extend_selection: bool,
    pub toggle_selection: bool,
    pub start_pos: Point<Pixels>,
    pub current_pos: Point<Pixels>,
    pub dragging: bool,
    pub preview: String,
    pub drop_before: usize,
}

/// Non-contiguous multi-row or multi-column selection created via Ctrl/⌘+Click on table handles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::desktop) struct TableMultiSelect {
    pub table_pos: usize,
    pub axis: TableDragAxis,
    pub indices: std::collections::BTreeSet<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum TableResizeAxis {
    /// Dragging the vertical divider between column `index - 1` and `index`.
    Column,
    /// Dragging the bottom border of row `index`.
    Row,
}

/// Active interactive resize drag for a table column border or row bottom border.
#[derive(Clone, Debug)]
pub(in crate::desktop) struct TableResize {
    pub table_id: usize,
    pub table_pos: usize,
    pub axis: TableResizeAxis,
    pub index: usize,
    pub start_pos: Point<Pixels>,
    pub start_shares: Vec<f32>,
    pub table_width: f32,
    pub start_height: f32,
}

/// Above this top-level block count, `render_prose_canvas` activates viewport virtualization
/// (rendering only the visible window + generous overscan with measured/estimated spacers).
pub(in crate::desktop) const VIRTUALIZE_THRESHOLD: usize = 140;

/// Shared layout geometry collected during `prepaint` across all rendered
/// `TextBlockElement`s in the current frame.
#[derive(Default)]
pub(in crate::desktop) struct ProseLayout {
    pub blocks: Vec<TextBlockLayout>,
    pub top_blocks: Vec<(usize, Bounds<Pixels>)>,
    /// Exact visual bounding boxes `(table_node_pos, bounds)` of rendered tables.
    pub table_bounds: Vec<(usize, Bounds<Pixels>)>,
    /// Measured bounding boxes `(table_node_pos, row_idx, bounds)` of rendered table rows.
    pub table_rows: Vec<(usize, usize, Bounds<Pixels>)>,
    /// Measured bounding boxes `(table_node_pos, col_idx, bounds)` of rendered table header columns.
    pub table_cols: Vec<(usize, usize, Bounds<Pixels>)>,
    /// Persistent per-top-level-block height cache (in px) for large-document virtualization.
    pub measured_heights: Vec<f32>,
    /// Snapshot of top-level `Node` handles from the previous frame for O(N) `Node::ptr_eq`
    /// prefix/suffix alignment of `measured_heights` across edits, pastes, and undo/redo.
    cached_top_nodes: Vec<crate::rich_editor::model::Node>,
    /// Frame-local `(block_index, min_top, max_bottom)` spans so multi-unit lists accumulate cleanly.
    frame_block_spans: Vec<(usize, f32, f32)>,
    pub cached_metrics: (f32, f32),
    pub total_blocks: usize,
    pub last_virtual_scroll_y: f32,
    /// `ProseEngine::revision()` reflected by the current `blocks` geometry.
    pub layout_revision: u64,
}

impl ProseLayout {
    pub fn clear(&mut self) {
        self.blocks.clear();
        self.top_blocks.clear();
        self.table_bounds.clear();
        self.table_rows.clear();
        self.table_cols.clear();
        self.frame_block_spans.clear();
    }

    pub fn is_virtualized(&self) -> bool {
        self.total_blocks > VIRTUALIZE_THRESHOLD
    }

    /// Incrementally reconcile `measured_heights` against `doc` using O(N) `Node::ptr_eq`
    /// prefix/suffix matching so multi-block pastes, find-and-replace, and undo/redo keep
    /// every untouched block's exact measured height aligned without shifting.
    pub fn reconcile_measured_heights(
        &mut self,
        metrics: (f32, f32),
        doc: &crate::rich_editor::model::Node,
    ) {
        let total_blocks = doc.child_count();
        if self.cached_metrics != metrics
            || self.measured_heights.is_empty()
            || self.measured_heights.len() != self.cached_top_nodes.len()
        {
            self.cached_metrics = metrics;
            self.measured_heights.clear();
            self.measured_heights.resize(total_blocks, 0.0);
            self.cached_top_nodes = (0..total_blocks).map(|i| doc.child(i).clone()).collect();
            return;
        }
        let old_len = self.cached_top_nodes.len();
        let mut prefix = 0usize;
        while prefix < old_len
            && prefix < total_blocks
            && self.cached_top_nodes[prefix].ptr_eq(doc.child(prefix))
        {
            prefix += 1;
        }
        if prefix == old_len && prefix == total_blocks {
            return;
        }
        let mut suffix = 0usize;
        while suffix < (old_len - prefix)
            && suffix < (total_blocks - prefix)
            && self.cached_top_nodes[old_len - 1 - suffix]
                .ptr_eq(doc.child(total_blocks - 1 - suffix))
        {
            suffix += 1;
        }

        let mut next_heights = vec![0.0_f32; total_blocks];
        if prefix > 0 {
            next_heights[..prefix].copy_from_slice(&self.measured_heights[..prefix]);
        }
        if suffix > 0 {
            next_heights[total_blocks - suffix..]
                .copy_from_slice(&self.measured_heights[old_len - suffix..]);
        }
        self.measured_heights = next_heights;
        self.cached_top_nodes = (0..total_blocks).map(|i| doc.child(i).clone()).collect();
    }

    pub fn estimated_y_for_block(&self, block_index: usize) -> Option<f32> {
        if self.measured_heights.is_empty() {
            return None;
        }
        let end = block_index.min(self.measured_heights.len());
        Some(self.measured_heights[..end].iter().sum())
    }

    pub fn push(&mut self, block: TextBlockLayout) {
        self.blocks.push(block);
    }

    pub fn push_top_block(
        &mut self,
        unit_index: usize,
        block_index: usize,
        bounds: Bounds<Pixels>,
    ) {
        self.top_blocks.push((unit_index, bounds));
        let top = f32::from(bounds.top());
        let bottom = f32::from(bounds.bottom());
        if bottom > top && block_index < self.measured_heights.len() {
            if let Some(span) = self
                .frame_block_spans
                .iter_mut()
                .rev()
                .find(|(b, _, _)| *b == block_index)
            {
                span.1 = span.1.min(top);
                span.2 = span.2.max(bottom);
                self.measured_heights[block_index] = (span.2 - span.1).max(16.0);
            } else {
                self.frame_block_spans.push((block_index, top, bottom));
                self.measured_heights[block_index] = (bottom - top).max(16.0);
            }
        }
    }

    /// Find the top-level block index under vertical coordinate `y` (flicker-free hover tracking).
    pub fn top_block_at_y(&self, y: Pixels) -> Option<usize> {
        self.top_blocks
            .iter()
            .find(|(_, b)| y >= b.top() && y <= b.bottom())
            .map(|(idx, _)| *idx)
    }

    /// Compute the top-level insertion slot (`0..=count`) for pointer `y` during drag-reorder.
    pub fn drop_before_for_y(&self, y: Pixels, total_blocks: usize) -> usize {
        for &(idx, bounds) in &self.top_blocks {
            if y < bounds.origin.y + bounds.size.height / 2. {
                return idx;
            }
        }
        total_blocks
    }

    /// Record a rendered table's exact visual border box.
    pub fn push_table_bounds(&mut self, table_pos: usize, bounds: Bounds<Pixels>) {
        self.table_bounds.push((table_pos, bounds));
    }

    /// Record a rendered table row's visual bounding box.
    pub fn push_table_row_bounds(
        &mut self,
        table_pos: usize,
        row_idx: usize,
        bounds: Bounds<Pixels>,
    ) {
        self.table_rows.push((table_pos, row_idx, bounds));
    }

    /// Record a rendered table header column's visual bounding box.
    pub fn push_table_col_bounds(
        &mut self,
        table_pos: usize,
        col_idx: usize,
        bounds: Bounds<Pixels>,
    ) {
        self.table_cols.push((table_pos, col_idx, bounds));
    }

    /// Compute the body-row insertion slot (`1..=total_rows`) for pointer `y` during table row drag.
    pub fn table_row_drop_before(&self, table_pos: usize, y: Pixels, total_rows: usize) -> usize {
        for &(tpos, row_idx, bounds) in &self.table_rows {
            if tpos == table_pos && row_idx >= 1 && y < bounds.origin.y + bounds.size.height / 2. {
                return row_idx;
            }
        }
        total_rows
    }

    /// Compute the column insertion slot (`0..=total_cols`) for pointer `x` during table column drag.
    pub fn table_col_drop_before(&self, table_pos: usize, x: Pixels, total_cols: usize) -> usize {
        for &(tpos, col_idx, bounds) in &self.table_cols {
            if tpos == table_pos && x < bounds.origin.x + bounds.size.width / 2. {
                return col_idx;
            }
        }
        total_cols
    }

    /// Track which table row / column the pointer is hovering over (including a small
    /// left/top gutter margin for the drag handles so moving onto a handle never flickers).
    pub fn hovered_table_target(
        &self,
        pt: Point<Pixels>,
    ) -> Option<(usize, Option<usize>, Option<usize>)> {
        let &(table_pos, tbounds) = self.table_bounds.iter().rev().find(|(_, b)| {
            pt.x >= b.left() - px(24.)
                && pt.x <= b.right()
                && pt.y >= b.top() - px(14.)
                && pt.y <= b.bottom()
        })?;
        let hovered_row = self
            .table_rows
            .iter()
            .find(|(t, _, b)| *t == table_pos && pt.y >= b.top() && pt.y <= b.bottom())
            .map(|(_, r, _)| *r);
        let hovered_col = self
            .table_cols
            .iter()
            .find(|(t, _, b)| *t == table_pos && pt.x >= b.left() && pt.x <= b.right())
            .map(|(_, c, _)| *c);
        // If pointer is in the top column-handle strip above row 0, keep col active.
        if hovered_row.is_none() && hovered_col.is_none() && !tbounds.contains(&pt) {
            return None;
        }
        Some((table_pos, hovered_row, hovered_col))
    }

    /// Return the document position of the table whose visual box directly
    /// contains `pt`, or `None` if `pt` is outside every rendered table.
    pub fn table_at(&self, pt: Point<Pixels>) -> Option<usize> {
        self.table_bounds
            .iter()
            .rev()
            .find(|(_, b)| b.contains(&pt))
            .map(|(pos, _)| *pos)
    }

    /// Whether `pt` directly lands inside any rendered textblock's bounding box.
    pub fn hit_test_block(&self, pt: Point<Pixels>) -> bool {
        // Include cell/paragraph padding tolerance so clicking near a block edge or inside
        // a table cell's padding places the caret on the first click instead of swallowing it.
        const PAD_X: Pixels = px(16.);
        const PAD_Y: Pixels = px(8.);
        self.blocks.iter().any(|b| {
            pt.x >= b.bounds.origin.x - PAD_X
                && pt.x <= b.bounds.origin.x + b.bounds.size.width + PAD_X
                && pt.y >= b.bounds.origin.y - PAD_Y
                && pt.y <= b.bounds.origin.y + b.bounds.size.height + PAD_Y
        }) || self.table_at(pt).is_some()
    }

    /// Map a window-space pointer coordinate to the nearest ProseMirror UTF-16 position.
    pub fn pos_at(&self, pt: Point<Pixels>) -> Option<usize> {
        self.pos_at_with_affinity(pt).map(|(pos, _)| pos)
    }

    /// If `pt` lands inside a rendered grid table's `(row, col)` cell intersection,
    /// return that cell's visual rectangle so clicks in the lower padding of a short
    /// cell stay locked to that cell instead of jumping sideways to a taller neighbor.
    pub(super) fn table_cell_bounds_at(&self, pt: Point<Pixels>) -> Option<Bounds<Pixels>> {
        let table_pos = self.table_at(pt)?;
        let row_bounds = self
            .table_rows
            .iter()
            .rev()
            .find(|&&(tpos, _, b)| tpos == table_pos && pt.y >= b.top() && pt.y <= b.bottom())
            .map(|&(_, _, b)| b)?;
        let col_bounds = self
            .table_cols
            .iter()
            .rev()
            .find(|&&(tpos, _, b)| tpos == table_pos && pt.x >= b.left() && pt.x <= b.right())
            .map(|&(_, _, b)| b)?;
        Some(Bounds::new(
            point(col_bounds.origin.x, row_bounds.origin.y),
            size(col_bounds.size.width, row_bounds.size.height),
        ))
    }

    /// Resolve which rendered `TextBlockLayout` owns pointer coordinate `pt`:
    /// 1. Exact bounding-box hit;
    /// 2. If inside a grid table's `(row, col)` cell box (e.g. clicking the empty lower
    ///    padding of a 1-line column inside a multi-line row), restrict fallback matching
    ///    to blocks inside that exact cell first;
    /// 3. Nearest block globally by `dist_to_bounds`.
    pub(super) fn best_block_index_at(&self, pt: Point<Pixels>) -> Option<usize> {
        fn nearest<'a>(
            pt: Point<Pixels>,
            iter: impl Iterator<Item = (usize, &'a TextBlockLayout)>,
        ) -> Option<usize> {
            iter.min_by(|(_, a), (_, b)| {
                let da = dist_to_bounds(pt, a.bounds);
                let db = dist_to_bounds(pt, b.bounds);
                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(idx, _)| idx)
        }

        if self.blocks.is_empty() {
            return None;
        }
        if let Some(idx) = self.blocks.iter().position(|b| b.bounds.contains(&pt)) {
            return Some(idx);
        }
        if let Some(cell) = self.table_cell_bounds_at(pt) {
            let left = cell.left() + px(1.);
            let right = (cell.right() - px(1.)).max(left);
            if let Some(idx) = nearest(
                pt,
                self.blocks.iter().enumerate().filter(|(_, b)| {
                    let cy = b.bounds.origin.y + b.bounds.size.height / 2.;
                    b.bounds.right() > left
                        && b.bounds.left() < right
                        && cy >= cell.top()
                        && cy <= cell.bottom()
                }),
            ) {
                return Some(idx);
            }
        }
        nearest(pt, self.blocks.iter().enumerate())
    }

    /// Map a window-space pointer coordinate to `(pos, caret_downstream)`.
    ///
    /// At a soft-wrap boundary (where visual line `k` ends and line `k + 1`
    /// starts at the same byte offset), `caret_downstream = true` places the
    /// caret at the start of line `k + 1`, while `false` places it at the end
    /// of line `k`.
    pub fn pos_at_with_affinity(&self, pt: Point<Pixels>) -> Option<(usize, bool)> {
        let best = self.blocks.get(self.best_block_index_at(pt)?)?;
        // Pick the closest wrapped line inside that textblock
        let seg = best
            .lines
            .iter()
            .find(|s| pt.y >= s.origin.y && pt.y <= s.origin.y + s.height)
            .or_else(|| {
                best.lines.iter().min_by(|a, b| {
                    let ya = (pt.y - (a.origin.y + a.height / 2.)).abs();
                    let yb = (pt.y - (b.origin.y + b.height / 2.)).abs();
                    ya.partial_cmp(&yb).unwrap_or(std::cmp::Ordering::Equal)
                })
            })?;
        let max_line_y =
            ((seg.shape.wrap_boundaries.len() + 1) as f32 * f32::from(best.line_height) - 0.5)
                .max(0.0);
        let local = point(
            (pt.x - seg.origin.x).max(px(0.)),
            (pt.y - seg.origin.y)
                .max(px(0.))
                .min((seg.height - px(1.)).max(px(0.)))
                .min(px(max_line_y)),
        );
        let seg_text = &best.text[seg.byte_range.clone()];
        let byte_idx = if seg_text.is_empty() {
            0
        } else {
            seg.shape
                .closest_index_for_position(local, best.line_height)
                .unwrap_or_else(|i| i)
                .min(seg_text.len())
        };
        let mut safe_byte = byte_idx;
        while safe_byte > 0 && !seg_text.is_char_boundary(safe_byte) {
            safe_byte -= 1;
        }
        let row_ix = if f32::from(best.line_height) > 0.0 {
            (f32::from(local.y) / f32::from(best.line_height))
                .floor()
                .max(0.0) as usize
        } else {
            0
        };
        let boundary_index = |k: usize| -> Option<usize> {
            let b = seg.shape.wrap_boundaries.get(k)?;
            let run = seg.shape.unwrapped_layout.runs.get(b.run_ix)?;
            run.glyphs.get(b.glyph_ix).map(|g| g.index)
        };
        let downstream = if row_ix > 0 && boundary_index(row_ix - 1) == Some(safe_byte) {
            true
        } else {
            boundary_index(row_ix) != Some(safe_byte)
        };
        let u16_off = utf16_len(&seg_text[..safe_byte]);
        let pos = (best.content_start + seg.u16_range.start + u16_off).min(best.content_end);
        Some((pos, downstream))
    }

    /// Caret screen rectangle for ProseMirror document position `pos`.
    pub fn caret_bounds(&self, pos: usize) -> Option<Bounds<Pixels>> {
        self.caret_bounds_with_affinity(pos, true)
    }

    /// Caret screen rectangle for ProseMirror document position `pos`, respecting
    /// soft-wrap affinity (`downstream = true` prefers the start of the wrapped
    /// line; `false` prefers the end of the previous visual line).
    pub fn caret_bounds_with_affinity(
        &self,
        pos: usize,
        downstream: bool,
    ) -> Option<Bounds<Pixels>> {
        let block = self
            .blocks
            .iter()
            .find(|b| pos >= b.content_start && pos <= b.content_end)?;
        let rel_u16 = pos.saturating_sub(block.content_start);
        let seg = block
            .lines
            .iter()
            .find(|s| rel_u16 >= s.u16_range.start && rel_u16 <= s.u16_range.end)
            .or_else(|| block.lines.last())?;
        let seg_text = &block.text[seg.byte_range.clone()];
        let local_u16 = rel_u16.saturating_sub(seg.u16_range.start);
        let byte_idx = u16_to_byte(seg_text, local_u16);
        let local_pt = if seg_text.is_empty() {
            point(px(0.), px(0.))
        } else {
            caret_position_for_index(&seg.shape, byte_idx, block.line_height, downstream)
        };
        let height = (block.font_size * 1.25).min(block.line_height);
        let top = seg.origin.y + local_pt.y + (block.line_height - height) / 2.;
        Some(Bounds::new(
            point(seg.origin.x + local_pt.x, top),
            size(px(1.5), height),
        ))
    }

    /// Screen rectangle for IME candidate window placement (`bounds_for_range`).
    ///
    /// On macOS (e.g. Squirrel / Rime), AppKit queries `firstRectForCharacterRange:`
    /// synchronously right after `setMarkedText:`, before GPUI repaints the enlarged
    /// block. When typing at the end of a line, `pos` can momentarily exceed the
    /// previous frame's `block.content_end`; clamping to the active block's end
    /// prevents returning `None` (which causes macOS to drop the candidate bar to
    /// the bottom-left of the window).
    pub fn ime_bounds_for_pos(&self, pos: usize, downstream: bool) -> Option<Bounds<Pixels>> {
        if let Some(exact) = self.caret_bounds_with_affinity(pos, downstream) {
            return Some(exact);
        }
        let fallback_block = self
            .blocks
            .iter()
            .rev()
            .find(|b| b.content_start <= pos)
            .or_else(|| self.blocks.first())?;
        let clamped = pos.clamp(fallback_block.content_start, fallback_block.content_end);
        self.caret_bounds_with_affinity(clamped, false)
    }

    /// Selection highlight rectangles spanning `from..to` (supports cross-block selections).
    pub fn selection_rects(&self, from: usize, to: usize) -> Vec<Bounds<Pixels>> {
        if from >= to {
            return Vec::new();
        }
        let mut rects = Vec::new();
        for block in &self.blocks {
            if to <= block.content_start || from >= block.content_end {
                continue;
            }
            let b_from = from.max(block.content_start) - block.content_start;
            let b_to = to.min(block.content_end) - block.content_start;
            for seg in &block.lines {
                if b_to <= seg.u16_range.start || b_from >= seg.u16_range.end {
                    continue;
                }
                let seg_text = &block.text[seg.byte_range.clone()];
                let s_u16 = b_from.max(seg.u16_range.start) - seg.u16_range.start;
                let e_u16 = b_to.min(seg.u16_range.end) - seg.u16_range.start;
                let a = if seg_text.is_empty() {
                    point(px(0.), px(0.))
                } else {
                    caret_position_for_index(
                        &seg.shape,
                        u16_to_byte(seg_text, s_u16),
                        block.line_height,
                        true,
                    )
                };
                let b = if seg_text.is_empty() {
                    point(px(4.), px(0.))
                } else {
                    caret_position_for_index(
                        &seg.shape,
                        u16_to_byte(seg_text, e_u16),
                        block.line_height,
                        false,
                    )
                };
                let mut y = a.y;
                while y <= b.y {
                    let x = if y == a.y { a.x } else { px(0.) };
                    let right = if y == b.y {
                        b.x
                    } else {
                        seg.shape.width().max(px(6.))
                    };
                    rects.push(Bounds::new(
                        seg.origin + point(x, y),
                        size((right - x).max(px(3.)), block.line_height),
                    ));
                    y += block.line_height;
                }
            }
        }
        rects
    }

    /// Vertical caret movement across blocks with column memory and soft-wrap affinity.
    pub fn move_vertical(
        &self,
        pos: usize,
        downstream: bool,
        down: bool,
        preferred_x: Pixels,
    ) -> Option<(usize, bool)> {
        let caret = self.caret_bounds_with_affinity(pos, downstream)?;
        let step = caret.size.height.max(px(18.));
        let origin_cell =
            self.table_cell_bounds_at(point(caret.left(), caret.origin.y + caret.size.height / 2.));
        let try_probe = |probe_y: Pixels| -> Option<(usize, bool)> {
            let (candidate, cand_downstream) =
                self.pos_at_with_affinity(point(preferred_x, probe_y))?;
            if candidate == pos && cand_downstream == downstream {
                return None;
            }
            let c_bounds = self.caret_bounds_with_affinity(candidate, cand_downstream)?;
            // Once a downward/upward probe leaves the current grid table row past its
            // outer edge (e.g. pressing Down from a short column in the last row at EOF),
            // reject global fallback hits that bounce back into a taller sibling column
            // within the same row.
            if let Some(cell) = origin_cell {
                if down && probe_y > cell.bottom() && c_bounds.top() < cell.bottom() - px(2.) {
                    return None;
                }
                if !down && probe_y < cell.top() && c_bounds.bottom() > cell.top() + px(2.) {
                    return None;
                }
            }
            let moved = if down {
                c_bounds.top() > caret.top() + px(2.)
            } else {
                c_bounds.top() + px(2.) < caret.top()
            };
            moved.then_some((candidate, cand_downstream))
        };
        // Probe vertically in small increments to smoothly cross block margins
        for mult in 1..=12 {
            let dy = step * (mult as f32 * 0.85);
            let probe_y = if down {
                caret.bottom() + dy * 0.65
            } else {
                caret.top() - dy * 0.65
            };
            if let Some(hit) = try_probe(probe_y) {
                return Some(hit);
            }
        }
        // In a tall grid table row (e.g. a 1-line column beside a multi-line neighbor),
        // cell-locked hit-testing keeps the 12-step probe inside this cell's lower
        // padding; step directly past the row bottom so Down lands in the next row's
        // same column (or the block below the last row) instead of getting stuck.
        if down && let Some(cell) = origin_cell {
            for mult in 1..=6 {
                let probe_y = cell.bottom() + step * (mult as f32 * 0.45);
                if let Some(hit) = try_probe(probe_y) {
                    return Some(hit);
                }
            }
        }
        None
    }
}

pub(super) fn caret_position_for_index(
    shape: &WrappedLine,
    index: usize,
    line_height: Pixels,
    downstream: bool,
) -> Point<Pixels> {
    if downstream {
        for (k, boundary) in shape.wrap_boundaries.iter().enumerate() {
            if let Some(run) = shape.unwrapped_layout.runs.get(boundary.run_ix)
                && let Some(glyph) = run.glyphs.get(boundary.glyph_ix)
                && glyph.index == index
            {
                return point(px(0.), (k + 1) as f32 * line_height);
            }
        }
    }
    shape
        .position_for_index(index, line_height)
        .unwrap_or_default()
}

fn dist_to_bounds(pt: Point<Pixels>, b: Bounds<Pixels>) -> f32 {
    let dx = if pt.x < b.left() {
        f32::from(b.left() - pt.x)
    } else if pt.x > b.right() {
        f32::from(pt.x - b.right())
    } else {
        0.
    };
    let dy = if pt.y < b.top() {
        f32::from(b.top() - pt.y)
    } else if pt.y > b.bottom() {
        f32::from(pt.y - b.bottom())
    } else {
        0.
    };
    // Weight vertical distance strongly so clicking in side margins lands on the right line
    dy * 8. + dx
}

pub(super) fn u16_to_byte(text: &str, u16_offset: usize) -> usize {
    let mut acc = 0usize;
    for (byte_i, ch) in text.char_indices() {
        if acc >= u16_offset {
            return byte_i;
        }
        acc += ch.len_utf16();
    }
    text.len()
}
