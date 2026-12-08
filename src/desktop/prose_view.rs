//! Native GPUI recursive block-tree renderer for MarkVerse's ProseMirror engine.
//!
//! Renders the live [`crate::rich_editor::model::Node`] tree directly into
//! GPUI elements (real persistent table grids with in-cell editing, rounded
//! syntax-highlighted code cards with line numbers, GitHub Callouts, nested
//! lists & interactive task checkboxes, inline images, horizontal rules, and
//! hover block controls) while sharing one unified [`ProseLayout`] for
//! cross-block selection, caret placement, IME geometry, and vertical navigation.

use super::assets::icon;
use super::controls::IconButton;
use super::theme::Palette;
use super::ui::{ButtonScale, ButtonTone, FeedbackTone, UiButton, UiInlineNotice};
use super::writer::{Changed, Writer};
use crate::ai::{GhostInkSession, InlineAiAction, InlineAiPhase, InlineAiSession};
use crate::media::RemoteImageState;
use crate::rich_editor::model::{Node, utf16_len};
use gpui_kit::{
    base::motion::{Presence, Transition},
    component::{
        ActiveTheme, Selectable, Sizable,
        button::{Button, ButtonVariants},
        color_picker::ColorPicker,
    },
    prelude::*,
    *,
};
use serde_json::{Value, json};
use std::{cell::RefCell, ops::Range, rc::Rc, time::Duration};

/// Measured layout entry for one rendered ProseMirror textblock (paragraph,
/// heading, code block, or paragraph inside a table cell / list item).
#[derive(Clone)]
pub(super) struct TextBlockLayout {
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
pub(super) enum PillKind {
    Code,
    Highlight,
    Math,
    BgColor(u32),
}

#[derive(Clone)]
pub(super) struct ShapedSegment {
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
pub(super) struct BlockDrag {
    pub from_index: usize,
    pub start_pos: Point<Pixels>,
    pub current_pos: Point<Pixels>,
    pub dragging: bool,
    pub preview: String,
    pub drop_before: usize,
}

/// Above this top-level block count, `render_prose_canvas` activates viewport virtualization
/// (rendering only the visible window + generous overscan with measured/estimated spacers).
pub(super) const VIRTUALIZE_THRESHOLD: usize = 140;

/// Shared layout geometry collected during `prepaint` across all rendered
/// `TextBlockElement`s in the current frame.
#[derive(Default)]
pub(super) struct ProseLayout {
    pub blocks: Vec<TextBlockLayout>,
    pub top_blocks: Vec<(usize, Bounds<Pixels>)>,
    /// Persistent per-top-level-block height cache (in px) for large-document virtualization.
    pub measured_heights: Vec<f32>,
    /// Frame-local `(block_index, min_top, max_bottom)` spans so multi-unit lists accumulate cleanly.
    frame_block_spans: Vec<(usize, f32, f32)>,
    pub cached_metrics: (f32, f32),
    pub total_blocks: usize,
    pub last_virtual_scroll_y: f32,
}

impl ProseLayout {
    pub fn clear(&mut self) {
        self.blocks.clear();
        self.top_blocks.clear();
        self.frame_block_spans.clear();
    }

    pub fn is_virtualized(&self) -> bool {
        self.total_blocks > VIRTUALIZE_THRESHOLD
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

    /// Whether `pt` directly lands inside any rendered textblock's bounding box.
    pub fn hit_test_block(&self, pt: Point<Pixels>) -> bool {
        self.blocks.iter().any(|b| b.bounds.contains(&pt))
    }

    /// Map a window-space pointer coordinate to the nearest ProseMirror UTF-16 position.
    pub fn pos_at(&self, pt: Point<Pixels>) -> Option<usize> {
        self.pos_at_with_affinity(pt).map(|(pos, _)| pos)
    }

    /// Map a window-space pointer coordinate to `(pos, caret_downstream)`.
    ///
    /// At a soft-wrap boundary (where visual line `k` ends and line `k + 1`
    /// starts at the same byte offset), `caret_downstream = true` places the
    /// caret at the start of line `k + 1`, while `false` places it at the end
    /// of line `k`.
    pub fn pos_at_with_affinity(&self, pt: Point<Pixels>) -> Option<(usize, bool)> {
        if self.blocks.is_empty() {
            return None;
        }
        // Prefer an exact bounding-box hit (crucial for multi-column table cells!)
        let best = self
            .blocks
            .iter()
            .find(|b| b.bounds.contains(&pt))
            .or_else(|| {
                self.blocks.iter().min_by(|a, b| {
                    let da = dist_to_bounds(pt, a.bounds);
                    let db = dist_to_bounds(pt, b.bounds);
                    da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                })
            })?;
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
        // Probe vertically in small increments to smoothly cross block margins
        for mult in 1..=12 {
            let dy = step * (mult as f32 * 0.85);
            let probe_y = if down {
                caret.bottom() + dy * 0.65
            } else {
                caret.top() - dy * 0.65
            };
            if let Some((candidate, cand_downstream)) =
                self.pos_at_with_affinity(point(preferred_x, probe_y))
                && (candidate != pos || cand_downstream != downstream)
                && let Some(c_bounds) = self.caret_bounds_with_affinity(candidate, cand_downstream)
            {
                let moved = if down {
                    c_bounds.top() > caret.top() + px(2.)
                } else {
                    c_bounds.top() + px(2.) < caret.top()
                };
                if moved {
                    return Some((candidate, cand_downstream));
                }
            }
        }
        None
    }
}

fn caret_position_for_index(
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

fn u16_to_byte(text: &str, u16_offset: usize) -> usize {
    let mut acc = 0usize;
    for (byte_i, ch) in text.char_indices() {
        if acc >= u16_offset {
            return byte_i;
        }
        acc += ch.len_utf16();
    }
    text.len()
}

/// Custom GPUI Element that shapes, lays out, and paints a single ProseMirror
/// textblock (paragraph, heading, code block, or cell paragraph) with exact
/// mark styling, syntect code tokens, selection highlights, IME underline, and caret.
struct TextBlockElement {
    writer: Entity<Writer>,
    layout: Rc<RefCell<ProseLayout>>,
    content_start: usize,
    content_end: usize,
    text: String,
    runs_spec: Vec<StyledSpan>,
    placeholder: Option<SharedString>,
    font_size: Pixels,
    line_height: Pixels,
    base_weight: FontWeight,
    is_code: bool,
    soft_wrap: bool,
    dimmed: bool,
    align: TextAlign,
    text_color: Hsla,
}

#[derive(Clone)]
struct StyledSpan {
    len: usize,
    bold: bool,
    italic: bool,
    strike: bool,
    underline: bool,
    code: bool,
    math: bool,
    math_delim: bool,
    highlight: bool,
    link: bool,
    color_override: Option<u32>,
    bg_override: Option<u32>,
}

impl Element for TextBlockElement {
    type RequestLayoutState = Rc<RefCell<Vec<ShapedSegment>>>;
    type PrepaintState = Vec<ShapedSegment>;

    fn id(&self) -> Option<ElementId> {
        Some(("pm-tb", self.content_start).into())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let segs_out = Rc::new(RefCell::new(Vec::new()));
        let out_clone = segs_out.clone();
        let text = self.text.clone();
        let runs_spec = self.runs_spec.clone();
        let placeholder = self.placeholder.clone();
        let font_size = self.font_size;
        let line_height = self.line_height;
        let base_weight = self.base_weight;
        let is_code = self.is_code;
        let soft_wrap = self.soft_wrap;
        let dimmed = self.dimmed;
        let text_color = self.text_color;
        let view = self.writer.read(cx);
        let p = view.palette;
        let prose_font = view.prose_font;
        let effective_prose_font =
            if view.serif && prose_font == crate::preferences::ProseFont::System {
                crate::preferences::ProseFont::Serif
            } else {
                prose_font
            };
        let prose_family = super::theme::resolve_prose_font(
            effective_prose_font,
            &view.prose_font_family,
            &view.code_font_family,
            cx,
        );
        let prose_fallbacks = super::theme::prose_font_fallbacks(effective_prose_font, cx);
        let code_fallbacks =
            super::theme::prose_font_fallbacks(crate::preferences::ProseFont::Mono, cx);
        let mono_font = super::theme::resolve_code_font(&view.code_font_family, cx);

        let mut style = Style::default();
        if is_code && !soft_wrap {
            // Leave width Auto so Taffy honors the measured `max_line_w` inside
            // `.overflow_x_scroll()`, while still filling at least 100% width.
            style.min_size.width = relative(1.).into();
        } else {
            style.size.width = relative(1.).into();
            style.min_size.width = px(0.).into();
        }

        let id = window.request_measured_layout(style, move |known, available, window, _| {
            let width = known
                .width
                .unwrap_or_else(|| match available.width {
                    AvailableSpace::Definite(w) => w,
                    AvailableSpace::MinContent => px(24.),
                    AvailableSpace::MaxContent => px(640.),
                })
                .max(px(24.));
            let wrap_width = if is_code && !soft_wrap {
                None
            } else {
                Some(width)
            };

            let base_family = if is_code {
                mono_font.clone()
            } else {
                prose_family.clone()
            };
            let mut base_font = font(base_family);
            base_font.weight = base_weight;
            base_font.fallbacks = if is_code {
                code_fallbacks.clone()
            } else {
                prose_fallbacks.clone()
            };

            let mut segments = Vec::new();
            let mut top = px(0.);
            let mut max_line_w = width;

            if text.is_empty() {
                let shown = placeholder.clone().unwrap_or_else(|| " ".into());
                let mut ph_color: Hsla = rgb(p.muted).into();
                ph_color.a = if dimmed { 0.18 } else { 0.45 };
                let run = TextRun {
                    len: shown.len(),
                    font: base_font,
                    color: ph_color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                if let Ok(lines) =
                    window
                        .text_system()
                        .shape_text(shown, font_size, &[run], wrap_width, None)
                    && let Some(shape) = lines.into_iter().next()
                {
                    let h = shape.size(line_height).height.max(line_height);
                    segments.push(ShapedSegment {
                        byte_range: 0..0,
                        u16_range: 0..0,
                        pills: Vec::new(),
                        shape: Rc::new(shape),
                        origin: point(px(0.), top),
                        height: h,
                    });
                    top += h;
                }
            } else {
                // Split by hard newlines (important for codeBlock lines & hardBreaks)
                let mut byte_cursor = 0usize;
                let mut u16_cursor = 0usize;
                let mut span_idx = 0usize;
                let mut span_consumed = 0usize;

                for line in text.split('\n') {
                    let line_bytes = line.len();
                    let line_u16 = utf16_len(line);
                    let mut line_runs = Vec::new();
                    let mut line_pills: Vec<(Range<usize>, PillKind)> = Vec::new();
                    let mut remaining = line_bytes;
                    let mut line_off = 0usize;

                    while remaining > 0 && span_idx < runs_spec.len() {
                        let sp = &runs_spec[span_idx];
                        let avail = sp.len.saturating_sub(span_consumed);
                        if avail == 0 {
                            span_idx += 1;
                            span_consumed = 0;
                            continue;
                        }
                        let take = remaining.min(avail);
                        let mut r_font = if sp.code {
                            let mut cf = font(mono_font.clone());
                            cf.fallbacks = code_fallbacks.clone();
                            cf
                        } else {
                            base_font.clone()
                        };
                        if sp.bold {
                            r_font.weight = FontWeight::BOLD;
                        }
                        if sp.italic {
                            r_font.style = FontStyle::Italic;
                        }
                        if sp.math {
                            r_font = font(mono_font.clone());
                            r_font.fallbacks = code_fallbacks.clone();
                            r_font.style = FontStyle::Italic;
                        }
                        let mut color: Hsla = if let Some(rgb_val) = sp.color_override {
                            rgb(rgb_val).into()
                        } else if sp.math_delim {
                            Hsla {
                                a: if dimmed { 0.14 } else { 0.36 },
                                ..rgb(p.accent).into()
                            }
                        } else if sp.math || sp.link {
                            rgb(p.accent).into()
                        } else if sp.code {
                            rgb(p.heading_ink()).into()
                        } else if sp.bold {
                            Hsla {
                                a: text_color.a,
                                ..rgb(p.heading_ink()).into()
                            }
                        } else {
                            text_color
                        };
                        if dimmed {
                            color.a *= 0.26;
                        }
                        // Record compact rounded pill ranges (painted at glyph height in `paint()`,
                        // avoiding ugly full-line-height rectangles from TextRun::background_color)
                        if let Some(bg_hex) = sp.bg_override {
                            if let Some((last_r, kind)) = line_pills.last_mut()
                                && *kind == PillKind::BgColor(bg_hex)
                                && last_r.end == line_off
                            {
                                last_r.end = line_off + take;
                            } else {
                                line_pills
                                    .push((line_off..line_off + take, PillKind::BgColor(bg_hex)));
                            }
                        } else if sp.math {
                            if let Some((last_r, kind)) = line_pills.last_mut()
                                && *kind == PillKind::Math
                                && last_r.end == line_off
                            {
                                last_r.end = line_off + take;
                            } else {
                                line_pills.push((line_off..line_off + take, PillKind::Math));
                            }
                        } else if sp.highlight {
                            if let Some((last_r, kind)) = line_pills.last_mut()
                                && *kind == PillKind::Highlight
                                && last_r.end == line_off
                            {
                                last_r.end = line_off + take;
                            } else {
                                line_pills.push((line_off..line_off + take, PillKind::Highlight));
                            }
                        } else if sp.code {
                            if let Some((last_r, kind)) = line_pills.last_mut()
                                && *kind == PillKind::Code
                                && last_r.end == line_off
                            {
                                last_r.end = line_off + take;
                            } else {
                                line_pills.push((line_off..line_off + take, PillKind::Code));
                            }
                        }
                        let underline = if sp.link {
                            Some(UnderlineStyle {
                                thickness: px(1.),
                                color: Some(Hsla {
                                    a: if dimmed { 0.18 } else { 0.55 },
                                    ..rgb(p.accent).into()
                                }),
                                wavy: false,
                            })
                        } else if sp.underline {
                            Some(UnderlineStyle {
                                thickness: px(1.),
                                color: Some(color),
                                wavy: false,
                            })
                        } else {
                            None
                        };
                        let strikethrough = if sp.strike {
                            Some(StrikethroughStyle {
                                thickness: px(1.),
                                color: Some(color),
                            })
                        } else {
                            None
                        };
                        line_runs.push(TextRun {
                            len: take,
                            font: r_font,
                            color,
                            background_color: None,
                            underline,
                            strikethrough,
                        });
                        remaining -= take;
                        line_off += take;
                        span_consumed += take;
                        if span_consumed >= sp.len {
                            span_idx += 1;
                            span_consumed = 0;
                        }
                    }

                    // Advance past the '\n' byte in runs_spec if present
                    let shown: SharedString = if line.is_empty() {
                        let mut c = text_color;
                        if dimmed {
                            c.a *= 0.26;
                        }
                        line_runs.clear();
                        line_runs.push(TextRun {
                            len: 1,
                            font: base_font.clone(),
                            color: c,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        });
                        " ".into()
                    } else {
                        line.to_owned().into()
                    };

                    if let Ok(shaped_lines) = window
                        .text_system()
                        .shape_text(shown, font_size, &line_runs, wrap_width, None)
                    {
                        for shape in shaped_lines {
                            let sz = shape.size(line_height);
                            let h = sz.height.max(line_height);
                            if is_code {
                                max_line_w = max_line_w.max(sz.width + px(16.));
                            }
                            segments.push(ShapedSegment {
                                byte_range: byte_cursor..byte_cursor + line_bytes,
                                u16_range: u16_cursor..u16_cursor + line_u16,
                                pills: std::mem::take(&mut line_pills),
                                shape: Rc::new(shape),
                                origin: point(px(0.), top),
                                height: h,
                            });
                            top += h;
                        }
                    }

                    // Consume the '\n' in runs_spec
                    let mut nl_skip = 1usize;
                    while nl_skip > 0 && span_idx < runs_spec.len() {
                        let avail = runs_spec[span_idx].len.saturating_sub(span_consumed);
                        if avail == 0 {
                            span_idx += 1;
                            span_consumed = 0;
                        } else {
                            let take = nl_skip.min(avail);
                            nl_skip -= take;
                            span_consumed += take;
                            if span_consumed >= runs_spec[span_idx].len {
                                span_idx += 1;
                                span_consumed = 0;
                            }
                        }
                    }
                    byte_cursor += line_bytes + 1;
                    u16_cursor += line_u16 + 1;
                }
            }

            *out_clone.borrow_mut() = segments;
            size(
                if is_code && !soft_wrap {
                    max_line_w
                } else {
                    width
                },
                top.max(line_height),
            )
        });
        (id, segs_out)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        _: &mut Window,
        _: &mut App,
    ) -> Vec<ShapedSegment> {
        let mut segs = state.borrow().clone();
        for seg in &mut segs {
            seg.origin += bounds.origin;
        }
        self.layout.borrow_mut().push(TextBlockLayout {
            content_start: self.content_start,
            content_end: self.content_end,
            text: self.text.clone(),
            lines: segs.clone(),
            bounds,
            font_size: self.font_size,
            line_height: self.line_height,
        });
        segs
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        segs: &mut Vec<ShapedSegment>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let writer = self.writer.read(cx);
        let p = writer.palette;
        let sel = writer.prose.selection();
        let (sel_from, sel_to) = (sel.from(), sel.to());
        let sel_head = sel.head();
        let focus = writer.focus_handle_clone();
        let caret_visible = sel.empty()
            && writer.caret_placed
            && writer.selected_image.is_none()
            && writer.blink_on
            && !writer.read_only
            && focus.is_focused(window);
        let caret_downstream = writer.caret_downstream;
        let preedit = writer.prose.preedit().cloned();

        // 1. Paint subtle, feather-light inline code / highlight pills BEFORE selection & text
        let pill_h = (self.font_size * 1.24).min(self.line_height - px(2.));
        let pill_vpad = (self.line_height - pill_h) / 2.;
        for seg in segs.iter() {
            if seg.pills.is_empty() {
                continue;
            }
            for (byte_r, kind) in &seg.pills {
                let a = seg
                    .shape
                    .position_for_index(byte_r.start, self.line_height)
                    .unwrap_or_default();
                let b = seg
                    .shape
                    .position_for_index(byte_r.end, self.line_height)
                    .unwrap_or_default();
                let bg = match kind {
                    PillKind::Code => p.code_bg(self.dimmed),
                    PillKind::Highlight => p.highlight_bg(self.dimmed),
                    PillKind::Math => p.accent_soft(if self.dimmed {
                        0.05
                    } else if p.dark {
                        0.16
                    } else {
                        0.09
                    }),
                    PillKind::BgColor(hex) => Hsla {
                        a: if self.dimmed {
                            0.18
                        } else if p.dark {
                            0.42
                        } else {
                            0.72
                        },
                        ..rgb(*hex).into()
                    },
                };
                let mut y = a.y;
                while y <= b.y {
                    let x = if y == a.y { a.x } else { px(0.) };
                    let right = if y == b.y {
                        b.x
                    } else {
                        seg.shape.width().max(px(6.))
                    };
                    let rect = Bounds::new(
                        seg.origin + point(x - px(2.5), y + pill_vpad),
                        size((right - x + px(5.)).max(px(6.)), pill_h),
                    );
                    window.paint_quad(quad(
                        rect,
                        Corners::all(px(3.5)),
                        bg,
                        Edges::default(),
                        transparent_black(),
                        BorderStyle::Solid,
                    ));
                    y += self.line_height;
                }
            }
        }

        // 2. Paint selection highlights intersecting this textblock (shared selection geometry)
        if sel_from < sel_to && sel_to > self.content_start && sel_from < self.content_end {
            let b_from = sel_from.max(self.content_start) - self.content_start;
            let b_to = sel_to.min(self.content_end) - self.content_start;
            for seg in segs.iter() {
                if b_to <= seg.u16_range.start || b_from >= seg.u16_range.end {
                    continue;
                }
                let seg_text = &self.text[seg.byte_range.clone()];
                let s_u16 = b_from.max(seg.u16_range.start) - seg.u16_range.start;
                let e_u16 = b_to.min(seg.u16_range.end) - seg.u16_range.start;
                let a = if seg_text.is_empty() {
                    point(px(0.), px(0.))
                } else {
                    caret_position_for_index(
                        &seg.shape,
                        u16_to_byte(seg_text, s_u16),
                        self.line_height,
                        true,
                    )
                };
                let b = if seg_text.is_empty() {
                    point(px(6.), px(0.))
                } else {
                    caret_position_for_index(
                        &seg.shape,
                        u16_to_byte(seg_text, e_u16),
                        self.line_height,
                        false,
                    )
                };
                super::ui::paint_wrapped_line_range_selection(
                    &seg.shape,
                    seg.origin,
                    a,
                    b,
                    self.font_size,
                    self.line_height,
                    p.selection_bg(),
                    window,
                );
            }
        }

        // 3. Paint text lines
        for seg in segs.iter() {
            let _ = seg
                .shape
                .paint(seg.origin, self.line_height, self.align, None, window, cx);
        }

        // 3. Paint IME preedit underline if active inside this block
        if let Some(pre) = preedit
            && pre.to > self.content_start
            && pre.from < self.content_end
        {
            let b_from = pre.from.max(self.content_start) - self.content_start;
            let b_to = pre.to.min(self.content_end) - self.content_start;
            for seg in segs.iter() {
                if b_to <= seg.u16_range.start || b_from >= seg.u16_range.end {
                    continue;
                }
                let seg_text = &self.text[seg.byte_range.clone()];
                let s_u16 = b_from.max(seg.u16_range.start) - seg.u16_range.start;
                let e_u16 = b_to.min(seg.u16_range.end) - seg.u16_range.start;
                let a = seg
                    .shape
                    .position_for_index(u16_to_byte(seg_text, s_u16), self.line_height)
                    .unwrap_or_default();
                let b = seg
                    .shape
                    .position_for_index(u16_to_byte(seg_text, e_u16), self.line_height)
                    .unwrap_or_default();
                window.paint_quad(fill(
                    Bounds::new(
                        seg.origin + point(a.x, a.y + self.line_height - px(2.)),
                        size((b.x - a.x).max(px(4.)), px(1.5)),
                    ),
                    rgb(p.accent),
                ));
            }
        }

        // 4. Paint blinking caret if inside this textblock
        if caret_visible && sel_head >= self.content_start && sel_head <= self.content_end {
            let rel_u16 = sel_head - self.content_start;
            if let Some(seg) = segs
                .iter()
                .find(|s| rel_u16 >= s.u16_range.start && rel_u16 <= s.u16_range.end)
                .or_else(|| segs.last())
            {
                let seg_text = &self.text[seg.byte_range.clone()];
                let local_u16 = rel_u16.saturating_sub(seg.u16_range.start);
                let local_pt = if seg_text.is_empty() {
                    point(px(0.), px(0.))
                } else {
                    caret_position_for_index(
                        &seg.shape,
                        u16_to_byte(seg_text, local_u16),
                        self.line_height,
                        caret_downstream,
                    )
                };
                let height = (self.font_size * 1.25).min(self.line_height);
                let top = seg.origin.y + local_pt.y + (self.line_height - height) / 2.;
                window.paint_quad(fill(
                    Bounds::new(point(seg.origin.x + local_pt.x, top), size(px(1.5), height)),
                    rgb(p.accent),
                ));
            }
        }
    }
}

/// Zero-interaction bounds recorder placed inside each top-level block row so
/// drag-and-drop knows the exact vertical span of every block (including tables,
/// images, code cards, and horizontal rules).
struct BlockBoundsProbe {
    index: usize,
    block_index: usize,
    layout: Rc<RefCell<ProseLayout>>,
}

impl Element for BlockBoundsProbe {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(("pm-top-probe", self.index).into())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            position: Position::Absolute,
            inset: Edges::all(px(0.).into()),
            ..Default::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
        self.layout
            .borrow_mut()
            .push_top_block(self.index, self.block_index, bounds);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}

/// Transparent wrapper that clears `ProseLayout` before children prepaint and
/// hooks GPUI's native `ElementInputHandler` for IME & OS text services.
struct ProseRootHook {
    writer: Entity<Writer>,
    layout: Rc<RefCell<ProseLayout>>,
}

impl Element for ProseRootHook {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some("prose-root-hook".into())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = px(0.).into();
        style.size.height = px(0.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
        self.layout.borrow_mut().clear();
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let writer = self.writer.read(cx);
        if !writer.read_only {
            let focus = writer.focus_handle_clone();
            window.handle_input(
                &focus,
                ElementInputHandler::new(bounds, self.writer.clone()),
                cx,
            );
        }
    }
}

/// Transparent tail element appended at the end of `render_prose_canvas`.
/// Runs `prepaint` AFTER every `TextBlockElement` has recorded its bounds into
/// `ProseLayout`, so autoscroll / Typewriter centering and floating overlays
/// (Bubble Menu / Slash Menu) always see up-to-date coordinates.
struct ProseTailHook {
    writer: Entity<Writer>,
    layout: Rc<RefCell<ProseLayout>>,
}

impl Element for ProseTailHook {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some("prose-tail-hook".into())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = px(0.).into();
        style.size.height = px(0.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        cx: &mut App,
    ) {
        let layout_count = self.layout.borrow().blocks.len();
        self.writer.update(cx, |writer, cx| {
            let need_overlay_refresh = writer.prose_overlay_dirty;
            writer.prose_overlay_dirty = false;
            if writer.reveal {
                let head = writer.prose.selection().head();
                if let Some(caret) = self.layout.borrow().caret_bounds(head) {
                    let viewport = writer.scroll.bounds();
                    let current_offset = writer.scroll.offset();
                    let max_y = f32::from(writer.scroll.max_offset().y).abs();
                    let caret_content_y =
                        f32::from(caret.top() - viewport.top() - current_offset.y);
                    let view_h = f32::from(viewport.size.height);
                    if writer.jump_to_top {
                        let target_y = (caret_content_y - 36.0).clamp(0.0, max_y);
                        writer.start_smooth_scroll(target_y, cx);
                    } else if writer.typewriter {
                        let target_y = (caret_content_y - view_h * 0.42).clamp(0.0, max_y);
                        writer.scroll.set_offset(point(px(0.), px(-target_y)));
                    } else if view_h > 40.0 {
                        let margin_top = 36.0_f32;
                        let margin_bottom = 48.0_f32;
                        let cur_scroll = f32::from(-current_offset.y).max(0.0);
                        let caret_h = f32::from(caret.size.height);
                        if caret_content_y < cur_scroll + margin_top {
                            let target_y = (caret_content_y - margin_top).clamp(0.0, max_y);
                            writer.scroll.set_offset(point(px(0.), px(-target_y)));
                        } else if caret_content_y + caret_h > cur_scroll + view_h - margin_bottom {
                            let target_y = (caret_content_y + caret_h - view_h + margin_bottom)
                                .clamp(0.0, max_y);
                            writer.scroll.set_offset(point(px(0.), px(-target_y)));
                        }
                    }
                }
                writer.jump_to_top = false;
                writer.reveal = false;
            }
            if need_overlay_refresh && layout_count > 0 {
                cx.notify();
            }
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}

/// Flatten a ProseMirror textblock node's inline children into plain UTF-8 text
/// and matching `StyledSpan`s (handling hardBreak as `\n`).
fn collect_inline_spans(node: &Node) -> (String, Vec<StyledSpan>) {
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

fn parse_hex_rgb(raw: &str) -> Option<u32> {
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
fn push_spans_with_inline_math(s: &str, base: StyledSpan, out: &mut Vec<StyledSpan>) {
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
fn is_standalone_math_paragraph(text: &str, runs_spec: &[StyledSpan]) -> bool {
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
fn split_wrappable_prose(s: &str) -> Vec<&str> {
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
fn render_inline_math_paragraph(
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
    let prose_font = super::theme::resolve_prose_font(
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
                let math_el =
                    super::math_preview::render_inline_math(scroll_id, raw_math, fs_f32, ink, cx);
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
fn render_math_editor_card(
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
    let inner_trimmed = super::math_preview::strip_math_fences(&text);
    let copy_text = if inner_trimmed.is_empty() {
        text.clone()
    } else {
        format!("$$\n{inner_trimmed}\n$$")
    };
    let live_preview =
        super::math_preview::render_math_live_preview(writer, &text, node_pos, p, cx);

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
                    dimmed,
                    align: TextAlign::Left,
                    text_color: rgb(p.ink).into(),
                }),
        )
        .child(live_preview)
        .into_any_element()
}

/// Build `StyledSpan`s from `syntect` syntax highlighting for a code block.
fn collect_code_spans(writer: &Writer, block_id: usize, lang: &str, text: &str) -> Vec<StyledSpan> {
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
fn detect_callout(node: &Node, p: Palette) -> Option<(&'static str, u32, usize)> {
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

fn trim_leading_spans(text: &mut String, spans: &mut Vec<StyledSpan>, skip: usize) {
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

/// Render the entire ProseMirror document tree into native GPUI elements.
pub(super) fn render_prose_canvas(writer: &Writer, cx: &mut Context<Writer>) -> AnyElement {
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
    let ai_settle_flash = writer.ai_settle_flash.and_then(|(b_idx, started)| {
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(started)
            .as_secs_f32();
        if elapsed >= 0.68 {
            None
        } else {
            let t = 1.0 - (elapsed / 0.68);
            Some((b_idx, elapsed, t * t * if p.dark { 0.16 } else { 0.095 }))
        }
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
                                        .child(icon("wand").with_size(px(13.)))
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
                        ai_settle_flash.and_then(|(b_idx, elapsed, alpha)| {
                            (b_idx == block_index && alpha > 0.002).then_some((elapsed, alpha))
                        }),
                        |d, (elapsed, alpha)| {
                            let mut d = d.child(
                                div()
                                    .absolute()
                                    .top(px(-3.))
                                    .bottom(px(-3.))
                                    .left(px(-8.))
                                    .right(px(-8.))
                                    .rounded(px(8.))
                                    .bg(p.accent_soft(alpha)),
                            );
                            if let Some(sweep) =
                                render_settle_sweep_once(p, elapsed, 0.68, reduced_motion)
                            {
                                d = d.child(sweep);
                            }
                            d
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
                        ai_target_state
                            .and_then(|(start_b, end_b, target_u, thinking_t, _)| {
                                let matched = match target_u {
                                    Some(u) => unit_idx == u,
                                    None => block_index >= start_b && block_index <= end_b,
                                };
                                matched.then_some(thinking_t)
                            })
                            .flatten(),
                        |d, elapsed| d.child(render_soft_paper_shimmer(p, elapsed, reduced_motion)),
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

    let estimate_block_h = |node: &Node| -> f32 {
        let name = node.ty().name();
        let col_px = writer.column.max(360.0);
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
            let metrics = (prose_size, writer.column);
            if layout.cached_metrics != metrics || layout.measured_heights.len() != total_blocks {
                layout.cached_metrics = metrics;
                layout.measured_heights.clear();
                layout.measured_heights.resize(total_blocks, 0.0);
            }
            for (i, h) in layout
                .measured_heights
                .iter_mut()
                .enumerate()
                .take(total_blocks)
            {
                if *h <= 0.0 {
                    *h = estimate_block_h(doc.child(i));
                }
            }
            let view_h = f32::from(writer.scroll.bounds().size.height).max(900.0);
            let mut scroll_y = f32::from(-writer.scroll.offset().y).max(0.0);
            let overscan = (view_h * 1.25).max(1200.0);
            // If caret/search reveal targets a block outside the current virtualized window,
            // shift the scroll offset immediately on this frame so it renders with zero lag.
            if writer.reveal && active_top < total_blocks {
                let target_y: f32 = layout.measured_heights[..active_top].iter().sum();
                if target_y < (scroll_y - overscan * 0.5).max(0.0)
                    || target_y > scroll_y + view_h + overscan * 0.5
                {
                    scroll_y = (target_y - view_h * 0.35).max(0.0);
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
        if child_index < vis_start || child_index >= vis_end {
            unit_idx += drag_units_for_block(&child);
            pos += node_size;
            continue;
        }
        // In-place AI transformation: once streaming tokens arrive (or in Reviewing),
        // seamlessly transform the targeted block range directly on the paper instead
        // of stacking a dimmed original block above a duplicate preview card.
        if let Some(session) = writer.inline_ai.as_ref().filter(|s| {
            !s.is_draft()
                && s.target_unit_index.is_none()
                && matches!(
                    s.phase,
                    InlineAiPhase::Streaming { .. } | InlineAiPhase::Reviewing
                )
                && !s.proposal.trim().is_empty()
                && child_index >= s.start_block_index
                && child_index <= s.block_index
        }) {
            if child_index == session.block_index {
                column = column.child(render_inline_ai_panel(writer, session, p, cx));
            }
            unit_idx += drag_units_for_block(&child);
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
            if let Some(session) = writer
                .inline_ai
                .as_ref()
                .filter(|s| s.target_unit_index.is_none() && s.block_index == child_index)
            {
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
            if let Some(session) = writer
                .inline_ai
                .as_ref()
                .filter(|s| s.target_unit_index.is_none() && s.block_index == child_index)
            {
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
            if !editing_raw && !super::html_preview::html_has_visible_content(&child.text_content())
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
            .filter(|s| s.block_index == child_index)
        {
            column = column.child(render_inline_ai_panel(writer, session, p, cx));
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

#[derive(Clone, Copy)]
struct BlockCtx {
    dimmed: bool,
    task_done: bool,
    in_quote: bool,
    in_table: bool,
    in_table_header: bool,
    list_depth: usize,
    active_table_pos: Option<usize>,
    show_empty_placeholder: bool,
    hide_prefix_bytes: usize,
}

#[allow(clippy::too_many_arguments)]
fn render_block_node(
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
            let scale = match level {
                1 => 1.85,
                2 => 1.44,
                3 => 1.22,
                4 => 1.08,
                _ => 0.98,
            };
            let font_size = px(prose_size * scale);
            let line_height = font_size
                * match level {
                    1 => 1.28,
                    2 => 1.32,
                    3 => 1.36,
                    _ => 1.42,
                };
            let weight = if level <= 2 {
                FontWeight::BOLD
            } else {
                FontWeight::SEMIBOLD
            };
            let heading_color: Hsla = if level >= 5 {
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
            div()
                .w_full()
                .mb(px(match level {
                    1 => 6.,
                    2 => 4.,
                    3 => 2.,
                    _ => 0.,
                }))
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
                    base_weight: weight,
                    is_code: false,
                    soft_wrap: true,
                    dimmed,
                    align: TextAlign::Left,
                    text_color: heading_color,
                })
                .into_any_element()
        }
        "paragraph" => {
            let font_size = px(if bctx.in_table {
                prose_size * 0.89
            } else {
                prose_size
            });
            let line_height = font_size
                * if bctx.in_table {
                    1.46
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
                    return super::math_preview::render_math_block_preview(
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
                    soft_wrap: true,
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
                return super::html_preview::render_html_block_preview(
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
                    return super::math_preview::render_math_block_preview(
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
                && let Some(preview) =
                    super::mermaid_preview::render_mermaid_preview(writer, &text, node_pos, p, cx)
            {
                return preview;
            }
            let line_count = text.split('\n').count().max(1);
            let runs_spec = collect_code_spans(writer, block_id, &lang, &text);
            let content_start = node_pos + 1;
            let content_end = content_start + node.content().size();
            let font_size = px(writer.code_size.clamp(12., 18.));
            let line_height = font_size * 1.62;
            let label = if lang.is_empty() {
                crate::i18n::current().code_plain_text.to_owned()
            } else {
                lang.clone()
            };
            let copied = writer.copied_code.is_some_and(|(i, t)| {
                i == node_pos && t.elapsed() < std::time::Duration::from_secs(2)
            });
            let copy_text = text.clone();

            // Subtle line numbers gutter
            let mut gutter = div()
                .w(px(32.))
                .pr(px(10.))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .items_end()
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(px(prose_size * 0.76))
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

            let soft_wrap = raw_kind.is_some();
            div()
                .w_full()
                .my(px(10.))
                .bg(rgb(p.rail))
                .border_1()
                .border_color(Hsla {
                    a: 0.68,
                    ..rgb(p.edge).into()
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
                                .child(
                                    Button::new(("copy-code", block_id))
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
                        .child(
                            div()
                                .id(("code-scroll", block_id))
                                .flex_1()
                                .min_w_0()
                                .when(!soft_wrap, |d| {
                                    d.overflow_x_scroll().restrict_scroll_to_axis()
                                })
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
                                    soft_wrap,
                                    dimmed,
                                    align: TextAlign::Left,
                                    text_color: rgb(p.ink).into(),
                                }),
                        ),
                )
                .into_any_element()
        }
        "table" => {
            // REAL PERSISTENT VISUAL TABLE GRID — stays a crisp grid while typing inside ANY cell!
            let my_table_id = *table_idx;
            *table_idx += 1;
            let is_active = !writer.read_only && bctx.active_table_pos == Some(node_pos);
            let mut table_box = div()
                .id(("pm-table", my_table_id))
                .w_full()
                .bg(rgb(p.paper))
                .border_1()
                .border_color(if is_active {
                    Hsla {
                        a: 0.42,
                        ..rgb(p.accent).into()
                    }
                } else {
                    Hsla {
                        a: 0.68,
                        ..rgb(p.edge).into()
                    }
                })
                .rounded(px(9.))
                .overflow_hidden()
                .flex()
                .flex_col();

            let mut rpos = node_pos + 1;
            for r_idx in 0..node.child_count() {
                let row = node.child(r_idx).clone();
                let r_sz = row.node_size();
                let mut row_div = div()
                    .w_full()
                    .flex()
                    .items_stretch()
                    .when(r_idx > 0, |d| d.border_t_1().border_color(rgb(p.edge)));

                let mut cpos = rpos + 1;
                let col_count = row.child_count();
                for c_idx in 0..col_count {
                    let cell = row.child(c_idx).clone();
                    let c_sz = cell.node_size();
                    let is_header = cell.ty().name() == "tableHeader";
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
                    row_div = row_div.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .px(px(11.))
                            .py(px(6.))
                            .when(is_header, |d| {
                                d.bg(Hsla {
                                    a: 0.72,
                                    ..rgb(p.rail).into()
                                })
                                .when(r_idx == 0 && c_idx == 0, |d| d.rounded_tl(px(8.)))
                                .when(r_idx == 0 && c_idx + 1 == col_count, |d| {
                                    d.rounded_tr(px(8.))
                                })
                            })
                            .when(c_idx > 0, |d| d.border_l_1().border_color(rgb(p.edge)))
                            .child(cell_content),
                    );
                    cpos += c_sz;
                }
                table_box = table_box.child(row_div);
                rpos += r_sz;
            }

            let surface = floating_palette(p);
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
                .w_full()
                .my(px(8.))
                .flex()
                .flex_col()
                .gap(px(5.))
                .when(
                    is_active
                        && !writer.read_only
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
                                .self_start()
                                .h(px(32.))
                                .px(px(4.))
                                .flex()
                                .items_center()
                                .gap(px(1.))
                                .bg(rgb(surface.paper))
                                .border_1()
                                .border_color(rgb(surface.edge))
                                .rounded(px(8.))
                                .shadow_sm()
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
                .child(table_box)
                .into_any_element()
        }
        "horizontalRule" => div()
            .w_full()
            .py(px(14.))
            .child(div().w_full().h(px(1.)).bg(Hsla {
                a: 0.58,
                ..rgb(p.edge).into()
            }))
            .into_any_element(),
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

fn cached_image_dimensions(writer: &Writer, path: &std::path::Path) -> Option<(u32, u32)> {
    const MAX_IMAGE_DIMS: usize = 256;
    let mut cache = writer.image_dims.borrow_mut();
    if let Some(&dims) = cache.get(path) {
        return dims;
    }
    let probed = image::image_dimensions(path)
        .ok()
        .filter(|&(w, h)| w > 0 && h > 0);
    if cache.len() >= MAX_IMAGE_DIMS {
        cache.clear();
    }
    cache.insert(path.to_path_buf(), probed);
    probed
}

fn fit_image_size(nat: (u32, u32), max_w: f32, max_h: f32, custom_w: Option<f32>) -> (f32, f32) {
    let (nw, nh) = (nat.0 as f32, nat.1 as f32);
    if let Some(cw) = custom_w {
        let w = cw.min(max_w).max(64.);
        let h = w * (nh / nw);
        if h > max_h {
            let s = max_h / h;
            return ((w * s).round(), max_h.round());
        }
        return (w.round(), h.round());
    }
    let scale = (max_w / nw).min(max_h / nh).min(1.0);
    ((nw * scale).round().max(1.), (nh * scale).round().max(1.))
}

fn resolve_local_image_path(
    src: &str,
    base_dir: Option<&std::path::Path>,
) -> Option<std::path::PathBuf> {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::time::{Duration, Instant};
    const MAX_ENTRIES: usize = 256;
    const TTL: Duration = Duration::from_secs(2);

    let trimmed = src.trim();
    if trimmed.is_empty() {
        return None;
    }

    type CacheKey = (Option<std::path::PathBuf>, String);
    type CacheVal = (Instant, Option<std::path::PathBuf>);

    thread_local! {
        static CACHE: RefCell<HashMap<CacheKey, CacheVal>> = RefCell::new(HashMap::new());
    }

    let key = (
        base_dir.map(std::path::Path::to_path_buf),
        trimmed.to_owned(),
    );
    let now = Instant::now();
    if let Some(hit) = CACHE.with(|cell| {
        cell.borrow()
            .get(&key)
            .filter(|(ts, _)| now.duration_since(*ts) < TTL)
            .map(|(_, path)| path.clone())
    }) {
        return hit;
    }

    let decoded = trimmed.replace("%20", " ");
    let mut resolved = None;
    for candidate_str in [trimmed, decoded.as_str()] {
        let path = std::path::Path::new(candidate_str);
        let candidate = if path.is_absolute() {
            Some(path.to_path_buf())
        } else {
            base_dir.map(|b| b.join(path))
        };
        if let Some(found) = candidate.filter(|f| f.is_file()) {
            resolved = Some(found);
            break;
        }
    }

    CACHE.with(|cell| {
        let mut map = cell.borrow_mut();
        if !map.contains_key(&key) && map.len() >= MAX_ENTRIES {
            map.clear();
        }
        map.insert(key, (now, resolved.clone()));
    });
    resolved
}

/// Parse simple top-level YAML/TOML front matter `key: value` / list entries
/// for the collapsed Document Properties card (leaving the original bytes intact).
fn parse_frontmatter_entries(raw: &str) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed == "---" || trimmed == "+++" || trimmed.starts_with('#') {
            continue;
        }
        if let Some(item) = trimmed.strip_prefix("- ") {
            let clean = item.trim().trim_matches('"').trim_matches('\'').to_owned();
            if !clean.is_empty()
                && let Some((_, vals)) = out.last_mut()
            {
                vals.push(clean);
            }
            continue;
        }
        let Some((k, v)) = trimmed.split_once(':') else {
            continue;
        };
        let key = k.trim();
        if key.is_empty() || key.contains(char::is_whitespace) {
            continue;
        }
        let val = v.trim();
        let values = if val.is_empty() {
            Vec::new()
        } else if val.starts_with('[') && val.ends_with(']') {
            val[1..val.len() - 1]
                .split(',')
                .map(|s| s.trim().trim_matches('"').trim_matches('\'').to_owned())
                .filter(|s| !s.is_empty())
                .collect()
        } else {
            vec![val.trim_matches('"').trim_matches('\'').to_owned()]
        };
        out.push((key.to_owned(), values));
    }
    out.retain(|(_, vals)| !vals.is_empty());
    out
}

/// Compact horizontal inline image/badge renderer (e.g., GitHub shields.io
/// badge rows inside `<p><a><img ...></a> ...</p>`), without full-width block
/// wrappers or vertical captions underneath.
pub(super) fn render_inline_badge_image(
    writer: &Writer,
    node: &Node,
    id_seed: usize,
    p: Palette,
    cx: &mut Context<Writer>,
) -> AnyElement {
    let src = node
        .attrs()
        .get("src")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let alt = node
        .attrs()
        .get("alt")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let is_http = crate::media::cache::is_allowed_remote_url(&src);
    let mut ready_path: Option<std::path::PathBuf> = None;
    let mut remote_state: Option<RemoteImageState> = None;

    if is_http {
        if writer.load_remote_images {
            let state = writer.image_cache.state(&src);
            if let RemoteImageState::Ready(ref path) = state {
                ready_path = Some(path.clone());
            } else if matches!(state, RemoteImageState::Idle)
                && writer.image_cache.begin_fetch(&src, false)
            {
                let cache = writer.image_cache.clone();
                let url_for_task = src.clone();
                cx.spawn(async move |this, cx| {
                    let _ = cx
                        .background_executor()
                        .spawn(async move { cache.fetch_blocking(&url_for_task) })
                        .await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                })
                .detach();
            }
            remote_state = Some(state);
        }
    } else {
        ready_path = resolve_local_image_path(&src, writer.base_dir.as_deref());
    }

    if let Some(path) = ready_path {
        let natural = cached_image_dimensions(writer, &path);
        let (w, h) = match natural {
            Some((nw, nh)) if nh > 0 => {
                let (nw, nh) = (nw as f32, nh as f32);
                let target_h = nh.clamp(16.0, 28.0);
                let target_w = (nw * (target_h / nh)).round().max(16.0);
                (Some(target_w), target_h)
            }
            _ => (None, 20.0),
        };
        let mut el = img(path)
            .h(px(h))
            .object_fit(ObjectFit::Contain)
            .rounded(px(3.));
        if let Some(w) = w {
            el = el.w(px(w));
        }
        return div()
            .id(("inline-badge", id_seed))
            .flex_shrink_0()
            .flex()
            .items_center()
            .child(el)
            .into_any_element();
    }

    // Compact inline fallback pill (never a 720px-wide error box!)
    let label = if !alt.is_empty() {
        alt
    } else {
        "image".to_owned()
    };
    let is_failed = matches!(remote_state, Some(RemoteImageState::Failed(_)));
    div()
        .id(("inline-badge-fallback", id_seed))
        .flex_shrink_0()
        .h(px(22.))
        .px(px(8.))
        .rounded(px(4.))
        .bg(rgb(p.rail))
        .border_1()
        .border_color(Hsla {
            a: 0.55,
            ..rgb(if is_failed { p.danger() } else { p.edge }).into()
        })
        .flex()
        .items_center()
        .gap(px(4.))
        .text_size(px(11.))
        .text_color(rgb(if is_failed { p.danger() } else { p.muted }))
        .child(label)
        .into_any_element()
}

pub(super) fn render_image_card(
    writer: &Writer,
    node: &Node,
    node_pos: usize,
    delete_pos: Option<usize>,
    p: Palette,
    cx: &mut Context<Writer>,
) -> AnyElement {
    let src = node
        .attrs()
        .get("src")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let alt = node
        .attrs()
        .get("alt")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let align = node
        .attrs()
        .get("align")
        .and_then(Value::as_str)
        .unwrap_or("left")
        .to_owned();
    let custom_width = node.attrs().get("width").and_then(|v| {
        v.as_u64()
            .or_else(|| {
                v.as_str()
                    .and_then(|s| s.trim().trim_end_matches("px").parse().ok())
            })
            .map(|w| w.clamp(80, 1200) as f32)
    });
    let is_http = crate::media::cache::is_allowed_remote_url(&src);
    let is_other_remote =
        !is_http && (src.contains("://") || src.starts_with("data:") || src.starts_with("//"));
    let fp = floating_palette(p);

    // Resolve either a local file or a cached remote HTTPS image.
    let mut ready_path: Option<std::path::PathBuf> = None;
    let mut remote_loading = false;
    let mut remote_disabled = false;
    let mut remote_error: Option<String> = None;

    if is_http {
        match writer.image_cache.state(&src) {
            RemoteImageState::Ready(path) => ready_path = Some(path),
            RemoteImageState::Loading => remote_loading = true,
            RemoteImageState::Idle => {
                if writer.load_remote_images {
                    remote_loading = true;
                    let fetch_url = src.clone();
                    let weak = cx.entity().downgrade();
                    cx.defer(move |cx| {
                        let _ =
                            weak.update(cx, |w, cx| w.request_remote_image(fetch_url, false, cx));
                    });
                } else {
                    remote_disabled = true;
                }
            }
            RemoteImageState::Failed(err) => remote_error = Some(err),
        }
    } else if !is_other_remote {
        ready_path = resolve_local_image_path(&src, writer.base_dir.as_deref());
    }

    if let Some(path) = ready_path {
        let lb_path = path.clone();
        let lb_alt = alt.clone();
        let lb_url = src.clone();
        let lb_path_btn = path.clone();
        let lb_alt_btn = alt.clone();
        let lb_url_btn = src.clone();
        let copy_url = src.clone();
        let select_key = delete_pos.unwrap_or(node_pos);
        let is_selected = !writer.read_only && writer.selected_image == Some(select_key);
        let sel = writer.prose.selection();
        let in_range_selection = !sel.empty() && sel.from() <= node_pos && node_pos < sel.to();
        let highlighted = is_selected || in_range_selection;
        let show_caption = !matches!(
            alt.trim(),
            "" | "图片" | "圖片" | "Image" | "画像" | "이미지"
        );

        let cur_align = align.as_str();
        let make_align_btn = |id_tag: &'static str,
                              ic: &'static str,
                              tip: &'static str,
                              target: Option<&'static str>,
                              active: bool| {
            IconButton::new((id_tag, node_pos), ic, tip, fp)
                .compact()
                .quiet()
                .active(active)
                .on_click(cx.listener(move |s, _, w, c| {
                    if !s.read_only && s.prose.set_image_align(node_pos, target) {
                        s.selected_image = Some(select_key);
                        s.after_prose_edit(w, c);
                    }
                    s.focus(w, c);
                }))
        };
        let make_width_btn =
            |id_tag: &'static str, label: &'static str, tip: &'static str, target: Option<u32>| {
                let active = match (custom_width, target) {
                    (None, None) => true,
                    (Some(cur), Some(t)) => (cur - t as f32).abs() < 24.,
                    _ => false,
                };
                UiButton::new((id_tag, node_pos), label, fp)
                    .tone(if active {
                        ButtonTone::Secondary
                    } else {
                        ButtonTone::Ghost
                    })
                    .scale(ButtonScale::Sm)
                    .tooltip(tip)
                    .on_click(cx.listener(move |s, _, w, c| {
                        if !s.read_only && s.prose.set_image_width(node_pos, target) {
                            s.selected_image = Some(select_key);
                            s.after_prose_edit(w, c);
                        }
                        s.focus(w, c);
                    }))
            };

        let actions_bar = div()
            .id(("pm-img-actions", node_pos))
            .role(Role::Toolbar)
            .aria_label(crate::i18n::current().img_toolbar_aria)
            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
            .mb(px(6.))
            .h(px(34.))
            .px(px(6.))
            .rounded(px(9.))
            .bg(rgb(fp.paper))
            .border_1()
            .border_color(rgb(fp.edge))
            .shadow_md()
            .flex()
            .items_center()
            .gap(px(2.))
            .child(make_align_btn(
                "img-align-l",
                "align-left",
                crate::i18n::current().img_align_left,
                None,
                cur_align != "center" && cur_align != "right",
            ))
            .child(make_align_btn(
                "img-align-c",
                "align-center",
                crate::i18n::current().img_align_center,
                Some("center"),
                cur_align == "center",
            ))
            .child(make_align_btn(
                "img-align-r",
                "align-right",
                crate::i18n::current().img_align_right,
                Some("right"),
                cur_align == "right",
            ))
            .child(div().w(px(1.)).h(px(16.)).mx(px(3.)).bg(rgb(fp.edge)))
            .child(make_width_btn(
                "img-w-sm",
                crate::i18n::current().img_size_sm,
                crate::i18n::current().img_size_sm_tip,
                Some(280),
            ))
            .child(make_width_btn(
                "img-w-md",
                crate::i18n::current().img_size_md,
                crate::i18n::current().img_size_md_tip,
                Some(480),
            ))
            .child(make_width_btn(
                "img-w-auto",
                crate::i18n::current().img_size_orig,
                crate::i18n::current().img_size_orig_tip,
                None,
            ))
            .child(div().w(px(1.)).h(px(16.)).mx(px(3.)).bg(rgb(fp.edge)))
            .child(
                IconButton::new(
                    ("img-zoom", node_pos),
                    "focus",
                    crate::i18n::current().img_zoom_tip,
                    fp,
                )
                .compact()
                .quiet()
                .on_click(cx.listener(move |_, _, _, c| {
                    c.emit(Changed::Lightbox {
                        path: lb_path_btn.clone(),
                        caption: lb_alt_btn.clone(),
                        url: lb_url_btn.clone(),
                    });
                })),
            )
            .child(
                IconButton::new(
                    ("img-copy", node_pos),
                    "copy",
                    crate::i18n::current().dlg_copy_image_url,
                    fp,
                )
                .compact()
                .quiet()
                .on_click(cx.listener(move |_, _, _, c| {
                    c.write_to_clipboard(ClipboardItem::new_string(copy_url.clone()));
                })),
            )
            .when_some(
                (!writer.read_only).then_some(delete_pos).flatten(),
                |d, dpos| {
                    d.child(div().w(px(1.)).h(px(16.)).mx(px(3.)).bg(rgb(fp.edge)))
                        .child(
                            IconButton::new(
                                ("img-del", node_pos),
                                "trash",
                                crate::i18n::current().img_delete_tip,
                                fp,
                            )
                            .compact()
                            .quiet()
                            .danger()
                            .on_click(cx.listener(
                                move |s, _, w, c| {
                                    s.selected_image = None;
                                    if !s.read_only && s.prose.delete_block_at(dpos) {
                                        s.after_prose_edit(w, c);
                                    }
                                    s.focus(w, c);
                                },
                            )),
                        )
                },
            );

        let avail_col = {
            let scroll_w = f32::from(writer.scroll.bounds().size.width);
            if scroll_w > 1.0 {
                writer.column.min((scroll_w - 172.).max(180.))
            } else {
                writer.column
            }
        };
        let max_w = (avail_col - 4.).max(180.);
        let max_h = 480.0_f32;
        let fitted = cached_image_dimensions(writer, &path)
            .map(|nat| fit_image_size(nat, max_w, max_h, custom_width));

        let img_el = match fitted {
            Some((w, h)) => img(ImageSource::from(path))
                .w(px(w))
                .h(px(h))
                .rounded(px(6.))
                .object_fit(ObjectFit::Fill),
            None => img(ImageSource::from(path))
                .max_h(px(max_h))
                .max_w_full()
                .when_some(custom_width, |el, w| el.w(px(w)))
                .rounded(px(6.))
                .object_fit(ObjectFit::Contain),
        };

        let mut container = div()
            .id(("pm-img", node_pos))
            .w_full()
            .my(px(8.))
            .flex()
            .flex_col()
            .gap(px(4.));
        container = match cur_align {
            "center" => container.items_center(),
            "right" => container.items_end(),
            _ => container.items_start(),
        };

        return container
            .when(is_selected, |d| d.child(actions_bar))
            .child(
                div()
                    .id(("pm-img-frame", node_pos))
                    .relative()
                    .max_w_full()
                    .rounded(px(8.))
                    .border_2()
                    .border_color(if highlighted {
                        rgb(p.accent).into()
                    } else {
                        transparent_black()
                    })
                    .child(
                        div()
                            .id(("pm-img-hit", node_pos))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |s, ev: &MouseDownEvent, w, c| {
                                    c.stop_propagation();
                                    s.slash = None;
                                    if s.read_only || ev.click_count >= 2 {
                                        c.emit(Changed::Lightbox {
                                            path: lb_path.clone(),
                                            caption: lb_alt.clone(),
                                            url: lb_url.clone(),
                                        });
                                    } else {
                                        s.selected_image = Some(select_key);
                                        let h = s.prose.selection().head();
                                        s.prose.set_text_selection(h, h);
                                        s.focus(w, c);
                                        c.notify();
                                    }
                                }),
                            )
                            .child(img_el),
                    )
                    .when(in_range_selection, |d| {
                        d.child(
                            div()
                                .absolute()
                                .inset_0()
                                .rounded(px(5.5))
                                .bg(p.selection_bg()),
                        )
                    }),
            )
            .when(show_caption, |d| {
                d.child(div().text_size(px(12.)).text_color(rgb(p.muted)).child(alt))
            })
            .into_any_element();
    }

    let card = div()
        .id(("pm-img", node_pos))
        .relative()
        .w_full()
        .my(px(12.))
        .p(px(12.))
        .bg(Hsla {
            a: if p.dark { 0.55 } else { 0.65 },
            ..rgb(p.rail).into()
        })
        .border_1()
        .border_color(Hsla {
            a: 0.60,
            ..rgb(p.edge).into()
        })
        .rounded(px(10.))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(8.));

    if remote_loading {
        let caption = if alt.is_empty() { src.clone() } else { alt };
        card.py(px(28.))
            .child(
                div()
                    .text_color(Hsla {
                        a: 0.65,
                        ..rgb(p.muted).into()
                    })
                    .child(icon("image").with_size(px(22.))),
            )
            .child(
                div()
                    .max_w(px(480.))
                    .text_ellipsis()
                    .text_size(px(12.5))
                    .text_color(rgb(p.ink))
                    .child(caption),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(p.muted))
                    .child(crate::i18n::current().img_loading_remote),
            )
            .into_any_element()
    } else if remote_disabled {
        let fetch_url = src.clone();
        let caption = if alt.is_empty() { src.clone() } else { alt };
        card.py(px(24.))
            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
            .child(
                div()
                    .text_color(rgb(p.muted))
                    .child(icon("image").with_size(px(20.))),
            )
            .child(
                div()
                    .max_w(px(480.))
                    .text_ellipsis()
                    .text_size(px(12.5))
                    .text_color(rgb(p.ink))
                    .child(caption),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(p.muted))
                    .child(crate::i18n::current().img_remote_disabled),
            )
            .child(
                UiButton::new(
                    ("img-load-once", node_pos),
                    crate::i18n::current().img_load_this,
                    p,
                )
                .tone(ButtonTone::Secondary)
                .scale(ButtonScale::Sm)
                .on_click(cx.listener(move |s, _, _, c| {
                    s.request_remote_image(fetch_url.clone(), true, c);
                    c.notify();
                })),
            )
            .into_any_element()
    } else if let Some(err) = remote_error {
        let retry_url = src.clone();
        let copy_url = src.clone();
        let caption = if alt.is_empty() { src.clone() } else { alt };
        card.py(px(24.))
            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
            .child(
                div()
                    .max_w(px(480.))
                    .text_ellipsis()
                    .text_size(px(12.5))
                    .text_color(rgb(p.ink))
                    .child(caption),
            )
            .child(
                div()
                    .max_w(px(520.))
                    .text_size(px(11.5))
                    .text_color(rgb(p.danger()))
                    .child(err),
            )
            .child(
                div()
                    .pt(px(2.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        UiButton::new(
                            ("img-retry", node_pos),
                            crate::i18n::current().img_retry_load,
                            p,
                        )
                        .tone(ButtonTone::Secondary)
                        .scale(ButtonScale::Sm)
                        .icon("refresh")
                        .on_click(cx.listener(move |s, _, _, c| {
                            s.request_remote_image(retry_url.clone(), true, c);
                            c.notify();
                        })),
                    )
                    .child(
                        UiButton::new(
                            ("img-copy-err", node_pos),
                            crate::i18n::current().img_copy_link,
                            p,
                        )
                        .tone(ButtonTone::Ghost)
                        .scale(ButtonScale::Sm)
                        .icon("copy")
                        .on_click(cx.listener(move |_, _, _, c| {
                            c.write_to_clipboard(ClipboardItem::new_string(copy_url.clone()));
                        })),
                    ),
            )
            .into_any_element()
    } else {
        let caption = if alt.is_empty() { src.clone() } else { alt };
        let is_selected =
            !writer.read_only && delete_pos.is_some() && writer.selected_image == delete_pos;
        div()
            .w_full()
            .my(px(6.))
            .px(px(12.))
            .py(px(8.))
            .rounded(px(7.))
            .bg(rgb(p.rail))
            .border_1()
            .border_color(if is_selected {
                rgb(p.accent).into()
            } else {
                Hsla {
                    a: 0.50,
                    ..rgb(p.edge).into()
                }
            })
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(rgb(p.muted))
                            .child(icon("image").with_size(px(15.))),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(rgb(p.ink))
                            .truncate()
                            .child(caption),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(p.muted))
                            .truncate()
                            .child(if is_other_remote {
                                crate::i18n::current().img_unsupported_protocol
                            } else {
                                crate::i18n::current().img_local_not_found
                            }),
                    ),
            )
            .when_some(
                (!writer.read_only).then_some(delete_pos).flatten(),
                |d, dpos| {
                    d.child(
                        div()
                            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                            .child(
                                UiButton::new(
                                    ("img-missing-del", node_pos),
                                    crate::i18n::current().remove,
                                    p,
                                )
                                .tone(ButtonTone::Ghost)
                                .scale(ButtonScale::Sm)
                                .icon("trash")
                                .on_click(cx.listener(
                                    move |s, _, w, c| {
                                        if !s.read_only && s.prose.delete_block_at(dpos) {
                                            s.after_prose_edit(w, c);
                                        }
                                        s.focus(w, c);
                                    },
                                )),
                            ),
                    )
                },
            )
            .into_any_element()
    }
}

/// Unified elevated surface palette for all floating editor overlays
/// (Bubble Menu, Slash Menu, Table Action Bar, Block Action Menu, Floating TOC).
pub(super) fn floating_palette(p: Palette) -> Palette {
    p.floating()
}

/// Unified floating Bubble Menu with smooth Presence pop-in animation and LIVE active-mark pills.
pub(super) fn render_prose_bubble_menu(
    writer: &Writer,
    viewport: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut Context<Writer>,
) -> Option<AnyElement> {
    let sel = writer.prose.selection();
    let active = !sel.empty()
        && !writer.suppress_bubble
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
                .child(
                    Button::new("bubble-ro-copy")
                        .ghost()
                        .h(px(26.))
                        .px(px(8.))
                        .rounded(px(6.))
                        .text_color(rgb(bp.ink))
                        .accessibility_label(t.copy)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .text_size(px(12.))
                                .child(icon("copy").with_size(px(12.5)))
                                .child(t.copy),
                        )
                        .on_click(cx.listener(|s, _, w, c| {
                            s.copy_current_selection(w, c);
                        })),
                )
                .when(writer.ai_enabled, |d| {
                    d.child(div().w(px(1.)).h(px(16.)).mx(px(2.)).bg(rgb(bp.edge)))
                        .child(
                            Button::new("bubble-ro-ai")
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
                            super::platform::labeled_shortcut(crate::i18n::current().fmt_bold, "B"),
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
                            super::platform::labeled_shortcut(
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
                            super::platform::labeled_shortcut(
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
                            super::platform::labeled_shift_shortcut(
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
                            super::platform::labeled_shortcut(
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
                            super::platform::labeled_shortcut(crate::i18n::current().fmt_h1, "1"),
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
                            super::platform::labeled_shortcut(crate::i18n::current().fmt_h2, "2"),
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
                            super::platform::labeled_shortcut(crate::i18n::current().fmt_h3, "3"),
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
                            super::platform::labeled_shortcut(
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
                                    .ghost()
                                    .h(px(26.))
                                    .px(px(8.))
                                    .rounded(px(6.))
                                    .accessibility_label(crate::i18n::current().bubble_magic_wand)
                                    .tooltip(super::platform::labeled_shift_shortcut(
                                        crate::i18n::current().bubble_magic_wand,
                                        "K",
                                    ))
                                    .bg(bp.accent_soft(if bp.dark { 0.22 } else { 0.11 }))
                                    .text_color(rgb(bp.accent))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.))
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(icon("wand").with_size(px(13.)))
                                            .child(crate::i18n::current().bubble_magic_wand),
                                    )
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
pub(super) fn render_block_drag_ghost(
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

/// NSH Block-editor-style side Live Visual Preview Card shown next to the `/` Slash Menu
/// so users unfamiliar with Markdown immediately see what each block looks like!
pub(super) fn render_slash_table_picker(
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

pub(super) fn render_slash_preview_card(
    block_index: usize,
    entry: &super::writer::BlockEntry,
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
                                .child(super::writer::localized_block_title(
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
                        .child(super::writer::localized_block_desc(
                            block_index,
                            crate::i18n::current_lang(),
                        )),
                ),
        )
        .into_any_element()
}

/// Stage 1 · Thinking Veil + Soft Paper Shimmer: overlays a calm frosted paper
/// veil over the original block while a luminous GPU accent wave sweeps across it.
fn render_soft_paper_shimmer(p: Palette, elapsed_secs: f32, reduced_motion: bool) -> AnyElement {
    let veil_a = if p.dark { 0.34 } else { 0.42 };
    if reduced_motion {
        return div()
            .absolute()
            .top(px(-3.))
            .bottom(px(-3.))
            .left(px(-8.))
            .right(px(-8.))
            .rounded(px(8.))
            .bg(Hsla {
                a: veil_a,
                ..rgb(p.paper).into()
            })
            .border_1()
            .border_color(p.accent_soft(0.28))
            .into_any_element();
    }
    let phase = (elapsed_secs % 1.45) / 1.45;
    let breath = 0.55 + 0.45 * (elapsed_secs * std::f32::consts::TAU / 1.45).sin();
    let accent = p.accent;
    let paper = p.paper;
    let peak = if p.dark { 0.18 } else { 0.12 };
    let rail_a = (if p.dark { 0.78 } else { 0.65 }) * (0.45 + 0.55 * breath);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            // Soft frosted paper veil so the original text recedes calmly while AI reads it.
            window.paint_quad(fill(
                bounds,
                Hsla {
                    a: veil_a,
                    ..rgb(paper).into()
                },
            ));
            // Subtle breathing accent filament along the left edge.
            let rail = Bounds::new(
                point(bounds.origin.x, bounds.origin.y + px(3.)),
                size(px(2.5), (bounds.size.height - px(6.)).max(px(4.))),
            );
            window.paint_quad(fill(
                rail,
                Hsla {
                    a: rail_a,
                    ..rgb(accent).into()
                },
            ));
            // Smooth 14-slice luminous scanning wave.
            let w = f32::from(bounds.size.width).max(1.0);
            let band_w = 180.0_f32.min(w * 0.72);
            let center = -band_w * 0.5 + (w + band_w) * phase;
            let slices = 14usize;
            let slice_w = band_w / (slices as f32);
            for i in 0..slices {
                let u = ((i as f32 + 0.5) / (slices as f32)) * std::f32::consts::PI;
                let a = peak * u.sin().powi(2);
                let x0 = (center - band_w * 0.5 + (i as f32) * slice_w).max(0.0);
                let x1 = (x0 + slice_w + 0.5).min(w);
                if x1 > x0 {
                    let rect = Bounds::new(
                        point(bounds.origin.x + px(x0), bounds.origin.y),
                        size(px(x1 - x0), bounds.size.height),
                    );
                    window.paint_quad(fill(
                        rect,
                        Hsla {
                            a,
                            ..rgb(accent).into()
                        },
                    ));
                }
            }
        },
    )
    .absolute()
    .top(px(-3.))
    .bottom(px(-3.))
    .left(px(-8.))
    .right(px(-8.))
    .rounded(px(8.))
    .into_any_element()
}

/// One-shot GPU luminous sweep that glides left-to-right across newly rewritten
/// text as it settles onto the paper (`duration` seconds, then fully transparent).
fn render_settle_sweep_once(
    p: Palette,
    elapsed_secs: f32,
    duration_secs: f32,
    reduced_motion: bool,
) -> Option<AnyElement> {
    if reduced_motion || elapsed_secs >= duration_secs {
        return None;
    }
    let t = (elapsed_secs / duration_secs).clamp(0.0, 1.0);
    // Ease-out cubic travel + smooth fade-out tail.
    let progress = 1.0 - (1.0 - t).powi(3);
    let fade = (1.0 - t).powf(0.8);
    let accent = p.accent;
    let peak = (if p.dark { 0.16 } else { 0.11 }) * fade;
    Some(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let w = f32::from(bounds.size.width).max(1.0);
                let band_w = 160.0_f32.min(w * 0.65);
                let center = -band_w * 0.4 + (w + band_w * 0.8) * progress;
                let slices = 12usize;
                let slice_w = band_w / (slices as f32);
                for i in 0..slices {
                    let u = ((i as f32 + 0.5) / (slices as f32)) * std::f32::consts::PI;
                    let a = peak * u.sin().powi(2);
                    let x0 = (center - band_w * 0.5 + (i as f32) * slice_w).max(0.0);
                    let x1 = (x0 + slice_w + 0.5).min(w);
                    if x1 > x0 {
                        let rect = Bounds::new(
                            point(bounds.origin.x + px(x0), bounds.origin.y),
                            size(px(x1 - x0), bounds.size.height),
                        );
                        window.paint_quad(fill(
                            rect,
                            Hsla {
                                a,
                                ..rgb(accent).into()
                            },
                        ));
                    }
                }
            },
        )
        .absolute()
        .top(px(-2.))
        .bottom(px(-2.))
        .left(px(-6.))
        .right(px(-6.))
        .rounded(px(6.))
        .into_any_element(),
    )
}

/// GPU-painted 3-dot ink pulse (Thinking) / 3-bar ink equalizer (Streaming)
/// indicator inside the floating AI loading capsule.
fn render_ink_pulse_indicator(
    p: Palette,
    elapsed_secs: f32,
    streaming: bool,
    reduced_motion: bool,
) -> AnyElement {
    let accent = p.accent;
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
            let start_x = f32::from(bounds.origin.x) + 1.0;
            for i in 0..3 {
                let phase = if reduced_motion {
                    0.5
                } else {
                    let freq = if streaming { 2.4 } else { 1.35 };
                    let t = elapsed_secs * std::f32::consts::TAU * freq - (i as f32) * 1.15;
                    0.5 + 0.5 * t.sin()
                };
                if streaming {
                    // 3 ultra-fine dancing ink equalizer bars.
                    let bar_h = 4.5 + 7.5 * phase;
                    let x = start_x + (i as f32) * 5.0;
                    let rect =
                        Bounds::new(point(px(x), px(cy - bar_h * 0.5)), size(px(2.4), px(bar_h)));
                    window.paint_quad(fill(
                        rect,
                        Hsla {
                            a: 0.45 + 0.55 * phase,
                            ..rgb(accent).into()
                        },
                    ));
                } else {
                    // 3 soft breathing ink dots rising smoothly in phase.
                    let dot_sz = 3.2 + 1.1 * phase;
                    let lift = -2.2 * phase;
                    let x = start_x + (i as f32) * 5.2;
                    let rect = Bounds::new(
                        point(px(x), px(cy - dot_sz * 0.5 + lift)),
                        size(px(dot_sz), px(dot_sz)),
                    );
                    window.paint_quad(fill(
                        rect,
                        Hsla {
                            a: 0.34 + 0.66 * phase,
                            ..rgb(accent).into()
                        },
                    ));
                }
            }
        },
    )
    .w(px(16.))
    .h(px(16.))
    .flex_shrink_0()
    .into_any_element()
}

/// Per-character luminous shimmer wave sweeping smoothly across the loading
/// status text (Apple Intelligence / Linear style, 100% native GPUI).
fn render_shimmer_text(
    text: String,
    p: Palette,
    elapsed_secs: f32,
    reduced_motion: bool,
) -> AnyElement {
    if reduced_motion || text.is_empty() {
        return div()
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(p.ink))
            .child(text)
            .into_any_element();
    }
    let char_count = text.chars().count().max(1) as f32;
    let phase = (elapsed_secs % 1.65) / 1.65;
    // Wave crest travels from -0.25 to +1.25 across the normalized string width.
    let crest = -0.25 + 1.50 * phase;
    let ink: Hsla = rgb(p.ink).into();
    let muted: Hsla = rgb(p.muted).into();
    let accent: Hsla = rgb(p.accent).into();

    let mut highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();
    for (idx, (byte_start, ch)) in text.char_indices().enumerate() {
        let byte_end = byte_start + ch.len_utf8();
        let u = (idx as f32 + 0.5) / char_count;
        let dist = (u - crest).abs();
        let glow = if dist < 0.24 {
            let x = (1.0 - dist / 0.24) * std::f32::consts::FRAC_PI_2;
            x.sin().powi(2)
        } else {
            0.0
        };
        let color = if glow > 0.45 {
            // Blend ink -> accent at the crest of the shimmer wave.
            let k = ((glow - 0.45) / 0.55).clamp(0.0, 1.0);
            Hsla {
                h: ink.h + (accent.h - ink.h) * k,
                s: ink.s + (accent.s - ink.s) * k,
                l: ink.l + (accent.l - ink.l) * k,
                a: 0.92 + 0.08 * k,
            }
        } else {
            // Subtle muted -> ink lift approaching the crest.
            let k = (glow / 0.45).clamp(0.0, 1.0);
            Hsla {
                h: muted.h + (ink.h - muted.h) * k,
                s: muted.s + (ink.s - muted.s) * k,
                l: muted.l + (ink.l - muted.l) * k,
                a: 0.78 + 0.18 * k,
            }
        };
        highlights.push((
            byte_start..byte_end,
            HighlightStyle {
                color: Some(color),
                ..Default::default()
            },
        ));
    }

    div()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(p.ink))
        .child(StyledText::new(text).with_highlights(highlights))
        .into_any_element()
}

/// Hairline 1.5px GPU luminous progress streak gliding smoothly along the
/// bottom edge of the floating AI loading capsule.
fn render_capsule_edge_shimmer(p: Palette, elapsed_secs: f32) -> AnyElement {
    let phase = (elapsed_secs % 1.5) / 1.5;
    let accent = p.accent;
    let peak = if p.dark { 0.85 } else { 0.72 };
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let w = f32::from(bounds.size.width).max(1.0);
            let band_w = (w * 0.42).clamp(36.0, 96.0);
            let center = -band_w * 0.4 + (w + band_w * 0.8) * phase;
            let slices = 12usize;
            let slice_w = band_w / (slices as f32);
            for i in 0..slices {
                let u = ((i as f32 + 0.5) / (slices as f32)) * std::f32::consts::PI;
                let a = peak * u.sin().powi(2);
                let x0 = (center - band_w * 0.5 + (i as f32) * slice_w).max(0.0);
                let x1 = (x0 + slice_w + 0.5).min(w);
                if x1 > x0 {
                    let rect = Bounds::new(
                        point(bounds.origin.x + px(x0), bounds.origin.y),
                        size(px(x1 - x0), bounds.size.height),
                    );
                    window.paint_quad(fill(
                        rect,
                        Hsla {
                            a,
                            ..rgb(accent).into()
                        },
                    ));
                }
            }
        },
    )
    .absolute()
    .left(px(14.))
    .right(px(14.))
    .bottom(px(0.))
    .h(px(1.5))
    .into_any_element()
}

/// Build a streaming [`StyledText`] with lightweight inline `**bold**` & `` `code` ``
/// parsing (auto-closing unclosed trailing delimiters so raw `**` never flashes)
/// plus an 8-character ink-feathering opacity gradient at the writing tip.
fn build_feathered_streaming_text(
    prefix: &str,
    revealed: &str,
    suffix: &str,
    p: Palette,
    caret_alpha: f32,
    reduced_motion: bool,
) -> StyledText {
    let mut full_text = String::new();
    let mut highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();
    if !prefix.is_empty() {
        full_text.push_str(prefix);
    }

    // Parse inline `**bold**` and `` `code` `` cleanly, tolerating an unclosed delimiter at EOF,
    // recording per-character `(byte_start, byte_end, bold, code)` so highlights are ALWAYS
    // strictly sorted and non-overlapping (safe for GPUI StyledText).
    let bytes = revealed.as_bytes();
    let mut i = 0usize;
    let mut in_bold = false;
    let mut in_code = false;
    let mut char_styles: Vec<(usize, usize, bool, bool)> = Vec::new();
    let code_bg = Hsla {
        a: if p.dark { 0.22 } else { 0.10 },
        ..rgb(p.muted).into()
    };

    while i < bytes.len() {
        if !in_code && bytes[i..].starts_with(b"**") {
            in_bold = !in_bold;
            i += 2;
            continue;
        }
        if bytes[i] == b'`' {
            in_code = !in_code;
            i += 1;
            continue;
        }
        if let Some(ch) = revealed[i..].chars().next() {
            let b0 = full_text.len();
            full_text.push(ch);
            let b1 = full_text.len();
            char_styles.push((b0, b1, in_bold, in_code));
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    let ink: Hsla = rgb(p.ink).into();
    let accent: Hsla = rgb(p.accent).into();
    let total_chars = char_styles.len();
    let tail_n = if reduced_motion {
        0
    } else {
        total_chars.min(8)
    };
    let tail_start_idx = total_chars - tail_n;

    // 1. Coalesce non-tail body runs with matching `(bold, code)`.
    let mut run_start: Option<(usize, usize, bool, bool)> = None;
    for &(b0, b1, bold, code) in &char_styles[..tail_start_idx] {
        match run_start {
            Some((rs, _, rb, rc)) if rb == bold && rc == code => {
                run_start = Some((rs, b1, rb, rc));
            }
            Some((rs, re, rb, rc)) => {
                if rb || rc {
                    highlights.push((
                        rs..re,
                        HighlightStyle {
                            font_weight: rb.then_some(FontWeight::BOLD),
                            background_color: rc.then_some(code_bg),
                            ..Default::default()
                        },
                    ));
                }
                run_start = Some((b0, b1, bold, code));
            }
            None => run_start = Some((b0, b1, bold, code)),
        }
    }
    if let Some((rs, re, rb, rc)) = run_start
        && (rb || rc)
    {
        highlights.push((
            rs..re,
            HighlightStyle {
                font_weight: rb.then_some(FontWeight::BOLD),
                background_color: rc.then_some(code_bg),
                ..Default::default()
            },
        ));
    }

    // 2. Apple-Intelligence-style 8-character tail ink feathering: newest characters
    //    emerge softly from accent-tinted wet ink into solid paper ink, preserving bold/code!
    for (step, &(b0, b1, bold, code)) in char_styles[tail_start_idx..].iter().enumerate() {
        let u = (step as f32 + 1.0) / (tail_n as f32);
        let alpha = (1.0 - 0.80 * u.powf(1.35)).clamp(0.16, 1.0);
        let tint = (u.powi(2) * 0.65).clamp(0.0, 0.65);
        let color = Hsla {
            h: ink.h + (accent.h - ink.h) * tint,
            s: ink.s + (accent.s - ink.s) * tint,
            l: ink.l + (accent.l - ink.l) * tint,
            a: alpha,
        };
        highlights.push((
            b0..b1,
            HighlightStyle {
                color: Some(color),
                font_weight: bold.then_some(FontWeight::BOLD),
                background_color: code.then_some(code_bg),
                ..Default::default()
            },
        ));
    }

    // Live pulsing accent ink caret glyph right at the exact writing tip.
    let caret_start = full_text.len();
    full_text.push('▍');
    highlights.push((
        caret_start..full_text.len(),
        HighlightStyle {
            color: Some(Hsla {
                a: caret_alpha,
                ..accent
            }),
            ..Default::default()
        },
    ));

    if !suffix.is_empty() {
        full_text.push_str(suffix);
    }

    StyledText::new(full_text).with_highlights(highlights)
}

/// Anchored Inline AI Panel (Stages 1–3): Prompting / Thinking / Live Rich-Block Diff
/// Preview / Reviewing / L1 Error capsule, aligned cleanly with the prose column.
fn render_inline_ai_panel(
    writer: &Writer,
    session: &InlineAiSession,
    p: Palette,
    cx: &mut Context<Writer>,
) -> AnyElement {
    let fp = p.floating();
    let now = cx.background_executor().now();
    let reduced = cx.reduce_motion();
    let breath = |started: std::time::Instant| -> f32 {
        if reduced {
            return 0.85;
        }
        let secs = now.saturating_duration_since(started).as_secs_f32();
        0.48 + 0.52 * (0.5 + 0.5 * (secs * std::f32::consts::TAU / 1.2).sin())
    };

    let mut wrapper = div()
        .id("inline-ai-panel")
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
        .w_full()
        .pl(px(74.))
        .pt(px(6.))
        .pb(px(10.))
        .flex()
        .flex_col()
        .gap(px(8.));

    // Stage 2 & 3 · In-Place Paper Transformation (never mutates `Document` until Accept)
    if matches!(
        session.phase,
        InlineAiPhase::Streaming { .. } | InlineAiPhase::Reviewing
    ) && !session.proposal.trim().is_empty()
    {
        let is_streaming = matches!(session.phase, InlineAiPhase::Streaming { .. });
        let (revealed_text, still_dripping) = session.revealed_proposal();
        let is_revealing = is_streaming || still_dripping;
        let stream_elapsed = match session.phase {
            InlineAiPhase::Streaming { started_at } => {
                Some(now.saturating_duration_since(started_at).as_secs_f32())
            }
            InlineAiPhase::Reviewing if still_dripping => session
                .finished_at
                .map(|t| now.saturating_duration_since(t).as_secs_f32()),
            _ => None,
        };
        let settle_elapsed = session
            .finished_at
            .map(|t| now.saturating_duration_since(t).as_secs_f32());
        let filament_alpha = match session.phase {
            InlineAiPhase::Streaming { started_at } => 0.35 + 0.65 * breath(started_at),
            InlineAiPhase::Reviewing => {
                let fade = settle_elapsed
                    .map(|e| (1.0 - (e / 1.35).clamp(0.0, 1.0)).powi(2))
                    .unwrap_or(0.0);
                0.38 + 0.52 * fade
            }
            _ => 0.55,
        };

        // If rewriting a partial inline selection, keep the untouched prefix & suffix
        // of the sentence completely still on paper while only the selected span morphs.
        let (inline_prefix, inline_suffix) = session
            .selection_range
            .and_then(|(from, to)| writer.prose.selection_prefix_suffix(from, to))
            .unwrap_or_default();

        let commit_text = session.commit_markdown();
        let has_complex_blocks = commit_text.contains("\n#")
            || commit_text.starts_with('#')
            || commit_text.contains("\n```")
            || commit_text.starts_with("```")
            || commit_text.contains("\n| ")
            || commit_text.starts_with("| ")
            || commit_text.contains("\n- ")
            || commit_text.starts_with("- ")
            || commit_text.contains("\n> ")
            || commit_text.starts_with("> ");

        let preview_content = if writer.inline_ai_diff_open
            && !session.is_draft()
            && matches!(session.phase, InlineAiPhase::Reviewing)
        {
            // On-demand Compare mode: in-place inline red-strike / green-add diff.
            let segs = crate::ai::compute_inline_diff(&session.original_text, &commit_text);
            let mut full_text = String::new();
            let mut highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();
            if !inline_prefix.is_empty() {
                full_text.push_str(&inline_prefix);
            }
            let del_fg: Hsla = rgb(p.danger()).into();
            let del_bg = Hsla {
                a: if p.dark { 0.22 } else { 0.11 },
                ..del_fg
            };
            let add_hex = if p.dark { 0x56d364 } else { 0x1a7f37 };
            let add_fg: Hsla = rgb(add_hex).into();
            let add_bg = Hsla {
                a: if p.dark { 0.22 } else { 0.13 },
                ..add_fg
            };
            for seg in segs {
                match seg {
                    crate::ai::DiffSegment::Equal(s) => full_text.push_str(&s),
                    crate::ai::DiffSegment::Removed(s) => {
                        let start = full_text.len();
                        full_text.push_str(&s);
                        highlights.push((
                            start..full_text.len(),
                            HighlightStyle {
                                color: Some(del_fg),
                                background_color: Some(del_bg),
                                strikethrough: Some(StrikethroughStyle {
                                    thickness: px(1.),
                                    color: Some(del_fg),
                                }),
                                ..Default::default()
                            },
                        ));
                    }
                    crate::ai::DiffSegment::Added(s) => {
                        let start = full_text.len();
                        full_text.push_str(&s);
                        highlights.push((
                            start..full_text.len(),
                            HighlightStyle {
                                color: Some(add_fg),
                                background_color: Some(add_bg),
                                ..Default::default()
                            },
                        ));
                    }
                }
            }
            if !inline_suffix.is_empty() {
                full_text.push_str(&inline_suffix);
            }
            div()
                .w_full()
                .text_size(px(writer.prose_size))
                .line_height(relative(writer.line_height_ratio))
                .text_color(rgb(p.ink))
                .child(StyledText::new(full_text).with_highlights(highlights))
                .into_any_element()
        } else if is_revealing && !has_complex_blocks {
            // Stage 2 · Smooth Ink-Drip streaming with live inline **bold** / `code`
            // tolerance + Apple-Intelligence-style 8-char tail ink feathering + pulsing caret!
            let caret_a = stream_elapsed
                .map(|e| {
                    if reduced {
                        0.85
                    } else {
                        0.28 + 0.72 * (0.5 + 0.5 * (e * std::f32::consts::TAU * 1.8).sin())
                    }
                })
                .unwrap_or(0.85);
            let styled = build_feathered_streaming_text(
                &inline_prefix,
                &revealed_text,
                &inline_suffix,
                p,
                caret_a,
                reduced,
            );
            div()
                .w_full()
                .text_size(px(writer.prose_size))
                .line_height(relative(writer.line_height_ratio))
                .text_color(rgb(p.ink))
                .child(styled)
                .into_any_element()
        } else if matches!(session.phase, InlineAiPhase::Reviewing)
            && !session.is_draft()
            && !has_complex_blocks
        {
            // Stage 3 · In-place final prose: show ONLY the new text (no red deletions),
            // with luminous bloom-to-calm highlight strictly on the changed words!
            let segs = crate::ai::compute_inline_diff(&session.original_text, &commit_text);
            let mut full_text = String::new();
            let mut highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();
            if !inline_prefix.is_empty() {
                full_text.push_str(&inline_prefix);
            }
            let bloom = if reduced {
                0.0
            } else {
                settle_elapsed
                    .map(|e| (1.0 - (e / 1.35).clamp(0.0, 1.0)).powi(2))
                    .unwrap_or(0.0)
            };
            let accent_hsla: Hsla = rgb(p.accent).into();
            let add_bg = Hsla {
                a: if p.dark {
                    0.15 + 0.20 * bloom
                } else {
                    0.09 + 0.16 * bloom
                },
                ..accent_hsla
            };
            let underline_color = Hsla {
                a: 0.28 + 0.38 * bloom,
                ..accent_hsla
            };
            for seg in segs {
                match seg {
                    crate::ai::DiffSegment::Equal(s) => full_text.push_str(&s),
                    crate::ai::DiffSegment::Removed(_) => {}
                    crate::ai::DiffSegment::Added(s) => {
                        let start = full_text.len();
                        full_text.push_str(&s);
                        highlights.push((
                            start..full_text.len(),
                            HighlightStyle {
                                background_color: Some(add_bg),
                                underline: Some(UnderlineStyle {
                                    thickness: px(1.5),
                                    color: Some(underline_color),
                                    wavy: false,
                                }),
                                ..Default::default()
                            },
                        ));
                    }
                }
            }
            if !inline_suffix.is_empty() {
                full_text.push_str(&inline_suffix);
            }
            div()
                .w_full()
                .text_size(px(writer.prose_size))
                .line_height(relative(writer.line_height_ratio))
                .text_color(rgb(p.ink))
                .child(StyledText::new(full_text).with_highlights(highlights))
                .into_any_element()
        } else {
            // Complex multi-block Markdown or fresh Draft: render rich blocks directly on paper
            // using the smooth revealed buffer so multi-block output also flows cleanly!
            let live_md = if is_revealing {
                &revealed_text
            } else {
                &session.proposal
            };
            match writer.prose.parse_markdown_preview(live_md) {
                Some(node) => render_markdown_preview_blocks(
                    &node,
                    p,
                    writer.prose_size,
                    writer.line_height_ratio,
                    cx,
                ),
                None => div()
                    .text_size(px(writer.prose_size))
                    .line_height(relative(writer.line_height_ratio))
                    .text_color(rgb(p.ink))
                    .child(live_md.to_owned())
                    .into_any_element(),
            }
        };

        // Seamless paper container: zero grey card box, zero heavy black border —
        // locked to original block height while revealing so paragraphs below NEVER jump!
        let mut stage_surface = div()
            .relative()
            .w_full()
            .when(session.locked_min_height > 1.0 && is_revealing, |d| {
                d.min_h(px(session.locked_min_height))
            })
            .py(px(6.5))
            .child(
                div()
                    .absolute()
                    .top(px(4.))
                    .bottom(px(4.))
                    .left(px(-12.))
                    .w(px(2.))
                    .rounded_full()
                    .bg(Hsla {
                        a: filament_alpha,
                        ..rgb(p.accent).into()
                    }),
            )
            .child(preview_content);

        if let Some(elapsed) = stream_elapsed
            && !reduced
            && let Some(sweep) = render_settle_sweep_once(p, elapsed % 1.6, 1.6, reduced)
        {
            // Gentle continuous luminous sweep while AI is actively writing.
            stage_surface = stage_surface.child(sweep);
        } else if let Some(elapsed) = settle_elapsed
            && let Some(sweep) = render_settle_sweep_once(p, elapsed, 1.05, reduced)
        {
            // One-shot luminous settle sweep when AI finishes writing.
            stage_surface = stage_surface.child(sweep);
        }

        wrapper = wrapper.child(stage_surface);
    }

    // Bottom Anchored Magic Wand Capsule (single-row, zero nested borders)
    let wand_badge = |accent_alpha_dark: f32, accent_alpha_light: f32| {
        div()
            .size(px(26.))
            .flex_shrink_0()
            .rounded_full()
            .bg(fp.accent_soft(if fp.dark {
                accent_alpha_dark
            } else {
                accent_alpha_light
            }))
            .flex()
            .items_center()
            .justify_center()
            .text_color(rgb(fp.accent))
            .child(icon("wand").with_size(px(13.)))
    };

    let hairline = || {
        div()
            .w(px(1.))
            .h(px(15.))
            .mx(px(2.))
            .flex_shrink_0()
            .bg(Hsla {
                a: 0.72,
                ..rgb(fp.edge).into()
            })
    };

    let capsule: AnyElement = match &session.phase {
        InlineAiPhase::Prompting => {
            // Unified Agent Command Bar: ONE always-ready input bar on top +
            // one quiet row of context-aware smart chips directly underneath.
            // No awkward `< 快捷` / `自定义` two-mode toggle!
            let border_a = if fp.dark { 0.46 } else { 0.30 };
            let primary_btn_label = if session.is_draft() {
                crate::i18n::current().inline_ai_generate
            } else {
                crate::i18n::current().inline_ai_optimize
            };

            let input_bar = div()
                .w(px(468.))
                .max_w_full()
                .min_h(px(40.))
                .pl(px(6.))
                .pr(px(6.))
                .py(px(5.))
                .rounded(px(20.))
                .bg(rgb(fp.paper))
                .border_1()
                .border_color(fp.accent_soft(border_a))
                .shadow_md()
                .flex()
                .items_end()
                .gap(px(6.))
                .child(div().pb(px(2.)).child(wand_badge(0.24, 0.13)))
                .when_some(writer.inline_ai_prompt.as_ref(), |d, input| {
                    d.child(
                        div()
                            .id("inline-ai-prompt-wrap")
                            .flex_1()
                            .min_w_0()
                            .aria_label(crate::i18n::current().inline_ai_input_aria)
                            .child(
                                gpui_kit::component::input::Textarea::new(input)
                                    .appearance(false)
                                    .bordered(false)
                                    .text_size(px(13.)),
                            ),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .flex_shrink_0()
                        .pb(px(1.))
                        .child(
                            div()
                                .id("inline-ai-send")
                                .h(px(28.))
                                .px(px(12.))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(rgb(fp.accent))
                                .text_color(rgb(fp.on_accent()))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .hover(move |s| s.bg(rgb(fp.accent_hover())))
                                .active(move |s| s.bg(rgb(fp.accent_pressed())))
                                .tooltip(|w, c| {
                                    gpui_kit::component::tooltip::Tooltip::new(
                                        crate::i18n::current().inline_ai_hint_enter,
                                    )
                                    .build(w, c)
                                })
                                .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                                .on_click(cx.listener(|s, _, w, c| s.submit_inline_ai_input(w, c)))
                                .child(icon("sparkles").with_size(px(11.5)))
                                .child(primary_btn_label),
                        )
                        .child(
                            div()
                                .id("inline-ai-cancel")
                                .size(px(24.))
                                .flex_shrink_0()
                                .rounded_full()
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(fp.muted))
                                .hover(move |s| s.bg(rgb(fp.hover)).text_color(rgb(fp.ink)))
                                .tooltip(|w, c| {
                                    gpui_kit::component::tooltip::Tooltip::new(
                                        crate::i18n::current().close_esc,
                                    )
                                    .build(w, c)
                                })
                                .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                                .on_click(cx.listener(|s, _, w, c| s.dismiss_inline_ai(w, c)))
                                .child(icon("close").with_size(px(11.))),
                        ),
                );

            let mut quick_row = div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(6.))
                .pl(px(6.));
            if session.is_draft() {
                for (idx, (label, prompt)) in [
                    (
                        crate::i18n::current().inline_ai_chip_draft,
                        crate::i18n::current().inline_ai_chip_draft_prompt,
                    ),
                    (
                        crate::i18n::current().inline_ai_chip_outline,
                        crate::i18n::current().inline_ai_chip_outline_prompt,
                    ),
                    (
                        crate::i18n::current().inline_ai_chip_table,
                        crate::i18n::current().inline_ai_chip_table_prompt,
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    let cmd = prompt.to_owned();
                    let is_primary = idx == 0;
                    quick_row = quick_row.child(
                        div()
                            .id(("ai-draft-preset", idx))
                            .h(px(25.))
                            .px(px(10.))
                            .flex_shrink_0()
                            .rounded_full()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .bg(if is_primary {
                                fp.accent_soft(if fp.dark { 0.22 } else { 0.11 })
                            } else {
                                rgb(fp.rail).into()
                            })
                            .border_1()
                            .border_color(if is_primary {
                                fp.accent_soft(0.35)
                            } else {
                                Hsla {
                                    a: 0.55,
                                    ..rgb(fp.edge).into()
                                }
                            })
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(if is_primary { fp.accent } else { fp.ink }))
                            .hover(move |s| {
                                s.bg(fp.accent_soft(if fp.dark { 0.28 } else { 0.16 }))
                                    .text_color(rgb(fp.accent))
                            })
                            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                            .on_click(cx.listener(move |s, _, w, c| {
                                s.submit_inline_ai(cmd.clone(), w, c);
                            }))
                            .when(is_primary, |d| {
                                d.child(icon("sparkles").with_size(px(10.5)))
                            })
                            .child(label),
                    );
                }
            } else {
                for (idx, (act, short_lbl)) in InlineAiAction::smart_chips_for_lang(
                    &session.original_text,
                    crate::i18n::current_lang(),
                )
                .into_iter()
                .enumerate()
                {
                    let is_primary = act == InlineAiAction::AutoOptimize;
                    let action = act.clone();
                    let tip = if is_primary {
                        crate::i18n::current().inline_ai_smart_tooltip.to_owned()
                    } else {
                        act.label_for(crate::i18n::current_lang()).to_owned()
                    };
                    quick_row = quick_row.child(
                        div()
                            .id(("ai-sel-preset", idx))
                            .h(px(25.))
                            .px(px(10.))
                            .flex_shrink_0()
                            .rounded_full()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .bg(if is_primary {
                                fp.accent_soft(if fp.dark { 0.22 } else { 0.11 })
                            } else {
                                rgb(fp.rail).into()
                            })
                            .border_1()
                            .border_color(if is_primary {
                                fp.accent_soft(0.35)
                            } else {
                                Hsla {
                                    a: 0.55,
                                    ..rgb(fp.edge).into()
                                }
                            })
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(if is_primary { fp.accent } else { fp.ink }))
                            .hover(move |s| {
                                s.bg(fp.accent_soft(if fp.dark { 0.28 } else { 0.16 }))
                                    .text_color(rgb(fp.accent))
                            })
                            .tooltip(move |w, c| {
                                gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, c)
                            })
                            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                            .on_click(cx.listener(move |s, _, w, c| {
                                s.submit_inline_ai_action(action.clone(), w, c);
                            }))
                            .when(is_primary, |d| {
                                d.child(icon("sparkles").with_size(px(10.5)))
                            })
                            .child(short_lbl),
                    );
                }
            }

            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(input_bar)
                .child(quick_row)
                .into_any_element()
        }
        InlineAiPhase::Thinking { started_at } | InlineAiPhase::Streaming { started_at } => {
            let elapsed = now.saturating_duration_since(*started_at).as_secs_f32();
            let dot_alpha = breath(*started_at);
            let is_thinking = matches!(session.phase, InlineAiPhase::Thinking { .. });
            let label = if session.display_label.trim().is_empty() {
                crate::i18n::current().block_ai_title
            } else {
                session.display_label.trim()
            };

            // Live reasoning single-line preview when a thinking model (e.g. DeepSeek-R1)
            // streams reasoning tokens before the final answer.
            let reasoning_snippet: Option<String> =
                if is_thinking && !session.reasoning.trim().is_empty() {
                    let last_line = session
                        .reasoning
                        .lines()
                        .rev()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("")
                        .trim();
                    let char_count = last_line.chars().count();
                    let tail: String = if char_count > 22 {
                        format!(
                            "…{}",
                            last_line.chars().skip(char_count - 22).collect::<String>()
                        )
                    } else {
                        last_line.to_owned()
                    };
                    (!tail.is_empty()).then(|| crate::i18n::current().inline_ai_thinking(&tail))
                } else {
                    None
                };

            // Stage-evolving editorial copy + live tabular char counter during streaming.
            let status_text = if let Some(snippet) = reasoning_snippet {
                snippet
            } else if is_thinking {
                if elapsed < 1.2 {
                    crate::i18n::current().inline_ai_reading(label)
                } else if elapsed < 3.2 {
                    crate::i18n::current().inline_ai_crafting(label)
                } else {
                    crate::i18n::current().inline_ai_running(label)
                }
            } else {
                let chars = session.proposal.chars().count();
                crate::i18n::current().inline_ai_writing(label, chars)
            };

            let timer_text = format!("{elapsed:.1}s");

            div()
                .flex()
                .items_center()
                .child(
                    div()
                        .relative()
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .h(px(34.))
                        .pl(px(11.))
                        .pr(px(6.))
                        .rounded_full()
                        .bg(rgb(fp.paper))
                        .border_1()
                        .border_color(fp.accent_soft(0.26 + 0.36 * dot_alpha))
                        .shadow_md()
                        .child(render_ink_pulse_indicator(
                            fp,
                            elapsed,
                            !is_thinking,
                            reduced,
                        ))
                        .child(render_shimmer_text(status_text, fp, elapsed, reduced))
                        .child(
                            div()
                                .min_w(px(28.))
                                .text_size(px(11.))
                                .text_color(Hsla {
                                    a: 0.72,
                                    ..rgb(fp.muted).into()
                                })
                                .child(timer_text),
                        )
                        .child(hairline())
                        .child(
                            div()
                                .id("inline-ai-stop")
                                .h(px(24.))
                                .px(px(8.))
                                .rounded_full()
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .text_size(px(11.5))
                                .text_color(rgb(fp.muted))
                                .hover(move |s| s.bg(rgb(fp.hover)).text_color(rgb(fp.ink)))
                                .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                                .on_click(cx.listener(|s, _, w, c| s.dismiss_inline_ai(w, c)))
                                .child(crate::i18n::current().stop),
                        )
                        .when(!reduced, |d| {
                            d.child(render_capsule_edge_shimmer(fp, elapsed))
                        }),
                )
                .into_any_element()
        }
        InlineAiPhase::Reviewing => {
            let rt = writer.inline_ai_refine_morph_t(cx);
            let pulse = (rt * std::f32::consts::PI).sin();
            let is_morphing = rt > 0.001 && rt < 0.999;
            let actions_w: f32 = if session.is_draft() { 260.0 } else { 354.0 };
            let refine_w: f32 = 456.0;
            let capsule_w = actions_w + (refine_w - actions_w) * rt;
            let act_stage_w = actions_w - 14.0;
            let refine_stage_w = refine_w - 14.0;
            let act_alpha = (1.0 - rt * 1.55).clamp(0.0, 1.0);
            let ref_alpha = ((rt - 0.12) / 0.88).clamp(0.0, 1.0);

            let build_actions = |cx: &mut Context<Writer>| {
                div()
                    .w(px(act_stage_w))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .child(
                                div()
                                    .id("inline-ai-accept")
                                    .h(px(28.))
                                    .px(px(12.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(rgb(fp.accent))
                                    .text_color(rgb(fp.on_accent()))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .hover(move |s| s.bg(rgb(fp.accent_hover())))
                                    .active(move |s| s.bg(rgb(fp.accent_pressed())))
                                    .tooltip(|w, c| {
                                        gpui_kit::component::tooltip::Tooltip::new(
                                            crate::i18n::current().inline_ai_accept_tip,
                                        )
                                        .build(w, c)
                                    })
                                    .on_mouse_down(MouseButton::Left, |_, _, c| {
                                        c.stop_propagation()
                                    })
                                    .on_click(
                                        cx.listener(|s, _, w, c| s.accept_inline_ai(false, w, c)),
                                    )
                                    .child(icon("check").with_size(px(12.)))
                                    .child(crate::i18n::current().inline_ai_accept),
                            )
                            .when(!session.is_draft(), |d| {
                                d.child(
                                    div()
                                        .id("inline-ai-append")
                                        .h(px(28.))
                                        .px(px(10.))
                                        .flex_shrink_0()
                                        .rounded_full()
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(fp.ink))
                                        .hover(move |s| s.bg(rgb(fp.hover)))
                                        .tooltip(|w, c| {
                                            gpui_kit::component::tooltip::Tooltip::new(
                                                crate::i18n::current().inline_ai_append_tip,
                                            )
                                            .build(w, c)
                                        })
                                        .on_mouse_down(MouseButton::Left, |_, _, c| {
                                            c.stop_propagation()
                                        })
                                        .on_click(
                                            cx.listener(|s, _, w, c| {
                                                s.accept_inline_ai(true, w, c)
                                            }),
                                        )
                                        .child(crate::i18n::current().inline_ai_append),
                                )
                            })
                            .child(
                                div()
                                    .id("inline-ai-retry")
                                    .h(px(28.))
                                    .px(px(9.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .text_size(px(12.))
                                    .text_color(rgb(fp.muted))
                                    .hover(move |s| s.bg(rgb(fp.hover)).text_color(rgb(fp.ink)))
                                    .on_mouse_down(MouseButton::Left, |_, _, c| {
                                        c.stop_propagation()
                                    })
                                    .on_click(cx.listener(|s, _, w, c| s.retry_inline_ai(w, c)))
                                    .child(icon("refresh").with_size(px(11.5)))
                                    .child(crate::i18n::current().inline_ai_retry_variant),
                            )
                            .when(!session.is_draft(), |d| {
                                let diff_on = writer.inline_ai_diff_open;
                                d.child(
                                    div()
                                        .id("inline-ai-diff-toggle")
                                        .h(px(28.))
                                        .px(px(9.))
                                        .flex_shrink_0()
                                        .rounded_full()
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .text_size(px(12.))
                                        .font_weight(if diff_on {
                                            FontWeight::MEDIUM
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .when(diff_on, |s| {
                                            s.bg(fp.accent_soft(if fp.dark { 0.24 } else { 0.14 }))
                                                .text_color(rgb(fp.accent))
                                        })
                                        .when(!diff_on, |s| {
                                            s.text_color(rgb(fp.muted)).hover(move |h| {
                                                h.bg(rgb(fp.hover)).text_color(rgb(fp.ink))
                                            })
                                        })
                                        .tooltip(|w, c| {
                                            gpui_kit::component::tooltip::Tooltip::new(
                                                crate::i18n::current().inline_ai_diff_tip,
                                            )
                                            .build(w, c)
                                        })
                                        .on_mouse_down(MouseButton::Left, |_, _, c| {
                                            c.stop_propagation()
                                        })
                                        .on_click(
                                            cx.listener(|s, _, _, c| s.toggle_inline_ai_diff(c)),
                                        )
                                        .child(crate::i18n::current().inline_ai_diff),
                                )
                            })
                            .child(
                                div()
                                    .id("inline-ai-refine-btn")
                                    .h(px(28.))
                                    .px(px(9.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .text_size(px(12.))
                                    .text_color(rgb(fp.muted))
                                    .hover(move |s| s.bg(rgb(fp.hover)).text_color(rgb(fp.ink)))
                                    .on_mouse_down(MouseButton::Left, |_, _, c| {
                                        c.stop_propagation()
                                    })
                                    .on_click(cx.listener(|s, _, w, c| {
                                        s.set_inline_ai_refine_open(true, w, c)
                                    }))
                                    .child(icon("edit").with_size(px(11.)))
                                    .child(crate::i18n::current().inline_ai_refine),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .child(hairline())
                            .child(
                                div()
                                    .id("inline-ai-discard")
                                    .size(px(26.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(rgb(fp.muted))
                                    .hover(move |s| s.bg(rgb(fp.hover)).text_color(rgb(fp.ink)))
                                    .tooltip(|w, c| {
                                        gpui_kit::component::tooltip::Tooltip::new(
                                            crate::i18n::current().inline_ai_discard_tip,
                                        )
                                        .build(w, c)
                                    })
                                    .on_mouse_down(MouseButton::Left, |_, _, c| {
                                        c.stop_propagation()
                                    })
                                    .on_click(cx.listener(|s, _, w, c| s.dismiss_inline_ai(w, c)))
                                    .child(icon("close").with_size(px(11.5))),
                            ),
                    )
            };

            let build_refine_row = |fixed_w: Option<f32>, cx: &mut Context<Writer>| {
                div()
                    .when_some(fixed_w, |d, w| d.w(px(w)).flex_shrink_0())
                    .when(fixed_w.is_none(), |d| d.w_full())
                    .flex()
                    .items_end()
                    .gap(px(5.))
                    .child(
                        div()
                            .self_start()
                            .mt(px(2.))
                            .child(wand_badge(0.24 + 0.14 * pulse, 0.14 + 0.12 * pulse)),
                    )
                    .when_some(writer.inline_ai_prompt.as_ref(), |d, input| {
                        d.child(
                            div()
                                .id("inline-ai-refine-wrap")
                                .flex_1()
                                .min_w_0()
                                .aria_label(crate::i18n::current().inline_ai_refine_aria)
                                .child(
                                    gpui_kit::component::input::Textarea::new(input)
                                        .appearance(false)
                                        .bordered(false)
                                        .text_size(px(13.)),
                                ),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .flex_shrink_0()
                            .pb(px(1.))
                            .child(
                                div()
                                    .id("inline-ai-refine-back")
                                    .h(px(26.))
                                    .px(px(8.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .text_size(px(11.5))
                                    .text_color(rgb(fp.muted))
                                    .hover(move |s| s.bg(rgb(fp.hover)).text_color(rgb(fp.ink)))
                                    .on_mouse_down(MouseButton::Left, |_, _, c| {
                                        c.stop_propagation()
                                    })
                                    .on_click(cx.listener(|s, _, w, c| {
                                        s.set_inline_ai_refine_open(false, w, c)
                                    }))
                                    .child(crate::i18n::current().inline_ai_back),
                            )
                            .child(
                                div()
                                    .id("inline-ai-refine-send")
                                    .h(px(28.))
                                    .px(px(12.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(rgb(fp.accent))
                                    .text_color(rgb(fp.on_accent()))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .hover(move |s| s.bg(rgb(fp.accent_hover())))
                                    .active(move |s| s.bg(rgb(fp.accent_pressed())))
                                    .tooltip(|w, c| {
                                        gpui_kit::component::tooltip::Tooltip::new(
                                            crate::i18n::current().inline_ai_refine_hint,
                                        )
                                        .build(w, c)
                                    })
                                    .on_mouse_down(MouseButton::Left, |_, _, c| {
                                        c.stop_propagation()
                                    })
                                    .on_click(
                                        cx.listener(|s, _, w, c| s.submit_inline_ai_input(w, c)),
                                    )
                                    .child(icon("sparkles").with_size(px(11.5)))
                                    .child(crate::i18n::current().inline_ai_refine),
                            ),
                    )
            };

            let mut shell = div()
                .w(px(capsule_w))
                .max_w_full()
                .min_h(px(40.))
                .px(px(6.))
                .py(px(5.))
                .rounded(px(20.))
                .bg(rgb(fp.paper))
                .border_1()
                .border_color(if rt > 0.05 {
                    fp.accent_soft(if fp.dark {
                        0.44 + 0.14 * rt + 0.10 * pulse
                    } else {
                        0.30 + 0.14 * rt + 0.08 * pulse
                    })
                } else {
                    rgb(fp.edge).into()
                })
                .shadow_md()
                .overflow_hidden()
                .flex()
                .items_start();

            if !is_morphing && rt <= 0.001 {
                shell = shell.child(div().mt(px(1.)).child(build_actions(cx)));
            } else if !is_morphing {
                shell = shell.child(div().flex_1().min_w_0().child(build_refine_row(None, cx)));
            } else {
                let mut stage = div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .min_h(px(30.))
                    .overflow_hidden();

                if ref_alpha > 0.01 {
                    stage = stage.child(
                        div()
                            .opacity(ref_alpha)
                            .ml(px(24.0 * (1.0 - rt)))
                            .child(build_refine_row(Some(refine_stage_w), cx)),
                    );
                }
                if act_alpha > 0.01 {
                    stage = stage.child(
                        div()
                            .absolute()
                            .top(px(1.))
                            .left(px(-30.0 * rt))
                            .opacity(act_alpha)
                            .child(build_actions(cx)),
                    );
                }
                shell = shell.child(stage);
            }

            div().flex().items_center().child(shell).into_any_element()
        }
        InlineAiPhase::Failed(msg) => div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div().flex_1().min_w_0().child(
                    UiInlineNotice::new("inline-ai-err", FeedbackTone::Error, msg.clone(), fp)
                        .on_dismiss(cx.listener(|s, _, w, c| s.dismiss_inline_ai(w, c))),
                ),
            )
            .child(
                UiButton::new("inline-ai-err-retry", crate::i18n::current().retry, fp)
                    .scale(ButtonScale::Sm)
                    .tone(ButtonTone::Secondary)
                    .on_click(cx.listener(|s, _, w, c| s.retry_inline_ai(w, c))),
            )
            .into_any_element(),
    };

    if matches!(session.phase, InlineAiPhase::Reviewing)
        && let Some(note) = session.rationale.as_deref()
    {
        wrapper = wrapper.child(
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .pl(px(4.))
                .text_size(px(11.5))
                .text_color(rgb(fp.muted))
                .child(
                    div()
                        .text_color(rgb(fp.accent))
                        .child(icon("sparkles").with_size(px(11.))),
                )
                .child(crate::i18n::current().inline_ai_diagnosed(note)),
        );
    }

    wrapper.child(capsule).into_any_element()
}

/// Ghost Ink Continuation (`Alt+\`): 54%-opacity prose continuation with breathing ink
/// dot and whisper-quiet `Tab` / `Ctrl+→` / `Esc` action pill.
fn render_ghost_ink_overlay(
    writer: &Writer,
    ghost: &GhostInkSession,
    p: Palette,
    cx: &mut Context<Writer>,
) -> AnyElement {
    let fp = p.floating();
    let now = cx.background_executor().now();
    let dot_alpha = if cx.reduce_motion() {
        0.8
    } else {
        let secs = now
            .saturating_duration_since(ghost.started_at)
            .as_secs_f32();
        0.4 + 0.6 * (0.5 + 0.5 * (secs * std::f32::consts::TAU / 1.2).sin())
    };
    let next_hint = if cfg!(target_os = "macos") {
        format!("⌘→ {}", crate::i18n::current().ghost_next_sentence)
    } else {
        format!("Ctrl+→ {}", crate::i18n::current().ghost_next_sentence)
    };

    div()
        .id("ghost-ink-overlay")
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
        .w_full()
        .pl(px(74.))
        .pt(px(2.))
        .pb(px(6.))
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(6.))
                .when(!ghost.text.is_empty(), |d| {
                    d.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(writer.prose_size))
                            .line_height(relative(writer.line_height_ratio))
                            .text_color(Hsla {
                                a: 0.54,
                                ..rgb(p.ink).into()
                            })
                            .child(ghost.text.clone()),
                    )
                })
                .when(ghost.thinking || ghost.streaming, |d| {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(div().size(px(5.)).rounded_full().bg(Hsla {
                                a: dot_alpha,
                                ..rgb(p.accent).into()
                            }))
                            .when(ghost.thinking && ghost.text.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(rgb(p.muted))
                                        .child(crate::i18n::current().ghost_generating),
                                )
                            }),
                    )
                }),
        )
        .when(!ghost.text.is_empty(), |d| {
            d.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        UiButton::new(
                            "ghost-accept-all",
                            crate::i18n::current().ghost_accept_all,
                            fp,
                        )
                        .scale(ButtonScale::Sm)
                        .tone(ButtonTone::Primary)
                        .on_click(cx.listener(|s, _, w, c| s.accept_ghost_ink(true, w, c))),
                    )
                    .child(
                        UiButton::new("ghost-accept-sent", next_hint, fp)
                            .scale(ButtonScale::Sm)
                            .tone(ButtonTone::Secondary)
                            .on_click(cx.listener(|s, _, w, c| s.accept_ghost_ink(false, w, c))),
                    )
                    .child(
                        UiButton::new("ghost-dismiss", crate::i18n::current().ghost_cancel, fp)
                            .scale(ButtonScale::Sm)
                            .tone(ButtonTone::Ghost)
                            .on_click(cx.listener(|s, _, _, c| s.dismiss_ghost_ink(c))),
                    ),
            )
        })
        .into_any_element()
}

/// Reusable detached native Markdown AST renderer for live Inline AI diff previews
/// and M4 AI Companion Chat bubbles (completely isolated from `ProseLayout`).
pub(super) fn render_markdown_preview_blocks(
    doc: &Node,
    p: Palette,
    prose_size: f32,
    lh_ratio: f32,
    cx: &App,
) -> AnyElement {
    let mono = cx.theme().mono_font_family.clone();
    let mut col = div().w_full().flex().flex_col().gap(px(6.));
    for i in 0..doc.child_count() {
        col = col.child(render_preview_node(
            doc.child(i),
            p,
            prose_size,
            lh_ratio,
            &mono,
        ));
    }
    col.into_any_element()
}

fn render_preview_node(
    node: &Node,
    p: Palette,
    prose_size: f32,
    lh_ratio: f32,
    mono: &SharedString,
) -> AnyElement {
    match node.ty().name() {
        "heading" => {
            let level = node
                .attrs()
                .get("level")
                .and_then(Value::as_u64)
                .unwrap_or(2) as u8;
            let scale = match level {
                1 => 1.45,
                2 => 1.24,
                3 => 1.12,
                _ => 1.0,
            };
            div()
                .w_full()
                .pt(px(2.))
                .text_size(px(prose_size * scale))
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(relative(1.32))
                .text_color(rgb(p.heading_ink()))
                .child(crate::document::format_cjk_latin_display_spacing(
                    &node.text_content(),
                ))
                .into_any_element()
        }
        "codeBlock" => {
            let lang = node
                .attrs()
                .get("language")
                .and_then(Value::as_str)
                .unwrap_or("");
            div()
                .w_full()
                .rounded(px(7.))
                .bg(rgb(p.rail))
                .border_1()
                .border_color(Hsla {
                    a: 0.72,
                    ..rgb(p.edge).into()
                })
                .px(px(10.))
                .py(px(8.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .when(!lang.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(px(10.5))
                            .font_family(mono.clone())
                            .text_color(rgb(p.muted))
                            .child(lang.to_owned()),
                    )
                })
                .child(
                    div()
                        .text_size(px((prose_size * 0.86).clamp(11.5, 14.5)))
                        .font_family(mono.clone())
                        .line_height(relative(1.52))
                        .text_color(rgb(p.ink))
                        .child(node.text_content()),
                )
                .into_any_element()
        }
        "blockquote" => {
            let mut inner = div()
                .w_full()
                .pl(px(10.))
                .py(px(2.))
                .border_l_2()
                .border_color(rgb(p.edge))
                .flex()
                .flex_col()
                .gap(px(4.));
            for i in 0..node.child_count() {
                inner = inner.child(render_preview_node(
                    node.child(i),
                    p,
                    prose_size,
                    lh_ratio,
                    mono,
                ));
            }
            inner.into_any_element()
        }
        "bulletList" | "orderedList" | "taskList" => {
            let ordered = node.ty().name() == "orderedList";
            let is_task = node.ty().name() == "taskList";
            let start = node
                .attrs()
                .get("start")
                .and_then(Value::as_u64)
                .unwrap_or(1);
            let mut list = div().w_full().flex().flex_col().gap(px(3.));
            for i in 0..node.child_count() {
                let item = node.child(i);
                let marker = if is_task {
                    let checked = item
                        .attrs()
                        .get("checked")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    if checked { "☑" } else { "☐" }.to_owned()
                } else if ordered {
                    format!("{}.", start + i as u64)
                } else {
                    "•".to_owned()
                };
                let mut body = div().flex_1().min_w_0().flex().flex_col().gap(px(2.));
                for j in 0..item.child_count() {
                    body = body.child(render_preview_node(
                        item.child(j),
                        p,
                        prose_size,
                        lh_ratio,
                        mono,
                    ));
                }
                list = list.child(
                    div()
                        .w_full()
                        .flex()
                        .items_start()
                        .gap(px(7.))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(prose_size))
                                .line_height(relative(lh_ratio))
                                .text_color(rgb(p.muted))
                                .child(marker),
                        )
                        .child(body),
                );
            }
            list.into_any_element()
        }
        "table" => {
            let mut table = div()
                .w_full()
                .rounded(px(7.))
                .border_1()
                .border_color(rgb(p.edge))
                .overflow_hidden()
                .flex()
                .flex_col();
            for r in 0..node.child_count() {
                let row = node.child(r);
                let is_hdr = r == 0;
                let mut row_el = div()
                    .w_full()
                    .flex()
                    .when(is_hdr, |d| d.bg(rgb(p.rail)))
                    .when(r > 0, |d| d.border_t_1().border_color(rgb(p.edge)));
                for c_idx in 0..row.child_count() {
                    let cell = row.child(c_idx);
                    row_el = row_el.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .px(px(8.))
                            .py(px(5.))
                            .when(c_idx > 0, |d| d.border_l_1().border_color(rgb(p.edge)))
                            .text_size(px((prose_size - 1.).max(12.)))
                            .when(is_hdr, |d| d.font_weight(FontWeight::SEMIBOLD))
                            .text_color(rgb(p.ink))
                            .child(cell.text_content()),
                    );
                }
                table = table.child(row_el);
            }
            table.into_any_element()
        }
        "horizontalRule" => div()
            .w_full()
            .h(px(1.))
            .my(px(4.))
            .bg(rgb(p.edge))
            .into_any_element(),
        _ => div()
            .w_full()
            .text_size(px(prose_size))
            .line_height(relative(lh_ratio))
            .text_color(rgb(p.prose_ink()))
            .child(crate::document::format_cjk_latin_display_spacing(
                &node.text_content(),
            ))
            .into_any_element(),
    }
}
