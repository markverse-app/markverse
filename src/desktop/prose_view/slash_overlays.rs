//! Slash menu interactive table dimension picker and live visual block preview card.

use super::bubble_menu::floating_palette;
use crate::desktop::assets::icon;
use crate::desktop::theme::Palette;
use crate::desktop::writer::Writer;
use gpui_kit::{component::Sizable, prelude::*, *};

/// NSH Block-editor-style side Live Visual Preview Card shown next to the `/` Slash Menu
/// so users unfamiliar with Markdown immediately see what each block looks like!
pub(in crate::desktop) fn render_slash_table_picker(
    dims: (usize, usize),
    left: Pixels,
    top: Pixels,
    opacity: f32,
    p: Palette,
    cx: &mut Context<Writer>,
) -> AnyElement {
    const GRID_ROWS: usize = 6;
    const GRID_COLS: usize = 8;
    let sp = floating_palette(p);
    let (sel_rows, sel_cols) = (dims.0.clamp(2, 12), dims.1.clamp(1, 10));

    let mut grid = div().flex().flex_col().gap(px(3.));
    for r in 1..=GRID_ROWS {
        let mut row_el = div().flex().items_center().gap(px(3.));
        for c in 1..=GRID_COLS {
            let active = r <= sel_rows && c <= sel_cols;
            let is_header = r == 1;
            let bg: Hsla = if active {
                sp.accent_soft(if sp.dark { 0.34 } else { 0.22 })
            } else if is_header {
                rgb(sp.rail).into()
            } else {
                rgb(sp.paper).into()
            };
            let border: Hsla = if active {
                sp.accent_soft(if sp.dark { 0.78 } else { 0.62 })
            } else {
                rgb(sp.edge).into()
            };
            row_el = row_el.child(
                div()
                    .id(("slash-tbl-cell", r * 16 + c))
                    .size(px(19.))
                    .rounded(px(3.5))
                    .bg(bg)
                    .border_1()
                    .border_color(border)
                    .cursor_pointer()
                    .on_hover(cx.listener(move |s, hovered: &bool, _, cx| {
                        if *hovered {
                            let target_r = r.max(2);
                            if s.slash_table_dims != (target_r, c) {
                                s.slash_table_dims = (target_r, c);
                                cx.notify();
                            }
                        }
                    }))
                    .on_click(cx.listener(move |s, _, w, cx| {
                        s.insert_slash_table(r.max(2), c, w, cx);
                    })),
            );
        }
        grid = grid.child(row_el);
    }

    let make_stepper = |id_prefix: &'static str,
                        val: usize,
                        min: usize,
                        max: usize,
                        is_row: bool,
                        cx: &mut Context<Writer>| {
        div()
            .h(px(24.))
            .rounded(px(6.))
            .bg(rgb(sp.rail))
            .border_1()
            .border_color(rgb(sp.edge))
            .flex()
            .items_center()
            .overflow_hidden()
            .child(
                div()
                    .id((id_prefix, 0usize))
                    .w(px(18.))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.))
                    .text_color(rgb(if val > min { sp.ink } else { sp.muted }))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(sp.hover)))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        let (r, c) = s.slash_table_dims;
                        s.slash_table_dims = if is_row {
                            (r.saturating_sub(1).max(min), c)
                        } else {
                            (r, c.saturating_sub(1).max(min))
                        };
                        cx.notify();
                    }))
                    .child("−"),
            )
            .child(
                div()
                    .w(px(20.))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(sp.ink))
                    .child(format!("{val}")),
            )
            .child(
                div()
                    .id((id_prefix, 1usize))
                    .w(px(18.))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.))
                    .text_color(rgb(if val < max { sp.ink } else { sp.muted }))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(sp.hover)))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        let (r, c) = s.slash_table_dims;
                        s.slash_table_dims = if is_row {
                            ((r + 1).min(max), c)
                        } else {
                            (r, (c + 1).min(max))
                        };
                        cx.notify();
                    }))
                    .child("+"),
            )
    };

    let row_step = make_stepper("slash-tbl-r", sel_rows, 2, 12, true, cx);
    let col_step = make_stepper("slash-tbl-c", sel_cols, 1, 10, false, cx);

    div()
        .id("slash-table-picker")
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .absolute()
        .left(left)
        .top(top)
        .opacity(opacity)
        .p(px(11.))
        .bg(rgb(sp.paper))
        .border_1()
        .border_color(rgb(sp.edge))
        .rounded(px(10.))
        .shadow_md()
        .flex()
        .flex_col()
        .gap(px(9.))
        .child(grid)
        .child(div().h(px(1.)).w_full().bg(rgb(sp.edge)))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(row_step)
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(sp.muted))
                                .child("×"),
                        )
                        .child(col_step),
                )
                .child(
                    div()
                        .id("slash-tbl-ok")
                        .h(px(24.))
                        .px(px(10.))
                        .rounded(px(6.))
                        .bg(rgb(sp.accent))
                        .hover(|s| s.bg(rgb(sp.accent_hover())))
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(sp.on_accent()))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.insert_slash_table(sel_rows, sel_cols, w, cx);
                        }))
                        .child("OK"),
                ),
        )
        .into_any_element()
}

pub(in crate::desktop) fn render_slash_preview_card(
    block_index: usize,
    entry: &crate::desktop::writer::BlockEntry,
    left: Pixels,
    top: Pixels,
    opacity: f32,
    p: Palette,
    mono_font: SharedString,
) -> AnyElement {
    let hint = entry.hint;
    let sp = floating_palette(p);
    let bar = |w: f32, h: f32, alpha: f32| {
        div().w(px(w)).h(px(h)).rounded_full().bg(Hsla {
            a: alpha,
            ..rgb(sp.muted).into()
        })
    };
    let ink_bar = |w: f32, h: f32, alpha: f32| {
        div().w(px(w)).h(px(h)).rounded_full().bg(Hsla {
            a: alpha,
            ..rgb(sp.ink).into()
        })
    };

    let graphic: AnyElement = match block_index {
        // 0: Paragraph
        0 => div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(bar(154., 6., 0.38))
            .child(bar(136., 6., 0.34))
            .child(bar(96., 6., 0.28))
            .into_any_element(),
        // 1: Heading 1
        1 => div()
            .flex()
            .flex_col()
            .gap(px(9.))
            .child(
                div()
                    .text_size(px(21.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(sp.ink))
                    .child(crate::i18n::current().slash_preview_h1),
            )
            .child(bar(148., 5., 0.28))
            .child(bar(112., 5., 0.22))
            .into_any_element(),
        // 2: Heading 2
        2 => div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(16.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(sp.ink))
                    .child(crate::i18n::current().slash_preview_h2),
            )
            .child(bar(144., 5., 0.28))
            .child(bar(106., 5., 0.22))
            .into_any_element(),
        // 3: Heading 3
        3 => div()
            .flex()
            .flex_col()
            .gap(px(7.))
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(sp.ink))
                    .child(crate::i18n::current().slash_preview_h3),
            )
            .child(bar(140., 5., 0.28))
            .child(bar(98., 5., 0.22))
            .into_any_element(),
        // 4: Bullet list
        4 => div()
            .flex()
            .flex_col()
            .gap(px(9.))
            .children([132., 116., 124.].into_iter().map(|w| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().size(px(5.)).rounded_full().bg(rgb(sp.accent)))
                    .child(bar(w, 6., 0.36))
            }))
            .into_any_element(),
        // 5: Ordered list
        5 => div()
            .flex()
            .flex_col()
            .gap(px(7.))
            .children([(1, 130.), (2, 114.), (3, 122.)].into_iter().map(|(n, w)| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(
                        div()
                            .w(px(14.))
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(sp.accent))
                            .child(format!("{n}.")),
                    )
                    .child(bar(w, 6., 0.36))
            }))
            .into_any_element(),
        // 6: Quote / Callout
        6 => div()
            .pl(px(12.))
            .py(px(4.))
            .border_l_2()
            .border_color(rgb(sp.accent))
            .flex()
            .flex_col()
            .gap(px(7.))
            .child(ink_bar(134., 6., 0.45))
            .child(bar(106., 6., 0.32))
            .into_any_element(),
        // 7: Code block
        7 => div()
            .w_full()
            .p(px(10.))
            .rounded(px(8.))
            .bg(rgb(sp.rail))
            .border_1()
            .border_color(rgb(sp.edge))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child(div().w(px(28.)).h(px(5.)).rounded_full().bg(rgb(sp.accent)))
                    .child(bar(78., 5., 0.42)),
            )
            .child(
                div()
                    .pl(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child(bar(52., 5., 0.38))
                    .child(bar(44., 5., 0.28)),
            )
            .child(bar(24., 5., 0.34))
            .into_any_element(),
        // 8: Task list
        8 => div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .size(px(13.))
                            .rounded(px(3.5))
                            .bg(rgb(sp.accent))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(rgb(sp.paper))
                            .child(icon("check").with_size(px(9.))),
                    )
                    .child(bar(114., 5.5, 0.24)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .size(px(13.))
                            .rounded(px(3.5))
                            .border_1()
                            .border_color(rgb(sp.muted)),
                    )
                    .child(ink_bar(124., 5.5, 0.42)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .size(px(13.))
                            .rounded(px(3.5))
                            .border_1()
                            .border_color(rgb(sp.muted)),
                    )
                    .child(ink_bar(92., 5.5, 0.35)),
            )
            .into_any_element(),
        // 9: Horizontal rule / Divider
        9 => div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(bar(136., 5., 0.28))
            .child(div().w_full().h(px(1.5)).bg(rgb(sp.edge)))
            .child(bar(108., 5., 0.28))
            .into_any_element(),
        // 11: Image
        11 => div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .w(px(124.))
                    .h(px(52.))
                    .rounded(px(6.))
                    .bg(rgb(sp.rail))
                    .border_1()
                    .border_color(rgb(sp.edge))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(sp.muted))
                    .child(icon("image").with_size(px(20.))),
            )
            .child(bar(64., 4.5, 0.35))
            .into_any_element(),
        // 12: AI Writing
        12 => div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(7.))
            .child(
                div()
                    .w_full()
                    .px(px(8.))
                    .py(px(5.))
                    .rounded(px(6.))
                    .bg(sp.accent_soft(if sp.dark { 0.18 } else { 0.10 }))
                    .border_1()
                    .border_color(sp.accent_soft(if sp.dark { 0.42 } else { 0.28 }))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(rgb(sp.accent))
                            .child(icon("sparkles").with_size(px(12.))),
                    )
                    .child(
                        div()
                            .w(px(86.))
                            .h(px(5.))
                            .rounded_full()
                            .bg(sp.accent_soft(if sp.dark { 0.55 } else { 0.42 })),
                    ),
            )
            .child(ink_bar(144., 5., 0.40))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(ink_bar(98., 5., 0.30))
                    .child(div().w(px(2.)).h(px(10.)).rounded_full().bg(rgb(sp.accent))),
            )
            .into_any_element(),
        // 13: Math block
        13 => div()
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(5.))
            .text_color(rgb(sp.ink))
            .child(
                div()
                    .text_size(px(16.))
                    .italic()
                    .font_weight(FontWeight::MEDIUM)
                    .child("E = mc²"),
            )
            .child(
                div()
                    .ml(px(6.))
                    .text_size(px(17.))
                    .text_color(rgb(sp.accent))
                    .child("∑"),
            )
            .into_any_element(),
        // 14: Mermaid diagram
        14 => div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(5.))
            .child(
                div()
                    .w(px(52.))
                    .h(px(16.))
                    .rounded(px(4.))
                    .bg(rgb(sp.rail))
                    .border_1()
                    .border_color(rgb(sp.edge))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(ink_bar(28., 4., 0.45)),
            )
            .child(div().w(px(1.5)).h(px(7.)).bg(rgb(sp.accent)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .w(px(44.))
                            .h(px(16.))
                            .rounded(px(4.))
                            .bg(rgb(sp.rail))
                            .border_1()
                            .border_color(rgb(sp.edge))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(ink_bar(22., 4., 0.38)),
                    )
                    .child(
                        div()
                            .w(px(44.))
                            .h(px(16.))
                            .rounded(px(4.))
                            .bg(rgb(sp.rail))
                            .border_1()
                            .border_color(rgb(sp.edge))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(ink_bar(22., 4., 0.38)),
                    ),
            )
            .into_any_element(),
        // 10: Table
        _ => div()
            .w_full()
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(sp.edge))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(20.))
                    .bg(rgb(sp.rail))
                    .flex()
                    .items_center()
                    .child(div().flex_1().px(px(6.)).child(ink_bar(30., 4.5, 0.45)))
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .border_l_1()
                            .border_color(rgb(sp.edge))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .child(ink_bar(26., 4.5, 0.45)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .border_l_1()
                            .border_color(rgb(sp.edge))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .child(ink_bar(28., 4.5, 0.45)),
                    ),
            )
            .children([0, 1].into_iter().map(|_| {
                div()
                    .h(px(19.))
                    .border_t_1()
                    .border_color(rgb(sp.edge))
                    .flex()
                    .items_center()
                    .child(div().flex_1().px(px(6.)).child(bar(28., 4., 0.30)))
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .border_l_1()
                            .border_color(rgb(sp.edge))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .child(bar(24., 4., 0.30)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .border_l_1()
                            .border_color(rgb(sp.edge))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .child(bar(22., 4., 0.30)),
                    )
            }))
            .into_any_element(),
    };

    div()
        .id("slash-preview-card")
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .absolute()
        .left(left)
        .top(top)
        .opacity(opacity)
        .w(px(192.))
        .p(px(10.))
        .bg(rgb(sp.paper))
        .border_1()
        .border_color(rgb(sp.edge))
        .rounded(px(9.))
        .shadow_md()
        .flex()
        .flex_col()
        .gap(px(9.))
        .child(
            div()
                .w_full()
                .h(px(72.))
                .px(px(10.))
                .py(px(8.))
                .rounded(px(6.))
                .bg(Hsla {
                    a: if sp.dark { 0.42 } else { 0.50 },
                    ..rgb(sp.rail).into()
                })
                .flex()
                .flex_col()
                .justify_center()
                .child(graphic),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(rgb(sp.ink))
                                .child(crate::desktop::writer::localized_block_title(
                                    block_index,
                                    crate::i18n::current_lang(),
                                )),
                        )
                        .child(
                            div()
                                .px(px(4.))
                                .py(px(1.))
                                .rounded(px(3.5))
                                .bg(rgb(sp.rail))
                                .text_size(px(10.))
                                .font_family(mono_font)
                                .text_color(rgb(sp.muted))
                                .child(hint),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .line_height(relative(1.42))
                        .text_color(Hsla {
                            a: 0.85,
                            ..rgb(sp.muted).into()
                        })
                        .child(crate::desktop::writer::localized_block_desc(
                            block_index,
                            crate::i18n::current_lang(),
                        )),
                ),
        )
        .into_any_element()
}
