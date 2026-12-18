//! Pure-Rust native GPUI Mermaid preview powered by `merman` (with ELK layout)
//! and `merman-export` (native HiDPI PNG rasterization with system CJK fonts).
//!
//! Supports flowcharts/graphs (with ELK orthogonal routing, shapes, diamonds,
//! subgraphs, back-edges, and multi-line labels), sequence diagrams, class
//! diagrams, state diagrams, ER diagrams, pie charts, gantt charts, git graphs,
//! mindmaps, timelines, journey maps, XY charts, and quadrant charts — all
//! without WebView or JS.
//!
//! Empty or syntactically invalid Mermaid blocks return `None` so
//! `prose_view.rs` cleanly keeps the standard syntax-highlighted code card.

use super::{theme::Palette, writer::Writer};
use crate::mermaid_layout::{
    extract_svg_dimensions, mask_non_ascii_sankey_labels, preprocess_mermaid_source,
    refine_mermaid_svg, restore_sankey_labels,
};
use gpui_kit::{
    IntoElement,
    component::{Sizable, scroll::ScrollableElement},
    prelude::*,
    *,
};
use merman::{
    OperationControl, OutlinedSvgRequest, PngRequest, Renderer, SvgRequest,
    theme::{Appearance, BuiltinPreset, ThemeCompiler, ThemePrecedence, ThemeSelection},
};
use merman_export::{NativeFontContext, NativeFontLimits, OutlinedSvgOptions, RasterOptions};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

/// HiDPI scale factor for GPUI Mermaid PNG previews and clipboard exports.
const PREVIEW_PNG_SCALE: f32 = 2.0;

static MERMAN_RENDERER: LazyLock<Renderer> = LazyLock::new(Renderer::new);
static MERMAN_FONT_CTX: OnceLock<Option<NativeFontContext>> = OnceLock::new();

fn merman_font_context() -> Option<&'static NativeFontContext> {
    MERMAN_FONT_CTX
        .get_or_init(|| {
            let mut font_bytes: Vec<Vec<u8>> = Vec::new();

            #[cfg(target_os = "windows")]
            const CANDIDATE_FONTS: &[&str] = &[
                r"C:\Windows\Fonts\msyh.ttc",
                r"C:\Windows\Fonts\simhei.ttf",
                r"C:\Windows\Fonts\segoeui.ttf",
            ];
            #[cfg(target_os = "macos")]
            const CANDIDATE_FONTS: &[&str] = &[
                "/System/Library/Fonts/PingFang.ttc",
                "/System/Library/Fonts/Hiragino Sans GB.ttc",
                "/System/Library/Fonts/HelveticaNeue.ttc",
            ];
            #[cfg(not(any(target_os = "windows", target_os = "macos")))]
            const CANDIDATE_FONTS: &[&str] = &[
                "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            ];

            for path in CANDIDATE_FONTS {
                if let Ok(bytes) = std::fs::read(path)
                    && !bytes.is_empty()
                {
                    font_bytes.push(bytes);
                    break;
                }
            }

            // Always include MarkVerse's bundled Inter font as a guaranteed fallback
            // for headless or minimal environments without OS font collections.
            font_bytes.push(super::INTER_VAR_TTF.to_vec());

            let limits = NativeFontLimits {
                max_bytes: 96 * 1024 * 1024,
                ..NativeFontLimits::default()
            };
            NativeFontContext::from_font_bytes(font_bytes, limits, &OperationControl::default())
                .ok()
        })
        .as_ref()
}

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

fn platform_mermaid_sans_fonts() -> &'static [&'static str] {
    #[cfg(target_os = "windows")]
    {
        &["Microsoft YaHei", "Segoe UI", "Inter", "sans-serif"]
    }
    #[cfg(target_os = "macos")]
    {
        &["PingFang SC", "Hiragino Sans GB", "Inter", "sans-serif"]
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        &[
            "Noto Sans CJK SC",
            "WenQuanYi Micro Hei",
            "Inter",
            "sans-serif",
        ]
    }
}

/// Compile a native Merman Theme v2 `ThemeSelection` directly from MarkVerse's
/// active 16-palette `Palette`, preserving user-authored diagram themes via
/// `ThemePrecedence::Source`.
fn merman_theme_for_palette(p: Palette) -> ThemeSelection {
    let key = PaletteKey::from(p);
    static THEME_CACHE: LazyLock<std::sync::Mutex<HashMap<PaletteKey, ThemeSelection>>> =
        LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

    if let Ok(guard) = THEME_CACHE.lock()
        && let Some(cached) = guard.get(&key)
    {
        return cached.clone();
    }

    let card_bg = card_surface_rgb(p);
    // Restrained editorial color hierarchy driven by the active theme's `accent`:
    // - Ordinary process nodes stay clean and readable on a crisp elevated surface.
    // - Decision diamonds (`surface.emphasis`) get a gentle accent wash so branches
    //   stand out visually from linear steps.
    // - Subgraph containers (`surface.container`) get a soft theme-tinted backdrop.
    // - Borders, connectors, and titles pick up subtle theme hue so all 16 palettes
    //   feel cohesive without loud saturation.
    let node_fill = if p.dark {
        mix_rgb(mix_rgb(p.rail, p.hover, 0.48), p.accent, 0.06)
    } else {
        mix_rgb(p.paper, p.accent, 0.03)
    };
    let emphasis_fill = if p.dark {
        mix_rgb(p.rail, p.accent, 0.22)
    } else {
        mix_rgb(p.paper, p.accent, 0.12)
    };
    let cluster_bg = if p.dark {
        mix_rgb(card_bg, p.accent, 0.10)
    } else {
        mix_rgb(card_bg, p.accent, 0.055)
    };
    let node_border = if p.dark {
        mix_rgb(mix_rgb(p.edge, p.muted, 0.35), p.accent, 0.38)
    } else {
        mix_rgb(mix_rgb(p.edge, p.muted, 0.28), p.accent, 0.34)
    };
    let line_color = if p.dark {
        mix_rgb(mix_rgb(p.muted, p.ink, 0.25), p.accent, 0.30)
    } else {
        mix_rgb(mix_rgb(p.muted, p.ink, 0.20), p.accent, 0.26)
    };
    let guide_color = mix_rgb(p.edge, p.accent, if p.dark { 0.22 } else { 0.18 });
    let title_color = mix_rgb(p.ink, p.accent, if p.dark { 0.32 } else { 0.34 });
    let callout_fill = mix_rgb(p.paper, p.accent, if p.dark { 0.24 } else { 0.11 });
    let appearance = if p.dark {
        Appearance::Dark
    } else {
        Appearance::Light
    };
    let mode_key = if p.dark { "dark" } else { "light" };

    let theme_json = serde_json::json!({
        "schema_version": 2,
        "id": format!("markverse-{}", p.id),
        "name": format!("MarkVerse {}", p.id),
        "description": "MarkVerse editorial palette mapped to Merman Theme v2.",
        "category": "editor",
        "typography": {
            "sans": platform_mermaid_sans_fonts(),
            "mono": ["JetBrains Mono", "Consolas", "monospace"],
            "serif": ["Source Serif 4", "Georgia", "serif"],
            "body_family": "sans",
            "title_family": "sans",
            "code_family": "mono",
            "base_size_px": 13.5,
            "title_weight": 600,
            "label_weight": 500
        },
        "form": {
            "density": "balanced",
            "radius": 6,
            "container_radius": 8,
            "stroke_width": 1.35,
            "connector_width": 1.45,
            "edge_style": "orthogonal",
            "marker_style": "classic",
            "edge_label_bg": "auto"
        },
        "appearances": {
            mode_key: {
                "seed": {
                    "canvas": rgb_hex(card_bg),
                    "surface": rgb_hex(node_fill),
                    "ink": rgb_hex(p.ink),
                    "accent": rgb_hex(p.accent),
                    "callout": rgb_hex(callout_fill)
                },
                "roles": {
                    "surface.container": rgb_hex(cluster_bg),
                    "surface.emphasis": rgb_hex(emphasis_fill),
                    "stroke.border": rgb_hex(node_border),
                    "stroke.connector": rgb_hex(line_color),
                    "stroke.guide": rgb_hex(guide_color),
                    "text.muted": rgb_hex(p.muted),
                    "text.title": rgb_hex(title_color),
                    "text.callout": rgb_hex(p.ink)
                }
            }
        }
    });

    let selection = serde_json::to_vec(&theme_json)
        .ok()
        .and_then(|bytes| {
            ThemeCompiler::new()
                .compile_json(&bytes, Some(appearance))
                .ok()
        })
        .map(ThemeSelection::compiled)
        .unwrap_or_else(|| ThemeSelection::preset(BuiltinPreset::Paper, Some(appearance)))
        .with_precedence(ThemePrecedence::Source);

    if let Ok(mut guard) = THEME_CACHE.lock() {
        guard.insert(key, selection.clone());
    }
    selection
}

/// Read pixel `(width, height)` from a PNG IHDR chunk without decoding pixels.
fn png_dimensions(bytes: &[u8]) -> Option<(f32, f32)> {
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 24 || &bytes[0..8] != PNG_SIG || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]) as f32;
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]) as f32;
    if w > 1.0 && h > 1.0 {
        Some((w, h))
    } else {
        None
    }
}

fn rasterize_svg_via_gpui_png(svg: &str, matte: Option<u32>) -> Option<(Vec<u8>, f32, f32)> {
    let renderer = gpui_kit::SvgRenderer::new(Arc::new(super::assets::Assets));
    let img = renderer
        .render_single_frame(svg.as_bytes(), PREVIEW_PNG_SCALE)
        .ok()?;
    let sz = img.size(0);
    let w = i32::from(sz.width).max(1) as u32;
    let h = i32::from(sz.height).max(1) as u32;
    let bgra = img.as_bytes(0)?;

    let mut rgba = Vec::with_capacity(bgra.len());
    if let Some(bg) = matte {
        let bg_r = (bg >> 16) & 0xFF;
        let bg_g = (bg >> 8) & 0xFF;
        let bg_b = bg & 0xFF;
        for &[b, g, r, a] in bgra.as_chunks::<4>().0 {
            let alpha = a as u32;
            let inv = 255 - alpha;
            let out_r = ((r as u32 * alpha + bg_r * inv) / 255) as u8;
            let out_g = ((g as u32 * alpha + bg_g * inv) / 255) as u8;
            let out_b = ((b as u32 * alpha + bg_b * inv) / 255) as u8;
            rgba.extend_from_slice(&[out_r, out_g, out_b, 255]);
        }
    } else {
        for &[b, g, r, a] in bgra.as_chunks::<4>().0 {
            rgba.extend_from_slice(&[r, g, b, a]);
        }
    }

    let buf = image::RgbaImage::from_raw(w, h, rgba)?;
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(buf)
        .write_to(&mut png, image::ImageFormat::Png)
        .ok()?;
    Some((
        png.into_inner(),
        w as f32 / PREVIEW_PNG_SCALE,
        h as f32 / PREVIEW_PNG_SCALE,
    ))
}

fn render_mermaid_png_inner(
    source: &str,
    p: Palette,
    matte: Option<u32>,
) -> Option<(Vec<u8>, f32, f32)> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some((masked, map)) = mask_non_ascii_sankey_labels(trimmed) {
        let theme = merman_theme_for_palette(p);
        let output = MERMAN_RENDERER
            .render_svg_with(
                &masked,
                SvgRequest::default().with_native_theme(theme),
                OperationControl::default(),
            )
            .ok()?;
        let svg = restore_sankey_labels(output.svg().to_owned(), &map);
        return rasterize_svg_via_gpui_png(&svg, matte);
    }

    let font_ctx = merman_font_context()?;

    let cleaned = preprocess_mermaid_source(trimmed);
    let theme = merman_theme_for_palette(p);

    let make_req = || {
        let svg_req = SvgRequest::default().with_native_theme(theme.clone());
        let mut raster = RasterOptions::default().with_font_context(font_ctx.clone());
        raster.scale = PREVIEW_PNG_SCALE;
        raster.matte = matte.map(rgb_hex);
        PngRequest::default().with_svg(svg_req).with_options(raster)
    };

    let output = MERMAN_RENDERER
        .render_png_with(&cleaned, make_req(), OperationControl::default())
        .or_else(|_| {
            MERMAN_RENDERER.render_png_with(trimmed, make_req(), OperationControl::default())
        })
        .ok()?;

    let png_bytes = output.bytes().to_vec();
    let (px_w, px_h) = png_dimensions(&png_bytes)?;
    let logical_w = px_w / PREVIEW_PNG_SCALE;
    let logical_h = px_h / PREVIEW_PNG_SCALE;
    if !logical_w.is_finite() || !logical_h.is_finite() || logical_w <= 1.0 || logical_h <= 1.0 {
        return None;
    }
    Some((png_bytes, logical_w, logical_h))
}

/// Return a concise syntax error message if `source` is non-empty and fails
/// Mermaid parsing/rendering, so the code block can display a friendly inline
/// hint instead of silently falling back with no feedback.
///
/// Results are cached by source hash so repeated UI repaints while editing
/// surrounding prose or navigating the document never re-run Merman's parser.
pub(crate) fn mermaid_syntax_error(source: &str) -> Option<String> {
    type SyntaxCacheMap = HashMap<u64, (String, Option<String>)>;
    const MAX_SYNTAX_CACHE: usize = 64;
    static SYNTAX_CACHE: LazyLock<Mutex<SyntaxCacheMap>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));

    let trimmed = source.trim();
    if trimmed.is_empty() {
        return None;
    }

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    trimmed.hash(&mut hasher);
    let key = hasher.finish();

    if let Ok(guard) = SYNTAX_CACHE.lock()
        && let Some((cached_src, cached_err)) = guard.get(&key)
        && cached_src == trimmed
    {
        return cached_err.clone();
    }

    let candidate = mask_non_ascii_sankey_labels(trimmed)
        .map(|(masked, _)| masked)
        .unwrap_or_else(|| preprocess_mermaid_source(trimmed));
    let result = match MERMAN_RENDERER
        .render_svg(&candidate)
        .or_else(|_| MERMAN_RENDERER.render_svg(trimmed))
    {
        Ok(_) => None,
        Err(e) => {
            let one_line: String = e
                .to_string()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let mut out = String::new();
            for ch in one_line.chars().take(180) {
                out.push(ch);
            }
            if one_line.chars().count() > 180 {
                out.push('…');
            }
            Some(out)
        }
    };

    if let Ok(mut guard) = SYNTAX_CACHE.lock() {
        if guard.len() >= MAX_SYNTAX_CACHE && !guard.contains_key(&key) {
            guard.clear();
        }
        guard.insert(key, (trimmed.to_owned(), result.clone()));
    }
    result
}

/// Compile a Mermaid source block into a themed SVG string and natural dimensions
/// for HTML/PDF export and browser-based renderers.
pub(super) fn render_mermaid_svg(source: &str, p: Palette) -> Option<(String, f32, f32)> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return None;
    }

    let sankey_masked = mask_non_ascii_sankey_labels(trimmed);
    let cleaned = sankey_masked
        .as_ref()
        .map(|(m, _)| m.clone())
        .unwrap_or_else(|| preprocess_mermaid_source(trimmed));
    let theme = merman_theme_for_palette(p);
    let make_req = || SvgRequest::default().with_native_theme(theme.clone());

    let output = MERMAN_RENDERER
        .render_svg_with(&cleaned, make_req(), OperationControl::default())
        .or_else(|_| {
            MERMAN_RENDERER.render_svg_with(trimmed, make_req(), OperationControl::default())
        })
        .ok()?;
    let raw_svg = output.svg().to_owned();
    let restored = match &sankey_masked {
        Some((_, map)) => restore_sankey_labels(raw_svg, map),
        None => raw_svg,
    };
    let svg = refine_mermaid_svg(restored);
    if !svg.contains("<svg") {
        return None;
    }
    let (w, h) = extract_svg_dimensions(&svg).unwrap_or((600.0, 400.0));
    if !w.is_finite() || !h.is_finite() || w <= 1.0 || h <= 1.0 {
        return None;
    }
    Some((svg, w, h))
}

/// Compile a Mermaid source block into a sanitizer-safe, pure-vector SVG for
/// HTML, PDF, and Long Image export.
///
/// Uses Merman's `outlined-svg` pipeline with native CJK/Latin fonts so
/// `<foreignObject>` HTML labels (flowcharts, class, state, ER, mindmaps, etc.)
/// are converted into crisp vector `<path>` glyphs that survive
/// [`crate::export::sanitize_mermaid_svg`] without losing any text or requiring
/// `<foreignObject>` in exported HTML.
pub(super) fn render_mermaid_export_svg(source: &str, p: Palette) -> Option<String> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Chinese sankey-beta uses pure SVG `<text>` elements (no `<foreignObject>`).
    if mask_non_ascii_sankey_labels(trimmed).is_some() {
        return render_mermaid_svg(trimmed, p).map(|(svg, _, _)| svg);
    }

    if let Some(font_ctx) = merman_font_context() {
        let cleaned = preprocess_mermaid_source(trimmed);
        let theme = merman_theme_for_palette(p);
        let paper_bg = merman::theme::Color::rgba(
            ((p.paper >> 16) & 0xFF) as u8,
            ((p.paper >> 8) & 0xFF) as u8,
            (p.paper & 0xFF) as u8,
            255,
        );
        let make_req = || {
            let svg_req = SvgRequest::default()
                .with_native_theme(theme.clone())
                .with_background(paper_bg);
            let opts = OutlinedSvgOptions::default().with_font_context(font_ctx.clone());
            OutlinedSvgRequest::default()
                .with_svg(svg_req)
                .with_options(opts)
        };
        if let Ok(output) = MERMAN_RENDERER
            .render_outlined_svg_with(&cleaned, make_req(), OperationControl::default())
            .or_else(|_| {
                MERMAN_RENDERER.render_outlined_svg_with(
                    trimmed,
                    make_req(),
                    OperationControl::default(),
                )
            })
        {
            let svg = refine_mermaid_svg(output.svg().to_owned());
            if svg.contains("<svg") {
                return Some(svg);
            }
        }
    }

    render_mermaid_svg(trimmed, p).map(|(svg, _, _)| svg)
}

/// Rasterize a Mermaid diagram into a crisp 2× HiDPI PNG on a solid themed background
/// so it can be copied directly to the OS image clipboard and pasted into chat/doc apps.
pub(super) fn rasterize_mermaid_png(source: &str, p: Palette) -> Option<Vec<u8>> {
    render_mermaid_png_inner(source, p, Some(card_surface_rgb(p))).map(|(bytes, _, _)| bytes)
}

struct MermaidCacheEntry {
    source: String,
    palette: PaletteKey,
    rendered: Option<RenderedMermaidSvg>,
    last_used: u64,
}

#[derive(Default)]
struct MermaidCacheState {
    entries: HashMap<u64, MermaidCacheEntry>,
    latest_by_source: HashMap<u64, (String, RenderedMermaidSvg)>,
    in_flight: HashSet<u64>,
    tick: u64,
}

static MERMAID_CACHE: LazyLock<Mutex<MermaidCacheState>> =
    LazyLock::new(|| Mutex::new(MermaidCacheState::default()));

const MERMAID_CACHE_MAX_ENTRIES: usize = 256;
const MERMAID_LATEST_MAX_ENTRIES: usize = 128;

fn mermaid_cache_keys(source: &str, palette_key: PaletteKey) -> (u64, u64) {
    let mut sh = std::collections::hash_map::DefaultHasher::new();
    source.hash(&mut sh);
    let src_hash = sh.finish();

    let mut kh = std::collections::hash_map::DefaultHasher::new();
    source.hash(&mut kh);
    palette_key.hash(&mut kh);
    (kh.finish(), src_hash)
}

fn render_mermaid_for_cache(source: &str, p: Palette) -> Option<RenderedMermaidSvg> {
    render_mermaid_png_inner(source, p, Some(card_surface_rgb(p))).map(
        |(png_bytes, width, height)| RenderedMermaidSvg {
            image: Arc::new(Image::from_bytes(ImageFormat::Png, png_bytes)),
            width,
            height,
        },
    )
}

fn store_mermaid_cache_entry(
    key: u64,
    src_hash: u64,
    source: String,
    palette: PaletteKey,
    rendered: Option<RenderedMermaidSvg>,
) {
    let Ok(mut state) = MERMAID_CACHE.lock() else {
        return;
    };
    state.in_flight.remove(&key);
    state.tick = state.tick.wrapping_add(1);
    let tick = state.tick;

    if let Some(valid) = &rendered {
        if state.latest_by_source.len() >= MERMAID_LATEST_MAX_ENTRIES
            && !state.latest_by_source.contains_key(&src_hash)
        {
            state.latest_by_source.clear();
        }
        state
            .latest_by_source
            .insert(src_hash, (source.clone(), valid.clone()));
    }

    if state.entries.len() >= MERMAID_CACHE_MAX_ENTRIES && !state.entries.contains_key(&key) {
        // Evict the oldest quarter of entries rather than clearing the whole cache.
        let mut by_age: Vec<(u64, u64)> = state
            .entries
            .iter()
            .map(|(&k, v)| (k, v.last_used))
            .collect();
        by_age.sort_unstable_by_key(|&(_, age)| age);
        for (evict_k, _) in by_age.into_iter().take(MERMAID_CACHE_MAX_ENTRIES / 4) {
            state.entries.remove(&evict_k);
        }
    }

    state.entries.insert(
        key,
        MermaidCacheEntry {
            source,
            palette,
            rendered,
            last_used: tick,
        },
    );
}

enum MermaidLookup {
    Ready(Option<RenderedMermaidSvg>),
    Pending(Option<RenderedMermaidSvg>),
}

/// Non-blocking cache lookup for document rendering: returns immediately on hit,
/// or schedules Merman rendering on GPUI's background thread pool while keeping
/// the previous theme's diagram visible (stale-while-revalidate) so switching
/// themes never freezes the UI thread.
fn lookup_or_schedule_mermaid(source: &str, p: Palette, cx: &mut Context<Writer>) -> MermaidLookup {
    let palette_key = PaletteKey::from(p);
    let (key, src_hash) = mermaid_cache_keys(source, palette_key);

    let (stale, should_spawn) = {
        let Ok(mut state) = MERMAID_CACHE.lock() else {
            return MermaidLookup::Ready(render_mermaid_for_cache(source, p));
        };
        if let Some(entry) = state.entries.get_mut(&key)
            && entry.source == source
            && entry.palette == palette_key
        {
            let rendered = entry.rendered.clone();
            state.tick = state.tick.wrapping_add(1);
            let tick = state.tick;
            if let Some(entry) = state.entries.get_mut(&key) {
                entry.last_used = tick;
            }
            return MermaidLookup::Ready(rendered);
        }

        let stale = state
            .latest_by_source
            .get(&src_hash)
            .and_then(|(s, img)| (s == source).then(|| img.clone()));
        let should_spawn = state.in_flight.insert(key);
        (stale, should_spawn)
    };

    if should_spawn {
        let src_for_worker = source.to_owned();
        let src_for_store = source.to_owned();
        cx.spawn(async move |this, cx| {
            let rendered = cx
                .background_executor()
                .spawn(async move { render_mermaid_for_cache(&src_for_worker, p) })
                .await;
            store_mermaid_cache_entry(key, src_hash, src_for_store, palette_key, rendered);
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    MermaidLookup::Pending(stale)
}

pub(super) fn cached_render_mermaid(
    source: &str,
    p: Palette,
    _selected: bool,
) -> Option<RenderedMermaidSvg> {
    let palette_key = PaletteKey::from(p);
    let (key, src_hash) = mermaid_cache_keys(source, palette_key);

    if let Ok(mut state) = MERMAID_CACHE.lock()
        && let Some(entry) = state.entries.get_mut(&key)
        && entry.source == source
        && entry.palette == palette_key
    {
        let rendered = entry.rendered.clone();
        state.tick = state.tick.wrapping_add(1);
        let tick = state.tick;
        if let Some(entry) = state.entries.get_mut(&key) {
            entry.last_used = tick;
        }
        return rendered;
    }

    let rendered = render_mermaid_for_cache(source, p);
    store_mermaid_cache_entry(
        key,
        src_hash,
        source.to_owned(),
        palette_key,
        rendered.clone(),
    );
    rendered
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

/// Render a Mermaid diagram natively in GPUI using pure-Rust Merman + ELK
/// layout and 2× HiDPI PNG rasterization, returning `None` for empty/invalid blocks.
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
    let card_bg = card_surface_rgb(p);
    let rendered = match lookup_or_schedule_mermaid(source, p, cx) {
        MermaidLookup::Ready(Some(r)) | MermaidLookup::Pending(Some(r)) => r,
        MermaidLookup::Ready(None) => return None,
        MermaidLookup::Pending(None) => {
            return Some(
                div()
                    .id(("mermaid-loading", node_pos))
                    .w_full()
                    .h(px(120.))
                    .my(px(10.))
                    .rounded(px(8.))
                    .bg(rgb(card_bg))
                    .border_1()
                    .border_color(Hsla {
                        a: 0.42,
                        ..rgb(p.edge).into()
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .text_color(rgb(p.muted))
                    .child("Mermaid…")
                    .into_any_element(),
            );
        }
    };
    let group_id = SharedString::from(format!("mermaid-preview-{node_pos}"));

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
                    .border_color(if is_card_selected || selected {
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

        let (sakura_svg, _, _) =
            render_mermaid_svg(chinese_flow, THEME_FAMILIES[5].light).expect("sakura flowchart");
        assert_ne!(
            svg, sakura_svg,
            "paper and sakura palettes should produce distinct themed SVGs"
        );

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

        // Export SVG must outline `<foreignObject>` HTML labels into pure vector `<path>`s
        // so `sanitize_mermaid_svg` preserves every node/edge label in HTML/PDF/Long-Image exports.
        let export_svg = super::render_mermaid_export_svg(chinese_flow, light)
            .expect("outlined export flowchart");
        let sanitized = crate::export::sanitize_mermaid_svg(&export_svg);
        assert!(sanitized.contains("<svg"));
        assert!(
            !sanitized.to_ascii_lowercase().contains("<foreignobject"),
            "export SVG must not contain <foreignObject>"
        );
        assert!(
            sanitized.matches("<path").count() > 20,
            "outlined export SVG should contain vector glyph paths after sanitization"
        );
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
    fn rasterizes_mermaid_via_merman_for_all_16_themes() {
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
        let sankey_diag = r#"sankey-beta

"GitHub访问","下载安装包",65
"GitHub访问","仅浏览离开",35
"下载安装包","日常写作留存",48
"下载安装包","试用后流失",17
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
            ("sankey-paper-light", sankey_diag, THEME_FAMILIES[0].light),
            ("flow-complex-light", complex_flow, THEME_FAMILIES[0].light),
            (
                "flow-lr-light",
                "flowchart LR\n  A[写作画布] -->|编辑块| B(块级拼接引擎)\n  B --> C{有改动?}\n  C -->|是| D[重写该块]\n  C -->|否| E[字节原样写回]\n",
                THEME_FAMILIES[0].light,
            ),
        ];

        for (name, src, pal) in samples {
            let (png, w, h) =
                super::render_mermaid_png_inner(src, pal, Some(super::card_surface_rgb(pal)))
                    .unwrap_or_else(|| panic!("merman png failed for {name}"));
            assert!(w > 80.0 && h > 60.0, "{name} logical size {w}x{h}");

            if let Some(dir) = &dump_dir {
                std::fs::write(dir.join(format!("{name}.png")), &png).expect("save png");
            }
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

        let (svg, _, _) = super::render_mermaid_svg(src, THEME_FAMILIES[0].light)
            .expect("visitor flowchart svg should render");
        assert!(
            !svg.contains("&quot;是&quot;")
                && !svg.contains("&quot;否&quot;")
                && !svg.contains("&quot;驳回或终止&quot;"),
            "quoted pipe edge labels must have outer quotes stripped"
        );
        let (png, w, h) = super::render_mermaid_png_inner(
            src,
            THEME_FAMILIES[0].light,
            Some(super::card_surface_rgb(THEME_FAMILIES[0].light)),
        )
        .expect("visitor flowchart png should render");
        assert!(w > 200.0 && h > 500.0, "unexpected dims {w}x{h}");
        if let Ok(dir) = std::env::var("MERMAID_DUMP_DIR") {
            let dir = std::path::PathBuf::from(dir);
            let _ = std::fs::create_dir_all(&dir);
            std::fs::write(dir.join("visitor-flowchart.png"), &png)
                .expect("save visitor flowchart png");
        }
    }
}
