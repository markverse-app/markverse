//! Recursive ProseMirror block node rendering (headings, paragraphs, lists, code, tables, diagrams, HTML).

use super::bubble_menu::floating_palette;
use super::hooks::{
    CodeHorizontalScroll, TableBoundsHook, TableColBoundsProbe, TableRowBoundsProbe,
};
use super::images::{parse_frontmatter_entries, render_image_card, render_inline_badge_image};
use super::inline::{
    collect_code_spans, collect_inline_spans, detect_callout, is_standalone_math_paragraph,
    render_inline_math_paragraph, render_math_editor_card, trim_leading_spans,
};
use super::layout::{TableDrag, TableDragAxis, TableResize, TableResizeAxis};
use super::preview::compute_table_col_shares;
use super::text_element::TextBlockElement;
use crate::desktop::assets::icon;
use crate::desktop::controls::IconButton;
use crate::desktop::writer::{Changed, Writer};
use crate::rich_editor::model::Node;
use gpui_kit::{
    component::{
        ActiveTheme, Sizable,
        button::{Button, ButtonVariants},
    },
    prelude::*,
    *,
};
use serde_json::Value;

#[derive(Clone, Copy)]
pub(super) struct BlockCtx {
    pub(super) dimmed: bool,
    pub(super) task_done: bool,
    pub(super) in_quote: bool,
    pub(super) in_table: bool,
    pub(super) in_table_header: bool,
    pub(super) list_depth: usize,
    pub(super) active_table_pos: Option<usize>,
    pub(super) show_empty_placeholder: bool,
    pub(super) hide_prefix_bytes: usize,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_block_node(
    writer: &Writer,
    node: &Node,
    node_pos: usize,
    bctx: BlockCtx,
    code_idx: &mut usize,
    task_idx: &mut usize,
    table_idx: &mut usize,
    cx: &mut Context<Writer>,
) -> AnyElement {
    let p = writer.palette;
    let prose_size = writer.prose_size;
    let dimmed = bctx.dimmed;
    let name = node.ty().name();

    match name {
        "heading" => {
            let level = node
                .attrs()
                .get("level")
                .and_then(Value::as_u64)
                .unwrap_or(1) as u8;
            let hm = crate::typography::heading_metrics(level);
            let font_size = px(prose_size * hm.scale);
            let line_height = font_size * hm.line_height;
            let weight = if hm.bold {
                FontWeight::BOLD
            } else {
                FontWeight::SEMIBOLD
            };
            let heading_color: Hsla = if hm.muted {
                rgb(p.muted).into()
            } else {
                rgb(p.heading_ink()).into()
            };
            let (mut text, mut runs_spec) = collect_inline_spans(node);
            let mut content_start = node_pos + 1;
            let content_end = content_start + node.content().size();
            if bctx.hide_prefix_bytes > 0
                && bctx.hide_prefix_bytes <= text.len()
                && text.is_char_boundary(bctx.hide_prefix_bytes)
            {
                trim_leading_spans(&mut text, &mut runs_spec, bctx.hide_prefix_bytes);
                content_start += bctx.hide_prefix_bytes;
            }
            let placeholder = if text.is_empty() {
                Some(SharedString::from(match level {
                    1 => crate::i18n::current().ph_heading_1,
                    2 => crate::i18n::current().ph_heading_2,
                    3 => crate::i18n::current().ph_heading_3,
                    _ => crate::i18n::current().ph_heading,
                }))
            } else {
                None
            };
            let sel = writer.prose.selection();
            let editing_heading = writer.caret_placed
                && !writer.read_only
                && sel.from() >= node_pos
                && sel.to() <= node_pos + node.node_size();
            let heading_body = if !editing_heading && runs_spec.iter().any(|sp| sp.math) {
                render_inline_math_paragraph(
                    writer,
                    &text,
                    &runs_spec,
                    node_pos,
                    font_size,
                    line_height,
                    weight,
                    heading_color,
                    false,
                    p,
                    cx,
                )
            } else {
                TextBlockElement {
                    writer: cx.entity(),
                    layout: writer.prose_layout.clone(),
                    content_start,
                    content_end,
                    text,
                    runs_spec,
                    placeholder,
                    font_size,
                    line_height,
                    base_weight: weight,
                    is_code: false,
                    tabular_numerals: false,
                    soft_wrap: true,
                    gutter_width: px(0.),
                    dimmed,
                    align: TextAlign::Left,
                    text_color: heading_color,
                }
                .into_any_element()
            };
            div()
                .w_full()
                .mb(px(hm.margin_bottom))
                .child(heading_body)
                .into_any_element()
        }
        "paragraph" => {
            let font_size = px(if bctx.in_table {
                prose_size * crate::typography::TABLE_CELL_SCALE
            } else {
                prose_size
            });
            let line_height = font_size
                * if bctx.in_table {
                    crate::typography::TABLE_CELL_LINE_HEIGHT
                } else {
                    writer.line_height_ratio
                };
            let (mut text, mut runs_spec) = collect_inline_spans(node);
            let mut content_start = node_pos + 1;
            let content_end = content_start + node.content().size();
            if bctx.hide_prefix_bytes > 0
                && bctx.hide_prefix_bytes <= text.len()
                && text.is_char_boundary(bctx.hide_prefix_bytes)
            {
                trim_leading_spans(&mut text, &mut runs_spec, bctx.hide_prefix_bytes);
                content_start += bctx.hide_prefix_bytes;
            }
            let placeholder = if bctx.show_empty_placeholder && text.is_empty() {
                Some(SharedString::from(crate::i18n::current().ph_prose_empty))
            } else {
                None
            };
            // Check if this paragraph contains ONLY a standalone inline image node
            if node.child_count() == 1 && node.child(0).ty().name() == "image" {
                let img_node = node.child(0);
                return render_image_card(writer, img_node, node_pos + 1, Some(node_pos), p, cx);
            }
            let mut inline_images: Vec<(Node, usize)> = Vec::new();
            let mut scan_pos = node_pos + 1;
            for idx in 0..node.child_count() {
                let child = node.child(idx);
                if child.ty().name() == "image" {
                    inline_images.push((child.clone(), scan_pos));
                }
                scan_pos += child.node_size();
            }
            let text_color: Hsla = if bctx.task_done {
                Hsla {
                    a: 0.78,
                    ..rgb(p.prose_ink()).into()
                }
            } else if bctx.in_quote {
                Hsla {
                    a: 0.86,
                    ..rgb(p.prose_ink()).into()
                }
            } else {
                rgb(p.prose_ink()).into()
            };
            let base_weight = if bctx.in_table_header {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            };
            let sel = writer.prose.selection();
            let editing_para = writer.caret_placed
                && !writer.read_only
                && sel.from() >= node_pos
                && sel.to() <= node_pos + node.node_size();
            let standalone_math = inline_images.is_empty()
                && !bctx.in_table
                && is_standalone_math_paragraph(&text, &runs_spec);
            if standalone_math {
                if !editing_para {
                    return crate::desktop::math_preview::render_math_block_preview(
                        writer, &text, node_pos, p, cx,
                    );
                }
                let block_id = *code_idx;
                *code_idx += 1;
                return render_math_editor_card(
                    writer,
                    block_id,
                    node_pos,
                    content_start,
                    content_end,
                    text,
                    dimmed,
                    p,
                    cx,
                );
            }
            if !editing_para && inline_images.is_empty() && runs_spec.iter().any(|sp| sp.math) {
                return render_inline_math_paragraph(
                    writer,
                    &text,
                    &runs_spec,
                    node_pos,
                    font_size,
                    line_height,
                    base_weight,
                    text_color,
                    bctx.in_table,
                    p,
                    cx,
                );
            }
            let mut para_box = div()
                .w_full()
                .py(px(if bctx.in_table { 0. } else { 1. }))
                .flex()
                .flex_col()
                .child(TextBlockElement {
                    writer: cx.entity(),
                    layout: writer.prose_layout.clone(),
                    content_start,
                    content_end,
                    text,
                    runs_spec,
                    placeholder,
                    font_size,
                    line_height,
                    base_weight,
                    is_code: false,
                    tabular_numerals: bctx.in_table,
                    soft_wrap: true,
                    gutter_width: px(0.),
                    dimmed,
                    align: TextAlign::Left,
                    text_color,
                });
            if inline_images.len() == 1 {
                let (img_node, img_pos) = &inline_images[0];
                para_box =
                    para_box.child(render_image_card(writer, img_node, *img_pos, None, p, cx));
            } else if inline_images.len() > 1 {
                let mut row = div()
                    .w_full()
                    .my(px(4.))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.));
                for (img_node, img_pos) in inline_images {
                    row = row.child(render_inline_badge_image(writer, &img_node, img_pos, p, cx));
                }
                para_box = para_box.child(row);
            }
            para_box.into_any_element()
        }
        "blockquote" => {
            let callout = detect_callout(node, p);
            let mut inner = div().w_full().flex().flex_col().gap(px(4.));
            let mut cpos = node_pos + 1;
            let child_ctx = BlockCtx {
                in_quote: callout.is_none(),
                show_empty_placeholder: false,
                hide_prefix_bytes: 0,
                ..bctx
            };
            let sel = writer.prose.selection();
            let (sel_from, sel_to) = (sel.from(), sel.to());
            for i in 0..node.child_count() {
                let c = node.child(i).clone();
                let sz = c.node_size();
                if i == 0
                    && let Some((_, _, prefix_len)) = callout
                {
                    let first_start = cpos + 1;
                    let prefix_end = first_start + prefix_len;
                    let editing_marker =
                        !writer.read_only && sel_from < prefix_end && sel_to >= first_start;
                    if !editing_marker {
                        if node.child_count() > 1 && prefix_len >= c.text_content().len() {
                            cpos += sz;
                            continue;
                        }
                        let mut first_ctx = child_ctx;
                        first_ctx.hide_prefix_bytes = prefix_len;
                        inner = inner.child(render_block_node(
                            writer, &c, cpos, first_ctx, code_idx, task_idx, table_idx, cx,
                        ));
                        cpos += sz;
                        continue;
                    }
                }
                inner = inner.child(render_block_node(
                    writer, &c, cpos, child_ctx, code_idx, task_idx, table_idx, cx,
                ));
                cpos += sz;
            }
            if let Some((label, color_hex, _)) = callout {
                div()
                    .w_full()
                    .my(px(6.))
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(8.))
                    .bg(Hsla {
                        a: if p.dark { 0.12 } else { 0.06 },
                        ..rgb(color_hex).into()
                    })
                    .border_1()
                    .border_color(Hsla {
                        a: 0.24,
                        ..rgb(color_hex).into()
                    })
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(rgb(color_hex))
                            .child(label),
                    )
                    .child(inner)
                    .into_any_element()
            } else {
                div()
                    .w_full()
                    .my(px(4.))
                    .flex()
                    .items_stretch()
                    .gap(px(12.))
                    .child(
                        div()
                            .w(px(2.5))
                            .my(px(2.))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(Hsla {
                                a: 0.36,
                                ..rgb(p.muted).into()
                            }),
                    )
                    .child(div().flex_1().min_w_0().child(inner))
                    .into_any_element()
            }
        }
        "bulletList" | "orderedList" => {
            let ordered = name == "orderedList";
            let start_num = node
                .attrs()
                .get("start")
                .and_then(Value::as_u64)
                .unwrap_or(1);
            let bullet_glyph = match bctx.list_depth % 3 {
                0 => "•",
                1 => "◦",
                _ => "▪",
            };
            let first_line_h = px(prose_size * 1.68);
            let mut list = div().w_full().my(px(2.)).flex().flex_col().gap(px(2.));
            let mut cpos = node_pos + 1;
            let child_ctx = BlockCtx {
                list_depth: bctx.list_depth + 1,
                show_empty_placeholder: false,
                ..bctx
            };
            for i in 0..node.child_count() {
                let item = node.child(i).clone();
                let sz = item.node_size();
                let marker = if ordered {
                    format!("{}.", start_num + i as u64)
                } else {
                    bullet_glyph.to_owned()
                };
                let mut item_body = div().flex_1().min_w_0().flex().flex_col().gap(px(2.));
                let mut ipos = cpos + 1;
                for j in 0..item.child_count() {
                    let sub = item.child(j).clone();
                    let ssz = sub.node_size();
                    item_body = item_body.child(render_block_node(
                        writer, &sub, ipos, child_ctx, code_idx, task_idx, table_idx, cx,
                    ));
                    ipos += ssz;
                }
                list = list.child(
                    div()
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
                        .child(item_body),
                );
                cpos += sz;
            }
            list.into_any_element()
        }
        "taskList" => {
            let first_line_h = px(prose_size * 1.68);
            let mut list = div().w_full().my(px(2.)).flex().flex_col().gap(px(2.));
            let mut cpos = node_pos + 1;
            for i in 0..node.child_count() {
                let item = node.child(i).clone();
                let item_pos = cpos;
                let my_task_id = *task_idx;
                *task_idx += 1;
                let sz = item.node_size();
                let checked = item
                    .attrs()
                    .get("checked")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let mut item_body = div().flex_1().min_w_0().flex().flex_col().gap(px(2.));
                let child_ctx = BlockCtx {
                    task_done: checked,
                    list_depth: bctx.list_depth + 1,
                    show_empty_placeholder: false,
                    ..bctx
                };
                let mut ipos = cpos + 1;
                for j in 0..item.child_count() {
                    let sub = item.child(j).clone();
                    let ssz = sub.node_size();
                    item_body = item_body.child(render_block_node(
                        writer, &sub, ipos, child_ctx, code_idx, task_idx, table_idx, cx,
                    ));
                    ipos += ssz;
                }
                list = list.child(
                    div()
                        .w_full()
                        .flex()
                        .items_start()
                        .gap(px(6.))
                        .child(
                            div()
                                .occlude()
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
                                                    d.bg(rgb(p.accent))
                                                        .text_color(rgb(p.on_accent()))
                                                })
                                                .rounded(px(4.))
                                                .when(checked, |d| {
                                                    d.child(icon("check").with_size(px(11.)))
                                                }),
                                        )
                                        .on_click(cx.listener(move |s, _, w, c| {
                                            if !s.read_only && s.prose.toggle_task_at(item_pos) {
                                                s.after_prose_edit(w, c);
                                            }
                                            s.focus(w, c);
                                        })),
                                ),
                        )
                        .child(item_body),
                );
                cpos += sz;
            }
            list.into_any_element()
        }
        "codeBlock" => {
            let block_id = *code_idx;
            *code_idx += 1;
            let raw_kind = node.attrs().get("raw").and_then(Value::as_str);
            let text = node.text_content();
            let sel = writer.prose.selection();
            let editing_raw = writer.caret_placed
                && !writer.read_only
                && sel.from() >= node_pos
                && sel.to() <= node_pos + node.node_size();
            if raw_kind == Some("html") && !editing_raw {
                return crate::desktop::html_preview::render_html_block_preview(
                    writer, &text, node_pos, dimmed, p, cx,
                );
            }
            if raw_kind == Some("frontmatter") && !editing_raw {
                let entries = parse_frontmatter_entries(&text);
                let mut card = div()
                    .id(("raw-block-preview", node_pos))
                    .w_full()
                    .my(px(8.))
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(9.))
                    .bg(rgb(p.rail))
                    .border_1()
                    .border_color(Hsla {
                        a: 0.55,
                        ..rgb(p.edge).into()
                    })
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                    .on_click(cx.listener(move |s, _, w, c| {
                        if !s.read_only && s.prose.focus_block(node_pos) {
                            s.caret_placed = true;
                            s.changed(w, c);
                            s.focus(w, c);
                        }
                    }))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.muted))
                                    .child(crate::i18n::current().frontmatter_label),
                            )
                            .when(!writer.read_only, |d| {
                                d.child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(Hsla {
                                            a: 0.72,
                                            ..rgb(p.muted).into()
                                        })
                                        .child("YAML"),
                                )
                            }),
                    );
                if entries.is_empty() {
                    card = card.child(
                        div()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(px(writer.code_size.clamp(12., 16.) * 0.90))
                            .line_height(px(writer.code_size.clamp(12., 16.) * 1.48))
                            .text_color(rgb(p.muted))
                            .child(text),
                    );
                } else {
                    for (key, values) in entries {
                        let value_el: AnyElement = if values.len() > 1 {
                            let mut pills = div().flex_1().min_w_0().flex().flex_wrap().gap(px(5.));
                            for v in values {
                                pills = pills.child(
                                    div()
                                        .px(px(7.))
                                        .py(px(1.5))
                                        .rounded(px(4.))
                                        .bg(rgb(p.paper))
                                        .border_1()
                                        .border_color(Hsla {
                                            a: 0.55,
                                            ..rgb(p.edge).into()
                                        })
                                        .text_size(px(11.5))
                                        .text_color(rgb(p.ink))
                                        .child(v),
                                );
                            }
                            pills.into_any_element()
                        } else {
                            let single = values.into_iter().next().unwrap_or_default();
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.5))
                                .text_color(rgb(p.ink))
                                .child(single)
                                .into_any_element()
                        };
                        card = card.child(
                            div()
                                .w_full()
                                .flex()
                                .items_start()
                                .gap(px(10.))
                                .child(
                                    div()
                                        .w(px(96.))
                                        .flex_shrink_0()
                                        .text_size(px(12.))
                                        .text_color(rgb(p.muted))
                                        .truncate()
                                        .child(key),
                                )
                                .child(value_el),
                        );
                    }
                }
                return card.into_any_element();
            }
            if raw_kind == Some("math") {
                if !editing_raw {
                    return crate::desktop::math_preview::render_math_block_preview(
                        writer, &text, node_pos, p, cx,
                    );
                }
                let content_start = node_pos + 1;
                let content_end = content_start + node.content().size();
                return render_math_editor_card(
                    writer,
                    block_id,
                    node_pos,
                    content_start,
                    content_end,
                    text,
                    dimmed,
                    p,
                    cx,
                );
            }
            if raw_kind == Some("footnote") && !editing_raw {
                let trimmed = text.trim();
                let (label, body) = trimmed
                    .split_once("]:")
                    .map(|(l, b)| (format!("{l}]"), b.trim().to_owned()))
                    .unwrap_or_else(|| {
                        (
                            crate::i18n::current().footnote_label.into(),
                            trimmed.to_owned(),
                        )
                    });
                return div()
                    .id(("footnote-preview", node_pos))
                    .w_full()
                    .my(px(4.))
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(7.))
                    .bg(Hsla {
                        a: 0.42,
                        ..rgb(p.rail).into()
                    })
                    .border_l_2()
                    .border_color(rgb(p.edge))
                    .when(!writer.read_only, |d| {
                        d.cursor_pointer()
                            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                            .on_click(cx.listener(move |s, _, w, c| {
                                if !s.read_only && s.prose.focus_block(node_pos) {
                                    s.caret_placed = true;
                                    s.changed(w, c);
                                    s.focus(w, c);
                                }
                            }))
                    })
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(5.))
                            .py(px(1.))
                            .rounded(px(4.))
                            .bg(rgb(p.paper))
                            .border_1()
                            .border_color(Hsla {
                                a: 0.6,
                                ..rgb(p.edge).into()
                            })
                            .text_size(px(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.accent))
                            .child(label),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(13.))
                            .line_height(px(20.))
                            .text_color(rgb(p.muted))
                            .child(body),
                    )
                    .into_any_element();
            }
            let lang = node
                .attrs()
                .get("language")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            if raw_kind.is_none()
                && !editing_raw
                && lang.eq_ignore_ascii_case("mermaid")
                && let Some(preview) = crate::desktop::mermaid_preview::render_mermaid_preview(
                    writer, &text, node_pos, p, cx,
                )
            {
                return preview;
            }
            let mermaid_err =
                if raw_kind.is_none() && !editing_raw && lang.eq_ignore_ascii_case("mermaid") {
                    crate::desktop::mermaid_preview::mermaid_syntax_error(&text)
                } else {
                    None
                };
            let line_count = text.split('\n').count().max(1);
            let runs_spec = collect_code_spans(writer, block_id, &lang, &text);
            let content_start = node_pos + 1;
            let content_end = content_start + node.content().size();
            let font_size = px(writer.code_size.clamp(
                f32::from(crate::typography::CODE_SIZE_MIN),
                f32::from(crate::typography::CODE_SIZE_MAX),
            ));
            let line_height = font_size * crate::typography::CODE_BLOCK_LINE_HEIGHT;
            let label = if lang.is_empty() {
                crate::i18n::current().code_plain_text.to_owned()
            } else {
                lang.clone()
            };
            let copied = writer.copied_code.is_some_and(|(i, t)| {
                i == node_pos && t.elapsed() < std::time::Duration::from_secs(2)
            });
            let copy_text = text.clone();

            // Subtle line numbers gutter (pinned on the left while code scrolls horizontally)
            let mut gutter = div()
                .w(px(32.))
                .pr(px(10.))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .items_end()
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(px(prose_size * crate::typography::CODE_LINE_NUMBER_SCALE))
                .text_color(Hsla {
                    a: if dimmed { 0.14 } else { 0.36 },
                    ..rgb(p.muted).into()
                });
            for n in 1..=line_count {
                gutter = gutter.child(
                    div()
                        .h(line_height)
                        .flex()
                        .items_center()
                        .child(format!("{n}")),
                );
            }

            let block_soft_wrap = !writer.unwrapped_code_blocks.contains(&block_id);
            let soft_wrap = raw_kind.is_some() || block_soft_wrap;
            let wrap_gutter_w = if raw_kind.is_none() {
                if line_count >= 100 { px(38.) } else { px(32.) }
            } else {
                px(0.)
            };
            let wrap_label = match writer.language {
                crate::preferences::UiLanguage::ZhCn => "自动换行",
                crate::preferences::UiLanguage::ZhTw => "自動換行",
                crate::preferences::UiLanguage::Ja => "折り返し",
                crate::preferences::UiLanguage::Ko => "줄바꿈",
                crate::preferences::UiLanguage::En => "Wrap",
            };
            let code_group = SharedString::from(format!("code-card-{block_id}"));
            let sel_head = writer.prose.selection().head();
            let caret_in_code = sel_head >= content_start && sel_head <= content_end;
            let show_code_actions = copied || caret_in_code;
            div()
                .group(code_group.clone())
                .w_full()
                .my(px(10.))
                .bg(rgb(p.rail))
                .border_1()
                .border_color(Hsla {
                    a: 0.68,
                    ..rgb(if caret_in_code && !writer.read_only {
                        p.accent
                    } else {
                        p.edge
                    })
                    .into()
                })
                .hover(move |s| {
                    s.border_color(Hsla {
                        a: 0.68,
                        ..rgb(p.accent).into()
                    })
                })
                .rounded(px(9.))
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(32.))
                        .px(px(8.))
                        .border_b_1()
                        .border_color(Hsla {
                            a: 0.50,
                            ..rgb(p.edge).into()
                        })
                        .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(if writer.read_only {
                            div()
                                .px(px(6.))
                                .text_size(px(11.5))
                                .text_color(rgb(p.muted))
                                .font_family(cx.theme().mono_font_family.clone())
                                .child(label)
                                .into_any_element()
                        } else {
                            Button::new(("code-language", block_id))
                                .cursor_pointer()
                                .ghost()
                                .h(px(24.))
                                .px(px(7.))
                                .rounded(px(5.))
                                .text_size(px(11.5))
                                .text_color(rgb(p.muted))
                                .font_family(cx.theme().mono_font_family.clone())
                                .label(label)
                                .tooltip(crate::i18n::current().code_set_language)
                                .on_click(
                                    cx.listener(move |_, _, _, c| c.emit(Changed::Code(node_pos))),
                                )
                                .into_any_element()
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(2.))
                                .opacity(if show_code_actions { 1. } else { 0. })
                                .group_hover(code_group, |s| s.opacity(1.))
                                .when(raw_kind.is_none(), |d| {
                                    d.child(
                                        Button::new(("wrap-code", block_id))
                                            .cursor_pointer()
                                            .ghost()
                                            .h(px(24.))
                                            .px(px(7.))
                                            .rounded(px(5.))
                                            .text_size(px(11.5))
                                            .text_color(rgb(if block_soft_wrap {
                                                p.accent
                                            } else {
                                                p.muted
                                            }))
                                            .label(wrap_label)
                                            .on_click(cx.listener(move |s, _, w, c| {
                                                if !s.unwrapped_code_blocks.remove(&block_id) {
                                                    s.unwrapped_code_blocks.insert(block_id);
                                                }
                                                c.notify();
                                                s.focus(w, c);
                                            })),
                                    )
                                })
                                .child(
                                    Button::new(("copy-code", block_id))
                                        .cursor_pointer()
                                        .ghost()
                                        .h(px(24.))
                                        .px(px(7.))
                                        .rounded(px(5.))
                                        .text_size(px(11.5))
                                        .text_color(rgb(if copied { p.accent } else { p.muted }))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(4.))
                                                .child(
                                                    icon(if copied { "check" } else { "copy" })
                                                        .with_size(px(12.5)),
                                                )
                                                .child(if copied {
                                                    crate::i18n::current().copied
                                                } else {
                                                    crate::i18n::current().copy
                                                }),
                                        )
                                        .on_click(cx.listener(move |s, _, w, c| {
                                            c.write_to_clipboard(ClipboardItem::new_string(
                                                copy_text.clone(),
                                            ));
                                            s.copied_code =
                                                Some((node_pos, std::time::Instant::now()));
                                            c.notify();
                                            s.focus(w, c);
                                        })),
                                )
                                .when(!writer.read_only, |d| {
                                    d.child(
                                        Button::new(("continue-code", block_id))
                                            .cursor_pointer()
                                            .ghost()
                                            .h(px(24.))
                                            .px(px(7.))
                                            .rounded(px(5.))
                                            .text_size(px(11.5))
                                            .text_color(rgb(p.muted))
                                            .label(crate::i18n::current().code_continue_writing)
                                            .on_click(cx.listener(move |s, _, w, c| {
                                                if !s.read_only
                                                    && s.prose.continue_after_block(node_pos)
                                                {
                                                    s.after_prose_edit(w, c);
                                                }
                                                s.focus(w, c);
                                            })),
                                    )
                                }),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .px(px(12.))
                        .py(px(12.))
                        .flex()
                        .items_start()
                        .when(!soft_wrap, |d| d.child(gutter))
                        .child(if soft_wrap {
                            div()
                                .id(("code-scroll", block_id))
                                .flex_1()
                                .min_w_0()
                                .child(TextBlockElement {
                                    writer: cx.entity(),
                                    layout: writer.prose_layout.clone(),
                                    content_start,
                                    content_end,
                                    text,
                                    runs_spec,
                                    placeholder: Some(crate::i18n::current().ph_code_empty.into()),
                                    font_size,
                                    line_height,
                                    base_weight: FontWeight::NORMAL,
                                    is_code: true,
                                    tabular_numerals: true,
                                    soft_wrap: true,
                                    gutter_width: wrap_gutter_w,
                                    dimmed,
                                    align: TextAlign::Left,
                                    text_color: rgb(p.ink).into(),
                                })
                                .into_any_element()
                        } else {
                            CodeHorizontalScroll {
                                id: ("code-scroll", block_id).into(),
                                content: div().pb(px(10.)).child(TextBlockElement {
                                    writer: cx.entity(),
                                    layout: writer.prose_layout.clone(),
                                    content_start,
                                    content_end,
                                    text,
                                    runs_spec,
                                    placeholder: Some(crate::i18n::current().ph_code_empty.into()),
                                    font_size,
                                    line_height,
                                    base_weight: FontWeight::NORMAL,
                                    is_code: true,
                                    tabular_numerals: true,
                                    soft_wrap: false,
                                    gutter_width: px(0.),
                                    dimmed,
                                    align: TextAlign::Left,
                                    text_color: rgb(p.ink).into(),
                                }),
                            }
                            .into_any_element()
                        }),
                )
                .when_some(mermaid_err, |d, err| {
                    let prefix = match writer.language {
                        crate::preferences::UiLanguage::ZhCn => "Mermaid 语法错误：",
                        crate::preferences::UiLanguage::ZhTw => "Mermaid 語法錯誤：",
                        crate::preferences::UiLanguage::Ja => "Mermaid 構文エラー：",
                        crate::preferences::UiLanguage::Ko => "Mermaid 구문 오류: ",
                        crate::preferences::UiLanguage::En => "Mermaid syntax error: ",
                    };
                    let danger = p.danger();
                    let ai_fix_label = match writer.language {
                        crate::preferences::UiLanguage::ZhCn => "AI 修复",
                        crate::preferences::UiLanguage::ZhTw => "AI 修復",
                        crate::preferences::UiLanguage::Ja => "AI 修正",
                        crate::preferences::UiLanguage::Ko => "AI 수정",
                        crate::preferences::UiLanguage::En => "AI Fix",
                    };
                    let err_for_ai = err.clone();
                    d.child(
                        div()
                            .w_full()
                            .px(px(12.))
                            .py(px(7.))
                            .border_t_1()
                            .border_color(Hsla {
                                a: if p.dark { 0.32 } else { 0.24 },
                                ..rgb(danger).into()
                            })
                            .bg(Hsla {
                                a: if p.dark { 0.14 } else { 0.07 },
                                ..rgb(danger).into()
                            })
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_start()
                                    .gap(px(6.))
                                    .text_size(px(12.))
                                    .text_color(rgb(danger))
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .mt(px(1.))
                                            .child(icon("diagram").with_size(px(13.))),
                                    )
                                    .child(
                                        div().flex_1().min_w_0().child(format!("{prefix}{err}")),
                                    ),
                            )
                            .when(writer.ai_enabled && !writer.read_only, |row| {
                                row.child(
                                    Button::new(("mermaid-ai-fix", block_id))
                                        .cursor_pointer()
                                        .ghost()
                                        .flex_shrink_0()
                                        .h(px(24.))
                                        .px(px(8.))
                                        .rounded(px(6.))
                                        .bg(p.accent_soft(if p.dark { 0.22 } else { 0.12 }))
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(p.accent))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(4.))
                                                .child(icon("wand").with_size(px(12.)))
                                                .child(ai_fix_label),
                                        )
                                        .on_click(cx.listener(move |s, _, w, c| {
                                            s.fix_mermaid_with_ai(
                                                node_pos,
                                                err_for_ai.clone(),
                                                w,
                                                c,
                                            );
                                        })),
                                )
                            }),
                    )
                })
                .into_any_element()
        }
        "table" => {
            // REAL PERSISTENT VISUAL TABLE GRID — stays a crisp grid while typing inside ANY cell!
            let my_table_id = *table_idx;
            *table_idx += 1;
            let row_count = node.child_count();
            let header_col_count = if row_count > 0 {
                node.child(0).child_count()
            } else {
                0
            };
            let default_col_shares = if writer.table_auto_width {
                compute_table_col_shares(node)
            } else if header_col_count > 0 {
                vec![1.0 / (header_col_count as f32); header_col_count]
            } else {
                Vec::new()
            };
            let col_shares = writer
                .table_col_shares
                .get(&my_table_id)
                .filter(|s| s.len() == header_col_count && !s.is_empty())
                .cloned()
                .unwrap_or(default_col_shares);
            let is_active =
                !writer.read_only && writer.caret_placed && bctx.active_table_pos == Some(node_pos);
            let active_multi_select = writer
                .table_multi_select
                .as_ref()
                .filter(|m| m.table_pos == node_pos);
            let selected_cells: Vec<usize> = if active_multi_select.is_some() {
                Vec::new()
            } else {
                writer
                    .prose
                    .selection()
                    .as_custom::<crate::rich_editor::tables::CellSelection>()
                    .map(|cs| cs.cell_positions())
                    .unwrap_or_default()
            };
            let mut has_rowspan = false;
            let mut has_colspan = false;
            let mut is_regular_grid = header_col_count > 0;
            for r in 0..row_count {
                let row = node.child(r);
                if row.child_count() != header_col_count {
                    is_regular_grid = false;
                }
                for c in 0..row.child_count() {
                    let attrs = row.child(c).attrs();
                    if attrs.get("rowspan").and_then(Value::as_u64).unwrap_or(1) > 1 {
                        has_rowspan = true;
                    }
                    if attrs.get("colspan").and_then(Value::as_u64).unwrap_or(1) > 1 {
                        has_colspan = true;
                    }
                }
            }
            let can_reorder_rows = !writer.read_only
                && writer.slash.is_none()
                && writer.block_drag.is_none()
                && row_count >= 3
                && !has_rowspan;
            let can_reorder_cols = !writer.read_only
                && writer.slash.is_none()
                && writer.block_drag.is_none()
                && header_col_count >= 2
                && is_regular_grid
                && !has_colspan
                && !has_rowspan;
            let active_drag = writer
                .table_drag
                .as_ref()
                .filter(|d| d.table_pos == node_pos)
                .cloned();
            let active_resize = writer
                .table_resize
                .as_ref()
                .filter(|r| r.table_pos == node_pos)
                .cloned();
            let can_resize_cols = !writer.read_only
                && writer.slash.is_none()
                && writer.block_drag.is_none()
                && active_drag.is_none()
                && header_col_count >= 2
                && is_regular_grid
                && !has_colspan
                && col_shares.len() == header_col_count;
            let can_resize_rows = !writer.read_only
                && writer.slash.is_none()
                && writer.block_drag.is_none()
                && active_drag.is_none();
            let hovered_this_table = writer
                .hovered_table
                .filter(|(tpos, _, _)| *tpos == node_pos);
            let surface = floating_palette(p);

            let table_border_color = if is_active || active_drag.is_some() {
                Hsla {
                    a: 0.42,
                    ..rgb(p.accent).into()
                }
            } else {
                Hsla {
                    a: 0.68,
                    ..rgb(p.edge).into()
                }
            };
            let mut table_box = div()
                .id(("pm-table", my_table_id))
                .relative()
                .w_full()
                .bg(rgb(p.paper))
                .rounded(px(9.))
                .p(px(1.))
                .flex()
                .flex_col()
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(9.))
                        .border_1()
                        .border_color(table_border_color),
                )
                .child(TableBoundsHook {
                    table_pos: node_pos,
                    layout: writer.prose_layout.clone(),
                });

            let mut rpos = node_pos + 1;
            for r_idx in 0..row_count {
                let row = node.child(r_idx).clone();
                let r_sz = row.node_size();
                let is_grabbed_row = active_drag
                    .as_ref()
                    .is_some_and(|d| d.axis == TableDragAxis::Row && d.from_index == r_idx);
                let is_dragged_row = active_drag.as_ref().is_some_and(|d| {
                    d.dragging && d.axis == TableDragAxis::Row && d.from_index == r_idx
                });
                let show_row_drop_before = active_drag.as_ref().is_some_and(|d| {
                    d.dragging
                        && d.axis == TableDragAxis::Row
                        && d.drop_before == r_idx
                        && d.drop_before != d.from_index
                        && d.drop_before != d.from_index + 1
                });
                let show_row_drop_after_last = r_idx + 1 == row_count
                    && active_drag.as_ref().is_some_and(|d| {
                        d.dragging
                            && d.axis == TableDragAxis::Row
                            && d.drop_before == row_count
                            && d.from_index + 1 != row_count
                    });
                let row_can_reorder = can_reorder_rows && r_idx >= 1;
                let show_row_handle = writer.slash.is_none()
                    && writer.block_drag.is_none()
                    && if active_drag.is_some() {
                        is_grabbed_row
                    } else {
                        hovered_this_table.is_some_and(|(_, hr, _)| hr == Some(r_idx))
                    };

                let custom_row_h = writer.table_row_heights.get(&(my_table_id, r_idx)).copied();
                let mut row_div = div()
                    .relative()
                    .w_full()
                    .flex()
                    .items_stretch()
                    .when_some(custom_row_h, |d, h| d.min_h(px(h)))
                    .when(r_idx > 0, |d| d.border_t_1().border_color(rgb(p.edge)))
                    .when(is_dragged_row, |d| {
                        d.opacity(0.45)
                            .bg(p.accent_soft(if p.dark { 0.14 } else { 0.08 }))
                            .when(r_idx + 1 == row_count, |d| d.rounded_b(px(8.)))
                    })
                    .child(TableRowBoundsProbe {
                        table_pos: node_pos,
                        row_idx: r_idx,
                        layout: writer.prose_layout.clone(),
                    });

                let mut cpos = rpos + 1;
                let col_count = row.child_count();
                let mut col_cursor = 0usize;
                for c_idx in 0..col_count {
                    let cell = row.child(c_idx).clone();
                    let c_sz = cell.node_size();
                    let colspan = cell
                        .attrs()
                        .get("colspan")
                        .and_then(Value::as_u64)
                        .unwrap_or(1)
                        .max(1) as usize;
                    let share: f32 = if !col_shares.is_empty() {
                        let end = (col_cursor + colspan).min(col_shares.len());
                        col_shares[col_cursor.min(end)..end].iter().sum()
                    } else {
                        1.0 / (col_count.max(1) as f32)
                    };
                    col_cursor += colspan;
                    let is_header = cell.ty().name() == "tableHeader";
                    let is_grabbed_col = active_drag
                        .as_ref()
                        .is_some_and(|d| d.axis == TableDragAxis::Column && d.from_index == c_idx);
                    let is_dragged_col = active_drag.as_ref().is_some_and(|d| {
                        d.dragging && d.axis == TableDragAxis::Column && d.from_index == c_idx
                    });
                    let show_col_drop_before = active_drag.as_ref().is_some_and(|d| {
                        d.dragging
                            && d.axis == TableDragAxis::Column
                            && d.drop_before == c_idx
                            && d.drop_before != d.from_index
                            && d.drop_before != d.from_index + 1
                    });
                    let show_col_drop_after_last = c_idx + 1 == col_count
                        && active_drag.as_ref().is_some_and(|d| {
                            d.dragging
                                && d.axis == TableDragAxis::Column
                                && d.drop_before == col_count
                                && d.from_index + 1 != col_count
                        });
                    let show_col_handle = writer.slash.is_none()
                        && writer.block_drag.is_none()
                        && r_idx == 0
                        && if active_drag.is_some() {
                            is_grabbed_col
                        } else {
                            hovered_this_table.is_some_and(|(_, _, hc)| hc == Some(c_idx))
                        };

                    let cell_ctx = BlockCtx {
                        in_table: true,
                        in_table_header: is_header,
                        show_empty_placeholder: false,
                        ..bctx
                    };
                    let mut cell_content = div().w_full().flex().flex_col().gap(px(2.));
                    let mut ipos = cpos + 1;
                    for k in 0..cell.child_count() {
                        let sub = cell.child(k).clone();
                        let ssz = sub.node_size();
                        cell_content = cell_content.child(render_block_node(
                            writer, &sub, ipos, cell_ctx, code_idx, task_idx, table_idx, cx,
                        ));
                        ipos += ssz;
                    }
                    let cell_selected = selected_cells.contains(&cpos)
                        || active_multi_select.is_some_and(|m| match m.axis {
                            TableDragAxis::Row => m.indices.contains(&r_idx),
                            TableDragAxis::Column => m.indices.contains(&c_idx),
                        });
                    let mut cell_div = div()
                        .relative()
                        .w(relative(share))
                        .flex_shrink_0()
                        .min_w_0()
                        .px(px(11.))
                        .py(px(6.))
                        .when(r_idx == 0, |d| {
                            d.child(TableColBoundsProbe {
                                table_pos: node_pos,
                                col_idx: c_idx,
                                layout: writer.prose_layout.clone(),
                            })
                        })
                        .when(is_header && !cell_selected && !is_dragged_col, |d| {
                            d.bg(Hsla {
                                a: 0.72,
                                ..rgb(p.rail).into()
                            })
                            .when(r_idx == 0 && c_idx == 0, |d| d.rounded_tl(px(8.)))
                            .when(r_idx == 0 && c_idx + 1 == col_count, |d| {
                                d.rounded_tr(px(8.))
                            })
                        })
                        .when(cell_selected, |d| {
                            d.bg(p.selection_bg())
                                .when(r_idx == 0 && c_idx == 0, |d| d.rounded_tl(px(8.)))
                                .when(r_idx == 0 && c_idx + 1 == col_count, |d| {
                                    d.rounded_tr(px(8.))
                                })
                                .when(r_idx + 1 == row_count && c_idx == 0, |d| {
                                    d.rounded_bl(px(8.))
                                })
                                .when(r_idx + 1 == row_count && c_idx + 1 == col_count, |d| {
                                    d.rounded_br(px(8.))
                                })
                        })
                        .when(is_dragged_col, |d| {
                            d.opacity(0.45)
                                .bg(p.accent_soft(if p.dark { 0.14 } else { 0.08 }))
                                .when(r_idx == 0 && c_idx == 0, |d| d.rounded_tl(px(8.)))
                                .when(r_idx == 0 && c_idx + 1 == col_count, |d| {
                                    d.rounded_tr(px(8.))
                                })
                                .when(r_idx + 1 == row_count && c_idx == 0, |d| {
                                    d.rounded_bl(px(8.))
                                })
                                .when(r_idx + 1 == row_count && c_idx + 1 == col_count, |d| {
                                    d.rounded_br(px(8.))
                                })
                        })
                        .when(c_idx > 0, |d| d.border_l_1().border_color(rgb(p.edge)))
                        .child(cell_content);

                    // Column drag handle (centered on top edge of header cell).
                    if show_col_handle {
                        let dot_color = if is_grabbed_col {
                            rgb(surface.accent)
                        } else {
                            rgb(surface.muted)
                        };
                        let col_dot = || div().size(px(2.)).rounded_full().bg(dot_color);
                        let col_dots = div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(2.5))
                                    .child(col_dot())
                                    .child(col_dot())
                                    .child(col_dot()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap(px(2.5))
                                    .child(col_dot())
                                    .child(col_dot())
                                    .child(col_dot()),
                            );
                        let mut handle = div()
                            .id(("pm-col-grip", my_table_id * 1024 + c_idx))
                            .role(Role::Button)
                            .aria_label(crate::i18n::current().table_col_drag)
                            .w(px(24.))
                            .h(px(14.))
                            .rounded(px(5.))
                            .border_1()
                            .shadow_xs()
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(is_grabbed_col, |b| {
                                #[cfg(target_os = "windows")]
                                let b = b.cursor_pointer();
                                #[cfg(not(target_os = "windows"))]
                                let b = b.cursor_grabbing();
                                b.bg(p.accent_soft(if p.dark { 0.28 } else { 0.16 }))
                                    .border_color(rgb(surface.accent))
                            })
                            .when(!is_grabbed_col, |b| {
                                #[cfg(target_os = "windows")]
                                let b = b.cursor_pointer();
                                #[cfg(not(target_os = "windows"))]
                                let b = b.cursor_grab();
                                b.bg(rgb(surface.paper))
                                    .border_color(rgb(surface.edge))
                                    .hover(|s| {
                                        s.bg(rgb(surface.hover)).border_color(rgb(surface.accent))
                                    })
                            })
                            .tooltip(move |w, c| {
                                gpui_kit::component::tooltip::Tooltip::new(
                                    crate::i18n::current().table_col_drag,
                                )
                                .build(w, c)
                            })
                            .child(col_dots);
                        handle = handle.on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |s, event: &MouseDownEvent, _, c| {
                                c.stop_propagation();
                                s.slash = None;
                                s.block_drag = None;
                                s.table_resize = None;
                                let extend = event.modifiers.shift;
                                let toggle = event.modifiers.control || event.modifiers.platform;
                                s.table_drag = Some(TableDrag {
                                    table_pos: node_pos,
                                    axis: TableDragAxis::Column,
                                    from_index: c_idx,
                                    total: header_col_count,
                                    can_reorder: can_reorder_cols && !extend && !toggle,
                                    extend_selection: extend,
                                    toggle_selection: toggle,
                                    start_pos: event.position,
                                    current_pos: event.position,
                                    dragging: false,
                                    preview: s.prose.table_col_preview(node_pos, c_idx),
                                    drop_before: c_idx,
                                });
                                c.notify();
                            }),
                        );
                        cell_div = cell_div.child(
                            div()
                                .absolute()
                                .top(px(-8.))
                                .left_0()
                                .right_0()
                                .flex()
                                .justify_center()
                                .child(handle),
                        );
                    }

                    // Column drop indicator line (vertical accent bar spanning every row).
                    if show_col_drop_before {
                        cell_div = cell_div.child(
                            div()
                                .absolute()
                                .left(px(-1.))
                                .top_0()
                                .bottom_0()
                                .w(px(2.))
                                .bg(rgb(p.accent))
                                .when(r_idx == 0, |d| {
                                    d.child(
                                        div()
                                            .absolute()
                                            .top(px(-3.))
                                            .left(px(-2.))
                                            .size(px(6.))
                                            .rounded_full()
                                            .bg(rgb(p.accent)),
                                    )
                                }),
                        );
                    }
                    if show_col_drop_after_last {
                        cell_div = cell_div.child(
                            div()
                                .absolute()
                                .right(px(-1.))
                                .top_0()
                                .bottom_0()
                                .w(px(2.))
                                .bg(rgb(p.accent))
                                .when(r_idx == 0, |d| {
                                    d.child(
                                        div()
                                            .absolute()
                                            .top(px(-3.))
                                            .left(px(-2.))
                                            .size(px(6.))
                                            .rounded_full()
                                            .bg(rgb(p.accent)),
                                    )
                                }),
                        );
                    }

                    // Interactive column-border resize strip (drag to resize, double-click to reset).
                    if can_resize_cols && c_idx > 0 {
                        let is_resizing_col = active_resize
                            .as_ref()
                            .is_some_and(|r| r.axis == TableResizeAxis::Column && r.index == c_idx);
                        let shares_snap = col_shares.clone();
                        let col_resize_group: SharedString =
                            format!("pm-col-rsz-{my_table_id}-{r_idx}-{c_idx}").into();
                        cell_div = cell_div.child(
                            div()
                                .id(("pm-col-resize", (my_table_id * 64 + r_idx) * 64 + c_idx))
                                .group(col_resize_group.clone())
                                .absolute()
                                .left(px(-4.))
                                .top_0()
                                .bottom_0()
                                .w(px(8.))
                                .cursor_col_resize()
                                .flex()
                                .justify_center()
                                .child(
                                    div()
                                        .w(px(2.))
                                        .h_full()
                                        .when(is_resizing_col, |d| d.bg(rgb(p.accent)))
                                        .when(!is_resizing_col, |d| {
                                            d.bg(transparent_black())
                                                .group_hover(col_resize_group, move |s| {
                                                    s.bg(p.accent_soft(0.65))
                                                })
                                        }),
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |s, event: &MouseDownEvent, _, c| {
                                        c.stop_propagation();
                                        s.slash = None;
                                        s.block_drag = None;
                                        s.table_drag = None;
                                        if event.click_count >= 2 {
                                            s.table_col_shares.remove(&my_table_id);
                                            s.table_resize = None;
                                            c.notify();
                                            return;
                                        }
                                        let table_width = s
                                            .prose_layout
                                            .borrow()
                                            .table_bounds
                                            .iter()
                                            .rev()
                                            .find(|(tp, _)| *tp == node_pos)
                                            .map(|(_, b)| f32::from(b.size.width))
                                            .unwrap_or(680.0);
                                        s.table_resize = Some(TableResize {
                                            table_id: my_table_id,
                                            table_pos: node_pos,
                                            axis: TableResizeAxis::Column,
                                            index: c_idx,
                                            start_pos: event.position,
                                            start_shares: shares_snap.clone(),
                                            table_width,
                                            start_height: 0.0,
                                        });
                                        c.notify();
                                    }),
                                ),
                        );
                    }

                    row_div = row_div.child(cell_div);
                    cpos += c_sz;
                }

                // Row drag handle (centered on left edge of body rows `r_idx >= 1`).
                if show_row_handle {
                    let dot_color = if is_grabbed_row {
                        rgb(surface.accent)
                    } else {
                        rgb(surface.muted)
                    };
                    let row_dot = || div().size(px(2.)).rounded_full().bg(dot_color);
                    let row_dots = div()
                        .flex()
                        .flex_col()
                        .gap(px(2.5))
                        .child(div().flex().gap(px(2.)).child(row_dot()).child(row_dot()))
                        .child(div().flex().gap(px(2.)).child(row_dot()).child(row_dot()))
                        .child(div().flex().gap(px(2.)).child(row_dot()).child(row_dot()));
                    let handle = div()
                        .id(("pm-row-grip", my_table_id * 1024 + r_idx))
                        .role(Role::Button)
                        .aria_label(crate::i18n::current().table_row_drag)
                        .w(px(14.))
                        .h(px(22.))
                        .rounded(px(5.))
                        .border_1()
                        .shadow_xs()
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(is_grabbed_row, |b| {
                            #[cfg(target_os = "windows")]
                            let b = b.cursor_pointer();
                            #[cfg(not(target_os = "windows"))]
                            let b = b.cursor_grabbing();
                            b.bg(p.accent_soft(if p.dark { 0.28 } else { 0.16 }))
                                .border_color(rgb(surface.accent))
                        })
                        .when(!is_grabbed_row, |b| {
                            #[cfg(target_os = "windows")]
                            let b = b.cursor_pointer();
                            #[cfg(not(target_os = "windows"))]
                            let b = b.cursor_grab();
                            b.bg(rgb(surface.paper))
                                .border_color(rgb(surface.edge))
                                .hover(|s| {
                                    s.bg(rgb(surface.hover)).border_color(rgb(surface.accent))
                                })
                        })
                        .tooltip(move |w, c| {
                            gpui_kit::component::tooltip::Tooltip::new(
                                crate::i18n::current().table_row_drag,
                            )
                            .build(w, c)
                        })
                        .child(row_dots)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |s, event: &MouseDownEvent, _, c| {
                                c.stop_propagation();
                                s.slash = None;
                                s.block_drag = None;
                                s.table_resize = None;
                                let extend = event.modifiers.shift;
                                let toggle = event.modifiers.control || event.modifiers.platform;
                                s.table_drag = Some(TableDrag {
                                    table_pos: node_pos,
                                    axis: TableDragAxis::Row,
                                    from_index: r_idx,
                                    total: row_count,
                                    can_reorder: row_can_reorder && !extend && !toggle,
                                    extend_selection: extend,
                                    toggle_selection: toggle,
                                    start_pos: event.position,
                                    current_pos: event.position,
                                    dragging: false,
                                    preview: s.prose.table_row_preview(node_pos, r_idx),
                                    drop_before: r_idx,
                                });
                                c.notify();
                            }),
                        );
                    row_div = row_div.child(
                        div()
                            .absolute()
                            .left(px(-9.))
                            .top_0()
                            .bottom_0()
                            .flex()
                            .items_center()
                            .child(handle),
                    );
                }

                // Row drop indicator line (horizontal accent bar across the table).
                if show_row_drop_before {
                    row_div = row_div.child(
                        div()
                            .absolute()
                            .left(px(-4.))
                            .right(px(-4.))
                            .top(px(-1.))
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
                            ),
                    );
                }
                if show_row_drop_after_last {
                    row_div = row_div.child(
                        div()
                            .absolute()
                            .left(px(-4.))
                            .right(px(-4.))
                            .bottom(px(-1.))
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
                            ),
                    );
                }

                // Interactive row bottom-border resize strip (drag to resize, double-click to reset).
                if can_resize_rows {
                    let is_resizing_row = active_resize
                        .as_ref()
                        .is_some_and(|r| r.axis == TableResizeAxis::Row && r.index == r_idx);
                    let row_resize_group: SharedString =
                        format!("pm-row-rsz-{my_table_id}-{r_idx}").into();
                    row_div = row_div.child(
                        div()
                            .id(("pm-row-resize", my_table_id * 1024 + r_idx))
                            .group(row_resize_group.clone())
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom(px(-3.5))
                            .h(px(7.))
                            .cursor_row_resize()
                            .flex()
                            .items_center()
                            .child(
                                div()
                                    .w_full()
                                    .h(px(2.))
                                    .when(is_resizing_row, |d| d.bg(rgb(p.accent)))
                                    .when(!is_resizing_row, |d| {
                                        d.bg(transparent_black())
                                            .group_hover(row_resize_group, move |s| {
                                                s.bg(p.accent_soft(0.65))
                                            })
                                    }),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |s, event: &MouseDownEvent, _, c| {
                                    c.stop_propagation();
                                    s.slash = None;
                                    s.block_drag = None;
                                    s.table_drag = None;
                                    if event.click_count >= 2 {
                                        s.table_row_heights.remove(&(my_table_id, r_idx));
                                        s.table_resize = None;
                                        c.notify();
                                        return;
                                    }
                                    let current_h = s
                                        .prose_layout
                                        .borrow()
                                        .table_rows
                                        .iter()
                                        .rev()
                                        .find(|(tp, ri, _)| *tp == node_pos && *ri == r_idx)
                                        .map(|(_, _, b)| f32::from(b.size.height))
                                        .or_else(|| {
                                            s.table_row_heights.get(&(my_table_id, r_idx)).copied()
                                        })
                                        .unwrap_or(36.0);
                                    s.table_resize = Some(TableResize {
                                        table_id: my_table_id,
                                        table_pos: node_pos,
                                        axis: TableResizeAxis::Row,
                                        index: r_idx,
                                        start_pos: event.position,
                                        start_shares: Vec::new(),
                                        table_width: 0.0,
                                        start_height: current_h,
                                    });
                                    c.notify();
                                }),
                            ),
                    );
                }

                table_box = table_box.child(row_div);
                rpos += r_sz;
            }

            let make_tbtn = |id: (&'static str, usize),
                             ic: &'static str,
                             tip: &'static str,
                             cmd: &'static str,
                             danger: bool| {
                let btn = IconButton::new(id, ic, tip, surface).compact().quiet();
                let btn = if danger { btn.danger() } else { btn };
                btn.on_click(cx.listener(move |s, _, w, c| {
                    if !s.read_only && s.prose.run_command(cmd, Value::Null) {
                        s.after_prose_edit(w, c);
                    }
                    s.focus(w, c);
                }))
            };

            div()
                .relative()
                .w_full()
                .my(px(8.))
                .child(table_box)
                .when(
                    is_active
                        && !writer.read_only
                        && !writer.dragging
                        && writer.table_drag.is_none()
                        && (writer.prose.selection().empty() || writer.suppress_bubble),
                    |d| {
                        d.child(
                            div()
                                .id(("pm-table-bar", my_table_id))
                                .role(Role::Toolbar)
                                .aria_label(crate::i18n::current().table_ops_aria)
                                .occlude()
                                .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                                .on_scroll(|_, _, c| c.stop_propagation())
                                .absolute()
                                .top(px(-42.))
                                .left_0()
                                .h(px(32.))
                                .px(px(4.))
                                .flex()
                                .items_center()
                                .gap(px(1.))
                                .bg(rgb(surface.paper))
                                .border_1()
                                .border_color(rgb(surface.edge))
                                .rounded(px(8.))
                                .shadow_md()
                                .child(make_tbtn(
                                    ("pm-row-up", my_table_id),
                                    "row-above",
                                    crate::i18n::current().table_row_above,
                                    "addRowBefore",
                                    false,
                                ))
                                .child(make_tbtn(
                                    ("pm-row-dn", my_table_id),
                                    "row-below",
                                    crate::i18n::current().table_row_below,
                                    "addRowAfter",
                                    false,
                                ))
                                .child(make_tbtn(
                                    ("pm-row-rm", my_table_id),
                                    "row-delete",
                                    crate::i18n::current().table_row_delete,
                                    "deleteRow",
                                    true,
                                ))
                                .child(div().w(px(1.)).h(px(16.)).mx(px(3.)).bg(rgb(surface.edge)))
                                .child(make_tbtn(
                                    ("pm-col-l", my_table_id),
                                    "col-before",
                                    crate::i18n::current().table_col_left,
                                    "addColumnBefore",
                                    false,
                                ))
                                .child(make_tbtn(
                                    ("pm-col-r", my_table_id),
                                    "col-after",
                                    crate::i18n::current().table_col_right,
                                    "addColumnAfter",
                                    false,
                                ))
                                .child(make_tbtn(
                                    ("pm-col-rm", my_table_id),
                                    "col-delete",
                                    crate::i18n::current().table_col_delete,
                                    "deleteColumn",
                                    true,
                                ))
                                .child(div().w(px(1.)).h(px(16.)).mx(px(3.)).bg(rgb(surface.edge)))
                                .child(make_tbtn(
                                    ("pm-tbl-del", my_table_id),
                                    "trash",
                                    crate::i18n::current().table_delete,
                                    "deleteTable",
                                    true,
                                )),
                        )
                    },
                )
                .into_any_element()
        }
        "horizontalRule" => {
            let selected = writer.prose.is_block_selected(node_pos);
            div()
                .w_full()
                .py(px(14.))
                .rounded(px(3.))
                .when(selected, |d| d.bg(p.selection_bg()))
                .child(div().w_full().h(px(1.)).bg(Hsla {
                    a: 0.58,
                    ..rgb(p.edge).into()
                }))
                .into_any_element()
        }
        "image" => render_image_card(writer, node, node_pos, Some(node_pos), p, cx),
        _ => {
            // Generic container fallback
            let mut box_div = div().w_full().flex().flex_col().gap(px(2.));
            let mut cpos = node_pos + 1;
            for i in 0..node.child_count() {
                let c = node.child(i).clone();
                let sz = c.node_size();
                box_div = box_div.child(render_block_node(
                    writer,
                    &c,
                    cpos,
                    BlockCtx {
                        show_empty_placeholder: false,
                        ..bctx
                    },
                    code_idx,
                    task_idx,
                    table_idx,
                    cx,
                ));
                cpos += sz;
            }
            box_div.into_any_element()
        }
    }
}
