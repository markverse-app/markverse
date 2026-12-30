//! Top-level virtualized ProseMirror document canvas renderer and block-row chrome.

use super::ai_effects::{render_ai_settled_capsule, render_soft_paper_shimmer};
use super::blocks::{BlockCtx, render_block_node};
use super::hooks::{BlockBoundsProbe, ProseRootHook, ProseTailHook};
use super::inline_ai::{render_ghost_ink_overlay, render_inline_ai_panel};
use super::layout::{BlockDrag, VIRTUALIZE_THRESHOLD};
use crate::ai::InlineAiPhase;
use crate::desktop::assets::icon;
use crate::desktop::writer::Writer;
use crate::rich_editor::model::Node;
use gpui_kit::{
    component::{
        Sizable,
        button::{Button, ButtonVariants},
    },
    prelude::*,
    *,
};
use serde_json::Value;

/// Render the entire ProseMirror document tree into native GPUI elements.
pub(in crate::desktop) fn render_prose_canvas(
    writer: &Writer,
    cx: &mut Context<Writer>,
) -> AnyElement {
    let p = writer.palette;
    let doc = writer.prose.doc().clone();
    let active_top = writer.prose.active_top_block_index();
    let active_table_pos = writer.prose.active_table_pos();
    let is_empty = writer.prose.is_empty();
    let hovered_block = writer.hovered_block;
    let block_drag = writer.block_drag.clone();
    let sel = writer.prose.selection();
    let sel_empty = sel.empty();
    let sel_head = sel.head();
    let total_blocks = doc.child_count();
    let hidden = if writer.is_prose_mode() && !writer.folded_headings.borrow().is_empty() {
        let index = |pos| doc.resolve(pos).map_or(0, |r| r.index(0));
        writer
            .folded_headings
            .borrow_mut()
            .hidden(&doc, index(sel.from())..index(sel.to()) + 1)
    } else {
        Vec::new()
    };
    let is_hidden = |i: usize| hidden.get(i).copied().unwrap_or(false);
    let total_units = writer.prose.drag_unit_count();
    let prose_size = writer.prose_size;
    let lh_ratio = writer.line_height_ratio;
    let first_line_h = px(prose_size * lh_ratio);
    let grab_active = block_drag.is_some();
    let heading_flash = writer.heading_flash.and_then(|(fpos, started)| {
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(started)
            .as_secs_f32();
        if elapsed >= 0.78 {
            None
        } else {
            let peak = if p.dark { 0.16 } else { 0.10 };
            let factor = if elapsed < 0.14 {
                (elapsed / 0.14).clamp(0.0, 1.0)
            } else {
                let fade = ((elapsed - 0.14) / 0.64).clamp(0.0, 1.0);
                (1.0 - fade) * (1.0 - fade)
            };
            Some((fpos, peak * factor))
        }
    });
    let ai_settle_flash = writer
        .ai_settle_flash
        .and_then(|(start_b, end_b, started)| {
            let elapsed = cx
                .background_executor()
                .now()
                .saturating_duration_since(started)
                .as_secs_f32();
            (elapsed < 0.78).then_some((start_b, end_b, elapsed))
        });
    let ai_target_state = writer.inline_ai.as_ref().map(|s| {
        let now = cx.background_executor().now();
        let thinking_t = match s.phase {
            InlineAiPhase::Thinking { started_at } => {
                Some(now.saturating_duration_since(started_at).as_secs_f32())
            }
            _ => None,
        };
        let is_prompting = matches!(s.phase, InlineAiPhase::Prompting);
        (
            s.start_block_index,
            s.block_index,
            s.target_unit_index,
            thinking_t,
            is_prompting,
        )
    });
    let reduced_motion = cx.reduce_motion();
    let expand_fade = if writer.is_prose_mode() {
        writer
            .folded_headings
            .borrow_mut()
            .expand_fade_state(cx.background_executor().now(), reduced_motion)
    } else {
        None
    };

    // Use `gap(0)` + per-unit padding so adjacent draggable-unit bounds touch edge-to-edge
    // with zero dead zones when moving the mouse vertically across blocks and list items.
    let mut column = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(0.))
        .child(ProseRootHook {
            writer: cx.entity(),
            layout: writer.prose_layout.clone(),
        });

    #[allow(clippy::too_many_arguments)]
    let wrap_unit = |unit_idx: usize,
                     block_index: usize,
                     list_item_index: Option<usize>,
                     unit_pos: usize,
                     outer_mt: Pixels,
                     outer_mb: Pixels,
                     pad_y: Pixels,
                     handle_top: Pixels,
                     handle_h: Pixels,
                     content_el: AnyElement,
                     cx: &mut Context<Writer>|
     -> AnyElement {
        let is_grabbed = block_drag
            .as_ref()
            .is_some_and(|d| d.from_index == unit_idx);
        let is_being_dragged = block_drag
            .as_ref()
            .is_some_and(|d| d.dragging && d.from_index == unit_idx);
        let show_drop_before = block_drag.as_ref().is_some_and(|d| {
            d.dragging
                && d.drop_before == unit_idx
                && d.drop_before != d.from_index
                && d.drop_before != d.from_index + 1
        });
        let show_drop_after_last = unit_idx + 1 == total_units
            && block_drag.as_ref().is_some_and(|d| {
                d.dragging && d.drop_before == total_units && d.from_index + 1 != total_units
            });
        // While dragging a unit, keep its `+` and `⋮⋮` visible (just like Notion / NSH);
        // otherwise show handles on the hovered unit.
        let show_handle = !writer.read_only
            && writer.slash.is_none()
            && sel_empty
            && if grab_active {
                is_grabbed
            } else {
                hovered_block == Some(unit_idx)
            };

        let drop_line = |at_bottom: bool| {
            div()
                .absolute()
                .left(px(-4.))
                .right(px(-4.))
                .when(!at_bottom, |d| d.top(px(-2.)))
                .when(at_bottom, |d| d.bottom(px(-2.)))
                .h(px(2.))
                .rounded_full()
                .bg(rgb(p.accent))
                .child(
                    div()
                        .absolute()
                        .left(px(-3.))
                        .top(px(-2.))
                        .size(px(6.))
                        .rounded_full()
                        .bg(rgb(p.accent)),
                )
        };

        div()
            .id(("drag-unit", unit_idx))
            .relative()
            .w_full()
            .mt(outer_mt)
            .mb(outer_mb)
            .py(pad_y)
            .flex()
            .items_start()
            .child(BlockBoundsProbe {
                index: unit_idx,
                block_index,
                layout: writer.prose_layout.clone(),
            })
            .child(
                div()
                    .id(("block-handle", unit_idx))
                    .w(px(74.))
                    .h(handle_h)
                    .mt(handle_top)
                    .pr(px(10.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(1.))
                    .when(show_handle, |d| {
                        d.on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                            .when(writer.ai_enabled && writer.inline_ai.is_none(), |d| {
                                d.child(
                                    div()
                                        .id(("blk-ai", unit_idx))
                                        .role(Role::Button)
                                        .aria_label(crate::i18n::current().handle_ai_block)
                                        .size(px(21.))
                                        .rounded(px(5.))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_color(Hsla {
                                            a: 0.78,
                                            ..rgb(p.accent).into()
                                        })
                                        .hover(|s| {
                                            s.bg(p.accent_soft(if p.dark { 0.22 } else { 0.12 }))
                                                .text_color(rgb(p.accent))
                                        })
                                        .tooltip(move |w, c| {
                                            gpui_kit::component::tooltip::Tooltip::new(
                                                crate::i18n::current().handle_ai_block,
                                            )
                                            .build(w, c)
                                        })
                                        .child(crate::desktop::controls::AnimatedWand::new(
                                            ("gutter-wand-icon", block_index),
                                            px(13.5),
                                        ))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |s, _, w, c| {
                                                c.stop_propagation();
                                                if let Some(item_idx) = list_item_index {
                                                    s.open_inline_ai_for_list_item(
                                                        block_index,
                                                        item_idx,
                                                        unit_idx,
                                                        w,
                                                        c,
                                                    );
                                                } else {
                                                    s.open_inline_ai_mode(
                                                        Some(block_index),
                                                        false,
                                                        w,
                                                        c,
                                                    );
                                                }
                                            }),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .id(("blk-add", unit_idx))
                                    .role(Role::Button)
                                    .aria_label(crate::i18n::current().handle_insert_below)
                                    .size(px(21.))
                                    .rounded(px(5.))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(Hsla {
                                        a: 0.72,
                                        ..rgb(p.muted).into()
                                    })
                                    .hover(|s| s.bg(rgb(p.hover)).text_color(rgb(p.ink)))
                                    .tooltip(move |w, c| {
                                        gpui_kit::component::tooltip::Tooltip::new(
                                            crate::i18n::current().handle_insert_slash,
                                        )
                                        .build(w, c)
                                    })
                                    .child(icon("plus").with_size(px(15.)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |s, _, w, c| {
                                            c.stop_propagation();
                                            s.block_drag = None;
                                            if !s.read_only && s.prose.insert_after_unit(unit_pos) {
                                                s.prose.insert_text("/");
                                                s.slash = Some(0);
                                                s.after_prose_edit(w, c);
                                            }
                                            s.focus(w, c);
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id(("blk-grip", unit_idx))
                                    .role(Role::Button)
                                    .aria_label(crate::i18n::current().handle_drag_reorder)
                                    .size(px(21.))
                                    .rounded(px(5.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(is_grabbed, |b| {
                                        #[cfg(target_os = "windows")]
                                        let b = b.cursor_pointer();
                                        #[cfg(not(target_os = "windows"))]
                                        let b = b.cursor_grabbing();
                                        b.bg(Hsla {
                                            a: if p.dark { 0.24 } else { 0.14 },
                                            ..rgb(p.accent).into()
                                        })
                                        .text_color(rgb(p.accent))
                                    })
                                    .when(!is_grabbed, |b| {
                                        #[cfg(target_os = "windows")]
                                        let b = b.cursor_pointer();
                                        #[cfg(not(target_os = "windows"))]
                                        let b = b.cursor_grab();
                                        b.text_color(Hsla {
                                            a: 0.72,
                                            ..rgb(p.muted).into()
                                        })
                                        .hover(|s| s.bg(rgb(p.hover)).text_color(rgb(p.ink)))
                                    })
                                    .tooltip(move |w, c| {
                                        gpui_kit::component::tooltip::Tooltip::new(
                                            crate::i18n::current().handle_drag_reorder,
                                        )
                                        .build(w, c)
                                    })
                                    .child(icon("grip").with_size(px(15.)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |s, event: &MouseDownEvent, _, c| {
                                            c.stop_propagation();
                                            s.slash = None;
                                            s.block_drag = Some(BlockDrag {
                                                from_index: unit_idx,
                                                start_pos: event.position,
                                                current_pos: event.position,
                                                dragging: false,
                                                preview: s.prose.drag_unit_preview(unit_idx),
                                                drop_before: unit_idx,
                                            });
                                            c.notify();
                                        }),
                                    ),
                            )
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .relative()
                    .when_some(
                        heading_flash.and_then(|(fpos, alpha)| {
                            (fpos >= unit_pos && fpos <= unit_pos + 1 && alpha > 0.002)
                                .then_some(alpha)
                        }),
                        |d, alpha| {
                            d.child(
                                div()
                                    .absolute()
                                    .top(px(-3.))
                                    .bottom(px(-3.))
                                    .left(px(-8.))
                                    .right(px(-8.))
                                    .rounded(px(8.))
                                    .bg(p.accent_soft(alpha)),
                            )
                        },
                    )
                    .when_some(
                        ai_settle_flash.and_then(|(start_b, end_b, elapsed)| {
                            if block_index < start_b || block_index > end_b {
                                return None;
                            }
                            // Peak on frame 0 simultaneously with the text change,
                            // then dissolve smoothly top-to-bottom like ink settling.
                            let tail_extra = if reduced_motion {
                                0.0
                            } else {
                                (block_index.saturating_sub(start_b) as f32 * 0.018).min(0.14)
                            };
                            let dur = 0.62 + tail_extra;
                            let t = (elapsed / dur).clamp(0.0, 1.0);
                            let env = if reduced_motion {
                                1.0 - t
                            } else {
                                (1.0 - t).powi(3)
                            };
                            (env > 0.004).then_some((
                                env,
                                block_index > start_b,
                                block_index < end_b,
                            ))
                        }),
                        |d, (env, has_prev, has_next)| {
                            let wash_a = env * if p.dark { 0.12 } else { 0.065 };
                            let rail_a = env * if p.dark { 0.72 } else { 0.56 };
                            let mut wash = div()
                                .absolute()
                                .top(px(if has_prev { -4. } else { -2. }))
                                .bottom(px(if has_next { -4. } else { -2. }))
                                .left(px(-8.))
                                .right(px(-8.))
                                .bg(p.accent_soft(wash_a));
                            if !has_prev {
                                wash = wash.rounded_t(px(6.));
                            }
                            if !has_next {
                                wash = wash.rounded_b(px(6.));
                            }
                            let mut rail = div()
                                .absolute()
                                .top(px(if has_prev { -8. } else { 1. }))
                                .bottom(px(if has_next { -8. } else { 1. }))
                                .left(px(-10.))
                                .w(px(2.5))
                                .bg(p.accent_soft(rail_a));
                            if !has_prev {
                                rail = rail.rounded_t(px(2.));
                            }
                            if !has_next {
                                rail = rail.rounded_b(px(2.));
                            }
                            d.child(wash).child(rail)
                        },
                    )
                    .when_some(
                        ai_target_state.and_then(|(start_b, end_b, target_u, _, prompting)| {
                            if !prompting {
                                return None;
                            }
                            match target_u {
                                Some(u) => (unit_idx == u).then_some((false, false)),
                                None => (block_index >= start_b && block_index <= end_b)
                                    .then_some((block_index > start_b, block_index < end_b)),
                            }
                        }),
                        |d, (has_prev, has_next)| {
                            d.child(
                                div()
                                    .absolute()
                                    .top(px(if has_prev { -4. } else { -2. }))
                                    .bottom(px(if has_next { -4. } else { -2. }))
                                    .left(px(-8.))
                                    .right(px(-8.))
                                    .rounded(px(6.))
                                    .bg(p.accent_soft(if p.dark { 0.09 } else { 0.048 })),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .top(px(if has_prev { -8. } else { 1. }))
                                    .bottom(px(if has_next { -8. } else { 1. }))
                                    .left(px(-10.))
                                    .w(px(2.5))
                                    .rounded_full()
                                    .bg(p.accent_soft(if p.dark { 0.80 } else { 0.65 })),
                            )
                        },
                    )
                    .when_some(
                        ai_target_state.and_then(|(start_b, end_b, target_u, thinking_t, _)| {
                            let elapsed = thinking_t?;
                            let (matched, has_prev, has_next, offset, total) = match target_u {
                                Some(u) => (unit_idx == u, false, false, 0usize, 1usize),
                                None => {
                                    let m = block_index >= start_b && block_index <= end_b;
                                    let total = end_b.saturating_sub(start_b) + 1;
                                    (
                                        m,
                                        block_index > start_b,
                                        block_index < end_b,
                                        block_index.saturating_sub(start_b),
                                        total,
                                    )
                                }
                            };
                            matched.then_some((elapsed, has_prev, has_next, offset, total))
                        }),
                        |d, (elapsed, has_prev, has_next, offset, total)| {
                            d.child(render_soft_paper_shimmer(
                                p,
                                elapsed,
                                has_prev,
                                has_next,
                                offset,
                                total,
                                reduced_motion,
                            ))
                        },
                    )
                    .when(is_grabbed, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top(px(-2.))
                                .bottom(px(-2.))
                                .left(px(-6.))
                                .right(px(-6.))
                                .rounded(px(6.))
                                .bg(Hsla {
                                    a: if p.dark {
                                        if is_being_dragged { 0.18 } else { 0.12 }
                                    } else if is_being_dragged {
                                        0.11
                                    } else {
                                        0.07
                                    },
                                    ..rgb(p.accent).into()
                                }),
                        )
                    })
                    .when(show_drop_before, |d| d.child(drop_line(false)))
                    .when(show_drop_after_last, |d| d.child(drop_line(true)))
                    .child(
                        div()
                            .w_full()
                            .when(
                                ai_target_state.is_some_and(
                                    |(start_b, end_b, target_u, thinking_t, _)| {
                                        let matched = match target_u {
                                            Some(u) => unit_idx == u,
                                            None => block_index >= start_b && block_index <= end_b,
                                        };
                                        thinking_t.is_some() && matched
                                    },
                                ),
                                |d| d.opacity(0.62),
                            )
                            .child(content_el),
                    ),
            )
            .into_any_element()
    };

    let effective_col = crate::desktop::writer::effective_prose_column(
        writer.column,
        f32::from(writer.scroll.bounds().size.width),
    );
    let estimate_block_h = |node: &Node| -> f32 {
        let name = node.ty().name();
        let col_px = effective_col.max(360.0);
        let chars_per_line = (col_px / (prose_size * 0.92)).max(18.0);
        let text_lines = |txt: &str| -> f32 {
            if txt.is_empty() {
                return 1.0;
            }
            txt.split('\n')
                .map(|line| {
                    let w: f32 = line
                        .chars()
                        .map(|c| if c.is_ascii() { 0.56 } else { 1.0 })
                        .sum();
                    (w / chars_per_line).ceil().max(1.0)
                })
                .sum::<f32>()
                .max(1.0)
        };
        match name {
            "heading" => {
                let level = node
                    .attrs()
                    .get("level")
                    .and_then(Value::as_u64)
                    .unwrap_or(2);
                let mt = match level {
                    1 => 28.0,
                    2 => 22.0,
                    3 => 16.0,
                    _ => 12.0,
                };
                let scale = match level {
                    1 => 1.85,
                    2 => 1.44,
                    3 => 1.22,
                    _ => 1.08,
                };
                mt + text_lines(&node.text_content()) * prose_size * scale * 1.32 + 6.0
            }
            "codeBlock" => {
                let raw = node.attrs().get("raw").and_then(Value::as_str);
                if raw == Some("html") {
                    84.0
                } else {
                    let lines = node.text_content().lines().count().max(1) as f32;
                    lines * (prose_size * 0.88 * 1.55) + 46.0
                }
            }
            "bulletList" | "orderedList" | "taskList" => {
                let mut sum = 6.0;
                for i in 0..node.child_count() {
                    let item = node.child(i);
                    sum += text_lines(&item.text_content()) * prose_size * lh_ratio + 6.0;
                }
                sum.max(32.0)
            }
            "table" => (node.child_count().max(1) as f32) * 36.0 + 24.0,
            "horizontalRule" => 29.0,
            "blockquote" => text_lines(&node.text_content()) * prose_size * lh_ratio + 20.0,
            _ => text_lines(&node.text_content()) * prose_size * lh_ratio + 13.0,
        }
    };

    let drag_units_for_block = |node: &Node| -> usize {
        match node.ty().name() {
            "bulletList" | "orderedList" | "taskList" => node.child_count(),
            _ => 1,
        }
    };
    fn advance_skipped_block_indices(
        node: &Node,
        code_idx: &mut usize,
        task_idx: &mut usize,
        table_idx: &mut usize,
    ) {
        match node.ty().name() {
            "codeBlock" => {
                *code_idx += 1;
                return;
            }
            "taskItem" => *task_idx += 1,
            "table" => *table_idx += 1,
            _ => {}
        }
        for i in 0..node.child_count() {
            advance_skipped_block_indices(node.child(i), code_idx, task_idx, table_idx);
        }
    }

    // Viewport virtualization for large documents (> VIRTUALIZE_THRESHOLD top-level blocks).
    let (vis_start, vis_end, top_spacer_h, bottom_spacer_h) = {
        let mut layout = writer.prose_layout.borrow_mut();
        layout.total_blocks = total_blocks;
        if total_blocks <= VIRTUALIZE_THRESHOLD {
            if layout.measured_heights.len() != total_blocks {
                layout.measured_heights.resize(total_blocks, 0.0);
            }
            (0, total_blocks, 0.0_f32, 0.0_f32)
        } else {
            let metrics = (prose_size, effective_col.round());
            layout.reconcile_measured_heights(metrics, &doc);
            for (i, h) in layout
                .measured_heights
                .iter_mut()
                .enumerate()
                .take(total_blocks)
            {
                if is_hidden(i) {
                    *h = 0.0;
                } else if *h <= 0.0 {
                    *h = estimate_block_h(doc.child(i));
                }
            }
            let view_h = f32::from(writer.scroll.bounds().size.height).max(900.0);
            let total_est_h: f32 = layout.measured_heights.iter().sum();
            let max_est_scroll = (total_est_h - view_h).max(0.0);
            let mut scroll_y = f32::from(-writer.scroll.offset().y).max(0.0);
            if scroll_y > max_est_scroll + view_h * 0.25 {
                scroll_y = max_est_scroll;
                writer.scroll.set_offset(point(px(0.), px(-scroll_y)));
            }
            let overscan = (view_h * 1.25).max(1200.0);
            // If caret/search reveal targets a block outside the current virtualized window,
            // shift the scroll offset immediately on this frame so it renders with zero lag.
            // Check the block's full vertical span `[block_top, block_bottom]` so tall blocks
            // (large tables, long code blocks, long lists) already visible in the viewport
            // never get yanked back to their top edge on reveal.
            if writer.reveal && active_top < total_blocks {
                let block_top: f32 = layout.measured_heights[..active_top].iter().sum();
                let block_h = layout.measured_heights[active_top].max(0.0);
                if should_virtual_reveal_jump(block_top, block_h, scroll_y, view_h, overscan) {
                    scroll_y = (block_top - view_h * 0.35).max(0.0);
                    writer.scroll.set_offset(point(px(0.), px(-scroll_y)));
                }
            }
            layout.last_virtual_scroll_y = scroll_y;
            let win_top = (scroll_y - overscan).max(0.0);
            let win_bot = scroll_y + view_h + overscan;

            let mut acc = 0.0_f32;
            let mut start = total_blocks;
            let mut end = 0usize;
            let mut top_h = 0.0_f32;
            let mut bot_h = 0.0_f32;
            for (i, &h) in layout.measured_heights.iter().enumerate() {
                let next_acc = acc + h;
                if next_acc < win_top {
                    top_h += h;
                } else if acc <= win_bot {
                    if start == total_blocks {
                        start = i;
                    }
                    end = i + 1;
                } else {
                    bot_h += h;
                }
                acc = next_acc;
            }
            if start >= end {
                start = total_blocks.saturating_sub(1);
                end = total_blocks;
            }
            (start, end, top_h, bot_h)
        }
    };

    if top_spacer_h > 0.5 {
        column = column.child(div().w_full().h(px(top_spacer_h)).flex_shrink_0());
    }

    let mut pos = 0usize;
    let mut unit_idx = 0usize;
    let mut code_idx = 0usize;
    let mut task_idx = 0usize;
    let mut table_idx = 0usize;
    for child_index in 0..total_blocks {
        let child = doc.child(child_index).clone();
        let node_pos = pos;
        let node_size = child.node_size();
        if is_hidden(child_index) || child_index < vis_start || child_index >= vis_end {
            unit_idx += drag_units_for_block(&child);
            advance_skipped_block_indices(&child, &mut code_idx, &mut task_idx, &mut table_idx);
            pos += node_size;
            continue;
        }
        // In-place AI transformation: once streaming tokens arrive (or in Reviewing),
        // seamlessly transform the targeted block range directly on the paper instead
        // of stacking a dimmed original block above a duplicate preview card.
        if let Some(session) = writer.inline_ai.as_ref().filter(|s| {
            let (eff_start, eff_end) = s.effective_block_range();
            !s.is_draft()
                && s.target_unit_index.is_none()
                && matches!(
                    s.phase,
                    InlineAiPhase::Streaming { .. } | InlineAiPhase::Reviewing
                )
                && !s.proposal.trim().is_empty()
                && child_index >= eff_start
                && child_index <= eff_end
        }) {
            let (_, eff_end) = session.effective_block_range();
            if child_index == eff_end {
                column = column.child(render_inline_ai_panel(writer, session, p, cx));
            }
            unit_idx += drag_units_for_block(&child);
            advance_skipped_block_indices(&child, &mut code_idx, &mut task_idx, &mut table_idx);
            pos += node_size;
            continue;
        }
        let dimmed =
            writer.paragraph_focus && writer.caret_placed && !is_empty && child_index != active_top;
        let name = child.ty().name();

        if name == "bulletList" || name == "orderedList" {
            // Render each direct list item as its own independently hoverable & draggable unit!
            let ordered = name == "orderedList";
            let start_num = child
                .attrs()
                .get("start")
                .and_then(Value::as_u64)
                .unwrap_or(1);
            let item_count = child.child_count();
            let mut item_pos = node_pos + 1;
            let item_ctx = BlockCtx {
                dimmed,
                task_done: false,
                in_quote: false,
                in_table: false,
                in_table_header: false,
                list_depth: 1,
                active_table_pos,
                show_empty_placeholder: false,
                hide_prefix_bytes: 0,
            };
            for i in 0..item_count {
                let item = child.child(i).clone();
                let item_sz = item.node_size();
                let marker = if ordered {
                    format!("{}.", start_num + i as u64)
                } else {
                    "•".to_owned()
                };
                let mut item_body = div().flex_1().min_w_0().flex().flex_col().gap(px(2.));
                let mut ipos = item_pos + 1;
                for j in 0..item.child_count() {
                    let sub = item.child(j).clone();
                    let ssz = sub.node_size();
                    item_body = item_body.child(render_block_node(
                        writer,
                        &sub,
                        ipos,
                        item_ctx,
                        &mut code_idx,
                        &mut task_idx,
                        &mut table_idx,
                        cx,
                    ));
                    ipos += ssz;
                }
                let item_el = div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .pl(px(4.))
                    .child(
                        div()
                            .w(px(20.))
                            .h(first_line_h)
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_end()
                            .text_size(px(if ordered {
                                prose_size * 0.94
                            } else {
                                prose_size * 1.05
                            }))
                            .text_color(Hsla {
                                a: if dimmed {
                                    0.25
                                } else if ordered {
                                    0.72
                                } else {
                                    0.84
                                },
                                ..rgb(if ordered { p.muted } else { p.ink }).into()
                            })
                            .child(marker),
                    )
                    .child(item_body)
                    .into_any_element();
                let mt = if i == 0 { px(3.) } else { px(0.) };
                let mb = if i + 1 == item_count { px(3.) } else { px(0.) };
                let item_ai_replacing = writer.inline_ai.as_ref().filter(|s| {
                    s.target_unit_index == Some(unit_idx)
                        && !s.is_draft()
                        && matches!(
                            s.phase,
                            InlineAiPhase::Streaming { .. } | InlineAiPhase::Reviewing
                        )
                        && !s.proposal.trim().is_empty()
                });
                if let Some(session) = item_ai_replacing {
                    column = column.child(render_inline_ai_panel(writer, session, p, cx));
                } else {
                    let row = wrap_unit(
                        unit_idx,
                        child_index,
                        Some(i),
                        item_pos,
                        mt,
                        mb,
                        px(1.5),
                        px(0.),
                        px((prose_size * 1.68 + 2.).max(28.)),
                        item_el,
                        cx,
                    );
                    column = column.child(row);
                    if let Some(session) = writer
                        .inline_ai
                        .as_ref()
                        .filter(|s| s.target_unit_index == Some(unit_idx))
                    {
                        column = column.child(render_inline_ai_panel(writer, session, p, cx));
                    }
                }
                unit_idx += 1;
                item_pos += item_sz;
            }
            if let Some(session) = writer.inline_ai.as_ref().filter(|s| {
                s.target_unit_index.is_none() && s.effective_block_range().1 == child_index
            }) {
                column = column.child(render_inline_ai_panel(writer, session, p, cx));
            }
            if let Some(ghost) = writer
                .ghost_ink
                .as_ref()
                .filter(|g| g.block_index == child_index)
            {
                column = column.child(render_ghost_ink_overlay(writer, ghost, p, cx));
            }
            pos += node_size;
            continue;
        }

        if name == "taskList" {
            // Render each direct task item as its own independently hoverable & draggable unit!
            let item_count = child.child_count();
            let mut item_pos = node_pos + 1;
            for i in 0..item_count {
                let item = child.child(i).clone();
                let item_sz = item.node_size();
                let my_task_id = task_idx;
                task_idx += 1;
                let checked = item
                    .attrs()
                    .get("checked")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let item_ctx = BlockCtx {
                    dimmed,
                    task_done: checked,
                    in_quote: false,
                    in_table: false,
                    in_table_header: false,
                    list_depth: 1,
                    active_table_pos,
                    show_empty_placeholder: false,
                    hide_prefix_bytes: 0,
                };
                let mut item_body = div().flex_1().min_w_0().flex().flex_col().gap(px(2.));
                let mut ipos = item_pos + 1;
                for j in 0..item.child_count() {
                    let sub = item.child(j).clone();
                    let ssz = sub.node_size();
                    item_body = item_body.child(render_block_node(
                        writer,
                        &sub,
                        ipos,
                        item_ctx,
                        &mut code_idx,
                        &mut task_idx,
                        &mut table_idx,
                        cx,
                    ));
                    ipos += ssz;
                }
                let toggle_pos = item_pos;
                let item_el = div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .child(
                        div()
                            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                            .h(first_line_h)
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .child(
                                Button::new(("task", my_task_id))
                                    .cursor_pointer()
                                    .ghost()
                                    .w(px(24.))
                                    .h(px(24.))
                                    .p(px(0.))
                                    .rounded(px(5.))
                                    .accessibility_label(if checked {
                                        crate::i18n::current().task_mark_incomplete
                                    } else {
                                        crate::i18n::current().task_mark_complete
                                    })
                                    .child(
                                        div()
                                            .size(px(15.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .border_1()
                                            .border_color(rgb(if checked {
                                                p.accent
                                            } else {
                                                p.muted
                                            }))
                                            .when(checked, |d| {
                                                d.bg(rgb(p.accent)).text_color(rgb(p.on_accent()))
                                            })
                                            .rounded(px(4.))
                                            .when(checked, |d| {
                                                d.child(icon("check").with_size(px(11.)))
                                            }),
                                    )
                                    .on_click(cx.listener(move |s, _, w, c| {
                                        if !s.read_only && s.prose.toggle_task_at(toggle_pos) {
                                            s.after_prose_edit(w, c);
                                        }
                                        s.focus(w, c);
                                    })),
                            ),
                    )
                    .child(item_body)
                    .into_any_element();
                let mt = if i == 0 { px(3.) } else { px(0.) };
                let mb = if i + 1 == item_count { px(3.) } else { px(0.) };
                let item_ai_replacing = writer.inline_ai.as_ref().filter(|s| {
                    s.target_unit_index == Some(unit_idx)
                        && !s.is_draft()
                        && matches!(
                            s.phase,
                            InlineAiPhase::Streaming { .. } | InlineAiPhase::Reviewing
                        )
                        && !s.proposal.trim().is_empty()
                });
                if let Some(session) = item_ai_replacing {
                    column = column.child(render_inline_ai_panel(writer, session, p, cx));
                } else {
                    let row = wrap_unit(
                        unit_idx,
                        child_index,
                        Some(i),
                        item_pos,
                        mt,
                        mb,
                        px(1.5),
                        px(0.),
                        px((prose_size * 1.68 + 2.).max(28.)),
                        item_el,
                        cx,
                    );
                    column = column.child(row);
                    if let Some(session) = writer
                        .inline_ai
                        .as_ref()
                        .filter(|s| s.target_unit_index == Some(unit_idx))
                    {
                        column = column.child(render_inline_ai_panel(writer, session, p, cx));
                    }
                }
                unit_idx += 1;
                item_pos += item_sz;
            }
            if let Some(session) = writer.inline_ai.as_ref().filter(|s| {
                s.target_unit_index.is_none() && s.effective_block_range().1 == child_index
            }) {
                column = column.child(render_inline_ai_panel(writer, session, p, cx));
            }
            if let Some(ghost) = writer
                .ghost_ink
                .as_ref()
                .filter(|g| g.block_index == child_index)
            {
                column = column.child(render_ghost_ink_overlay(writer, ghost, p, cx));
            }
            pos += node_size;
            continue;
        }

        // Pure structural HTML wrappers (`<div align="center">`, `</div>`, comments)
        // take zero visual space when not being edited, so they never leave blank gaps.
        if name == "codeBlock" && child.attrs().get("raw").and_then(Value::as_str) == Some("html") {
            let sel = writer.prose.selection();
            let editing_raw = writer.caret_placed
                && !writer.read_only
                && sel.from() >= node_pos
                && sel.to() <= node_pos + node_size;
            if !editing_raw
                && !crate::desktop::html_preview::html_has_visible_content(&child.text_content())
            {
                unit_idx += 1;
                pos += node_size;
                continue;
            }
        }

        // Non-list top-level block: 1 draggable unit with exact first-line handle centering.
        let (outer_mt, handle_top, handle_h) = match name {
            "heading" => {
                let level = child
                    .attrs()
                    .get("level")
                    .and_then(Value::as_u64)
                    .unwrap_or(1) as u8;
                let mt = if child_index == 0 {
                    px(0.)
                } else {
                    match level {
                        1 => px(28.),
                        2 => px(22.),
                        3 => px(16.),
                        _ => px(12.),
                    }
                };
                let scale = match level {
                    1 => 1.85,
                    2 => 1.44,
                    3 => 1.22,
                    4 => 1.08,
                    _ => 0.98,
                };
                let lh_mult = match level {
                    1 => 1.28,
                    2 => 1.32,
                    3 => 1.36,
                    _ => 1.42,
                };
                let first_h = (prose_size * scale * lh_mult).max(28.);
                (mt, px(0.), px(first_h))
            }
            "blockquote" => (px(0.), px(4.), px((prose_size * lh_ratio).max(28.))),
            "codeBlock" | "table" => (px(6.), px(8.), px(32.)),
            "horizontalRule" => (px(0.), px(0.), px(29.)),
            _ => (px(0.), px(0.), px((prose_size * lh_ratio + 2.).max(28.))),
        };

        let is_active_empty_para = !writer.read_only
            && name == "paragraph"
            && child.content().size() == 0
            && (is_empty || (sel_empty && sel_head == node_pos + 1));

        let block_el = render_block_node(
            writer,
            &child,
            node_pos,
            BlockCtx {
                dimmed,
                task_done: false,
                in_quote: false,
                in_table: false,
                in_table_header: false,
                list_depth: 0,
                active_table_pos,
                show_empty_placeholder: is_active_empty_para,
                hide_prefix_bytes: 0,
            },
            &mut code_idx,
            &mut task_idx,
            &mut table_idx,
            cx,
        );

        let block_el = if let Some((ref fade_range, alpha)) = expand_fade
            && fade_range.contains(&child_index)
        {
            div()
                .w_full()
                .opacity(alpha)
                .child(block_el)
                .into_any_element()
        } else {
            block_el
        };

        // Use the paper's trailing margin so the existing drag, add and AI controls
        // stay reachable even on narrow windows. Keep the first line aligned.
        let block_el = if name == "heading"
            && writer.is_prose_mode()
            && super::folding::foldable(&doc, child_index)
        {
            let closed = writer.folded_headings.borrow().contains(&child);
            let row_hovered = hovered_block == Some(unit_idx);
            let t = crate::i18n::current();
            let label = if closed {
                t.expand_section
            } else {
                t.collapse_section
            };
            div()
                .relative()
                .w_full()
                .pr(px(6.))
                .child(block_el)
                .child(
                    div()
                        .absolute()
                        .right(px(-34.))
                        .top((handle_h - px(40.)) * 0.5)
                        .opacity(if closed {
                            1.0
                        } else if row_hovered {
                            0.85
                        } else {
                            0.0
                        })
                        .hover(|s| s.opacity(1.0))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            Button::new(("heading-fold", child_index))
                                .cursor_pointer()
                                .ghost()
                                .size(px(40.))
                                .p(px(0.))
                                .accessibility_label(label)
                                .text_color(rgb(if closed { p.accent } else { p.muted }))
                                .child(crate::desktop::views::SpringChevron::new(
                                    ("heading-fold-chev", child_index),
                                    !closed,
                                    px(15.),
                                ))
                                .on_click(cx.listener(move |s, _, w, c| {
                                    c.stop_propagation();
                                    s.toggle_heading(child_index, w, c);
                                })),
                        ),
                )
                .into_any_element()
        } else {
            block_el
        };
        let row = wrap_unit(
            unit_idx,
            child_index,
            None,
            node_pos,
            outer_mt,
            px(0.),
            px(if name == "paragraph" { 6.5 } else { 2.5 }),
            handle_top,
            handle_h,
            block_el,
            cx,
        );
        column = column.child(row);
        if let Some(session) = writer
            .inline_ai
            .as_ref()
            .filter(|s| s.effective_block_range().1 == child_index)
        {
            column = column.child(render_inline_ai_panel(writer, session, p, cx));
        } else if let Some((anchor_b, started)) = writer.ai_settled_capsule
            && anchor_b == child_index
            && writer.inline_ai.is_none()
        {
            column = column.child(render_ai_settled_capsule(started, p, cx));
        }
        if let Some(ghost) = writer
            .ghost_ink
            .as_ref()
            .filter(|g| g.block_index == child_index)
        {
            column = column.child(render_ghost_ink_overlay(writer, ghost, p, cx));
        }
        unit_idx += 1;
        pos += node_size;
    }

    if bottom_spacer_h > 0.5 {
        column = column.child(div().w_full().h(px(bottom_spacer_h)).flex_shrink_0());
    }

    column = column.child(ProseTailHook {
        writer: cx.entity(),
        layout: writer.prose_layout.clone(),
    });

    column.into_any_element()
}

/// Whether a virtualized block spanning `[block_top, block_top + block_h]` lies
/// completely outside the active reveal band around `[scroll_y, scroll_y + view_h]`.
/// Checking the full vertical span prevents tall single blocks (tables, long code
/// blocks, long lists) from yanking the scroll offset back to their top edge when
/// the user is working in their lower rows.
pub(super) fn should_virtual_reveal_jump(
    block_top: f32,
    block_h: f32,
    scroll_y: f32,
    view_h: f32,
    overscan: f32,
) -> bool {
    let block_bottom = block_top + block_h.max(0.0);
    block_bottom < (scroll_y - overscan * 0.5).max(0.0)
        || block_top > scroll_y + view_h + overscan * 0.5
}
