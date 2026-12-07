//! Native GPUI HTML5 block preview renderer for raw HTML blocks in Markdown.
//!
//! Uses the real `html5ever` HTML5 parser (zero WebView, `#![forbid(unsafe_code)]`)
//! to render GitHub-style README HTML, `<details>`/`<summary>`, `<figure>`,
//! theme-aware `<picture>`, multi-column `<table>`, nested lists, `<dl>`,
//! `<kbd>`, `<mark>`, `<sub>`/`<sup>`, `<u>`/`<del>`, `<br>`, alignment,
//! safe colors, checkboxes, and `<video>`/`<audio>`/`<iframe>` placeholders
//! natively in GPUI while keeping the original HTML bytes untouched in the
//! ProseMirror tree.

use super::{
    assets::icon,
    prose_view::{render_image_card, render_inline_badge_image},
    theme::Palette,
    writer::Writer,
};
use crate::rich_editor::model::{Attrs, Fragment};
use gpui_kit::{
    component::{ActiveTheme, Sizable},
    prelude::*,
    *,
};
use html5ever::{ParseOpts, parse_document, tendril::TendrilSink};
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use serde_json::Value;

const MAX_DOM_DEPTH: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum HtmlNode {
    Text(String),
    Element(HtmlEl),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct HtmlEl {
    pub tag: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<HtmlNode>,
}

impl HtmlEl {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HtmlAlign {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Default)]
struct InlineStyle {
    bold: bool,
    italic: bool,
    code: bool,
    kbd: bool,
    mark: bool,
    strike: bool,
    underline: bool,
    link: bool,
    sub_or_sup: bool,
    color: Option<u32>,
}

#[derive(Debug, Clone)]
struct InlineSpan {
    len: usize,
    style: InlineStyle,
}

#[derive(Debug, Clone)]
struct ExtractedImage {
    src: String,
    alt: String,
    width: Option<u64>,
    align: Option<HtmlAlign>,
}

/// Parse an HTML snippet into a clean, depth-bounded DOM tree (stripping
/// `<script>`, `<style>`, `<noscript>`, `<template>` and comments).
pub(super) fn parse_html_fragment(html: &str) -> Vec<HtmlNode> {
    let dom = parse_document(RcDom::default(), ParseOpts::default()).one(html);
    let root = dom.document.clone();
    let body = find_child_tag(&root, "html")
        .and_then(|h| find_child_tag(&h, "body"))
        .unwrap_or(root);
    convert_children(&body, 0)
}

fn find_child_tag(handle: &Handle, tag: &str) -> Option<Handle> {
    for child in handle.children.borrow().iter() {
        if let NodeData::Element { name, .. } = &child.data
            && name.local.as_ref().eq_ignore_ascii_case(tag)
        {
            return Some(child.clone());
        }
    }
    None
}

fn convert_children(handle: &Handle, depth: usize) -> Vec<HtmlNode> {
    if depth >= MAX_DOM_DEPTH {
        return Vec::new();
    }
    let mut out = Vec::new();
    for child in handle.children.borrow().iter() {
        match &child.data {
            NodeData::Text { contents } => {
                let s = contents.borrow().to_string();
                if !s.is_empty() {
                    out.push(HtmlNode::Text(s));
                }
            }
            NodeData::Element { name, attrs, .. } => {
                let tag = name.local.as_ref().to_ascii_lowercase();
                if matches!(
                    tag.as_str(),
                    "script" | "style" | "noscript" | "template" | "head" | "meta" | "link"
                ) {
                    continue;
                }
                let attr_list = attrs
                    .borrow()
                    .iter()
                    .map(|a| {
                        (
                            a.name.local.as_ref().to_ascii_lowercase(),
                            a.value.to_string(),
                        )
                    })
                    .collect();
                let children = convert_children(child, depth + 1);
                out.push(HtmlNode::Element(HtmlEl {
                    tag,
                    attrs: attr_list,
                    children,
                }));
            }
            _ => {}
        }
    }
    out
}

/// Returns `true` if the HTML snippet produces any visible content (text,
/// image, picture, table, hr, checkbox, media, details, etc.). Pure wrapper
/// tags like `<div align="center">` or `</div>` return `false`.
pub(super) fn html_has_visible_content(html: &str) -> bool {
    let nodes = parse_html_fragment(html);
    nodes.iter().any(node_is_visible)
}

fn node_is_visible(node: &HtmlNode) -> bool {
    match node {
        HtmlNode::Text(s) => !s.trim().is_empty(),
        HtmlNode::Element(el) => {
            if matches!(
                el.tag.as_str(),
                "img" | "picture" | "hr" | "table" | "video" | "audio" | "iframe" | "input"
            ) {
                return true;
            }
            el.children.iter().any(node_is_visible)
        }
    }
}

/// Resolve a `<picture>` element into its theme-appropriate `(src, alt, width)`.
fn resolve_picture(el: &HtmlEl, dark: bool) -> Option<ExtractedImage> {
    if el.tag != "picture" {
        return None;
    }
    let want_scheme = if dark { "dark" } else { "light" };
    let mut chosen_src: Option<String> = None;
    let mut fallback_img: Option<&HtmlEl> = None;
    for child in &el.children {
        if let HtmlNode::Element(c) = child {
            if c.tag == "source"
                && chosen_src.is_none()
                && let Some(media) = c.attr("media")
                && media.to_ascii_lowercase().contains(want_scheme)
                && let Some(srcset) = c.attr("srcset")
            {
                let first = srcset.split_whitespace().next().unwrap_or("").trim();
                if !first.is_empty() {
                    chosen_src = Some(first.to_owned());
                }
            } else if c.tag == "img" && fallback_img.is_none() {
                fallback_img = Some(c);
            }
        }
    }
    let img = fallback_img?;
    let src = chosen_src.or_else(|| img.attr("src").map(str::to_owned))?;
    if src.trim().is_empty() {
        return None;
    }
    Some(ExtractedImage {
        src,
        alt: img.attr("alt").unwrap_or("").to_owned(),
        width: parse_width_px(img),
        align: parse_align(img).or_else(|| parse_align(el)),
    })
}

fn parse_align(el: &HtmlEl) -> Option<HtmlAlign> {
    if el.tag == "center" {
        return Some(HtmlAlign::Center);
    }
    if let Some(a) = el.attr("align") {
        match a.trim().to_ascii_lowercase().as_str() {
            "center" => return Some(HtmlAlign::Center),
            "right" => return Some(HtmlAlign::Right),
            "left" => return Some(HtmlAlign::Left),
            _ => {}
        }
    }
    if let Some(style) = el.attr("style") {
        for decl in style.split(';') {
            let mut parts = decl.splitn(2, ':');
            let prop = parts.next().unwrap_or("").trim().to_ascii_lowercase();
            let val = parts.next().unwrap_or("").trim().to_ascii_lowercase();
            if prop == "text-align" {
                match val.as_str() {
                    "center" => return Some(HtmlAlign::Center),
                    "right" | "end" => return Some(HtmlAlign::Right),
                    "left" | "start" => return Some(HtmlAlign::Left),
                    _ => {}
                }
            }
        }
    }
    None
}

fn parse_width_px(el: &HtmlEl) -> Option<u64> {
    if let Some(w) = el.attr("width") {
        let cleaned = w.trim().trim_end_matches("px").trim();
        if let Ok(n) = cleaned.parse::<u64>()
            && (16..=4096).contains(&n)
        {
            return Some(n);
        }
    }
    if let Some(style) = el.attr("style") {
        for decl in style.split(';') {
            let mut parts = decl.splitn(2, ':');
            let prop = parts.next().unwrap_or("").trim().to_ascii_lowercase();
            let val = parts.next().unwrap_or("").trim().to_ascii_lowercase();
            if (prop == "width" || prop == "max-width")
                && let Some(px_str) = val.strip_suffix("px")
                && let Ok(n) = px_str.trim().parse::<u64>()
                && (16..=4096).contains(&n)
            {
                return Some(n);
            }
        }
    }
    None
}

fn parse_css_color(raw: &str) -> Option<u32> {
    let s = raw.trim().to_ascii_lowercase();
    if let Some(hex) = s.strip_prefix('#') {
        if hex.len() == 6 {
            return u32::from_str_radix(hex, 16).ok();
        }
        if hex.len() == 3 {
            let bytes = hex.as_bytes();
            let expanded = format!(
                "{0}{0}{1}{1}{2}{2}",
                bytes[0] as char, bytes[1] as char, bytes[2] as char
            );
            return u32::from_str_radix(&expanded, 16).ok();
        }
    }
    match s.as_str() {
        "red" | "crimson" => Some(0xdc2626),
        "orange" | "darkorange" => Some(0xd97706),
        "gold" | "yellow" => Some(0xca8a04),
        "green" | "forestgreen" | "seagreen" => Some(0x16a34a),
        "teal" | "cyan" => Some(0x0d9488),
        "blue" | "royalblue" | "dodgerblue" => Some(0x2563eb),
        "indigo" => Some(0x4f46e5),
        "purple" | "violet" | "magenta" => Some(0x9333ea),
        "pink" | "hotpink" => Some(0xdb2777),
        "gray" | "grey" | "dimgray" => Some(0x6b7280),
        "brown" | "saddlebrown" => Some(0x92400e),
        _ => None,
    }
}

fn parse_element_color(el: &HtmlEl) -> Option<u32> {
    if let Some(c) = el.attr("color")
        && let Some(rgb) = parse_css_color(c)
    {
        return Some(rgb);
    }
    if let Some(style) = el.attr("style") {
        for decl in style.split(';') {
            let mut parts = decl.splitn(2, ':');
            let prop = parts.next().unwrap_or("").trim().to_ascii_lowercase();
            let val = parts.next().unwrap_or("").trim();
            if prop == "color"
                && let Some(rgb) = parse_css_color(val)
            {
                return Some(rgb);
            }
        }
    }
    None
}

fn is_block_tag(tag: &str) -> bool {
    matches!(
        tag,
        "div"
            | "p"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "table"
            | "ul"
            | "ol"
            | "dl"
            | "blockquote"
            | "pre"
            | "hr"
            | "details"
            | "figure"
            | "section"
            | "article"
            | "main"
            | "header"
            | "footer"
            | "nav"
            | "aside"
            | "center"
            | "picture"
            | "video"
            | "audio"
            | "iframe"
    )
}

fn plain_text_of(nodes: &[HtmlNode]) -> String {
    let mut out = String::new();
    for n in nodes {
        match n {
            HtmlNode::Text(s) => out.push_str(s),
            HtmlNode::Element(el) => {
                if el.tag == "br" {
                    out.push('\n');
                } else {
                    out.push_str(&plain_text_of(&el.children));
                }
            }
        }
    }
    out
}

/// Normalize whitespace in inline HTML text (collapsing runs of ASCII
/// whitespace/newlines into a single space, while preserving explicit `<br>`).
fn push_collapsed_text(
    buf: &mut String,
    spans: &mut Vec<InlineSpan>,
    raw: &str,
    style: &InlineStyle,
) {
    let mut piece = String::with_capacity(raw.len());
    let mut prev_space = buf.is_empty() || buf.ends_with([' ', '\n']);
    for ch in raw.chars() {
        if ch == ' ' || ch == '\t' || ch == '\n' || ch == '\r' {
            if !prev_space {
                piece.push(' ');
                prev_space = true;
            }
        } else {
            piece.push(ch);
            prev_space = false;
        }
    }
    if !piece.is_empty() {
        let len = piece.len();
        buf.push_str(&piece);
        spans.push(InlineSpan {
            len,
            style: style.clone(),
        });
    }
}

fn collect_inline(
    nodes: &[HtmlNode],
    dark: bool,
    style: &InlineStyle,
    buf: &mut String,
    spans: &mut Vec<InlineSpan>,
    images: &mut Vec<ExtractedImage>,
) {
    for node in nodes {
        match node {
            HtmlNode::Text(s) => push_collapsed_text(buf, spans, s, style),
            HtmlNode::Element(el) => match el.tag.as_str() {
                "br" => {
                    while buf.ends_with(' ') {
                        buf.pop();
                        if let Some(last) = spans.last_mut() {
                            last.len = last.len.saturating_sub(1);
                            if last.len == 0 {
                                spans.pop();
                            }
                        }
                    }
                    buf.push('\n');
                    spans.push(InlineSpan {
                        len: 1,
                        style: style.clone(),
                    });
                }
                "picture" => {
                    if let Some(img) = resolve_picture(el, dark) {
                        images.push(img);
                    }
                }
                "img" => {
                    if let Some(src) = el.attr("src").filter(|s| !s.trim().is_empty()) {
                        images.push(ExtractedImage {
                            src: src.to_owned(),
                            alt: el.attr("alt").unwrap_or("").to_owned(),
                            width: parse_width_px(el),
                            align: parse_align(el),
                        });
                    }
                }
                "input" => {
                    if el
                        .attr("type")
                        .is_some_and(|t| t.eq_ignore_ascii_case("checkbox"))
                    {
                        let mark = if el.attr("checked").is_some() {
                            "☑ "
                        } else {
                            "☐ "
                        };
                        buf.push_str(mark);
                        spans.push(InlineSpan {
                            len: mark.len(),
                            style: style.clone(),
                        });
                    }
                }
                _ => {
                    let mut next = style.clone();
                    match el.tag.as_str() {
                        "strong" | "b" => next.bold = true,
                        "em" | "i" | "cite" | "var" | "dfn" => next.italic = true,
                        "code" | "samp" | "tt" => next.code = true,
                        "kbd" => {
                            next.kbd = true;
                            next.code = true;
                        }
                        "mark" => next.mark = true,
                        "s" | "del" | "strike" => next.strike = true,
                        "u" | "ins" | "abbr" => next.underline = true,
                        "a" => {
                            next.link = true;
                            next.underline = true;
                        }
                        "sub" | "sup" | "small" => next.sub_or_sup = true,
                        _ => {}
                    }
                    if let Some(c) = parse_element_color(el) {
                        next.color = Some(c);
                    }
                    collect_inline(&el.children, dark, &next, buf, spans, images);
                }
            },
        }
    }
}

/// Custom GPUI text element for selected HTML text blocks that paints exact
/// per-wrapped-line selection highlights (properly centered/right-aligned per
/// line, avoiding GPUI's `StyledText` centered-wrap `background_color` bug and
/// rectangular block backgrounds).
struct HtmlSelectedTextElement {
    text: SharedString,
    runs: Vec<TextRun>,
    font_size: Pixels,
    line_height: Pixels,
    align: TextAlign,
    selection_bg: Hsla,
}

impl Element for HtmlSelectedTextElement {
    type RequestLayoutState = std::rc::Rc<std::cell::RefCell<Vec<WrappedLine>>>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let text = self.text.clone();
        let runs = self.runs.clone();
        let font_size = self.font_size;
        let line_height = self.line_height;
        let shaped_out = std::rc::Rc::new(std::cell::RefCell::new(Vec::<WrappedLine>::new()));
        let shaped_writer = shaped_out.clone();
        let style = Style {
            size: size(relative(1.).into(), auto()),
            ..Default::default()
        };
        let layout_id =
            window.request_measured_layout(style, move |known, available, window, _| {
                let wrap_width = known.width.or(match available.width {
                    AvailableSpace::Definite(w) => Some(w),
                    _ => None,
                });
                let lines = window
                    .text_system()
                    .shape_text(text.clone(), font_size, &runs, wrap_width, None)
                    .unwrap_or_default();
                let mut total_h = px(0.);
                let mut max_w = px(0.);
                for line in &lines {
                    let sz = line.size(line_height);
                    total_h += sz.height.max(line_height);
                    max_w = max_w.max(sz.width);
                }
                *shaped_writer.borrow_mut() = lines.into_iter().collect();
                size(wrap_width.unwrap_or(max_w), total_h.max(line_height))
            });
        (layout_id, shaped_out)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        lines: &mut Self::RequestLayoutState,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let sel_h = (self.font_size * 1.34).min(self.line_height);
        let sel_vpad = (self.line_height - sel_h) / 2.;
        let mut y = bounds.origin.y;
        let box_w = bounds.size.width;
        let lines_ref = lines.borrow();

        for shape in lines_ref.iter() {
            let ul = &shape.unwrapped_layout;
            let total_w = ul.width;
            let mut row_xs: Vec<Pixels> = Vec::with_capacity(shape.wrap_boundaries.len() + 2);
            row_xs.push(px(0.));
            for b in &shape.wrap_boundaries {
                let x = ul
                    .runs
                    .get(b.run_ix)
                    .and_then(|r| r.glyphs.get(b.glyph_ix))
                    .map(|g| g.position.x)
                    .unwrap_or(px(0.));
                row_xs.push(x);
            }
            row_xs.push(total_w);

            for (row_ix, pair) in row_xs.windows(2).enumerate() {
                let row_w = (pair[1] - pair[0]).max(px(0.)).min(box_w);
                if row_w > px(0.) {
                    let x_off = match self.align {
                        TextAlign::Center => ((box_w - row_w) / 2.).max(px(0.)),
                        TextAlign::Right => (box_w - row_w).max(px(0.)),
                        TextAlign::Left => px(0.),
                    };
                    let row_y = y + self.line_height * (row_ix as f32) + sel_vpad;
                    window.paint_quad(fill(
                        Bounds::new(point(bounds.origin.x + x_off, row_y), size(row_w, sel_h)),
                        self.selection_bg,
                    ));
                }
            }

            let _ = shape.paint(
                point(bounds.origin.x, y),
                self.line_height,
                self.align,
                None,
                window,
                cx,
            );
            y += shape.size(self.line_height).height.max(self.line_height);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_styled_runs(
    text: String,
    spans: Vec<InlineSpan>,
    font_size: Pixels,
    base_weight: FontWeight,
    align: HtmlAlign,
    dimmed: bool,
    selected: bool,
    p: Palette,
    cx: &App,
) -> AnyElement {
    let trimmed_end = text.trim_end_matches(' ');
    let trimmed_len = trimmed_end.len();
    let final_text = trimmed_end.to_owned();

    let base_family = cx.theme().font_family.clone();
    let mono_family = cx.theme().mono_font_family.clone();
    let mut base_ink: Hsla = rgb(p.prose_ink()).into();
    if dimmed {
        base_ink.a = 0.26;
    }

    let mut runs = Vec::with_capacity(spans.len());
    let mut consumed = 0usize;
    for sp in spans {
        if consumed >= trimmed_len {
            break;
        }
        let len = sp.len.min(trimmed_len - consumed);
        if len == 0 {
            continue;
        }
        consumed += len;
        let st = &sp.style;
        let font = Font {
            family: if st.code {
                mono_family.clone()
            } else {
                base_family.clone()
            },
            weight: if st.bold {
                FontWeight::BOLD
            } else {
                base_weight
            },
            style: if st.italic {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            },
            ..Default::default()
        };
        let mut color: Hsla = if let Some(custom_rgb) = st.color {
            rgb(custom_rgb).into()
        } else if st.link {
            rgb(p.accent).into()
        } else if st.sub_or_sup {
            rgb(p.muted).into()
        } else {
            base_ink
        };
        if dimmed {
            color.a = 0.26;
        }
        let background_color = if st.mark {
            Some(Hsla {
                a: if p.dark { 0.34 } else { 0.26 },
                ..rgb(0xeab308).into()
            })
        } else if st.kbd || st.code {
            Some(Hsla {
                a: if p.dark { 0.72 } else { 0.85 },
                ..rgb(p.rail).into()
            })
        } else {
            None
        };
        let underline = st.underline.then(|| UnderlineStyle {
            thickness: px(1.),
            color: Some(if st.link {
                Hsla { a: 0.65, ..color }
            } else {
                color
            }),
            wavy: false,
        });
        let strikethrough = st.strike.then(|| StrikethroughStyle {
            thickness: px(1.),
            color: Some(color),
        });
        runs.push(TextRun {
            len,
            font,
            color,
            background_color,
            underline,
            strikethrough,
        });
    }

    if selected {
        let gpui_align = match align {
            HtmlAlign::Left => TextAlign::Left,
            HtmlAlign::Center => TextAlign::Center,
            HtmlAlign::Right => TextAlign::Right,
        };
        return HtmlSelectedTextElement {
            text: SharedString::from(final_text),
            runs,
            font_size,
            line_height: font_size * 1.62,
            align: gpui_align,
            selection_bg: p.selection_bg(),
        }
        .into_any_element();
    }

    if align == HtmlAlign::Left {
        return div()
            .w_full()
            .text_size(font_size)
            .line_height(font_size * 1.62)
            .child(StyledText::new(final_text).with_runs(runs))
            .into_any_element();
    }

    // In GPUI, a full-width `StyledText` does not center-align individual lines
    // unless each `<br>`-separated line is placed inside a flex-aligned row.
    let mut line_els: Vec<AnyElement> = Vec::new();
    let mut cursor = 0usize;
    let mut run_idx = 0usize;
    let mut run_offset = 0usize;
    for raw_line in final_text.split('\n') {
        let line_len = raw_line.len();
        let mut line_runs = Vec::new();
        let mut rem = line_len;
        while rem > 0 && run_idx < runs.len() {
            let avail = runs[run_idx].len.saturating_sub(run_offset);
            let take = rem.min(avail);
            if take > 0 {
                let mut r = runs[run_idx].clone();
                r.len = take;
                line_runs.push(r);
                rem -= take;
                run_offset += take;
            }
            if run_offset >= runs[run_idx].len {
                run_idx += 1;
                run_offset = 0;
            }
        }
        // Advance past the `\n` separator (1 byte) if not at the end.
        cursor += line_len;
        if cursor < final_text.len() {
            cursor += 1;
            let mut nl_rem = 1usize;
            while nl_rem > 0 && run_idx < runs.len() {
                let avail = runs[run_idx].len.saturating_sub(run_offset);
                let take = nl_rem.min(avail);
                nl_rem -= take;
                run_offset += take;
                if run_offset >= runs[run_idx].len {
                    run_idx += 1;
                    run_offset = 0;
                }
            }
        }
        let line_text = raw_line.to_owned();
        line_els.push(
            div()
                .max_w_full()
                .text_size(font_size)
                .line_height(font_size * 1.62)
                .when(align == HtmlAlign::Center, |d| d.text_center())
                .when(align == HtmlAlign::Right, |d| d.text_right())
                .child(StyledText::new(line_text).with_runs(line_runs))
                .into_any_element(),
        );
    }

    div()
        .w_full()
        .flex()
        .flex_col()
        .when(align == HtmlAlign::Center, |d| d.items_center())
        .when(align == HtmlAlign::Right, |d| d.items_end())
        .children(line_els)
        .into_any_element()
}

fn make_image_node(
    writer: &Writer,
    img: &ExtractedImage,
    fallback_align: HtmlAlign,
) -> Option<crate::rich_editor::model::Node> {
    let mut attrs = Attrs::new();
    attrs.insert("src".into(), Value::String(img.src.clone()));
    attrs.insert("alt".into(), Value::String(img.alt.clone()));
    let align_str = match img.align.unwrap_or(fallback_align) {
        HtmlAlign::Center => "center",
        HtmlAlign::Right => "right",
        HtmlAlign::Left => "left",
    };
    attrs.insert("align".into(), Value::String(align_str.into()));
    if let Some(w) = img.width {
        attrs.insert("width".into(), Value::from(w));
    }
    writer
        .prose
        .schema()
        .node("image", Some(attrs), Fragment::empty(), Vec::new())
        .ok()
}

/// Render an entire raw HTML block natively in GPUI using the `html5ever` DOM.
pub(super) fn render_html_block_preview(
    writer: &Writer,
    html: &str,
    node_pos: usize,
    dimmed: bool,
    p: Palette,
    cx: &mut Context<Writer>,
) -> AnyElement {
    let nodes = parse_html_fragment(html);
    if !nodes.iter().any(node_is_visible) {
        return div().into_any_element();
    }

    let prose_size = writer.prose_size.clamp(14., 24.);
    let mut id_counter = node_pos.saturating_mul(64) + 1;
    let body = render_block_list(
        writer,
        &nodes,
        prose_size,
        HtmlAlign::Left,
        dimmed,
        node_pos,
        nodes.len() == 1,
        &mut id_counter,
        p,
        cx,
    );

    if writer.read_only {
        return body;
    }

    let group_id = SharedString::from(format!("raw-html-{node_pos}"));
    div()
        .id(("html-preview", node_pos))
        .group(group_id.clone())
        .relative()
        .mx(px(-10.))
        .px(px(10.))
        .py(px(6.))
        .rounded(px(9.))
        .border_1()
        .border_color(gpui::transparent_black())
        .hover(move |s| {
            s.border_color(Hsla {
                a: 0.42,
                ..rgb(p.edge).into()
            })
            .bg(Hsla {
                a: 0.14,
                ..rgb(p.rail).into()
            })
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
        .child(body)
        .child(
            div()
                .absolute()
                .top(px(-10.))
                .right(px(10.))
                .px(px(7.))
                .py(px(1.5))
                .rounded(px(5.))
                .bg(rgb(p.paper))
                .border_1()
                .border_color(Hsla {
                    a: 0.72,
                    ..rgb(p.edge).into()
                })
                .shadow_xs()
                .text_size(px(10.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(p.muted))
                .opacity(0.)
                .group_hover(group_id, |s| s.opacity(1.))
                .child("</> HTML"),
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_block_list(
    writer: &Writer,
    nodes: &[HtmlNode],
    prose_size: f32,
    align: HtmlAlign,
    dimmed: bool,
    root_pos: usize,
    allow_single_image_delete: bool,
    id_counter: &mut usize,
    p: Palette,
    cx: &mut Context<Writer>,
) -> AnyElement {
    let mut children: Vec<AnyElement> = Vec::new();
    let mut inline_batch: Vec<HtmlNode> = Vec::new();
    let flush_inline = |batch: &mut Vec<HtmlNode>,
                        children: &mut Vec<AnyElement>,
                        id_counter: &mut usize,
                        cx: &mut Context<Writer>| {
        if batch.is_empty() {
            return;
        }
        let taken = std::mem::take(batch);
        if let Some(el) = render_inline_group(
            writer,
            &taken,
            px(prose_size),
            FontWeight::NORMAL,
            align,
            dimmed,
            root_pos,
            allow_single_image_delete && nodes.len() == 1,
            id_counter,
            p,
            cx,
        ) {
            children.push(el);
        }
    };

    for node in nodes {
        match node {
            HtmlNode::Element(el) if is_block_tag(&el.tag) => {
                flush_inline(&mut inline_batch, &mut children, id_counter, cx);
                if let Some(rendered) = render_block_element(
                    writer,
                    el,
                    prose_size,
                    align,
                    dimmed,
                    root_pos,
                    allow_single_image_delete,
                    id_counter,
                    p,
                    cx,
                ) {
                    children.push(rendered);
                }
            }
            _ => inline_batch.push(node.clone()),
        }
    }
    flush_inline(&mut inline_batch, &mut children, id_counter, cx);

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.))
        .when(align == HtmlAlign::Center, |d| d.items_center())
        .when(align == HtmlAlign::Right, |d| d.items_end())
        .children(children)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_inline_group(
    writer: &Writer,
    nodes: &[HtmlNode],
    font_size: Pixels,
    base_weight: FontWeight,
    align: HtmlAlign,
    dimmed: bool,
    root_pos: usize,
    allow_delete: bool,
    id_counter: &mut usize,
    p: Palette,
    cx: &mut Context<Writer>,
) -> Option<AnyElement> {
    let mut text = String::new();
    let mut spans = Vec::new();
    let mut images = Vec::new();
    collect_inline(
        nodes,
        p.dark,
        &InlineStyle::default(),
        &mut text,
        &mut spans,
        &mut images,
    );
    let has_text = !text.trim().is_empty();
    if !has_text && images.is_empty() {
        return None;
    }

    let mut group = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(4.))
        .when(align == HtmlAlign::Center, |d| d.items_center())
        .when(align == HtmlAlign::Right, |d| d.items_end());

    if !images.is_empty() {
        if images.len() == 1 {
            if let Some(img_node) = make_image_node(writer, &images[0], align) {
                let seed = *id_counter;
                *id_counter += 1;
                let del = (allow_delete && !has_text).then_some(root_pos);
                group = group.child(render_image_card(writer, &img_node, seed, del, p, cx));
            }
        } else {
            let mut row = div()
                .w_full()
                .my(px(2.))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.))
                .when(align == HtmlAlign::Center, |d| d.justify_center())
                .when(align == HtmlAlign::Right, |d| d.justify_end());
            for img in &images {
                if let Some(img_node) = make_image_node(writer, img, align) {
                    let seed = *id_counter;
                    *id_counter += 1;
                    row = row.child(render_inline_badge_image(writer, &img_node, seed, p, cx));
                }
            }
            group = group.child(row);
        }
    }

    if has_text {
        let selected = writer.prose.is_block_selected(root_pos);
        group = group.child(render_styled_runs(
            text,
            spans,
            font_size,
            base_weight,
            align,
            dimmed,
            selected,
            p,
            cx,
        ));
    }

    Some(group.into_any_element())
}

#[allow(clippy::too_many_arguments)]
fn render_block_element(
    writer: &Writer,
    el: &HtmlEl,
    prose_size: f32,
    parent_align: HtmlAlign,
    dimmed: bool,
    root_pos: usize,
    allow_single_image_delete: bool,
    id_counter: &mut usize,
    p: Palette,
    cx: &mut Context<Writer>,
) -> Option<AnyElement> {
    let align = parse_align(el).unwrap_or(parent_align);
    match el.tag.as_str() {
        "div" | "section" | "article" | "main" | "header" | "footer" | "nav" | "aside"
        | "center" => {
            if !el.children.iter().any(node_is_visible) {
                return None;
            }
            Some(render_block_list(
                writer,
                &el.children,
                prose_size,
                align,
                dimmed,
                root_pos,
                allow_single_image_delete && el.children.len() == 1,
                id_counter,
                p,
                cx,
            ))
        }
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let scale = match el.tag.as_str() {
                "h1" => 1.72,
                "h2" => 1.38,
                "h3" => 1.16,
                "h4" => 1.05,
                _ => 0.96,
            };
            render_inline_group(
                writer,
                &el.children,
                px(prose_size * scale),
                FontWeight::SEMIBOLD,
                align,
                dimmed,
                root_pos,
                false,
                id_counter,
                p,
                cx,
            )
            .map(|inner| div().w_full().pt(px(4.)).child(inner).into_any_element())
        }
        "p" => {
            // If `<p>` contains nested block tags (malformed HTML), delegate to block list.
            if el
                .children
                .iter()
                .any(|c| matches!(c, HtmlNode::Element(sub) if is_block_tag(&sub.tag) && sub.tag != "picture"))
            {
                return Some(render_block_list(
                    writer,
                    &el.children,
                    prose_size,
                    align,
                    dimmed,
                    root_pos,
                    false,
                    id_counter,
                    p,
                    cx,
                ));
            }
            render_inline_group(
                writer,
                &el.children,
                px(prose_size),
                FontWeight::NORMAL,
                align,
                dimmed,
                root_pos,
                allow_single_image_delete,
                id_counter,
                p,
                cx,
            )
        }
        "picture" => {
            let img = resolve_picture(el, p.dark)?;
            let img_node = make_image_node(writer, &img, align)?;
            let seed = *id_counter;
            *id_counter += 1;
            let del = allow_single_image_delete.then_some(root_pos);
            Some(render_image_card(writer, &img_node, seed, del, p, cx))
        }
        "hr" => Some(
            div()
                .w_full()
                .h(px(1.))
                .my(px(8.))
                .bg(rgb(p.edge))
                .into_any_element(),
        ),
        "figure" => {
            let mut body_nodes = Vec::new();
            let mut captions = Vec::new();
            for c in &el.children {
                if let HtmlNode::Element(sub) = c
                    && sub.tag == "figcaption"
                {
                    captions.push(sub);
                } else {
                    body_nodes.push(c.clone());
                }
            }
            let mut fig = div()
                .w_full()
                .my(px(6.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.));
            if body_nodes.iter().any(node_is_visible) {
                fig = fig.child(render_block_list(
                    writer,
                    &body_nodes,
                    prose_size,
                    HtmlAlign::Center,
                    dimmed,
                    root_pos,
                    false,
                    id_counter,
                    p,
                    cx,
                ));
            }
            for cap in captions {
                if let Some(cap_el) = render_inline_group(
                    writer,
                    &cap.children,
                    px(prose_size * 0.86),
                    FontWeight::NORMAL,
                    HtmlAlign::Center,
                    true,
                    root_pos,
                    false,
                    id_counter,
                    p,
                    cx,
                ) {
                    fig = fig.child(cap_el);
                }
            }
            Some(fig.into_any_element())
        }
        "details" => {
            let mut summary_el: Option<&HtmlEl> = None;
            let mut body_nodes = Vec::new();
            for c in &el.children {
                if let HtmlNode::Element(sub) = c
                    && sub.tag == "summary"
                    && summary_el.is_none()
                {
                    summary_el = Some(sub);
                } else {
                    body_nodes.push(c.clone());
                }
            }
            let summary_text = summary_el
                .map(|s| plain_text_of(&s.children).trim().to_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| crate::i18n::current().html_details_fallback.into());
            let mut card = div()
                .w_full()
                .my(px(4.))
                .px(px(12.))
                .py(px(10.))
                .rounded(px(8.))
                .bg(rgb(p.rail))
                .border_1()
                .border_color(Hsla {
                    a: 0.55,
                    ..rgb(p.edge).into()
                })
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(prose_size * 0.94))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.ink))
                        .child(
                            div()
                                .text_color(rgb(p.muted))
                                .child(icon("chevron-down").with_size(px(13.))),
                        )
                        .child(summary_text),
                );
            if body_nodes.iter().any(node_is_visible) {
                card = card.child(div().pl(px(18.)).child(render_block_list(
                    writer,
                    &body_nodes,
                    prose_size * 0.94,
                    HtmlAlign::Left,
                    dimmed,
                    root_pos,
                    false,
                    id_counter,
                    p,
                    cx,
                )));
            }
            Some(card.into_any_element())
        }
        "ul" | "ol" => {
            let ordered = el.tag == "ol";
            let mut list = div()
                .w_full()
                .my(px(4.))
                .pl(px(16.))
                .flex()
                .flex_col()
                .gap(px(4.));
            let mut item_idx = 0usize;
            for c in &el.children {
                if let HtmlNode::Element(li) = c
                    && li.tag == "li"
                {
                    item_idx += 1;
                    let marker = if ordered {
                        format!("{item_idx}.")
                    } else {
                        "•".into()
                    };
                    list = list.child(
                        div()
                            .w_full()
                            .flex()
                            .items_start()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(prose_size))
                                    .line_height(px(prose_size * 1.62))
                                    .text_color(rgb(p.muted))
                                    .child(marker),
                            )
                            .child(div().flex_1().min_w_0().child(render_block_list(
                                writer,
                                &li.children,
                                prose_size,
                                HtmlAlign::Left,
                                dimmed,
                                root_pos,
                                false,
                                id_counter,
                                p,
                                cx,
                            ))),
                    );
                }
            }
            Some(list.into_any_element())
        }
        "dl" => {
            let mut list = div().w_full().my(px(4.)).flex().flex_col().gap(px(4.));
            for c in &el.children {
                if let HtmlNode::Element(sub) = c {
                    if sub.tag == "dt" {
                        if let Some(dt) = render_inline_group(
                            writer,
                            &sub.children,
                            px(prose_size),
                            FontWeight::SEMIBOLD,
                            HtmlAlign::Left,
                            dimmed,
                            root_pos,
                            false,
                            id_counter,
                            p,
                            cx,
                        ) {
                            list = list.child(dt);
                        }
                    } else if sub.tag == "dd" {
                        list = list.child(div().pl(px(18.)).child(render_block_list(
                            writer,
                            &sub.children,
                            prose_size * 0.96,
                            HtmlAlign::Left,
                            dimmed,
                            root_pos,
                            false,
                            id_counter,
                            p,
                            cx,
                        )));
                    }
                }
            }
            Some(list.into_any_element())
        }
        "blockquote" => Some(
            div()
                .w_full()
                .my(px(4.))
                .pl(px(12.))
                .border_l_2()
                .border_color(rgb(p.edge))
                .child(render_block_list(
                    writer,
                    &el.children,
                    prose_size,
                    HtmlAlign::Left,
                    true,
                    root_pos,
                    false,
                    id_counter,
                    p,
                    cx,
                ))
                .into_any_element(),
        ),
        "pre" => {
            let code_txt = plain_text_of(&el.children);
            if code_txt.trim().is_empty() {
                return None;
            }
            Some(
                div()
                    .w_full()
                    .my(px(4.))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(7.))
                    .bg(rgb(p.rail))
                    .border_1()
                    .border_color(Hsla {
                        a: 0.55,
                        ..rgb(p.edge).into()
                    })
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(px(writer.code_size.clamp(12., 16.)))
                    .line_height(px(writer.code_size.clamp(12., 16.) * 1.5))
                    .text_color(rgb(p.prose_ink()))
                    .child(code_txt.trim_matches('\n').to_owned())
                    .into_any_element(),
            )
        }
        "table" => render_html_table(writer, el, prose_size, dimmed, root_pos, id_counter, p, cx),
        "video" | "audio" | "iframe" => {
            let t = crate::i18n::current();
            let label = match el.tag.as_str() {
                "video" => t.html_embed_video,
                "audio" => t.html_embed_audio,
                _ => t.html_embed_iframe,
            };
            let src = el
                .attr("src")
                .or_else(|| el.attr("title"))
                .unwrap_or("")
                .trim();
            Some(
                div()
                    .w_full()
                    .my(px(6.))
                    .px(px(12.))
                    .py(px(9.))
                    .rounded(px(7.))
                    .bg(rgb(p.rail))
                    .border_1()
                    .border_color(Hsla {
                        a: 0.50,
                        ..rgb(p.edge).into()
                    })
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(rgb(p.muted))
                            .child(icon("link").with_size(px(14.))),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.ink))
                            .child(label),
                    )
                    .when(!src.is_empty(), |d| {
                        d.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(11.5))
                                .text_color(rgb(p.muted))
                                .truncate()
                                .child(src.to_owned()),
                        )
                    })
                    .into_any_element(),
            )
        }
        _ => None,
    }
}

fn collect_table_rows<'a>(nodes: &'a [HtmlNode], out: &mut Vec<&'a HtmlEl>) {
    for n in nodes {
        if let HtmlNode::Element(el) = n {
            match el.tag.as_str() {
                "tr" => out.push(el),
                "thead" | "tbody" | "tfoot" => collect_table_rows(&el.children, out),
                _ => {}
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_html_table(
    writer: &Writer,
    table_el: &HtmlEl,
    prose_size: f32,
    dimmed: bool,
    root_pos: usize,
    id_counter: &mut usize,
    p: Palette,
    cx: &mut Context<Writer>,
) -> Option<AnyElement> {
    let mut rows = Vec::new();
    collect_table_rows(&table_el.children, &mut rows);
    if rows.is_empty() {
        return None;
    }

    let mut tbl = div()
        .w_full()
        .my(px(6.))
        .rounded(px(8.))
        .border_1()
        .border_color(Hsla {
            a: 0.55,
            ..rgb(p.edge).into()
        })
        .overflow_hidden()
        .flex()
        .flex_col();

    for (r_idx, row) in rows.iter().enumerate() {
        let mut row_div = div().w_full().flex().items_stretch().when(r_idx > 0, |d| {
            d.border_t_1().border_color(Hsla {
                a: 0.45,
                ..rgb(p.edge).into()
            })
        });
        let mut c_idx = 0usize;
        for c in &row.children {
            if let HtmlNode::Element(cell) = c
                && (cell.tag == "td" || cell.tag == "th")
            {
                let is_hdr = cell.tag == "th";
                let cell_align = parse_align(cell).unwrap_or(HtmlAlign::Left);
                let cell_div = div()
                    .flex_1()
                    .min_w_0()
                    .px(px(12.))
                    .py(px(10.))
                    .when(is_hdr, |d| d.bg(rgb(p.rail)))
                    .when(c_idx > 0, |d| {
                        d.border_l_1().border_color(Hsla {
                            a: 0.45,
                            ..rgb(p.edge).into()
                        })
                    })
                    .child(render_block_list(
                        writer,
                        &cell.children,
                        prose_size * 0.92,
                        cell_align,
                        dimmed,
                        root_pos,
                        false,
                        id_counter,
                        p,
                        cx,
                    ));
                row_div = row_div.child(cell_div);
                c_idx += 1;
            }
        }
        tbl = tbl.child(row_div);
    }

    Some(tbl.into_any_element())
}

#[cfg(test)]
mod tests {
    use super::{
        HtmlAlign, HtmlNode, InlineStyle, collect_inline, html_has_visible_content, parse_align,
        parse_element_color, parse_html_fragment, resolve_picture,
    };

    #[test]
    fn empty_html_wrappers_and_scripts_have_no_visible_content() {
        assert!(!html_has_visible_content("<div align=\"center\">"));
        assert!(!html_has_visible_content("</div>"));
        assert!(!html_has_visible_content(
            "<!-- comment --><script>alert(1)</script><style>body{}</style>"
        ));
        assert!(html_has_visible_content("<hr />"));
        assert!(html_has_visible_content("<img src=\"a.png\" alt=\"a\" />"));
        assert!(html_has_visible_content(
            "<details><summary>展开</summary><p>内容</p></details>"
        ));
    }

    #[test]
    fn picture_resolves_dark_and_light_sources_accurately() {
        let html = r#"<picture>
            <source media="(prefers-color-scheme: dark)" srcset="dark.png 1x" />
            <source media="(prefers-color-scheme: light)" srcset="light.png" />
            <img src="fallback.png" alt="Demo" width="880" />
        </picture>"#;
        let nodes = parse_html_fragment(html);
        let HtmlNode::Element(pic) = &nodes[0] else {
            panic!("expected picture element");
        };
        let dark_img = resolve_picture(pic, true).expect("dark");
        assert_eq!(dark_img.src, "dark.png");
        assert_eq!(dark_img.alt, "Demo");
        assert_eq!(dark_img.width, Some(880));

        let light_img = resolve_picture(pic, false).expect("light");
        assert_eq!(light_img.src, "light.png");
    }

    #[test]
    fn css_alignment_and_safe_colors_parse_cleanly() {
        let nodes = parse_html_fragment(
            r#"<div style="text-align: center"><span style="color: #dc2626">红字</span><font color="teal">青字</font></div>"#,
        );
        let HtmlNode::Element(div) = &nodes[0] else {
            panic!("expected div");
        };
        assert_eq!(parse_align(div), Some(HtmlAlign::Center));
        let HtmlNode::Element(span) = &div.children[0] else {
            panic!("expected span");
        };
        assert_eq!(parse_element_color(span), Some(0xdc2626));
        let HtmlNode::Element(font) = &div.children[1] else {
            panic!("expected font");
        };
        assert_eq!(parse_element_color(font), Some(0x0d9488));
    }

    #[test]
    fn inline_collector_handles_kbd_mark_br_sub_and_checkbox() {
        let nodes = parse_html_fragment(
            r#"<p><input type="checkbox" checked />按 <kbd>Ctrl+P</kbd> <mark>高亮</mark><br /><sub>脚注</sub></p>"#,
        );
        let HtmlNode::Element(p) = &nodes[0] else {
            panic!("expected p");
        };
        let mut text = String::new();
        let mut spans = Vec::new();
        let mut images = Vec::new();
        collect_inline(
            &p.children,
            false,
            &InlineStyle::default(),
            &mut text,
            &mut spans,
            &mut images,
        );
        assert!(text.contains("☑ "), "got: {text:?}");
        assert!(text.contains("Ctrl+P"), "got: {text:?}");
        assert!(text.contains('\n'), "expected <br> newline in {text:?}");
        assert!(spans.iter().any(|s| s.style.kbd));
        assert!(spans.iter().any(|s| s.style.mark));
        assert!(spans.iter().any(|s| s.style.sub_or_sup));
    }
}
