//! Pure-Rust native GPUI Mermaid preview powered by `mermaid-rs-renderer`
//! (SVG layout & generation) and GPUI's built-in `resvg` HiDPI SVG decoder.
//!
//! Supports flowcharts/graphs (with shapes, diamonds, subgraphs, back-edges,
//! and multi-line labels), sequence diagrams, class diagrams, state diagrams,
//! ER diagrams, pie charts, gantt charts, git graphs, mindmaps, timelines,
//! journey maps, XY charts, and quadrant charts — all without WebView or JS.
//!
//! Empty or syntactically invalid Mermaid blocks return `None` so
//! `prose_view.rs` cleanly keeps the standard syntax-highlighted code card.

use super::{theme::Palette, writer::Writer};
use crate::mermaid_layout::{polish_graph_layout, preprocess_mermaid_source, refine_mermaid_svg};
use gpui_kit::{
    IntoElement,
    component::{Sizable, scroll::ScrollableElement},
    prelude::*,
    *,
};
use mermaid_rs_renderer::{
    DiagramKind, LayoutConfig, Theme as MermaidTheme, compute_layout, measure_svg_dimensions,
    parse_mermaid_strict, render_svg,
};
use std::collections::HashMap;
use std::sync::Arc;

/// Horizontally scrollable container that renders a native draggable horizontal
/// scrollbar whenever a wide Mermaid diagram overflows the prose column,
/// while forwarding vertical mouse wheel events directly to the parent document
/// scroll handle so scrolling down never jitters the diagram sideways.
#[derive(IntoElement)]
struct MermaidHorizontalScroll {
    id: ElementId,
    content: Div,
    parent_scroll: ScrollHandle,
}

impl RenderOnce for MermaidHorizontalScroll {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = window
            .use_keyed_state(self.id.clone(), cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        let parent_scroll = self.parent_scroll;
        div()
            .relative()
            .w_full()
            .child(
                self.content
                    .id(self.id)
                    .w_full()
                    .overflow_x_scroll()
                    .track_scroll(&handle)
                    .on_scroll(move |ev: &ScrollEvent, _w, cx| {
                        let delta = ev.delta.pixel_delta(px(24.));
                        if !ev.modifiers.shift && delta.y.abs() > delta.x.abs() {
                            let mut off = parent_scroll.offset();
                            let min_y = -parent_scroll.max_offset().y;
                            off.y = (off.y + delta.y).clamp(min_y, px(0.));
                            parent_scroll.set_offset(off);
                            cx.stop_propagation();
                        }
                    }),
            )
            .horizontal_scrollbar(&handle)
    }
}

#[derive(Clone)]
pub(super) struct RenderedMermaidSvg {
    pub image: Arc<Image>,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct PaletteKey {
    paper: u32,
    rail: u32,
    hover: u32,
    edge: u32,
    ink: u32,
    muted: u32,
    accent: u32,
    dark: bool,
}

impl From<Palette> for PaletteKey {
    fn from(p: Palette) -> Self {
        Self {
            paper: p.paper,
            rail: p.rail,
            hover: p.hover,
            edge: p.edge,
            ink: p.ink,
            muted: p.muted,
            accent: p.accent,
            dark: p.dark,
        }
    }
}

fn rgb_hex(color: u32) -> String {
    format!("#{:06X}", color & 0x00FF_FFFF)
}

/// Linearly blend two 24-bit RGB colors (`t = 0.0` -> `a`, `t = 1.0` -> `b`).
fn mix_rgb(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ar = ((a >> 16) & 0xFF) as f32;
    let ag = ((a >> 8) & 0xFF) as f32;
    let ab = (a & 0xFF) as f32;
    let br = ((b >> 16) & 0xFF) as f32;
    let bg = ((b >> 8) & 0xFF) as f32;
    let bb = (b & 0xFF) as f32;
    let r = (ar + (br - ar) * t).round().clamp(0.0, 255.0) as u32;
    let g = (ag + (bg - ag) * t).round().clamp(0.0, 255.0) as u32;
    let bl = (ab + (bb - ab) * t).round().clamp(0.0, 255.0) as u32;
    (r << 16) | (g << 8) | bl
}

fn card_surface_rgb(p: Palette) -> u32 {
    if p.dark {
        mix_rgb(p.paper, p.rail, 0.55)
    } else {
        mix_rgb(p.paper, p.rail, 0.35)
    }
}

fn platform_mermaid_font_family() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "\"Microsoft YaHei UI\", \"Microsoft YaHei\", \"Segoe UI\", \"DejaVu Sans\", sans-serif"
    }
    #[cfg(target_os = "macos")]
    {
        "\"PingFang SC\", \"Hiragino Sans GB\", -apple-system, \"Helvetica Neue\", sans-serif"
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        "\"Noto Sans CJK SC\", \"WenQuanYi Micro Hei\", \"DejaVu Sans\", sans-serif"
    }
}

fn mermaid_theme_from_palette(p: Palette) -> MermaidTheme {
    let card_bg = card_surface_rgb(p);
    let node_fill = if p.dark {
        mix_rgb(p.rail, p.hover, 0.55)
    } else {
        mix_rgb(p.paper, p.rail, 0.72)
    };
    let node_border = if p.dark {
        mix_rgb(p.edge, p.muted, 0.35)
    } else {
        mix_rgb(p.edge, p.muted, 0.28)
    };
    let line_color = if p.dark {
        mix_rgb(p.muted, p.ink, 0.25)
    } else {
        mix_rgb(p.muted, p.ink, 0.20)
    };
    let cluster_bg = if p.dark {
        mix_rgb(p.paper, p.rail, 0.30)
    } else {
        mix_rgb(p.paper, p.rail, 0.65)
    };
    let note_fill = mix_rgb(p.paper, p.accent, if p.dark { 0.20 } else { 0.10 });
    let note_border = mix_rgb(p.edge, p.accent, 0.45);

    let mut theme = if p.dark {
        MermaidTheme::dark()
    } else {
        MermaidTheme::modern()
    };
    theme.font_family = platform_mermaid_font_family().to_owned();
    theme.font_size = 13.5;
    theme.background = rgb_hex(card_bg);
    theme.primary_color = rgb_hex(node_fill);
    theme.primary_text_color = rgb_hex(p.ink);
    theme.primary_border_color = rgb_hex(node_border);
    theme.line_color = rgb_hex(line_color);
    theme.secondary_color = rgb_hex(p.hover);
    theme.tertiary_color = rgb_hex(p.paper);
    theme.edge_label_background = rgb_hex(card_bg);
    theme.cluster_background = rgb_hex(cluster_bg);
    theme.cluster_border = rgb_hex(node_border);
    theme.sequence_actor_fill = rgb_hex(node_fill);
    theme.sequence_actor_border = rgb_hex(node_border);
    theme.sequence_actor_line = rgb_hex(line_color);
    theme.sequence_note_fill = rgb_hex(note_fill);
    theme.sequence_note_border = rgb_hex(note_border);
    theme.sequence_activation_fill = rgb_hex(p.hover);
    theme.sequence_activation_border = rgb_hex(node_border);
    theme.text_color = rgb_hex(p.ink);
    theme.pie_title_text_color = rgb_hex(p.ink);
    theme.pie_section_text_color = rgb_hex(p.ink);
    theme.pie_legend_text_color = rgb_hex(p.ink);
    theme.pie_stroke_color = rgb_hex(card_bg);
    theme.pie_outer_stroke_color = rgb_hex(node_border);
    theme
}

fn render_mermaid_svg_inner(
    source: &str,
    p: Palette,
    selected: bool,
) -> Option<(String, f32, f32)> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return None;
    }

    let cleaned = preprocess_mermaid_source(trimmed);
    let parsed = parse_mermaid_strict(&cleaned)
        .or_else(|_| parse_mermaid_strict(trimmed))
        .ok()?;
    let theme = mermaid_theme_from_palette(p);
    let config = LayoutConfig {
        node_spacing: 64.0,
        rank_spacing: 72.0,
        ..Default::default()
    };

    let mut layout = compute_layout(&parsed.graph, &theme, &config);
    if matches!(layout.kind, DiagramKind::Flowchart | DiagramKind::State) {
        polish_graph_layout(&mut layout, parsed.graph.direction);
    }
    let dims = measure_svg_dimensions(&layout, &config, None);
    if !dims.width.is_finite()
        || !dims.height.is_finite()
        || dims.width <= 1.0
        || dims.height <= 1.0
    {
        return None;
    }

    let mut svg = refine_mermaid_svg(render_svg(&layout, &theme, &config));
    if !svg.contains("<svg") {
        return None;
    }
    if selected {
        let sel_color = rgb_hex(p.accent);
        let sel_alpha = if p.dark { 0.32 } else { 0.22 };
        svg = inject_svg_text_selection(&svg, &sel_color, sel_alpha);
    }

    Some((svg, dims.width, dims.height))
}

/// Return a concise syntax error message if `source` is non-empty and fails
/// strict Mermaid parsing, so the code block can display a friendly inline hint
/// instead of silently falling back with no feedback.
pub(crate) fn mermaid_syntax_error(source: &str) -> Option<String> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return None;
    }
    let cleaned = preprocess_mermaid_source(trimmed);
    let err = match parse_mermaid_strict(&cleaned).or_else(|_| parse_mermaid_strict(trimmed)) {
        Ok(_) => return None,
        Err(e) => e.to_string(),
    };
    let one_line: String = err.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for ch in one_line.chars().take(180) {
        out.push(ch);
    }
    if one_line.chars().count() > 180 {
        out.push('…');
    }
    Some(out)
}

/// Compile a Mermaid source block into a themed SVG string and natural dimensions.
pub(super) fn render_mermaid_svg(source: &str, p: Palette) -> Option<(String, f32, f32)> {
    render_mermaid_svg_inner(source, p, false)
}

/// Rasterize a Mermaid diagram into a crisp 2× HiDPI PNG on a solid themed background
/// so it can be copied directly to the OS image clipboard and pasted into chat/doc apps.
pub(super) fn rasterize_mermaid_png(source: &str, p: Palette) -> Option<Vec<u8>> {
    let (svg, _, _) = render_mermaid_svg_inner(source, p, false)?;
    let renderer = gpui_kit::SvgRenderer::new(Arc::new(super::assets::Assets));
    let img = renderer.render_single_frame(svg.as_bytes(), 2.0).ok()?;
    let sz = img.size(0);
    let w = i32::from(sz.width).max(1) as u32;
    let h = i32::from(sz.height).max(1) as u32;
    let bgra = img.as_bytes(0)?;

    let bg = card_surface_rgb(p);
    let bg_r = (bg >> 16) & 0xFF;
    let bg_g = (bg >> 8) & 0xFF;
    let bg_b = bg & 0xFF;

    let mut rgba = Vec::with_capacity(bgra.len());
    for &[b, g, r, a] in bgra.as_chunks::<4>().0 {
        // Composite premultiplied/alpha pixels cleanly over the solid card background.
        let alpha = a as u32;
        let inv = 255 - alpha;
        let out_r = ((r as u32 * alpha + bg_r * inv) / 255) as u8;
        let out_g = ((g as u32 * alpha + bg_g * inv) / 255) as u8;
        let out_b = ((b as u32 * alpha + bg_b * inv) / 255) as u8;
        rgba.extend_from_slice(&[out_r, out_g, out_b, 255]);
    }

    let buf = image::RgbaImage::from_raw(w, h, rgba)?;
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(buf)
        .write_to(&mut png, image::ImageFormat::Png)
        .ok()?;
    Some(png.into_inner())
}

/// Insert tight, text-only selection highlight `<rect>`s immediately behind each
/// `<text>` element in the rendered Mermaid SVG so `Ctrl+A` highlights only the
/// diagram's text labels (matching prose and math text selection).
fn inject_svg_text_selection(svg: &str, fill_hex: &str, fill_opacity: f32) -> String {
    fn attr_val<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
        let needle = format!("{name}=\"");
        let start = tag.find(&needle)? + needle.len();
        let end = tag[start..].find('"')? + start;
        Some(&tag[start..end])
    }

    fn parse_f32_attr(tag: &str, name: &str) -> Option<f32> {
        attr_val(tag, name)?
            .trim_end_matches("px")
            .trim()
            .parse::<f32>()
            .ok()
    }

    fn strip_tags_and_entities(raw: &str) -> String {
        let mut out = String::with_capacity(raw.len());
        let mut in_tag = false;
        for ch in raw.chars() {
            match ch {
                '<' => in_tag = true,
                '>' => in_tag = false,
                _ if !in_tag => out.push(ch),
                _ => {}
            }
        }
        out.replace("&amp;", "&")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&#39;", "'")
    }

    fn estimate_text_width(text: &str, font_size: f32) -> f32 {
        let mut units = 0.0_f32;
        for ch in text.chars() {
            if ch.is_ascii() {
                units += if ch == ' ' { 0.34 } else { 0.56 };
            } else {
                units += 1.0;
            }
        }
        (units * font_size).max(font_size * 0.6)
    }

    let mut out = String::with_capacity(svg.len() + 1024);
    let mut cursor = 0usize;

    while let Some(rel_start) = svg[cursor..].find("<text ") {
        let start = cursor + rel_start;
        out.push_str(&svg[cursor..start]);

        let Some(rel_tag_end) = svg[start..].find('>') else {
            out.push_str(&svg[start..]);
            return out;
        };
        let tag_end = start + rel_tag_end;
        let open_tag = &svg[start..=tag_end];

        let Some(rel_close) = svg[tag_end + 1..].find("</text>") else {
            out.push_str(&svg[start..]);
            return out;
        };
        let close_start = tag_end + 1 + rel_close;
        let close_end = close_start + "</text>".len();
        let inner = &svg[tag_end + 1..close_start];

        let plain = strip_tags_and_entities(inner);
        let trimmed = plain.trim();
        if !trimmed.is_empty()
            && let (Some(x), Some(y)) =
                (parse_f32_attr(open_tag, "x"), parse_f32_attr(open_tag, "y"))
        {
            let font_size = parse_f32_attr(open_tag, "font-size").unwrap_or(13.5);
            let anchor = attr_val(open_tag, "text-anchor").unwrap_or("start");
            let baseline = attr_val(open_tag, "dominant-baseline").unwrap_or("alphabetic");

            let lines: Vec<String> = if inner.contains("<tspan") {
                inner
                    .split("<tspan")
                    .skip(1)
                    .filter_map(|part| {
                        let gt = part.find('>')?;
                        let end = part.find("</tspan>").unwrap_or(part.len());
                        let s = strip_tags_and_entities(&part[gt + 1..end]);
                        let t = s.trim();
                        (!t.is_empty()).then(|| t.to_owned())
                    })
                    .collect()
            } else {
                vec![trimmed.to_owned()]
            };

            let line_h = font_size * 1.28;
            let pad_x = 3.0_f32;
            let pad_y = 1.5_f32;
            for (idx, line) in lines.iter().enumerate() {
                let w = estimate_text_width(line, font_size) + pad_x * 2.0;
                let h = font_size * 1.18 + pad_y * 2.0;
                let rx = match anchor {
                    "middle" => x - w * 0.5,
                    "end" => x - w + pad_x,
                    _ => x - pad_x,
                };
                let ly = y + (idx as f32) * line_h;
                let ry = match baseline {
                    "middle" | "central" => ly - h * 0.5,
                    "hanging" => ly - pad_y,
                    _ => ly - font_size * 0.88 - pad_y,
                };
                out.push_str(&format!(
                    "<rect x=\"{rx:.2}\" y=\"{ry:.2}\" width=\"{w:.2}\" height=\"{h:.2}\" rx=\"2.5\" fill=\"{fill_hex}\" fill-opacity=\"{fill_opacity:.2}\"/>"
                ));
            }
        }

        out.push_str(&svg[start..close_end]);
        cursor = close_end;
    }

    out.push_str(&svg[cursor..]);
    out
}

pub(super) fn cached_render_mermaid(
    source: &str,
    p: Palette,
    selected: bool,
) -> Option<RenderedMermaidSvg> {
    use std::cell::RefCell;
    use std::hash::{Hash, Hasher};

    const MAX_ENTRIES: usize = 64;

    type CacheEntry = (String, PaletteKey, bool, Option<RenderedMermaidSvg>);

    thread_local! {
        static CACHE: RefCell<HashMap<u64, CacheEntry>> = RefCell::new(HashMap::new());
    }

    let palette_key = PaletteKey::from(p);
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    source.hash(&mut hasher);
    palette_key.hash(&mut hasher);
    selected.hash(&mut hasher);
    let key = hasher.finish();

    CACHE.with(|cell| {
        let mut map = cell.borrow_mut();
        if let Some((cached_src, cached_palette, cached_sel, rendered)) = map.get(&key)
            && cached_src == source
            && *cached_palette == palette_key
            && *cached_sel == selected
        {
            return rendered.clone();
        }

        let rendered = render_mermaid_svg_inner(source, p, selected).map(|(svg, width, height)| {
            RenderedMermaidSvg {
                image: Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes())),
                width,
                height,
            }
        });

        if map.len() >= MAX_ENTRIES {
            map.clear();
        }
        map.insert(
            key,
            (source.to_owned(), palette_key, selected, rendered.clone()),
        );
        rendered
    })
}

/// Compute display dimensions (`width`, `height`, `needs_horizontal_scroll`)
/// for a Mermaid diagram inside a prose column of `max_w` DIPs.
///
/// Slightly wide diagrams (within ~18% of the column) gently scale to fit so
/// no tiny scrollbar appears; genuinely wide diagrams (such as large `LR`
/// flowcharts or multi-participant sequence diagrams) stay at full readable
/// 1:1 size inside a native draggable horizontal scroll container.
fn fit_mermaid_display_size(natural_w: f32, natural_h: f32, max_w: f32) -> (f32, f32, bool) {
    const GENTLE_FIT_MIN_SCALE: f32 = 0.85;

    let max_w = max_w.max(200.0);
    if natural_w <= max_w {
        return (natural_w, natural_h, false);
    }

    let fit_scale = max_w / natural_w;
    if fit_scale >= GENTLE_FIT_MIN_SCALE {
        (max_w, (natural_h * fit_scale).max(40.0), false)
    } else {
        (natural_w, natural_h, true)
    }
}

/// Render a Mermaid diagram natively in GPUI using pure-Rust SVG layout and
/// GPUI's HiDPI `resvg` rasterizer, returning `None` for empty/invalid blocks.
pub(super) fn render_mermaid_preview(
    writer: &Writer,
    source: &str,
    node_pos: usize,
    p: Palette,
    cx: &mut Context<Writer>,
) -> Option<AnyElement> {
    let is_card_selected = writer.selected_image == Some(node_pos);
    let is_card_select_all = is_card_selected && writer.block_select_all_armed;
    let selected = writer.prose.is_block_selected(node_pos) || is_card_select_all;
    let rendered = cached_render_mermaid(source, p, selected)?;
    let group_id = SharedString::from(format!("mermaid-preview-{node_pos}"));
    let card_bg = card_surface_rgb(p);

    let avail_col = super::writer::effective_prose_column(
        writer.column,
        f32::from(writer.scroll.bounds().size.width),
    );
    let inner_max_w = (avail_col - 36.0).max(200.0);
    let (disp_w, disp_h, needs_h_scroll) =
        fit_mermaid_display_size(rendered.width, rendered.height, inner_max_w);

    let diagram_img = img(ImageSource::Image(rendered.image))
        .w(px(disp_w))
        .h(px(disp_h))
        .object_fit(ObjectFit::Contain);

    let diagram_box = div().w(px(disp_w)).h(px(disp_h)).child(diagram_img);

    let inner = if needs_h_scroll {
        MermaidHorizontalScroll {
            id: ("mermaid-scroll", node_pos).into(),
            content: div().pb(px(12.)).child(diagram_box),
            parent_scroll: writer.scroll.clone(),
        }
        .into_any_element()
    } else {
        div()
            .w_full()
            .flex()
            .justify_center()
            .child(diagram_box)
            .into_any_element()
    };

    let lb_source_card = source.to_owned();
    let lb_source_btn = source.to_owned();
    let read_only = writer.read_only;

    Some(
        div()
            .id(("mermaid-preview", node_pos))
            .group(group_id.clone())
            .relative()
            .w_full()
            .my(px(10.))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, ev: &MouseDownEvent, w, c| {
                    c.stop_propagation();
                    s.slash = None;
                    if s.read_only {
                        c.emit(super::writer::Changed::Lightbox(
                            super::writer::LightboxContent::Mermaid {
                                source: lb_source_card.clone(),
                                node_pos,
                            },
                        ));
                    } else if ev.click_count >= 2 && s.prose.focus_block(node_pos) {
                        s.selected_image = None;
                        s.block_select_all_armed = false;
                        s.caret_placed = true;
                        s.changed(w, c);
                        s.focus(w, c);
                    } else {
                        s.selected_image = Some(node_pos);
                        s.block_select_all_armed = false;
                        s.prose_overlay_dirty = true;
                        s.focus(w, c);
                        c.notify();
                    }
                }),
            )
            .child(
                div()
                    .w_full()
                    .px(px(16.))
                    .py(px(14.))
                    .rounded(px(8.))
                    .bg(rgb(card_bg))
                    .border_1()
                    .border_color(if is_card_selected {
                        Hsla {
                            a: 0.85,
                            ..rgb(p.accent).into()
                        }
                    } else {
                        Hsla {
                            a: 0.52,
                            ..rgb(p.edge).into()
                        }
                    })
                    .group_hover(group_id.clone(), move |s| {
                        s.border_color(Hsla {
                            a: 0.72,
                            ..rgb(p.accent).into()
                        })
                    })
                    .child(inner),
            )
            .child({
                let fp = p.floating();
                div()
                    .absolute()
                    .top(px(8.))
                    .right(px(8.))
                    .h(px(28.))
                    .px(px(3.))
                    .rounded(px(7.))
                    .bg(rgb(fp.paper))
                    .border_1()
                    .border_color(rgb(fp.edge))
                    .shadow_sm()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .opacity(if is_card_selected { 1. } else { 0. })
                    .group_hover(group_id, |s| s.opacity(1.))
                    .child(
                        div()
                            .id(("mermaid-view-btn", node_pos))
                            .size(px(22.))
                            .rounded(px(5.))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(rgb(fp.muted))
                            .hover(move |s| s.bg(rgb(fp.hover)).text_color(rgb(fp.ink)))
                            .tooltip(|w, c| {
                                gpui_kit::component::tooltip::Tooltip::new(
                                    crate::i18n::current().img_zoom_tip,
                                )
                                .build(w, c)
                            })
                            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                            .on_click(cx.listener(move |_, _, _, c| {
                                c.emit(super::writer::Changed::Lightbox(
                                    super::writer::LightboxContent::Mermaid {
                                        source: lb_source_btn.clone(),
                                        node_pos,
                                    },
                                ));
                            }))
                            .child(super::assets::icon("eye").with_size(px(13.5))),
                    )
                    .when(!read_only, |d| {
                        d.child(div().w(px(1.)).h(px(12.)).bg(rgb(p.edge))).child(
                            div()
                                .id(("mermaid-edit-btn", node_pos))
                                .size(px(24.))
                                .rounded(px(5.))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(p.muted))
                                .hover(move |s| s.bg(rgb(p.hover)).text_color(rgb(p.accent)))
                                .tooltip(|w, c| {
                                    gpui_kit::component::tooltip::Tooltip::new(
                                        crate::i18n::current().edit_source,
                                    )
                                    .build(w, c)
                                })
                                .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                                .on_click(cx.listener(move |s, _, w, c| {
                                    if !s.read_only && s.prose.focus_block(node_pos) {
                                        s.caret_placed = true;
                                        s.changed(w, c);
                                        s.focus(w, c);
                                    }
                                }))
                                .child(super::assets::icon("edit").with_size(px(13.))),
                        )
                    })
            })
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::{fit_mermaid_display_size, render_mermaid_svg};
    use crate::desktop::theme::THEME_FAMILIES;

    #[test]
    fn renders_chinese_branching_flowchart_sequence_and_pie_diagrams() {
        let light = THEME_FAMILIES[0].light;
        let dark = THEME_FAMILIES[0].dark;

        let chinese_flow = r#"flowchart TD
    A[访客到达访客机<br/>（内网设备）] --> B[放置身份证<br/>读卡器读取文字信息 + 证件照]
    B --> C{读取成功}
    C -->|否| D[提示重新放置<br/>连续失败转人工]
    C -->|是| E[按身份证号查询内网可登记记录]
    E --> F{命中的有效单据数}
    F -->|0| G[提示无有效预约<br/>引导联系被访人或前台]
    F -->|多张| H[列出多张单据<br/>由访客现场选择本次办理哪一张]
    F -->|1| I[显示单据]
    H --> I
"#;
        let (svg, w, h) = render_mermaid_svg(chinese_flow, light).expect("chinese flowchart");
        assert!(svg.contains("<svg"));
        assert!(svg.contains("访客到达访客机"));
        assert!(svg.contains("读取成功"));
        assert!(w > 100.0 && h > 200.0);

        let (dark_svg, _, _) = render_mermaid_svg(chinese_flow, dark).expect("dark flowchart");
        assert!(dark_svg.contains("<svg"));
        assert_ne!(svg, dark_svg, "dark and light themes should differ");

        let (seq_svg, sw, sh) = render_mermaid_svg(
            "sequenceDiagram\n  User->>App: Ctrl+S\n  App-->>User: 已保存\n",
            light,
        )
        .expect("sequence");
        assert!(seq_svg.contains("<svg"));
        assert!(sw > 50.0 && sh > 50.0);

        let (pie_svg, pw, ph) = render_mermaid_svg(
            "pie showData\n  title 语言占比\n  \"Rust\" : 80\n  \"Other\" : 20\n",
            light,
        )
        .expect("pie");
        assert!(pie_svg.contains("<svg"));
        assert!(pw > 50.0 && ph > 50.0);

        assert!(render_mermaid_svg("   \n  ", light).is_none());
        assert!(render_mermaid_svg("not a valid mermaid diagram {{{", light).is_none());
    }

    #[test]
    fn fits_diagram_dimensions_within_column_or_scrolls_wide_charts() {
        assert_eq!(
            fit_mermaid_display_size(400.0, 600.0, 680.0),
            (400.0, 600.0, false)
        );

        let (w, h, scroll) = fit_mermaid_display_size(760.0, 380.0, 680.0);
        assert!(!scroll);
        assert!((w - 680.0).abs() < 0.01);
        assert!((h - 340.0).abs() < 0.01);

        let (w, h, scroll) = fit_mermaid_display_size(2000.0, 500.0, 680.0);
        assert!(scroll);
        assert!((w - 2000.0).abs() < 0.01);
        assert!((h - 500.0).abs() < 0.01);
    }

    #[test]
    fn rasterizes_mermaid_via_gpui_svg_renderer_for_all_16_themes() {
        use crate::desktop::assets::Assets;
        use gpui_kit::SvgRenderer;
        use std::sync::Arc;

        let renderer = SvgRenderer::new(Arc::new(Assets));
        let chinese_flow = r#"flowchart TD
    A[访客到达访客机<br/>（内网设备）] --> B[放置身份证<br/>读卡器读取文字信息 + 证件照]
    B --> C{读取成功}
    C -->|否| D[提示重新放置<br/>连续失败转人工]
    C -->|是| E[按身份证号查询内网可登记记录]
    E --> F{命中的有效单据数}
    F -->|0| G[提示无有效预约<br/>引导联系被访人或前台]
    F -->|多张| H[列出多张单据<br/>由访客现场选择本次办理哪一张]
    F -->|1| I[显示单据]
    H --> I
"#;
        let seq = r#"sequenceDiagram
    participant 访客
    participant 访客机
    participant 内网服务
    访客->>访客机: 放置身份证
    访客机->>内网服务: 按身份证号查询预约单
    内网服务-->>访客机: 返回有效单据列表
    访客机-->>访客: 展示单据与人脸核验
"#;

        // Verify all 8 paired Light/Dark theme families (16 palettes) produce valid SVGs.
        for family in THEME_FAMILIES {
            for p in [family.light, family.dark] {
                let (svg, w, h) = render_mermaid_svg(chinese_flow, p)
                    .unwrap_or_else(|| panic!("failed for palette {}", p.id));
                assert!(w > 100.0 && h > 200.0, "bad dims for {}", p.id);
                assert!(svg.contains("<svg"), "bad svg for {}", p.id);
            }
        }

        // Rasterize representative Light/Dark/Sakura + Sequence diagrams via GPUI's SvgRenderer.
        let dump_dir = std::env::var_os("MARKVERSE_DUMP_MERMAID_DIR").map(std::path::PathBuf::from);
        if let Some(dir) = &dump_dir {
            let _ = std::fs::create_dir_all(dir);
        }

        let complex_flow = r#"flowchart TD
    Start([访客到达访客机<br/>内网自助终端]) --> ReadCard[放置二代身份证<br/>读卡器读取文字信息 + 证件照]

    ReadCard --> CardOk{证件读取成功？}
    CardOk -->|否| RetryCard[提示重新放置身份证<br/>记录连续失败次数]
    RetryCard --> CardLimit{失败达到 3 次？}
    CardLimit -->|否| ReadCard
    CardLimit -->|是| ManualDesk[转人工前台登记<br/>并上报告警事件]

    CardOk -->|是| QueryOrder[按身份证号查询<br/>内网当日有效预约单]
    QueryOrder --> OrderCount{命中有效单据数}
    OrderCount -->|0 张| NoOrder[提示无有效预约<br/>引导联系被访人或前台]
    OrderCount -->|多张| PickOrder[列出全部有效单据<br/>由访客现场选择本次办理单据]
    OrderCount -->|1 张| ShowOrder[展示单据详情<br/>被访人 / 事由 / 有效期 / 通行区域]
    PickOrder --> ShowOrder

    subgraph 安全核验与风控校验
        ShowOrder --> FrozenCheck{访客是否处于<br/>黑名单 / 冻结状态？}
        FrozenCheck -->|是| RejectFrozen[拒绝办理并留存日志<br/>提示已被临时限制进入]
        FrozenCheck -->|否| CaptureFace[现场采集实时人像<br/>活体检测 + 光照质量评估]
        CaptureFace --> FaceCompare[1:1 人证比对<br/>基准 = 身份证证件照]
        FaceCompare --> FacePass{比对通过？}
        FacePass -->|否| FaceLimit{连续比对失败<br/>达到上限？}
        FaceLimit -->|否| CaptureFace
        FaceLimit -->|是| ManualDesk
    end

    subgraph 通行凭证签发
        FacePass -->|是| IssuePass[写入门禁权限<br/>生成临时二维码 / 人脸白名单]
        IssuePass --> PrintBadge{需要打印<br/>纸质访客单？}
        PrintBadge -->|是| Printer[热敏打印访客凭证<br/>显示到访楼层与有效期]
        PrintBadge -->|否| NotifyHost[向被访人推送<br/>访客已到访通知]
        Printer --> NotifyHost
    end

    NotifyHost --> Done([登记完成<br/>请通过闸机进入])
"#;

        let state_diag = r#"stateDiagram-v2
    [*] --> 待核验: 预约创建成功
    待核验 --> 核验中: 访客刷证报到
    核验中 --> 已放行: 人证比对通过
    核验中 --> 人工复核: 连续比对失败
    人工复核 --> 已放行: 前台确认放行
    人工复核 --> 已拒绝: 复核未通过
    已放行 --> 已签离: 离开园区刷闸机
    已签离 --> [*]
    已拒绝 --> [*]
"#;
        let seq_complex = r#"sequenceDiagram
    participant 访客
    participant 访客机
    participant 预约服务
    participant 人脸引擎
    participant 门禁网关

    访客->>访客机: 放置身份证
    访客机->>预约服务: 查询当日有效预约单（身份证号）
    预约服务-->>访客机: 返回单据列表与风控状态

    loop 最多 3 次活体与比对
        访客->>访客机: 面向摄像头采集人像
        访客机->>人脸引擎: 1:1 人证核验（证件照 vs 现场照）
        人脸引擎-->>访客机: 返回相似度与活体结果
    end

    alt 核验通过
        访客机->>门禁网关: 下发临时通行权限
        门禁网关-->>访客机: 授权成功
        访客机-->>访客: 打印凭条并放行
    else 核验失败或账号冻结
        访客机-->>访客: 拒绝通行并引导联系前台
    end
"#;
        let class_diag = r#"classDiagram
    class Document {
        +String content
        +save() bool
    }
    class MarkdownDoc {
        +parse() Ast
    }
    class MermaidBlock {
        +render_svg() String
    }
    Document <|-- MarkdownDoc
    MarkdownDoc *-- MermaidBlock
"#;
        let er_diag = r#"erDiagram
    VISITOR ||--o{ APPOINTMENT : submits
    APPOINTMENT ||--|{ ACCESS_PASS : generates
    HOST ||--o{ APPOINTMENT : approves
"#;

        let samples = [
            ("flow-paper-light", chinese_flow, THEME_FAMILIES[0].light),
            ("flow-graphite-dark", chinese_flow, THEME_FAMILIES[4].dark),
            ("flow-sakura-light", chinese_flow, THEME_FAMILIES[5].light),
            ("seq-paper-light", seq, THEME_FAMILIES[0].light),
            ("seq-complex-light", seq_complex, THEME_FAMILIES[0].light),
            ("state-paper-light", state_diag, THEME_FAMILIES[0].light),
            ("class-paper-light", class_diag, THEME_FAMILIES[0].light),
            ("er-paper-light", er_diag, THEME_FAMILIES[0].light),
            ("flow-complex-light", complex_flow, THEME_FAMILIES[0].light),
            (
                "flow-lr-light",
                "flowchart LR\n  A[写作画布] -->|编辑块| B(块级拼接引擎)\n  B --> C{有改动?}\n  C -->|是| D[重写该块]\n  C -->|否| E[字节原样写回]\n",
                THEME_FAMILIES[0].light,
            ),
        ];

        for (name, src, pal) in samples {
            let (svg, _, _) = render_mermaid_svg(src, pal).expect("svg");
            let img = renderer
                .render_single_frame(svg.as_bytes(), 1.0)
                .expect("gpui SvgRenderer should rasterize Mermaid SVG");
            let sz = img.size(0);
            let w = i32::from(sz.width) as u32;
            let h = i32::from(sz.height) as u32;
            assert!(w > 100 && h > 100, "{name} raster size {w}x{h}");

            if let Some(dir) = &dump_dir {
                let bgra = img.as_bytes(0).expect("frame bytes");
                let mut rgba = Vec::with_capacity(bgra.len());
                for &[b, g, r, a] in bgra.as_chunks::<4>().0 {
                    rgba.extend_from_slice(&[r, g, b, a]);
                }
                let buf = image::RgbaImage::from_raw(w, h, rgba).expect("rgba image");
                buf.save(dir.join(format!("{name}.png"))).expect("save png");
            }
        }

        // Verify selected SVG highlights only text labels.
        let (sel_svg, _, _) = super::render_mermaid_svg_inner(
            "flowchart LR\n  A[写作画布] -->|编辑块| B(块级拼接引擎)\n  B --> C{有改动?}\n  C -->|是| D[重写该块]\n  C -->|否| E[字节原样写回]\n",
            THEME_FAMILIES[0].light,
            true,
        )
        .expect("selected svg");
        let sel_img = renderer
            .render_single_frame(sel_svg.as_bytes(), 1.0)
            .expect("selected raster");
        if let Some(dir) = &dump_dir {
            let sz = sel_img.size(0);
            let w = i32::from(sz.width) as u32;
            let h = i32::from(sz.height) as u32;
            let bgra = sel_img.as_bytes(0).expect("frame bytes");
            let mut rgba = Vec::with_capacity(bgra.len());
            for &[b, g, r, a] in bgra.as_chunks::<4>().0 {
                rgba.extend_from_slice(&[r, g, b, a]);
            }
            let buf = image::RgbaImage::from_raw(w, h, rgba).expect("rgba image");
            buf.save(dir.join("flow-lr-selected.png"))
                .expect("save selected png");
        }
    }

    #[test]
    fn compacts_cascading_td_decision_chain_and_strips_edge_quotes() {
        let src = r#"flowchart TD
    A["访客在小程序提交预约申请<br/>被访人 / 事由 / 来访时间 / 随行 / 车牌"] --> B["外网侧审批（本次不改造）<br/>被访人一级 → 部门领导二级（前序改造）"]
    B --> C{"审批结果"}
    C -->|"驳回或终止"| C1["申请终止<br/>需重新发起"]
    C -->|"通过"| D["审批通过<br/>关联或新建访客档案"]
    D --> E["内外网同步（复用既有通道）<br/>访客预约数据进入内网"]
    E --> F{"内网能查到本人在有效期内的记录"}
    F -->|"否"| F1["访客机提示无有效预约<br/>转人工或联系被访人"]
    F -->|"是"| G["访客在自助登记机刷身份证"]
    G --> H{"身份证读取成功"}
    H -->|"否"| H1["提示重试或人工核验<br/>记录异常"]
    H -->|"是"| I["现场采集人像<br/>历史人像仅界面展示供核对"]
    I --> J["1:1 人证合一比对<br/>基准 = 证件照"]
    J --> K{"比对通过"}
    K -->|"否"| K1["重试后仍失败<br/>告警 + 人工处置"]
    K -->|"是"| L["生成单次授权<br/>一进一出 + 有效期"]
    L --> M["调用海康门禁授权面板下发<br/>人像 = 本次现场采集"]
    M --> N{"下发成功"}
    N -->|"否"| N1["记录失败并重试<br/>人工处理前不放行"]
    N -->|"是"| O["访客刷脸入园"]
    O --> P["海康平台自行判定进出与次数<br/>到点或次数用尽自动失效"]
    P --> Q["再次进入需回访客机重新办理<br/>重新刷证 + 重新比对"]"#;

        let (svg, w, h) = super::render_mermaid_svg(src, THEME_FAMILIES[0].light)
            .expect("visitor flowchart should render");
        assert!(
            w <= 740.0,
            "cascading TD decision chain should stay compact (got width={w}, height={h})"
        );
        assert!(
            !svg.contains("&quot;是&quot;")
                && !svg.contains("&quot;否&quot;")
                && !svg.contains("&quot;驳回或终止&quot;"),
            "quoted pipe edge labels must have outer quotes stripped"
        );
        if let Ok(dir) = std::env::var("MERMAID_DUMP_DIR") {
            let dir = std::path::PathBuf::from(dir);
            let _ = std::fs::create_dir_all(&dir);
            let renderer =
                gpui_kit::SvgRenderer::new(std::sync::Arc::new(crate::desktop::assets::Assets));
            let img = renderer
                .render_single_frame(svg.as_bytes(), 1.0)
                .expect("visitor flowchart raster");
            let sz = img.size(0);
            let iw = i32::from(sz.width) as u32;
            let ih = i32::from(sz.height) as u32;
            let bgra = img.as_bytes(0).expect("frame bytes");
            let mut rgba = Vec::with_capacity(bgra.len());
            for &[b, g, r, a] in bgra.as_chunks::<4>().0 {
                rgba.extend_from_slice(&[r, g, b, a]);
            }
            let buf = image::RgbaImage::from_raw(iw, ih, rgba).expect("rgba image");
            buf.save(dir.join("visitor-flowchart.png"))
                .expect("save visitor flowchart png");
        }
    }
}
