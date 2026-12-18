//! Floating Bubble Menu (formatting, color pickers, AI trigger) and block drag ghost overlay.

use super::inline::parse_hex_rgb;
use crate::desktop::assets::icon;
use crate::desktop::controls::IconButton;
use crate::desktop::theme::Palette;
use crate::desktop::writer::{Changed, Writer};
use gpui_kit::{
    base::motion::{Presence, Transition},
    component::{
        Selectable, Sizable,
        button::{Button, ButtonVariants},
        color_picker::ColorPicker,
    },
    prelude::*,
    *,
};
use serde_json::{Value, json};
use std::time::Duration;

/// Unified elevated surface palette for all floating editor overlays
/// (Bubble Menu, Slash Menu, Table Action Bar, Block Action Menu, Floating TOC).
pub(in crate::desktop) fn floating_palette(p: Palette) -> Palette {
    p.floating()
}

/// Unified floating Bubble Menu with smooth Presence pop-in animation and LIVE active-mark pills.
pub(in crate::desktop) fn render_prose_bubble_menu(
    writer: &Writer,
    viewport: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut Context<Writer>,
) -> Option<AnyElement> {
    let sel = writer.prose.selection();
    let active = !sel.empty()
        && !writer.suppress_bubble
        && !writer.prose.in_code_block()
        && writer.selected_image.is_none()
        && writer.inline_ai.is_none()
        && !writer.dragging
        && writer.slash.is_none()
        && writer.prose.preedit().is_none();
    let presence = Presence::new("prose-bubble", active)
        .transition(Transition::new(Duration::from_millis(if active {
            115
        } else {
            75
        })))
        .sample(window, cx);
    if !presence.should_render() {
        return None;
    }
    let rects = writer
        .prose_layout
        .borrow()
        .selection_rects(sel.from(), sel.to());
    let first = rects.first()?;
    let p = writer.palette;
    let bp = floating_palette(p);
    let bubble_w = if writer.read_only {
        px(if writer.ai_enabled { 216. } else { 144. })
    } else {
        px(if writer.ai_enabled { 414. } else { 334. })
    };
    let bubble_h = px(34.);
    let center_x = first.left() + first.size.width / 2. - viewport.left();
    let left = (center_x - bubble_w / 2.)
        .max(px(12.))
        .min((viewport.size.width - bubble_w - px(12.)).max(px(12.)));
    let above = first.top() - viewport.top() - bubble_h - px(10.);
    let (base_top, flipped_below) = if above >= px(8.) {
        (above, false)
    } else {
        (
            (first.bottom() - viewport.top() + px(12.))
                .min((viewport.size.height - bubble_h - px(8.)).max(px(8.))),
            true,
        )
    };
    let lift = if cx.reduce_motion() {
        0.
    } else {
        let dist = (1. - presence.progress) * 4.;
        if flipped_below { -dist } else { dist }
    };
    let top = base_top + px(lift);

    if writer.read_only {
        let t = crate::i18n::current();
        return Some(
            div()
                .id("bubble-menu")
                .role(Role::Toolbar)
                .aria_label(t.bubble_aria)
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .absolute()
                .left(left)
                .top(top)
                .opacity(presence.progress)
                .h(bubble_h)
                .px(px(5.))
                .rounded(px(9.))
                .bg(rgb(bp.paper))
                .border_1()
                .border_color(rgb(bp.edge))
                .shadow_lg()
                .flex()
                .items_center()
                .gap(px(2.))
                .child({
                    let ro_copied = writer.is_copied("bubble-ro-copy");
                    Button::new("bubble-ro-copy")
                        .cursor_pointer()
                        .ghost()
                        .h(px(26.))
                        .px(px(8.))
                        .rounded(px(6.))
                        .text_color(rgb(if ro_copied { bp.accent } else { bp.ink }))
                        .accessibility_label(if ro_copied { t.copied } else { t.copy })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .text_size(px(12.))
                                .child(
                                    icon(if ro_copied { "check" } else { "copy" })
                                        .with_size(px(12.5)),
                                )
                                .child(if ro_copied { t.copied } else { t.copy }),
                        )
                        .on_click(cx.listener(|s, _, w, c| {
                            s.copy_current_selection(w, c);
                            s.mark_copied("bubble-ro-copy", c);
                        }))
                })
                .when(writer.ai_enabled, |d| {
                    d.child(div().w(px(1.)).h(px(16.)).mx(px(2.)).bg(rgb(bp.edge)))
                        .child(
                            Button::new("bubble-ro-ai")
                                .cursor_pointer()
                                .ghost()
                                .h(px(26.))
                                .px(px(8.))
                                .rounded(px(6.))
                                .text_color(rgb(bp.ink))
                                .accessibility_label(t.bubble_ask_ai)
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .text_size(px(12.))
                                        .child(icon("sparkles").with_size(px(12.5)))
                                        .child(t.bubble_ask_ai),
                                )
                                .on_click(cx.listener(|_, _, _, c| {
                                    c.emit(Changed::AskAiSelection);
                                })),
                        )
                })
                .child(div().w(px(1.)).h(px(16.)).mx(px(2.)).bg(rgb(bp.edge)))
                .child(
                    Button::new("bubble-ro-edit")
                        .cursor_pointer()
                        .ghost()
                        .h(px(26.))
                        .px(px(8.))
                        .rounded(px(6.))
                        .bg(bp.accent_soft(if bp.dark { 0.22 } else { 0.11 }))
                        .text_color(rgb(bp.accent))
                        .accessibility_label(t.switch_to_write_mode)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(icon("edit").with_size(px(12.)))
                                .child(t.bubble_edit_mode),
                        )
                        .on_click(cx.listener(|_, _, _, c| {
                            c.emit(Changed::EnterWriteMode);
                        })),
                )
                .into_any_element(),
        );
    }

    let bold_on = writer.prose.is_mark_active("bold");
    let italic_on = writer.prose.is_mark_active("italic");
    let underline_on = writer.prose.is_mark_active("underline");
    let strike_on = writer.prose.is_mark_active("strike");
    let code_on = writer.prose.is_mark_active("code");
    let math_on = writer.prose.is_inline_math_active();
    let hl_on = writer.prose.is_mark_active("highlight");
    let h_level = writer.prose.active_heading_level();
    let link_on = writer.prose.is_mark_active("link");

    let active_fg_hex = writer.prose.active_text_style_attr("color");
    let active_bg_hex = writer.prose.active_text_style_attr("backgroundColor");
    let active_fg_rgb = active_fg_hex.as_deref().and_then(parse_hex_rgb);
    let active_bg_rgb = active_bg_hex.as_deref().and_then(parse_hex_rgb);
    let color_open = writer.bubble_color_open;
    let color_popover = color_open.then(|| {
        const TEXT_SWATCHES: [(&str, u32); 7] = [
            ("#64748B", 0x64748B),
            ("#DC2626", 0xDC2626),
            ("#EA580C", 0xEA580C),
            ("#CA8A04", 0xCA8A04),
            ("#16A34A", 0x16A34A),
            ("#2563EB", 0x2563EB),
            ("#7C3AED", 0x7C3AED),
        ];
        const BG_SWATCHES: [(&str, u32); 7] = [
            ("#E2E8F0", 0xE2E8F0),
            ("#FEE2E2", 0xFEE2E2),
            ("#FFEDD5", 0xFFEDD5),
            ("#FEF9C3", 0xFEF9C3),
            ("#DCFCE7", 0xDCFCE7),
            ("#DBEAFE", 0xDBEAFE),
            ("#EDE9FE", 0xEDE9FE),
        ];
        let t = crate::i18n::current();
        let make_row = |prefix: &'static str,
                        attr: &'static str,
                        swatches: &[(&'static str, u32)],
                        current_rgb: Option<u32>,
                        is_bg: bool| {
            let mut row = div().flex().items_center().gap(px(5.));
            row = row.child(
                Button::new((prefix, 0usize))
                    .cursor_pointer()
                    .ghost()
                    .size(px(24.))
                    .p(px(0.))
                    .rounded(px(5.5))
                    .bg(rgb(bp.paper))
                    .border_1()
                    .border_color(if current_rgb.is_none() {
                        rgb(bp.accent)
                    } else {
                        rgb(bp.edge)
                    })
                    .child(if is_bg {
                        icon("no-color")
                            .with_size(px(14.))
                            .text_color(rgb(bp.muted))
                            .into_any_element()
                    } else {
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(bp.ink))
                            .child("A")
                            .into_any_element()
                    })
                    .on_click(cx.listener(move |s, _, w, c| {
                        s.prose_set_text_style_color(attr, None, w, c);
                    })),
            );
            for (i, (hex_str, hex_u32)) in swatches.iter().enumerate() {
                let selected = current_rgb == Some(*hex_u32);
                let hex_val = *hex_str;
                let swatch_bg: Hsla = if is_bg {
                    rgb(*hex_u32).into()
                } else {
                    rgb(bp.paper).into()
                };
                row = row.child(
                    Button::new((prefix, i + 1))
                        .cursor_pointer()
                        .ghost()
                        .size(px(24.))
                        .p(px(0.))
                        .rounded(px(5.5))
                        .bg(swatch_bg)
                        .border_1()
                        .border_color(if selected {
                            rgb(bp.accent)
                        } else {
                            rgb(bp.edge)
                        })
                        .child(if is_bg {
                            div()
                                .size(px(14.))
                                .rounded(px(3.))
                                .bg(rgb(*hex_u32))
                                .into_any_element()
                        } else {
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(*hex_u32))
                                .child("A")
                                .into_any_element()
                        })
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.prose_set_text_style_color(attr, Some(hex_val), w, c);
                        })),
                );
            }
            row
        };

        div()
            .id("bubble-color-popover")
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .mt(px(6.))
            .p(px(10.))
            .rounded(px(10.))
            .bg(rgb(bp.paper))
            .border_1()
            .border_color(rgb(bp.edge))
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(px(9.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(bp.muted))
                                    .child(t.fmt_text_color),
                            )
                            .when_some(writer.text_color_picker.as_ref(), |d, picker| {
                                d.child(
                                    ColorPicker::new(picker)
                                        .xsmall()
                                        .accessibility_label(t.fmt_text_color),
                                )
                            }),
                    )
                    .child(make_row(
                        "fg-sw",
                        "color",
                        &TEXT_SWATCHES,
                        active_fg_rgb,
                        false,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(bp.muted))
                                    .child(t.fmt_bg_color),
                            )
                            .when_some(writer.bg_color_picker.as_ref(), |d, picker| {
                                d.child(
                                    ColorPicker::new(picker)
                                        .xsmall()
                                        .accessibility_label(t.fmt_bg_color),
                                )
                            }),
                    )
                    .child(make_row(
                        "bg-sw",
                        "backgroundColor",
                        &BG_SWATCHES,
                        active_bg_rgb,
                        true,
                    )),
            )
            .child(
                Button::new("bubble-color-reset")
                    .cursor_pointer()
                    .outline()
                    .w_full()
                    .h(px(28.))
                    .rounded(px(6.5))
                    .text_size(px(12.))
                    .label(t.reset)
                    .on_click(cx.listener(|s, _, w, c| {
                        s.prose_reset_text_style_colors(w, c);
                    })),
            )
    });

    Some(
        div()
            .id("bubble-menu-wrap")
            .absolute()
            .left(left)
            .top(top)
            .opacity(presence.progress)
            .flex()
            .flex_col()
            .items_start()
            .child(
                div()
                    .id("bubble-menu")
                    .role(Role::Toolbar)
                    .aria_label(crate::i18n::current().bubble_aria)
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_scroll(|_, _, cx| cx.stop_propagation())
                    .h(bubble_h)
                    .px(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(1.))
                    .bg(rgb(bp.paper))
                    .border_1()
                    .border_color(rgb(bp.edge))
                    .rounded(px(8.))
                    .shadow_md()
                    .child(
                        IconButton::new(
                            "bubble-bold",
                            "bold",
                            crate::desktop::platform::labeled_shortcut(
                                crate::i18n::current().fmt_bold,
                                "B",
                            ),
                            bp,
                        )
                        .compact()
                        .active(bold_on)
                        .on_click(
                            cx.listener(|s, _, w, c| s.prose_cmd("toggleBold", Value::Null, w, c)),
                        ),
                    )
                    .child(
                        IconButton::new(
                            "bubble-italic",
                            "italic",
                            crate::desktop::platform::labeled_shortcut(
                                crate::i18n::current().fmt_italic,
                                "I",
                            ),
                            bp,
                        )
                        .compact()
                        .active(italic_on)
                        .on_click(
                            cx.listener(|s, _, w, c| {
                                s.prose_cmd("toggleItalic", Value::Null, w, c)
                            }),
                        ),
                    )
                    .child(
                        IconButton::new(
                            "bubble-underline",
                            "underline",
                            crate::desktop::platform::labeled_shortcut(
                                crate::i18n::current().fmt_underline,
                                "U",
                            ),
                            bp,
                        )
                        .compact()
                        .active(underline_on)
                        .on_click(cx.listener(|s, _, w, c| {
                            s.prose_cmd("toggleUnderline", Value::Null, w, c)
                        })),
                    )
                    .child(
                        IconButton::new(
                            "bubble-strike",
                            "strikethrough",
                            crate::desktop::platform::labeled_shift_shortcut(
                                crate::i18n::current().fmt_strike,
                                "X",
                            ),
                            bp,
                        )
                        .compact()
                        .active(strike_on)
                        .on_click(
                            cx.listener(|s, _, w, c| {
                                s.prose_cmd("toggleStrike", Value::Null, w, c)
                            }),
                        ),
                    )
                    .child(
                        IconButton::new(
                            "bubble-code",
                            "code",
                            crate::desktop::platform::labeled_shortcut(
                                crate::i18n::current().fmt_inline_code,
                                "E",
                            ),
                            bp,
                        )
                        .compact()
                        .active(code_on)
                        .on_click(
                            cx.listener(|s, _, w, c| s.prose_cmd("toggleCode", Value::Null, w, c)),
                        ),
                    )
                    .child(
                        IconButton::new(
                            "bubble-math",
                            "math",
                            crate::i18n::current().fmt_inline_math,
                            bp,
                        )
                        .compact()
                        .active(math_on)
                        .on_click(cx.listener(|s, _, w, c| s.prose_toggle_inline_math(w, c))),
                    )
                    .child(
                        IconButton::new(
                            "bubble-highlight",
                            "highlight",
                            crate::i18n::current().fmt_highlight,
                            bp,
                        )
                        .compact()
                        .active(hl_on)
                        .on_click(cx.listener(|s, _, w, c| {
                            s.prose_cmd("toggleHighlight", Value::Null, w, c)
                        })),
                    )
                    .child(
                        Button::new("bubble-color")
                            .cursor_pointer()
                            .ghost()
                            .selected(
                                color_open || active_fg_rgb.is_some() || active_bg_rgb.is_some(),
                            )
                            .size(px(26.))
                            .p(px(0.))
                            .rounded(px(6.))
                            .flex_shrink_0()
                            .accessibility_label(crate::i18n::current().fmt_text_color)
                            .tooltip(format!(
                                "{} / {}",
                                crate::i18n::current().fmt_text_color,
                                crate::i18n::current().fmt_bg_color
                            ))
                            .when_some(active_bg_rgb, |b, bg| {
                                b.bg(Hsla {
                                    a: if bp.dark { 0.40 } else { 0.65 },
                                    ..rgb(bg).into()
                                })
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .line_height(px(13.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(active_fg_rgb.unwrap_or(bp.ink)))
                                            .child("A"),
                                    )
                                    .child(
                                        div()
                                            .w(px(12.))
                                            .h(px(2.))
                                            .rounded_full()
                                            .bg(rgb(active_fg_rgb.unwrap_or(bp.accent))),
                                    ),
                            )
                            .on_click(cx.listener(|s, _, w, c| {
                                s.bubble_color_open = !s.bubble_color_open;
                                if s.bubble_color_open {
                                    s.sync_color_pickers(w, c);
                                }
                                c.notify();
                            })),
                    )
                    .child(div().w(px(1.)).h(px(16.)).mx(px(3.)).bg(rgb(bp.edge)))
                    .child(
                        IconButton::new(
                            "bubble-h1",
                            "h1",
                            crate::desktop::platform::labeled_shortcut(
                                crate::i18n::current().fmt_h1,
                                "1",
                            ),
                            bp,
                        )
                        .compact()
                        .active(h_level == Some(1))
                        .on_click(cx.listener(|s, _, w, c| {
                            s.prose_cmd("toggleHeading", json!({ "level": 1 }), w, c)
                        })),
                    )
                    .child(
                        IconButton::new(
                            "bubble-h2",
                            "h2",
                            crate::desktop::platform::labeled_shortcut(
                                crate::i18n::current().fmt_h2,
                                "2",
                            ),
                            bp,
                        )
                        .compact()
                        .active(h_level == Some(2))
                        .on_click(cx.listener(|s, _, w, c| {
                            s.prose_cmd("toggleHeading", json!({ "level": 2 }), w, c)
                        })),
                    )
                    .child(
                        IconButton::new(
                            "bubble-h3",
                            "h3",
                            crate::desktop::platform::labeled_shortcut(
                                crate::i18n::current().fmt_h3,
                                "3",
                            ),
                            bp,
                        )
                        .compact()
                        .active(h_level == Some(3))
                        .on_click(cx.listener(|s, _, w, c| {
                            s.prose_cmd("toggleHeading", json!({ "level": 3 }), w, c)
                        })),
                    )
                    .child(div().w(px(1.)).h(px(16.)).mx(px(3.)).bg(rgb(bp.edge)))
                    .child(
                        IconButton::new(
                            "bubble-link",
                            "link",
                            crate::desktop::platform::labeled_shortcut(
                                crate::i18n::current().fmt_edit_link,
                                "K",
                            ),
                            bp,
                        )
                        .compact()
                        .active(link_on)
                        .on_click(cx.listener(|_, _, _, c| c.emit(Changed::Link))),
                    )
                    .when(writer.ai_enabled, |d| {
                        d.child(div().w(px(1.)).h(px(16.)).mx(px(3.)).bg(rgb(bp.edge)))
                            .child(
                                Button::new("bubble-ai")
                                    .cursor_pointer()
                                    .ghost()
                                    .h(px(26.))
                                    .px(px(8.))
                                    .rounded(px(6.))
                                    .accessibility_label(crate::i18n::current().bubble_magic_wand)
                                    .tooltip(crate::desktop::platform::labeled_shift_shortcut(
                                        crate::i18n::current().bubble_magic_wand,
                                        "K",
                                    ))
                                    .bg(bp.accent_soft(if bp.dark { 0.22 } else { 0.11 }))
                                    .text_color(rgb(bp.accent))
                                    .child({
                                        let wand_hover = window.use_keyed_state(
                                            "bubble-magic-wand-btn-hover",
                                            cx,
                                            |_, _| (false, 0u64),
                                        );
                                        let wand_epoch = wand_hover.read(cx).1;
                                        div()
                                            .id("bubble-magic-wand-inner")
                                            .flex()
                                            .items_center()
                                            .gap(px(4.))
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .on_hover(move |&is_hovered, w, cx| {
                                                let mut changed = false;
                                                wand_hover.update(cx, |st, _| {
                                                    if is_hovered && !st.0 {
                                                        st.0 = true;
                                                        st.1 = st.1.wrapping_add(1).max(1);
                                                        changed = true;
                                                    } else if !is_hovered && st.0 {
                                                        st.0 = false;
                                                    }
                                                });
                                                if changed {
                                                    w.refresh();
                                                }
                                            })
                                            .child(
                                                crate::desktop::controls::AnimatedWand::new(
                                                    "bubble-magic-wand-icon",
                                                    px(13.5),
                                                )
                                                .trigger_epoch(wand_epoch),
                                            )
                                            .child(crate::i18n::current().bubble_magic_wand)
                                    })
                                    .on_click(cx.listener(|s, _, w, c| {
                                        s.open_inline_ai_mode(None, false, w, c)
                                    })),
                            )
                    }),
            )
            .children(color_popover)
            .into_any_element(),
    )
}

/// Floating ghost pill following the cursor while dragging a block via `⋮⋮`.
/// Compact inline Link Pill shown whenever the collapsed caret sits inside an
/// existing link (matching Table / Image inline object pills: open, copy,
/// edit inline, or 1-click unlink without manually selecting the whole link).
pub(in crate::desktop) fn render_prose_link_pill(
    writer: &Writer,
    viewport: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut Context<Writer>,
) -> Option<AnyElement> {
    let sel = writer.prose.selection();
    let link_info = if sel.empty()
        && !writer.read_only
        && !writer.suppress_bubble
        && !writer.prose.in_code_block()
        && writer.selected_image.is_none()
        && writer.inline_ai.is_none()
        && !writer.dragging
        && writer.slash.is_none()
        && writer.prose.preedit().is_none()
    {
        writer.prose.active_link_info()
    } else {
        None
    };
    let active = link_info.is_some();
    let presence = Presence::new("prose-link-pill", active)
        .transition(Transition::new(Duration::from_millis(if active {
            115
        } else {
            75
        })))
        .sample(window, cx);
    if !presence.should_render() {
        return None;
    }
    let (link_start, link_end, _label, href) = link_info?;
    let rects = writer
        .prose_layout
        .borrow()
        .selection_rects(link_start, link_end);
    let first = rects.first()?;
    let bp = floating_palette(writer.palette);
    let t = crate::i18n::current();
    let pill_h = px(32.);
    let approx_w = px(316.);
    let left = (first.left() - viewport.left())
        .max(px(12.))
        .min((viewport.size.width - approx_w - px(12.)).max(px(12.)));
    let above = first.top() - viewport.top() - pill_h - px(6.);
    let (base_top, flipped_below) = if above >= px(8.) {
        (above, false)
    } else {
        (
            (first.bottom() - viewport.top() + px(8.))
                .min((viewport.size.height - pill_h - px(8.)).max(px(8.))),
            true,
        )
    };
    let lift = if cx.reduce_motion() {
        0.
    } else {
        let dist = (1. - presence.progress) * 4.;
        if flipped_below { -dist } else { dist }
    };
    let top = base_top + px(lift);
    let href_open = href.clone();
    let href_copy = href.clone();
    let href_tip = href.clone();

    Some(
        div()
            .id("prose-link-pill")
            .role(Role::Toolbar)
            .aria_label(t.dlg_link_title)
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .absolute()
            .left(left)
            .top(top)
            .opacity(presence.progress)
            .h(pill_h)
            .px(px(6.))
            .rounded(px(9.))
            .bg(rgb(bp.paper))
            .border_1()
            .border_color(rgb(bp.edge))
            .shadow_lg()
            .flex()
            .items_center()
            .gap(px(2.))
            .child(
                Button::new("link-pill-open")
                    .cursor_pointer()
                    .ghost()
                    .h(px(24.))
                    .px(px(6.))
                    .rounded(px(6.))
                    .tooltip(href_tip)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .max_w(px(204.))
                            .overflow_hidden()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(rgb(bp.accent))
                                    .child(icon("link").with_size(px(12.5))),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12.))
                                    .text_color(rgb(bp.accent))
                                    .text_ellipsis()
                                    .child(href),
                            ),
                    )
                    .on_click(cx.listener(move |_, _, _, c| {
                        c.emit(Changed::OpenTarget(href_open.clone()));
                    })),
            )
            .child(div().w(px(1.)).h(px(14.)).mx(px(2.)).bg(rgb(bp.edge)))
            .child({
                let link_copied = writer.is_copied("link-pill-copy");
                IconButton::new(
                    "link-pill-copy",
                    if link_copied { "check" } else { "copy" },
                    if link_copied { t.copied } else { t.copy },
                    bp,
                )
                .compact()
                .accent(link_copied)
                .on_click(cx.listener(move |s, _, _, c| {
                    c.write_to_clipboard(ClipboardItem::new_string(href_copy.clone()));
                    s.mark_copied("link-pill-copy", c);
                }))
            })
            .child(
                IconButton::new(
                    "link-pill-edit",
                    "edit",
                    crate::desktop::platform::labeled_shortcut(t.fmt_edit_link, "K"),
                    bp,
                )
                .compact()
                .on_click(cx.listener(|_, _, _, c| c.emit(Changed::Link))),
            )
            .child(
                IconButton::new("link-pill-unlink", "close", t.dlg_link_remove, bp)
                    .compact()
                    .danger()
                    .on_click(cx.listener(|s, _, w, c| {
                        if s.prose.unlink_active_link() {
                            s.after_prose_edit(w, c);
                        }
                    })),
            )
            .into_any_element(),
    )
}

pub(in crate::desktop) fn render_block_drag_ghost(
    writer: &Writer,
    viewport: Bounds<Pixels>,
) -> Option<AnyElement> {
    let drag = writer.block_drag.as_ref()?;
    if !drag.dragging {
        return None;
    }
    let surface = floating_palette(writer.palette);
    let left = (drag.current_pos.x - viewport.left() + px(14.))
        .max(px(8.))
        .min((viewport.size.width - px(252.)).max(px(8.)));
    let top = (drag.current_pos.y - viewport.top() + px(12.))
        .max(px(8.))
        .min((viewport.size.height - px(42.)).max(px(8.)));
    Some(
        div()
            .id("block-drag-ghost")
            .absolute()
            .left(left)
            .top(top)
            .max_w(px(240.))
            .px(px(10.))
            .py(px(6.))
            .bg(rgb(surface.paper))
            .border_1()
            .border_color(rgb(surface.edge))
            .rounded(px(8.))
            .shadow_md()
            .opacity(0.96)
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .text_color(rgb(surface.accent))
                    .child(icon("grip").with_size(px(14.))),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(rgb(surface.ink))
                    .text_ellipsis()
                    .child(drag.preview.clone()),
            )
            .into_any_element(),
    )
}

pub(in crate::desktop) fn render_table_drag_ghost(
    writer: &Writer,
    viewport: Bounds<Pixels>,
) -> Option<AnyElement> {
    let drag = writer.table_drag.as_ref()?;
    if !drag.dragging {
        return None;
    }
    let surface = floating_palette(writer.palette);
    let left = (drag.current_pos.x - viewport.left() + px(14.))
        .max(px(8.))
        .min((viewport.size.width - px(252.)).max(px(8.)));
    let top = (drag.current_pos.y - viewport.top() + px(12.))
        .max(px(8.))
        .min((viewport.size.height - px(42.)).max(px(8.)));
    Some(
        div()
            .id("table-drag-ghost")
            .absolute()
            .left(left)
            .top(top)
            .max_w(px(240.))
            .px(px(10.))
            .py(px(6.))
            .bg(rgb(surface.paper))
            .border_1()
            .border_color(rgb(surface.edge))
            .rounded(px(8.))
            .shadow_md()
            .opacity(0.96)
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .text_color(rgb(surface.accent))
                    .child(icon("grip").with_size(px(14.))),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(rgb(surface.ink))
                    .text_ellipsis()
                    .child(drag.preview.clone()),
            )
            .into_any_element(),
    )
}
