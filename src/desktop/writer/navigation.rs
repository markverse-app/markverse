//! Caret movement, line-edge jumps, hit-testing, and mouse drag selection.

use super::{BLOCKS, Changed, Writer};
use crate::document::Selection;
use gpui_kit::{prelude::*, *};

impl Writer {
    pub(super) fn move_horizontal(
        &mut self,
        forward: bool,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_image = None;
        self.table_multi_select = None;
        self.caret_placed = true;
        self.caret_downstream = true;
        if self.is_prose_mode() {
            let prev_rev = self.prose.committed_revision();
            self.prose.move_horizontal(forward, extend);
            self.slash = None;
            if self.prose.committed_revision() != prev_rev {
                self.after_prose_edit(window, cx);
            } else {
                self.prose_overlay_dirty = true;
                self.changed(window, cx);
            }
            return;
        }
        self.editor.horizontal(forward, extend);
        self.slash = None;
        self.changed(window, cx);
    }
    pub(super) fn move_vertical(
        &mut self,
        down: bool,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_image = None;
        self.table_multi_select = None;
        if self.table_picker {
            let (rows, cols) = self.slash_table_dims;
            self.insert_slash_table(rows, cols, window, cx);
            return;
        }
        if let Some(selected) = self.slash {
            let choices = self.choices();
            let count = choices.len();
            if count > 0 {
                let next = if down {
                    (selected + 1) % count
                } else {
                    (selected + count - 1) % count
                };
                self.slash = Some(next);
                // Account for group header rows inserted before `next` inside `slash-choices`
                let mut child_idx = next;
                let mut last_group = "";
                for &blk_idx in choices.iter().take(next + 1) {
                    let g = BLOCKS[blk_idx].group;
                    if g != last_group {
                        child_idx += 1;
                        last_group = g;
                    }
                }
                self.slash_scroll.scroll_to_item(child_idx);
                cx.notify();
            }
            return;
        }
        if self.is_prose_mode() {
            self.caret_placed = true;
            self.prose.cancel_preedit();
            let head = self.prose.selection().head();
            let anchor = self.prose.selection().anchor();
            let moved = {
                let layout = self.prose_layout.borrow();
                let x = self.preferred_x.or_else(|| {
                    layout
                        .caret_bounds_with_affinity(head, self.caret_downstream)
                        .map(|b| b.left())
                });
                x.and_then(|x| {
                    layout
                        .move_vertical(head, self.caret_downstream, down, x)
                        .map(|(target, downstream)| (target, downstream, x))
                })
            };
            if let Some((target, downstream, x)) = moved {
                self.caret_downstream = downstream;
                let prev_rev = self.prose.committed_revision();
                self.prose
                    .set_text_selection(if extend { anchor } else { target }, target);
                if self.prose.committed_revision() != prev_rev {
                    self.after_prose_edit(window, cx);
                } else {
                    self.prose_overlay_dirty = true;
                    self.changed(window, cx);
                }
                self.preferred_x = Some(x);
                return;
            }
            self.changed(window, cx);
            return;
        }
        self.caret_placed = true;
        self.editor.cancel_composition();
        let selection = self.editor.selection();
        if let Some(bounds) = self.caret(selection.head) {
            let x = self.preferred_x.unwrap_or_else(|| bounds.left());
            let target = point(
                x,
                bounds.top()
                    + if down {
                        bounds.size.height * 1.15
                    } else {
                        -bounds.size.height * 0.65
                    },
            );
            let at = self.hit(target);
            let _ = self.editor.select(Selection {
                anchor: if extend { selection.anchor } else { at },
                head: at,
            });
            self.changed(window, cx);
            self.preferred_x = Some(x);
            return;
        }
        self.changed(window, cx);
    }
    pub(super) fn line_edge(
        &mut self,
        end: bool,
        extend: bool,
        whole: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.caret_placed = true;
        self.caret_downstream = !end;
        if self.is_prose_mode() {
            let prev_rev = self.prose.committed_revision();
            if whole {
                self.prose.cancel_preedit();
                let anchor = self.prose.selection().anchor();
                let max = self.prose.doc().content().size().saturating_sub(1).max(1);
                let target = if end { max } else { 1 };
                self.prose
                    .set_text_selection(if extend { anchor } else { target }, target);
            } else {
                self.prose.move_line_edge(end, extend);
            }
            if self.prose.committed_revision() != prev_rev {
                self.after_prose_edit(window, cx);
            } else {
                self.prose_overlay_dirty = true;
                self.changed(window, cx);
            }
            return;
        }
        self.editor.cancel_composition();
        let text = self.editor.text();
        let s = self.editor.selection();
        let at = if whole {
            if end { text.len() } else { 0 }
        } else if end {
            text[s.head..].find('\n').map_or(text.len(), |i| s.head + i)
        } else {
            text[..s.head].rfind('\n').map_or(0, |i| i + 1)
        };
        let _ = self.editor.select_native(Selection {
            anchor: if extend { s.anchor } else { at },
            head: at,
        });
        self.changed(window, cx);
    }
    pub(super) fn hit(&self, point: Point<Pixels>) -> usize {
        let Some(row) = self
            .layout
            .iter()
            .find(|r| point.y < r.origin.y + r.height)
            .or(self.layout.last())
        else {
            return 0;
        };
        let local = point - row.origin;
        let index = row
            .shape
            .closest_index_for_position(
                point_fn(local.x, local.y.max(px(0.)).min(row.height - px(1.))),
                row.line_height,
            )
            .unwrap_or_else(|i| i);
        (row.range.start + index).min(row.range.end)
    }
    pub(super) fn caret(&self, index: usize) -> Option<Bounds<Pixels>> {
        let row = self
            .layout
            .iter()
            .find(|r| r.range.contains(&index) || r.range.end == index)
            .or(self.layout.last())?;
        let position = row
            .shape
            .position_for_index(
                index.saturating_sub(row.range.start).min(row.shape.len()),
                row.line_height,
            )
            .unwrap_or_default();
        // Track the glyphs, not the line box: a heading's caret is taller and
        // a list item's shorter, each centered in its line.
        let height = (row.font_size * 1.25).min(row.line_height);
        let top = row.origin.y + position.y + (row.line_height - height) / 2.;
        Some(Bounds::new(
            point(row.origin.x + position.x, top),
            size(px(1.5), height),
        ))
    }
    pub(super) fn mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let deferred = self.handle_mouse_down(event, window, cx);
        // Direct pointer clicks already target visible text; suppress keyboard
        // comfort-margin reveal autoscroll underneath the user's cursor (which ruins
        // drag-to-copy and yanks tall tables back to their top). Clear `reveal` BEFORE
        // emitting deferred navigation events such as `OpenTarget` so `jump_to_heading`
        // keeps its own scroll animation / reveal flag.
        self.reveal = false;
        if let Some(ev) = deferred {
            cx.emit(ev);
        }
    }
    fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Changed> {
        cx.stop_propagation();
        self.scroll_anim = None;
        self.selected_image = None;
        self.table_multi_select = None;
        self.table_picker = false;
        if self.uses_prose_canvas() {
            self.prose.cancel_preedit();
            self.slash = None;
            self.focus(window, cx);
            let (direct_hit, hit_table, hit) = {
                let layout = self.prose_layout.borrow();
                (
                    layout.hit_test_block(event.position),
                    layout.table_at(event.position),
                    layout.pos_at_with_affinity(event.position),
                )
            };
            if !direct_hit && self.caret_placed && self.prose.in_raw_block() {
                self.caret_placed = false;
                self.dragging = false;
                self.drag_anchor = None;
                self.prose_overlay_dirty = true;
                self.changed(window, cx);
                return None;
            }
            if !direct_hit && event.click_count >= 2 {
                // Double/triple-clicking in empty whitespace outside any text block
                // must never snap to a distant paragraph above/below and select its words.
                if !self.prose.selection().empty() {
                    let head = self.prose.selection().head();
                    self.prose.set_text_selection(head, head);
                }
                if self.prose.in_table() {
                    self.caret_placed = false;
                }
                self.dragging = false;
                self.drag_anchor = None;
                self.prose_overlay_dirty = true;
                self.changed(window, cx);
                return None;
            }
            if !direct_hit && !event.modifiers.shift && !self.prose.selection().empty() {
                // Clicking empty whitespace outside any text block cleanly cancels
                // the current selection and dismisses the floating bubble menu.
                let head = self.prose.selection().head();
                self.prose.set_text_selection(head, head);
                if self.prose.in_table() {
                    self.caret_placed = false;
                }
                self.dragging = false;
                self.drag_anchor = None;
                self.prose_overlay_dirty = true;
                self.changed(window, cx);
                return None;
            }
            if let Some((pos, _)) = hit
                && let Some(target_table) = self.prose.table_pos_at(pos)
                && hit_table != Some(target_table)
            {
                if self.prose.in_table() {
                    self.caret_placed = false;
                }
                self.dragging = false;
                self.drag_anchor = None;
                self.prose_overlay_dirty = true;
                self.changed(window, cx);
                return None;
            }
            self.dragging = event.click_count == 1;
            self.drag_anchor = None;
            if let Some((pos, downstream)) = hit {
                self.caret_placed = true;
                self.caret_downstream = downstream;
                if event.click_count == 2 {
                    self.prose.select_word_at(pos);
                } else if event.click_count >= 3 {
                    self.prose.select_block_at(pos);
                } else {
                    let anchor = if event.modifiers.shift {
                        self.prose.selection_anchor_pos()
                    } else {
                        pos
                    };
                    if self.dragging {
                        self.drag_anchor = Some(anchor);
                    }
                    let prev_rev = self.prose.committed_revision();
                    self.prose.set_text_selection(anchor, pos);
                    if self.prose.committed_revision() != prev_rev {
                        if self.dragging {
                            self.drag_anchor = Some(self.prose.selection().anchor());
                        }
                        self.after_prose_edit(window, cx);
                        return None;
                    }
                    if self.read_only || event.modifiers.control || event.modifiers.platform {
                        let open_target = if let Some(href) = self.prose.active_link_href() {
                            if href.starts_with("https://") || href.starts_with("http://") {
                                cx.open_url(&href);
                                None
                            } else if !href.trim().is_empty()
                                && !href.to_ascii_lowercase().starts_with("javascript:")
                            {
                                Some(href)
                            } else {
                                None
                            }
                        } else if let Some(wiki_target) = self.prose.wikilink_at(pos) {
                            Some(wiki_target)
                        } else {
                            self.prose.footnote_at(pos).map(|fn_id| format!("^{fn_id}"))
                        };
                        if let Some(target) = open_target {
                            // Stop drag tracking so slight pointer jitter before mouse-up cannot
                            // yank selection back to the clicked link after `jump_to_heading`.
                            self.dragging = false;
                            self.drag_anchor = None;
                            self.prose_overlay_dirty = true;
                            return Some(Changed::OpenTarget(target));
                        }
                    }
                }
            }
            self.prose_overlay_dirty = true;
            self.changed(window, cx);
            return None;
        }
        let index = self
            .editor
            .committed_display_offset(self.hit(event.position), false);
        self.editor.cancel_composition();
        self.slash = None;
        self.caret_placed = true;
        self.focus(window, cx);
        self.dragging = event.click_count == 1;
        let selection = self.editor.selection();
        let mut next = Selection {
            anchor: if event.modifiers.shift {
                selection.anchor
            } else {
                index
            },
            head: index,
        };
        if event.click_count == 2 {
            let text = self.editor.text();
            if let Some(range) = crate::editing::word_range_at(&text, index) {
                next = Selection {
                    anchor: range.start,
                    head: range.end,
                };
            }
        } else if event.click_count >= 3 {
            let text = self.editor.text();
            let start = text[..index].rfind('\n').map_or(0, |i| i + 1);
            let end = text[index..].find('\n').map_or(text.len(), |i| index + i);
            next = Selection {
                anchor: start,
                head: end,
            };
        }
        let _ = self.editor.select(next);
        self.changed(window, cx);
        None
    }
    fn auto_scroll_on_drag_edge(&mut self, pointer_y: Pixels) {
        let viewport = self.scroll.bounds();
        let delta = drag_edge_scroll_delta(
            f32::from(pointer_y),
            f32::from(viewport.top()),
            f32::from(viewport.bottom()),
        );
        if delta.abs() > 0.1 {
            let cur_y = f32::from(-self.scroll.offset().y).max(0.0);
            let max_y = f32::from(self.scroll.max_offset().y).abs();
            let next_y = (cur_y + delta).clamp(0.0, max_y);
            if (next_y - cur_y).abs() > 0.5 {
                self.scroll.set_offset(point(px(0.), px(-next_y)));
            }
        }
    }
    fn handle_drag_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Edge auto-scroll during multi-screen drag selection works identically in both
        // Prose and Source modes so dragging past the top/bottom viewport edge smoothly
        // extends selection across paragraphs without relying on keyboard comfort margins.
        self.auto_scroll_on_drag_edge(event.position.y);
        if self.uses_prose_canvas() {
            let hit = self
                .prose_layout
                .borrow()
                .pos_at_with_affinity(event.position);
            if let Some((pos, downstream)) = hit {
                self.caret_downstream = downstream;
                let anchor = self
                    .drag_anchor
                    .unwrap_or_else(|| self.prose.selection_anchor_pos());
                let prev_rev = self.prose.committed_revision();
                self.prose.set_text_selection(anchor, pos);
                if self.prose.committed_revision() != prev_rev {
                    if self.dragging {
                        self.drag_anchor = Some(self.prose.selection().anchor());
                    }
                    self.after_prose_edit(window, cx);
                    return;
                }
                self.prose_overlay_dirty = true;
                self.changed(window, cx);
            }
            return;
        }
        let at = self.hit(event.position);
        let _ = self.editor.select(Selection {
            anchor: self.editor.selection().anchor,
            head: at,
        });
        self.changed(window, cx);
    }
    pub(super) fn mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(resize) = self.table_resize.clone() {
            match resize.axis {
                crate::desktop::prose_view::TableResizeAxis::Column => {
                    let left_idx = resize.index.saturating_sub(1);
                    let right_idx = resize.index;
                    if right_idx < resize.start_shares.len() && left_idx < right_idx {
                        let table_w = resize.table_width.max(120.0);
                        let delta_share =
                            f32::from(event.position.x - resize.start_pos.x) / table_w;
                        let pair_total =
                            resize.start_shares[left_idx] + resize.start_shares[right_idx];
                        let min_share = (48.0 / table_w).clamp(0.06, pair_total * 0.45);
                        let new_left = (resize.start_shares[left_idx] + delta_share)
                            .clamp(min_share, pair_total - min_share);
                        let mut updated = resize.start_shares;
                        updated[left_idx] = new_left;
                        updated[right_idx] = pair_total - new_left;
                        self.table_col_shares.insert(resize.table_id, updated);
                        cx.notify();
                    }
                }
                crate::desktop::prose_view::TableResizeAxis::Row => {
                    let delta_y = f32::from(event.position.y - resize.start_pos.y);
                    let new_h = (resize.start_height + delta_y).clamp(28.0, 480.0).round();
                    self.table_row_heights
                        .insert((resize.table_id, resize.index), new_h);
                    cx.notify();
                }
            }
            return;
        }
        if let Some(drag) = &mut self.table_drag {
            let dx = f32::from(event.position.x - drag.start_pos.x);
            let dy = f32::from(event.position.y - drag.start_pos.y);
            if drag.can_reorder && !drag.dragging && (dx * dx + dy * dy).sqrt() > 4. {
                drag.dragging = true;
            }
            drag.current_pos = event.position;
            if drag.dragging {
                drag.drop_before = match drag.axis {
                    crate::desktop::prose_view::TableDragAxis::Row => self
                        .prose_layout
                        .borrow()
                        .table_row_drop_before(drag.table_pos, event.position.y, drag.total),
                    crate::desktop::prose_view::TableDragAxis::Column => self
                        .prose_layout
                        .borrow()
                        .table_col_drop_before(drag.table_pos, event.position.x, drag.total),
                };
                cx.notify();
            }
            return;
        }
        if let Some(drag) = &mut self.block_drag {
            let dx = f32::from(event.position.x - drag.start_pos.x);
            let dy = f32::from(event.position.y - drag.start_pos.y);
            if !drag.dragging && (dx * dx + dy * dy).sqrt() > 2. {
                drag.dragging = true;
            }
            drag.current_pos = event.position;
            if drag.dragging {
                let total = self.prose.drag_unit_count();
                drag.drop_before = self
                    .prose_layout
                    .borrow()
                    .drop_before_for_y(event.position.y, total);
                cx.notify();
            }
            return;
        }
        if self.dragging {
            if event.pressed_button != Some(MouseButton::Left) {
                self.dragging = false;
                self.drag_anchor = None;
                return;
            }
            self.handle_drag_move(event, window, cx);
            // Pointer drag manages edge auto-scrolling directly in `auto_scroll_on_drag_edge`;
            // keep keyboard comfort-margin reveal off so dragging never fights the cursor.
            self.reveal = false;
            return;
        }
        // Flicker-free block and table hover tracking directly against measured bounds.
        if self.is_prose_mode() && !self.read_only && self.slash.is_none() {
            let viewport = self.scroll.bounds();
            let (next_block, next_table) = if viewport.contains(&event.position) {
                let layout = self.prose_layout.borrow();
                (
                    layout.top_block_at_y(event.position.y),
                    layout.hovered_table_target(event.position),
                )
            } else {
                (None, None)
            };
            let mut changed = false;
            if next_block != self.hovered_block {
                self.hovered_block = next_block;
                changed = true;
            }
            if next_table != self.hovered_table {
                self.hovered_table = next_table;
                changed = true;
            }
            if changed {
                cx.notify();
            }
        }
    }
    pub(super) fn finish_mouse_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.table_resize.take().is_some() {
            cx.notify();
            return;
        }
        if let Some(drag) = self.table_drag.take() {
            let moved = drag.dragging
                && !self.read_only
                && match drag.axis {
                    crate::desktop::prose_view::TableDragAxis::Row => self.prose.move_table_row_to(
                        drag.table_pos,
                        drag.from_index,
                        drag.drop_before,
                    ),
                    crate::desktop::prose_view::TableDragAxis::Column => self
                        .prose
                        .move_table_column_to(drag.table_pos, drag.from_index, drag.drop_before),
                };
            if moved {
                self.table_multi_select = None;
                let landed = if drag.drop_before > drag.from_index {
                    drag.drop_before.saturating_sub(1)
                } else {
                    drag.drop_before
                };
                self.hovered_table = match drag.axis {
                    crate::desktop::prose_view::TableDragAxis::Row => {
                        Some((drag.table_pos, Some(landed), None))
                    }
                    crate::desktop::prose_view::TableDragAxis::Column => {
                        Some((drag.table_pos, None, Some(landed)))
                    }
                };
                self.after_prose_edit(window, cx);
            } else if !drag.dragging {
                // Click selects a single row/column; Shift+Click selects a contiguous range;
                // Ctrl/Cmd+Click toggles a row/column in a non-contiguous multi-selection.
                self.selected_image = None;
                if drag.toggle_selection {
                    let mut indices = match self.table_multi_select.take() {
                        Some(prev)
                            if prev.table_pos == drag.table_pos && prev.axis == drag.axis =>
                        {
                            prev.indices
                        }
                        _ => match drag.axis {
                            crate::desktop::prose_view::TableDragAxis::Row => self
                                .prose
                                .table_selected_rows(drag.table_pos)
                                .into_iter()
                                .collect(),
                            crate::desktop::prose_view::TableDragAxis::Column => self
                                .prose
                                .table_selected_cols(drag.table_pos)
                                .into_iter()
                                .collect(),
                        },
                    };
                    if !indices.remove(&drag.from_index) {
                        indices.insert(drag.from_index);
                    }
                    match indices.len() {
                        0 => {}
                        1 => {
                            let only = *indices.iter().next().unwrap();
                            let selected = match drag.axis {
                                crate::desktop::prose_view::TableDragAxis::Row => {
                                    self.prose.select_table_row(drag.table_pos, only)
                                }
                                crate::desktop::prose_view::TableDragAxis::Column => {
                                    self.prose.select_table_col(drag.table_pos, only)
                                }
                            };
                            if selected {
                                self.caret_placed = true;
                            }
                        }
                        _ => {
                            self.table_multi_select =
                                Some(crate::desktop::prose_view::TableMultiSelect {
                                    table_pos: drag.table_pos,
                                    axis: drag.axis,
                                    indices,
                                });
                            self.caret_placed = true;
                        }
                    }
                    cx.notify();
                } else {
                    self.table_multi_select = None;
                    let selected = match drag.axis {
                        crate::desktop::prose_view::TableDragAxis::Row => {
                            if drag.extend_selection {
                                let anchor = self
                                    .prose
                                    .table_selection_anchor_row(drag.table_pos)
                                    .unwrap_or(drag.from_index);
                                self.prose.select_table_row_range(
                                    drag.table_pos,
                                    anchor,
                                    drag.from_index,
                                )
                            } else {
                                self.prose.select_table_row(drag.table_pos, drag.from_index)
                            }
                        }
                        crate::desktop::prose_view::TableDragAxis::Column => {
                            if drag.extend_selection {
                                let anchor = self
                                    .prose
                                    .table_selection_anchor_col(drag.table_pos)
                                    .unwrap_or(drag.from_index);
                                self.prose.select_table_col_range(
                                    drag.table_pos,
                                    anchor,
                                    drag.from_index,
                                )
                            } else {
                                self.prose.select_table_col(drag.table_pos, drag.from_index)
                            }
                        }
                    };
                    if selected {
                        self.caret_placed = true;
                    }
                    cx.notify();
                }
            } else {
                cx.notify();
            }
            self.focus(window, cx);
            return;
        }
        if let Some(drag) = self.block_drag.take() {
            if drag.dragging
                && !self.read_only
                && self
                    .prose
                    .move_drag_unit_to(drag.from_index, drag.drop_before)
            {
                let landed = if drag.drop_before > drag.from_index {
                    drag.drop_before.saturating_sub(1)
                } else {
                    drag.drop_before
                };
                self.hovered_block = Some(landed);
                self.after_prose_edit(window, cx);
            } else {
                cx.notify();
            }
            self.focus(window, cx);
            return;
        }
        self.dragging = false;
        self.drag_anchor = None;
        if self.is_prose_mode() && !self.prose.selection().empty() {
            self.prose_overlay_dirty = true;
        }
        cx.emit(Changed::Selection);
        cx.notify();
    }
}

/// Compute the vertical scroll delta (in px) when drag-selecting near or past the
/// top/bottom viewport lip. Keeps the trigger strip narrower (`12px`) than half a
/// default prose line (`14px`) with a gentle `3px` minimum step so horizontal word
/// selection on the top/bottom visible line never triggers runaway scrolling on
/// high-polling-rate mice.
fn drag_edge_scroll_delta(pointer_y: f32, viewport_top: f32, viewport_bottom: f32) -> f32 {
    if viewport_bottom - viewport_top <= 80.0 {
        return 0.0;
    }
    const EDGE_ZONE: f32 = 12.0;
    let top_dist = (viewport_top + EDGE_ZONE) - pointer_y;
    let bot_dist = pointer_y - (viewport_bottom - EDGE_ZONE);
    if top_dist > 0.0 {
        -(top_dist * 0.5).clamp(3.0, 48.0)
    } else if bot_dist > 0.0 {
        (bot_dist * 0.5).clamp(3.0, 48.0)
    } else {
        0.0
    }
}

pub(super) fn point_fn(x: Pixels, y: Pixels) -> Point<Pixels> {
    point(x, y)
}

#[cfg(test)]
mod tests {
    use super::drag_edge_scroll_delta;

    #[::core::prelude::v1::test]
    fn drag_edge_scroll_ignores_first_and_last_line_centerlines_and_ramps_smoothly() {
        let (top, bottom) = (100.0_f32, 900.0_f32);
        // Default 16px * 1.75 = 28px line height -> centerlines sit 14px inside edges.
        assert_eq!(drag_edge_scroll_delta(top + 14.0, top, bottom), 0.0);
        assert_eq!(drag_edge_scroll_delta(bottom - 14.0, top, bottom), 0.0);
        // Grazing the 12px lip uses a gentle 3px minimum step and ramps smoothly past edge.
        assert_eq!(drag_edge_scroll_delta(bottom - 10.0, top, bottom), 3.0);
        assert_eq!(drag_edge_scroll_delta(bottom, top, bottom), 6.0);
        assert_eq!(drag_edge_scroll_delta(bottom + 36.0, top, bottom), 24.0);
        assert_eq!(drag_edge_scroll_delta(bottom + 200.0, top, bottom), 48.0);
        // Top edge mirrors bottom edge cleanly.
        assert_eq!(drag_edge_scroll_delta(top + 10.0, top, bottom), -3.0);
        assert_eq!(drag_edge_scroll_delta(top, top, bottom), -6.0);
        assert_eq!(drag_edge_scroll_delta(top - 200.0, top, bottom), -48.0);
        // Degenerate tiny viewport disables edge scrolling.
        assert_eq!(drag_edge_scroll_delta(100.0, 100.0, 170.0), 0.0);
    }
}
