//! Inline span extraction, inline/block math rendering, syntax-highlighted code spans, and callouts.

use super::text_element::{StyledSpan, TextBlockElement};
use crate::desktop::assets::icon;
use crate::desktop::theme::Palette;
use crate::desktop::writer::Writer;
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

/// Flatten a ProseMirror textblock node's inline children into plain UTF-8 text
/// and matching `StyledSpan`s (handling hardBreak as `\n`).
pub(super) fn collect_inline_spans(node: &Node) -> (String, Vec<StyledSpan>) {
    let mut text = String::new();
    let mut spans = Vec::new();
    for i in 0..node.child_count() {
        let child = node.child(i);
        if child.is_text() {
            let s = child.text().unwrap_or("");
            if s.is_empty() {
                continue;
            }
            text.push_str(s);
            let mut sp = StyledSpan {
                len: s.len(),
                bold: false,
                italic: false,
                strike: false,
                underline: false,
                code: false,
                math: false,
                math_delim: false,
                highlight: false,
                link: false,
                color_override: None,
                bg_override: None,
            };
            for mark in child.marks() {
                match mark.ty().name() {
                    "bold" | "strong" => sp.bold = true,
                    "italic" | "em" => sp.italic = true,
                    "strike" => sp.strike = true,
                    "underline" => sp.underline = true,
                    "code" => sp.code = true,
                    "highlight" => sp.highlight = true,
                    "link" => sp.link = true,
                    "raw" if mark.attrs().get("kind").and_then(Value::as_str) == Some("math") => {
                        sp.math = true;
                    }
                    "textStyle" => {
                        if let Some(hex) = mark
                            .attrs()
                            .get("color")
                            .and_then(Value::as_str)
                            .and_then(parse_hex_rgb)
                        {
                            sp.color_override = Some(hex);
                        }
                        if let Some(hex) = mark
                            .attrs()
                            .get("backgroundColor")
                            .and_then(Value::as_str)
                            .and_then(parse_hex_rgb)
                        {
                            sp.bg_override = Some(hex);
                        }
                    }
                    _ => {}
                }
            }
            if sp.math && s.starts_with('$') && s.ends_with('$') && s.len() >= 3 {
                let delim_len = if s.starts_with("$$") && s.ends_with("$$") && s.len() >= 5 {
                    2
                } else {
                    1
                };
                let mut open = sp.clone();
                open.len = delim_len;
                open.math_delim = true;
                let mut body = sp.clone();
                body.len = s.len() - delim_len * 2;
                let mut close = sp;
                close.len = delim_len;
                close.math_delim = true;
                spans.push(open);
                spans.push(body);
                spans.push(close);
            } else if !sp.math && !sp.code && !sp.link && s.contains('$') {
                push_spans_with_inline_math(s, sp, &mut spans);
            } else {
                spans.push(sp);
            }
        } else if child.ty().name() == "hardBreak" {
            text.push('\n');
            spans.push(StyledSpan {
                len: 1,
                bold: false,
                italic: false,
                strike: false,
                underline: false,
                code: false,
                math: false,
                math_delim: false,
                highlight: false,
                link: false,
                color_override: None,
                bg_override: None,
            });
        }
    }
    (text, spans)
}

pub(super) fn parse_hex_rgb(raw: &str) -> Option<u32> {
    let s = raw.trim().strip_prefix('#')?;
    match s.len() {
        3 => {
            let r = u8::from_str_radix(&s[0..1], 16).ok()? * 0x11;
            let g = u8::from_str_radix(&s[1..2], 16).ok()? * 0x11;
            let b = u8::from_str_radix(&s[2..3], 16).ok()? * 0x11;
            Some(((r as u32) << 16) | ((g as u32) << 8) | (b as u32))
        }
        6 => u32::from_str_radix(s, 16).ok(),
        8 => u32::from_str_radix(&s[..6], 16).ok(),
        _ => None,
    }
}

/// Split a plain text span around currency-safe inline `$...$` / `$$...$$` math
/// expressions so hand-typed or plain-pasted LaTeX renders live without mutating
/// document bytes.
pub(super) fn push_spans_with_inline_math(s: &str, base: StyledSpan, out: &mut Vec<StyledSpan>) {
    let bytes = s.as_bytes();
    let mut cursor = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'$' && (i == 0 || bytes[i - 1] != b'\\') {
            let is_double = i + 1 < bytes.len() && bytes[i + 1] == b'$';
            let delim = if is_double { "$$" } else { "$" };
            let dlen = delim.len();
            let search_from = i + dlen;
            if let Some(rel_end) = s[search_from..].find(delim) {
                let inner = &s[search_from..search_from + rel_end];
                let end_idx = search_from + rel_end + dlen;
                let next_digit = s
                    .get(end_idx..)
                    .and_then(|r| r.chars().next())
                    .is_some_and(|c| c.is_ascii_digit());
                let has_tex = inner.contains('\\') || inner.contains('^') || inner.contains('_');
                let valid = !inner.trim().is_empty()
                    && (is_double
                        || (!next_digit
                            && ((!inner.starts_with(char::is_whitespace)
                                && !inner.ends_with(char::is_whitespace))
                                || has_tex)));
                if valid {
                    if i > cursor {
                        let mut before = base.clone();
                        before.len = i - cursor;
                        out.push(before);
                    }
                    let mut open = base.clone();
                    open.len = dlen;
                    open.math = true;
                    open.math_delim = true;
                    let mut body = base.clone();
                    body.len = rel_end;
                    body.math = true;
                    let mut close = base.clone();
                    close.len = dlen;
                    close.math = true;
                    close.math_delim = true;
                    out.push(open);
                    out.push(body);
                    out.push(close);
                    cursor = end_idx;
                    i = end_idx;
                    continue;
                }
            }
        }
        i += 1;
    }
    if cursor < s.len() {
        let mut tail = base;
        tail.len = s.len() - cursor;
        out.push(tail);
    }
}

/// True when an entire paragraph consists solely of a single `$...$` math span
/// (including multi-line `$...\n...$` spans created via the inline-math action).
pub(super) fn is_standalone_math_paragraph(text: &str, runs_spec: &[StyledSpan]) -> bool {
    let trimmed = text.trim();
    if trimmed.len() < 3 || !trimmed.starts_with('$') || !trimmed.ends_with('$') {
        return false;
    }
    let mut off = 0usize;
    let mut saw_math = false;
    for sp in runs_spec {
        let end = (off + sp.len).min(text.len());
        let slice = &text[off..end];
        off = end;
        if sp.math {
            saw_math = true;
        } else if !slice.trim().is_empty() {
            return false;
        }
    }
    saw_math
}

/// Split a non-math prose chunk into small wrappable tokens (words for Latin,
/// short runs/clauses for CJK) so `flex_wrap` wraps naturally alongside inline math.
pub(super) fn split_wrappable_prose(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut cjk_run = 0usize;
    let bytes = s.as_bytes();
    let mut idx = 0usize;
    while idx < bytes.len() {
        let ch = s[idx..].chars().next().unwrap();
        let clen = ch.len_utf8();
        let next = idx + clen;
        if ch.is_whitespace() {
            if next > start {
                out.push(&s[start..next]);
                start = next;
                cjk_run = 0;
            }
        } else if !ch.is_ascii() {
            cjk_run += 1;
            let is_punct = matches!(
                ch,
                '，' | '。' | '、' | '；' | '：' | '！' | '？' | '）' | '】' | '》' | '」'
            );
            if is_punct || cjk_run >= 4 {
                out.push(&s[start..next]);
                start = next;
                cjk_run = 0;
            }
        } else if cjk_run > 0 {
            out.push(&s[start..idx]);
            start = idx;
            cjk_run = 0;
        }
        idx = next;
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// Render an unfocused paragraph containing inline `$...$` math spans as a
/// live-rendered prose + 2D math flow. Clicking focuses the paragraph for editing.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_inline_math_paragraph(
    writer: &Writer,
    text: &str,
    runs_spec: &[StyledSpan],
    node_pos: usize,
    font_size: Pixels,
    line_height: Pixels,
    base_weight: FontWeight,
    text_color: Hsla,
    in_table: bool,
    p: Palette,
    cx: &mut Context<Writer>,
) -> AnyElement {
    let prose_font = crate::desktop::theme::resolve_prose_font(
        writer.prose_font,
        &writer.prose_font_family,
        &writer.code_font_family,
        cx,
    );
    let mono_font = cx.theme().mono_font_family.clone();
    let fs_f32 = f32::from(font_size);

    let selected = writer.prose.is_block_selected(node_pos);
    let mut lines: Vec<Vec<AnyElement>> = vec![Vec::new()];
    let mut off = 0usize;
    let mut i = 0usize;
    while i < runs_spec.len() {
        let sp = &runs_spec[i];
        if sp.math {
            let math_start = off;
            while i < runs_spec.len() && runs_spec[i].math {
                off = (off + runs_spec[i].len).min(text.len());
                i += 1;
            }
            let raw_math = &text[math_start..off];
            let ink = sp
                .color_override
                .map(|c| rgb(c).into())
                .unwrap_or(text_color);
            if let Some(cur) = lines.last_mut() {
                let scroll_id = node_pos.wrapping_mul(10007).wrapping_add(math_start);
                let math_el = crate::desktop::math_preview::render_inline_math(
                    scroll_id, raw_math, fs_f32, ink, cx,
                );
                cur.push(if selected {
                    div()
                        .flex_shrink_0()
                        .rounded(px(3.))
                        .bg(p.selection_bg())
                        .child(math_el)
                        .into_any_element()
                } else {
                    math_el
                });
            }
            continue;
        }

        let end = (off + sp.len).min(text.len());
        let slice = &text[off..end];
        off = end;
        i += 1;

        for (li, part) in slice.split('\n').enumerate() {
            if li > 0 {
                lines.push(Vec::new());
            }
            if part.is_empty() {
                continue;
            }
            let fg: Hsla = if let Some(c) = sp.color_override {
                rgb(c).into()
            } else if sp.link {
                rgb(p.accent).into()
            } else {
                text_color
            };
            for tok in split_wrappable_prose(part) {
                let mut el = div()
                    .flex_shrink_0()
                    .font_family(if sp.code {
                        mono_font.clone()
                    } else {
                        prose_font.clone()
                    })
                    .text_size(if sp.code {
                        px(fs_f32 * 0.88)
                    } else {
                        font_size
                    })
                    .line_height(line_height)
                    .font_weight(if sp.bold {
                        FontWeight::BOLD
                    } else {
                        base_weight
                    })
                    .text_color(fg)
                    .when(sp.italic, |d| d.italic())
                    .when(sp.underline || sp.link, |d| d.underline())
                    .when(sp.strike, |d| d.line_through());
                if selected {
                    el = el.bg(p.selection_bg());
                } else if sp.code {
                    el = el.px(px(4.)).rounded(px(4.)).bg(Hsla {
                        a: if p.dark { 0.65 } else { 0.80 },
                        ..rgb(p.rail).into()
                    });
                } else if sp.highlight {
                    el = el.px(px(2.)).rounded(px(3.)).bg(p.highlight_bg(false));
                } else if let Some(bg) = sp.bg_override {
                    el = el.px(px(2.)).rounded(px(3.)).bg(Hsla {
                        a: if p.dark { 0.42 } else { 0.72 },
                        ..rgb(bg).into()
                    });
                }
                if let Some(cur) = lines.last_mut() {
                    cur.push(el.child(tok.to_owned()).into_any_element());
                }
            }
        }
    }

    let mut box_el = div()
        .id(("inline-math-para", node_pos))
        .w_full()
        .py(px(if in_table { 0. } else { 1. }))
        .flex()
        .flex_col()
        .gap(px(2.))
        .when(!writer.read_only, |d| {
            d.cursor_text()
                .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                .on_click(cx.listener(move |s, _, w, c| {
                    if !s.read_only && s.prose.focus_block(node_pos) {
                        s.caret_placed = true;
                        s.changed(w, c);
                        s.focus(w, c);
                    }
                }))
        });

    for line_items in lines {
        let mut row = div().w_full().flex().flex_row().flex_wrap().items_center();
        for item in line_items {
            row = row.child(item);
        }
        box_el = box_el.child(row);
    }
    box_el.into_any_element()
}

/// Unified LaTeX editor card used for both `$$ ... $$` math blocks and
/// standalone `$ ... $` math paragraphs while actively focused, with syntax
/// highlighting on top and a live 2D rendered preview underneath.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_math_editor_card(
    writer: &Writer,
    block_id: usize,
    node_pos: usize,
    content_start: usize,
    content_end: usize,
    text: String,
    dimmed: bool,
    p: Palette,
    cx: &mut Context<Writer>,
) -> AnyElement {
    let runs_spec = collect_code_spans(writer, block_id, "latex", &text);
    let font_size = px(writer.code_size.clamp(12., 18.));
    let line_height = font_size * 1.62;
    let copied = writer
        .copied_code
        .is_some_and(|(i, t)| i == node_pos && t.elapsed() < std::time::Duration::from_secs(2));
    let inner_trimmed = crate::desktop::math_preview::strip_math_fences(&text);
    let copy_text = if inner_trimmed.is_empty() {
        text.clone()
    } else {
        format!("$$\n{inner_trimmed}\n$$")
    };
    let live_preview =
        crate::desktop::math_preview::render_math_live_preview(writer, &text, node_pos, p, cx);

    div()
        .w_full()
        .my(px(10.))
        .bg(rgb(p.rail))
        .border_1()
        .border_color(Hsla {
            a: 0.72,
            ..rgb(p.accent).into()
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
                .child(
                    div()
                        .px(px(6.))
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.muted))
                        .font_family(cx.theme().mono_font_family.clone())
                        .child("LaTeX"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .child(
                            Button::new(("copy-math", node_pos))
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
                                    s.copied_code = Some((node_pos, std::time::Instant::now()));
                                    c.notify();
                                    s.focus(w, c);
                                })),
                        )
                        .when(!writer.read_only, |d| {
                            d.child(
                                Button::new(("continue-math", node_pos))
                                    .ghost()
                                    .h(px(24.))
                                    .px(px(7.))
                                    .rounded(px(5.))
                                    .text_size(px(11.5))
                                    .text_color(rgb(p.muted))
                                    .label(crate::i18n::current().code_continue_writing)
                                    .on_click(cx.listener(move |s, _, w, c| {
                                        if !s.read_only && s.prose.continue_after_block(node_pos) {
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
                .py(px(10.))
                .child(TextBlockElement {
                    writer: cx.entity(),
                    layout: writer.prose_layout.clone(),
                    content_start,
                    content_end,
                    text,
                    runs_spec,
                    placeholder: None,
                    font_size,
                    line_height,
                    base_weight: FontWeight::NORMAL,
                    is_code: true,
                    soft_wrap: true,
                    gutter_width: px(0.),
                    dimmed,
                    align: TextAlign::Left,
                    text_color: rgb(p.ink).into(),
                }),
        )
        .child(live_preview)
        .into_any_element()
}

/// Build `StyledSpan`s from `syntect` syntax highlighting for a code block.
pub(super) fn collect_code_spans(
    writer: &Writer,
    block_id: usize,
    lang: &str,
    text: &str,
) -> Vec<StyledSpan> {
    if text.is_empty() {
        return Vec::new();
    }
    let Some(tokens) = writer
        .highlights
        .tokens(block_id, lang, text, writer.palette.dark)
    else {
        return vec![StyledSpan {
            len: text.len(),
            bold: false,
            italic: false,
            strike: false,
            underline: false,
            code: false,
            math: false,
            math_delim: false,
            highlight: false,
            link: false,
            color_override: None,
            bg_override: None,
        }];
    };
    let mut out = Vec::new();
    let mut cursor = 0usize;
    for tok in tokens.iter() {
        if tok.range.start > cursor {
            out.push(StyledSpan {
                len: tok.range.start - cursor,
                bold: false,
                italic: false,
                strike: false,
                underline: false,
                code: false,
                math: false,
                math_delim: false,
                highlight: false,
                link: false,
                color_override: None,
                bg_override: None,
            });
        }
        if tok.range.end > tok.range.start {
            out.push(StyledSpan {
                len: tok.range.end - tok.range.start,
                bold: tok.bold,
                italic: tok.italic,
                strike: false,
                underline: false,
                code: false,
                math: false,
                math_delim: false,
                highlight: false,
                link: false,
                color_override: Some(tok.rgb),
                bg_override: None,
            });
        }
        cursor = tok.range.end;
    }
    if cursor < text.len() {
        out.push(StyledSpan {
            len: text.len() - cursor,
            bold: false,
            italic: false,
            strike: false,
            underline: false,
            code: false,
            math: false,
            math_delim: false,
            highlight: false,
            link: false,
            color_override: None,
            bg_override: None,
        });
    }
    out
}

/// Detect GitHub-style Callout prefix inside a blockquote (`[!NOTE]`, `[!TIP]`, `[!WARNING]`, `[!CAUTION]`, `[!IMPORTANT]`).
pub(super) fn detect_callout(node: &Node, p: Palette) -> Option<(&'static str, u32, usize)> {
    let first = node.child_count().gt(&0).then(|| node.child(0))?;
    if first.ty().name() != "paragraph" {
        return None;
    }
    let txt = first.text_content();
    let leading_ws = txt.len() - txt.trim_start().len();
    let trimmed = &txt[leading_ws..];
    let t = crate::i18n::current();
    let (marker, label, color) = if trimmed.starts_with("[!NOTE]") {
        ("[!NOTE]", t.callout_note, p.info())
    } else if trimmed.starts_with("[!TIP]") {
        ("[!TIP]", t.callout_tip, p.success())
    } else if trimmed.starts_with("[!IMPORTANT]") {
        ("[!IMPORTANT]", t.callout_important, p.important())
    } else if trimmed.starts_with("[!WARNING]") {
        ("[!WARNING]", t.callout_warning, p.warning())
    } else if trimmed.starts_with("[!CAUTION]") {
        ("[!CAUTION]", t.callout_caution, p.danger())
    } else {
        return None;
    };
    let mut skip = leading_ws + marker.len();
    let rest = &txt[skip..];
    if rest.starts_with(['\n', ' ']) {
        skip += 1;
    }
    if txt[..skip].is_ascii() {
        Some((label, color, skip))
    } else {
        None
    }
}

pub(super) fn trim_leading_spans(text: &mut String, spans: &mut Vec<StyledSpan>, skip: usize) {
    if skip == 0 || skip > text.len() || !text.is_char_boundary(skip) {
        return;
    }
    text.drain(..skip);
    let mut rem = skip;
    let mut out = Vec::with_capacity(spans.len());
    for mut sp in spans.drain(..) {
        if rem == 0 {
            out.push(sp);
        } else if sp.len <= rem {
            rem -= sp.len;
        } else {
            sp.len -= rem;
            rem = 0;
            out.push(sp);
        }
    }
    *spans = out;
}
