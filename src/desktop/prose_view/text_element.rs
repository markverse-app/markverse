//! Custom GPUI `Element` that shapes, lays out, and paints a single ProseMirror textblock.

use super::layout::{
    PillKind, ProseLayout, ShapedSegment, TextBlockLayout, caret_position_for_index, u16_to_byte,
};
use crate::desktop::writer::Writer;
use crate::rich_editor::model::utf16_len;
use gpui_kit::*;
use std::{
    cell::RefCell,
    collections::HashMap,
    hash::{Hash, Hasher},
    ops::Range,
    rc::Rc,
};

struct ShapeCacheEntry {
    text: String,
    line: Rc<WrappedLine>,
}

struct ShapedLineCache {
    owner: std::rc::Weak<WindowTextSystem>,
    entries: HashMap<u64, ShapeCacheEntry>,
}

impl ShapedLineCache {
    fn new() -> Self {
        Self {
            owner: std::rc::Weak::new(),
            entries: HashMap::new(),
        }
    }

    fn ensure_owner(&mut self, ts: &Rc<WindowTextSystem>) {
        let same_owner =
            self.owner.strong_count() > 0 && std::ptr::eq(self.owner.as_ptr(), Rc::as_ptr(ts));
        if !same_owner {
            self.entries.clear();
            self.owner = Rc::downgrade(ts);
        }
    }
}

const MAX_SHAPED_LINE_CACHE: usize = 4096;

thread_local! {
    static SHAPED_LINE_CACHE: RefCell<ShapedLineCache> = RefCell::new(ShapedLineCache::new());
}

fn hash_hsla(h: &mut impl Hasher, c: Hsla) {
    c.h.to_bits().hash(h);
    c.s.to_bits().hash(h);
    c.l.to_bits().hash(h);
    c.a.to_bits().hash(h);
}

fn shape_line_cache_key(
    text: &str,
    font_size: Pixels,
    wrap_width: Option<Pixels>,
    scale_factor: f32,
    runs: &[TextRun],
) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    f32::from(font_size).to_bits().hash(&mut h);
    wrap_width.map(|w| f32::from(w).to_bits()).hash(&mut h);
    scale_factor.to_bits().hash(&mut h);
    runs.len().hash(&mut h);
    for r in runs {
        r.len.hash(&mut h);
        r.font.hash(&mut h);
        hash_hsla(&mut h, r.color);
        if let Some(u) = r.underline {
            1u8.hash(&mut h);
            f32::from(u.thickness).to_bits().hash(&mut h);
            u.wavy.hash(&mut h);
            if let Some(c) = u.color {
                1u8.hash(&mut h);
                hash_hsla(&mut h, c);
            } else {
                0u8.hash(&mut h);
            }
        } else {
            0u8.hash(&mut h);
        }
        if let Some(s) = r.strikethrough {
            1u8.hash(&mut h);
            f32::from(s.thickness).to_bits().hash(&mut h);
            if let Some(c) = s.color {
                1u8.hash(&mut h);
                hash_hsla(&mut h, c);
            } else {
                0u8.hash(&mut h);
            }
        } else {
            0u8.hash(&mut h);
        }
    }
    h.finish()
}

/// Shape a single unwrapped paragraph/code line using a bounded thread-local cache
/// so 500ms caret blinks, block-handle hovers, and scroll repaints skip redundant shaping.
fn shape_single_line_cached(
    text: &str,
    font_size: Pixels,
    runs: &[TextRun],
    wrap_width: Option<Pixels>,
    window: &Window,
) -> Option<Rc<WrappedLine>> {
    let ts = window.text_system();
    let key = shape_line_cache_key(text, font_size, wrap_width, window.scale_factor(), runs);
    let hit = SHAPED_LINE_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        cache.ensure_owner(ts);
        cache
            .entries
            .get(&key)
            .filter(|e| e.text == text)
            .map(|e| Rc::clone(&e.line))
    });
    if let Some(cached) = hit {
        return Some(cached);
    }
    let shaped = ts
        .shape_text(
            SharedString::from(text.to_owned()),
            font_size,
            runs,
            wrap_width,
            None,
        )
        .ok()?;
    let line = Rc::new(shaped.into_iter().next()?);
    SHAPED_LINE_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        cache.ensure_owner(ts);
        if cache.entries.len() >= MAX_SHAPED_LINE_CACHE {
            cache.entries.clear();
        }
        cache.entries.insert(
            key,
            ShapeCacheEntry {
                text: text.to_owned(),
                line: Rc::clone(&line),
            },
        );
    });
    Some(line)
}

/// Custom GPUI Element that shapes, lays out, and paints a single ProseMirror
/// textblock (paragraph, heading, code block, or cell paragraph) with exact
/// mark styling, syntect code tokens, selection highlights, IME underline, and caret.
pub(super) struct TextBlockElement {
    pub(super) writer: Entity<Writer>,
    pub(super) layout: Rc<RefCell<ProseLayout>>,
    pub(super) content_start: usize,
    pub(super) content_end: usize,
    pub(super) text: String,
    pub(super) runs_spec: Vec<StyledSpan>,
    pub(super) placeholder: Option<SharedString>,
    pub(super) font_size: Pixels,
    pub(super) line_height: Pixels,
    pub(super) base_weight: FontWeight,
    pub(super) is_code: bool,
    pub(super) tabular_numerals: bool,
    pub(super) soft_wrap: bool,
    pub(super) gutter_width: Pixels,
    pub(super) dimmed: bool,
    pub(super) align: TextAlign,
    pub(super) text_color: Hsla,
}

#[derive(Clone)]
pub(super) struct StyledSpan {
    pub(super) len: usize,
    pub(super) bold: bool,
    pub(super) italic: bool,
    pub(super) strike: bool,
    pub(super) underline: bool,
    pub(super) code: bool,
    pub(super) math: bool,
    pub(super) math_delim: bool,
    pub(super) highlight: bool,
    pub(super) link: bool,
    pub(super) color_override: Option<u32>,
    pub(super) bg_override: Option<u32>,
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
        let tabular_numerals = self.tabular_numerals;
        let soft_wrap = self.soft_wrap;
        let gutter_width = self.gutter_width;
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
        let prose_family = crate::desktop::theme::resolve_prose_font(
            effective_prose_font,
            &view.prose_font_family,
            &view.code_font_family,
            cx,
        );
        let prose_fallbacks = crate::desktop::theme::prose_font_fallbacks_for(
            effective_prose_font,
            &view.prose_font_family,
            cx,
        );
        let code_fallbacks =
            crate::desktop::theme::prose_font_fallbacks(crate::preferences::ProseFont::Mono, cx);
        let mono_font = crate::desktop::theme::resolve_code_font(&view.code_font_family, cx);
        let code_features = crate::desktop::theme::code_font_features(view.code_ligatures);
        let tnum_features = crate::desktop::theme::tabular_numerals_features();

        let mut style = Style::default();
        if is_code && !soft_wrap {
            // Leave width Auto and disable flex shrinking so Taffy honors the measured
            // `max_line_w` inside `.overflow_x_scroll()`, while filling at least 100% width.
            style.flex_shrink = 0.0;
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
            let content_width = (width - gutter_width).max(px(24.));
            let wrap_width = if is_code && !soft_wrap {
                None
            } else {
                Some(content_width)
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
            if is_code {
                base_font.features = code_features.clone();
            } else if tabular_numerals {
                base_font.features = tnum_features.clone();
            }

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
                        origin: point(gutter_width, top),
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
                            cf.features = code_features.clone();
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
                    let shown_str: &str = if line.is_empty() {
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
                        " "
                    } else {
                        line
                    };

                    if let Some(shape) = shape_single_line_cached(
                        shown_str, font_size, &line_runs, wrap_width, window,
                    ) {
                        let sz = shape.size(line_height);
                        let h = sz.height.max(line_height);
                        if is_code {
                            max_line_w = max_line_w.max(sz.width + px(16.));
                        }
                        segments.push(ShapedSegment {
                            byte_range: byte_cursor..byte_cursor + line_bytes,
                            u16_range: u16_cursor..u16_cursor + line_u16,
                            pills: std::mem::take(&mut line_pills),
                            shape,
                            origin: point(gutter_width, top),
                            height: h,
                        });
                        top += h;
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
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        segs: &mut Vec<ShapedSegment>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let writer = self.writer.read(cx);
        let p = writer.palette;
        let sel = writer.prose.selection();
        let is_cell_selection = sel
            .as_custom::<crate::rich_editor::tables::CellSelection>()
            .is_some();
        let (sel_from, sel_to) = (sel.from(), sel.to());
        let sel_head = sel.head();
        let focus = writer.focus_handle_clone();
        let caret_visible = sel.empty()
            && !is_cell_selection
            && writer.caret_placed
            && writer.selected_image.is_none()
            && writer.blink_on
            && !writer.read_only
            && focus.is_focused(window);
        let caret_downstream = writer.caret_downstream;
        let preedit = writer.prose.preedit().cloned();

        // 1. Paint subtle, feather-light inline code / highlight pills BEFORE selection & text
        let pill_h = (self.font_size * 1.24).min(self.line_height - px(2.));
        for seg in segs.iter() {
            if seg.pills.is_empty() {
                continue;
            }
            for (byte_r, kind) in &seg.pills {
                if byte_r.is_empty() {
                    continue;
                }
                // Use downstream affinity for the pill start so a span that wraps cleanly
                // onto the next visual line starts at x = 0 on that line instead of leaving
                // a phantom empty pill at the trailing edge of the previous line.
                let a = caret_position_for_index(&seg.shape, byte_r.start, self.line_height, true);
                let b = caret_position_for_index(&seg.shape, byte_r.end, self.line_height, false);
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
                let seg_text = &self.text[seg.byte_range.clone()];
                let left_free = seg_text
                    .get(..byte_r.start)
                    .and_then(|s| s.chars().next_back())
                    .is_none_or(char::is_whitespace);
                let right_free = seg_text
                    .get(byte_r.end..)
                    .and_then(|s| s.chars().next())
                    .is_none_or(char::is_whitespace);
                let lh_f32 = f32::from(self.line_height).max(1.0);
                let start_line = (f32::from(a.y) / lh_f32).round().max(0.0) as usize;
                let end_line = (f32::from(b.y) / lh_f32).round().max(0.0) as usize;
                for line_idx in start_line..=end_line {
                    let y = self.line_height * line_idx as f32;
                    let x = if line_idx == start_line { a.x } else { px(0.) };
                    let right = if line_idx == end_line {
                        b.x
                    } else if let Some(boundary) = seg.shape.wrap_boundaries.get(line_idx)
                        && let Some(run) = seg.shape.unwrapped_layout.runs.get(boundary.run_ix)
                        && let Some(glyph) = run.glyphs.get(boundary.glyph_ix)
                    {
                        caret_position_for_index(&seg.shape, glyph.index, self.line_height, false).x
                    } else {
                        seg.shape.width().max(px(6.))
                    };
                    if right <= x + px(0.5) {
                        continue;
                    }
                    let is_code_pill = matches!(kind, PillKind::Code);
                    let this_pill_h = if is_code_pill {
                        (self.font_size * 1.24).min(self.line_height - px(2.))
                    } else {
                        pill_h
                    };
                    let this_vpad = (self.line_height - this_pill_h) / 2.;
                    let pad_l = if line_idx == start_line && !left_free {
                        px(0.5)
                    } else {
                        px(2.5)
                    };
                    let pad_r = if line_idx == end_line && !right_free {
                        px(0.5)
                    } else {
                        px(2.5)
                    };
                    let rect = Bounds::new(
                        seg.origin + point(x - pad_l, y + this_vpad),
                        size((right - x + pad_l + pad_r).max(px(6.)), this_pill_h),
                    );
                    let (border_widths, border_color) = if is_code_pill {
                        let mut bc: Hsla = rgb(p.edge).into();
                        bc.a = if self.dimmed {
                            0.18
                        } else if p.dark {
                            0.55
                        } else {
                            0.72
                        };
                        (Edges::all(px(0.75)), bc)
                    } else {
                        (Edges::default(), transparent_black())
                    };
                    window.paint_quad(quad(
                        rect,
                        Corners::all(px(4.)),
                        bg,
                        border_widths,
                        border_color,
                        BorderStyle::Solid,
                    ));
                }
            }
        }

        // 2. Paint selection highlights intersecting this textblock (shared selection geometry).
        // Suppress jagged per-line selection pink during inline AI Thinking/Streaming/Reviewing
        // so the unified calm thinking container & left flowing rail own the visual focus.
        let suppress_selection_for_ai = writer.inline_ai.as_ref().is_some_and(|s| {
            matches!(
                s.phase,
                crate::ai::InlineAiPhase::Thinking { .. }
                    | crate::ai::InlineAiPhase::Streaming { .. }
                    | crate::ai::InlineAiPhase::Reviewing
            )
        });
        let active_search_range = writer
            .search_active_match
            .and_then(|idx| writer.search_matches.get(idx))
            .cloned();
        let selection_is_active_search = active_search_range
            .as_ref()
            .is_some_and(|r| r.start == sel_from && r.end == sel_to);
        if !is_cell_selection
            && !suppress_selection_for_ai
            && !selection_is_active_search
            && sel_from < sel_to
            && sel_to > self.content_start
            && sel_from < self.content_end
        {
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
                crate::desktop::ui::paint_wrapped_line_range_selection(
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

        // 2b. Paint Ctrl+F search match highlights intersecting this textblock
        if !writer.search_matches.is_empty() {
            let first_idx = writer
                .search_matches
                .partition_point(|r| r.end <= self.content_start);
            for (offset, m) in writer.search_matches[first_idx..].iter().enumerate() {
                if m.start >= self.content_end {
                    break;
                }
                if m.start >= m.end {
                    continue;
                }
                let match_idx = first_idx + offset;
                let is_active = writer.search_active_match == Some(match_idx);
                let bg = if is_active {
                    p.search_active_match_bg()
                } else {
                    p.search_match_bg()
                };
                let border = is_active.then(|| p.search_active_match_border());
                let b_from = m.start.max(self.content_start) - self.content_start;
                let b_to = m.end.min(self.content_end) - self.content_start;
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
                    crate::desktop::ui::paint_wrapped_line_range_highlight(
                        &seg.shape,
                        seg.origin,
                        a,
                        b,
                        self.font_size,
                        self.line_height,
                        bg,
                        border,
                        window,
                    );
                }
            }
        }

        // 2b. Paint aligned line numbers in the left gutter for soft-wrapped code blocks so
        // logical line numbers stay pinned to the first visual row of each wrapped line.
        if self.is_code && self.gutter_width > px(0.) {
            let num_size = self.font_size * crate::typography::CODE_LINE_NUMBER_SCALE;
            let mut num_font = font(
                gpui_kit::component::ActiveTheme::theme(cx)
                    .mono_font_family
                    .clone(),
            );
            num_font.features = crate::desktop::theme::tabular_numerals_features();
            let num_color = Hsla {
                a: if self.dimmed { 0.14 } else { 0.36 },
                ..rgb(p.muted).into()
            };
            let right_edge = bounds.origin.x + self.gutter_width - px(10.);
            let y_pad = (self.line_height - num_size * 1.25).max(px(0.)) / 2.;
            for (idx, seg) in segs.iter().enumerate() {
                let label: SharedString = format!("{}", idx + 1).into();
                let run = TextRun {
                    len: label.len(),
                    font: num_font.clone(),
                    color: num_color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                if let Ok(lines) =
                    window
                        .text_system()
                        .shape_text(label, num_size, &[run], None, None)
                    && let Some(shaped) = lines.into_iter().next()
                {
                    let w = shaped.size(self.line_height).width;
                    let origin = point((right_edge - w).max(bounds.origin.x), seg.origin.y + y_pad);
                    let _ =
                        shaped.paint(origin, self.line_height, TextAlign::Left, None, window, cx);
                }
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
