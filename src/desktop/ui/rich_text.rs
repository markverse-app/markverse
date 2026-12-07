//! Shared rich-text layout and selection-painting primitives (`UiRichText`).
//!
//! Single source of truth for:
//! - Glyph-centered selection metrics (`SelectionPaintMetrics`) shared between
//!   editable `TextBlockElement` and preview rich-text surfaces.
//! - Per-wrapped-line selection quad painting (`paint_wrapped_line_full_selection`,
//!   `paint_wrapped_line_range_selection`) that handles `Left`, `Center`, and
//!   `Right` alignment accurately without GPUI `StyledText` background-offset bugs.
//! - `UiRichText`: a reusable GPUI `Element` for any read-only or preview rich
//!   text surface (HTML preview blocks, footnotes, callouts, captions, etc.).

use gpui_kit::*;
use std::{cell::RefCell, rc::Rc};

/// Shared glyph-centered vertical geometry for text selection highlights.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SelectionPaintMetrics {
    pub height: Pixels,
    pub vpad: Pixels,
}

impl SelectionPaintMetrics {
    pub fn for_line(font_size: Pixels, line_height: Pixels) -> Self {
        let height = (font_size * 1.34).min(line_height);
        let vpad = (line_height - height) / 2.;
        Self { height, vpad }
    }
}

/// Paint exact per-wrapped-line selection quads covering an entire `WrappedLine`,
/// honoring `Left`, `Center`, and `Right` alignment for each individual wrapped row.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_wrapped_line_full_selection(
    shape: &WrappedLine,
    origin: Point<Pixels>,
    box_width: Pixels,
    font_size: Pixels,
    line_height: Pixels,
    align: TextAlign,
    selection_bg: Hsla,
    window: &mut Window,
) {
    let metrics = SelectionPaintMetrics::for_line(font_size, line_height);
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
        let row_w = (pair[1] - pair[0]).max(px(0.)).min(box_width);
        if row_w > px(0.) {
            let x_off = match align {
                TextAlign::Center => ((box_width - row_w) / 2.).max(px(0.)),
                TextAlign::Right => (box_width - row_w).max(px(0.)),
                TextAlign::Left => px(0.),
            };
            let row_y = origin.y + line_height * (row_ix as f32) + metrics.vpad;
            window.paint_quad(fill(
                Bounds::new(point(origin.x + x_off, row_y), size(row_w, metrics.height)),
                selection_bg,
            ));
        }
    }
}

/// Paint glyph-centered selection quads between local coordinates `start` and
/// `end` within a `WrappedLine` (used by editable `TextBlockElement`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_wrapped_line_range_selection(
    shape: &WrappedLine,
    origin: Point<Pixels>,
    start: Point<Pixels>,
    end: Point<Pixels>,
    font_size: Pixels,
    line_height: Pixels,
    selection_bg: Hsla,
    window: &mut Window,
) {
    let metrics = SelectionPaintMetrics::for_line(font_size, line_height);
    let mut y = start.y;
    while y <= end.y {
        let x = if y == start.y { start.x } else { px(0.) };
        let right = if y == end.y {
            end.x
        } else {
            shape.width().max(px(6.))
        };
        window.paint_quad(fill(
            Bounds::new(
                origin + point(x, y + metrics.vpad),
                size((right - x).max(px(3.)), metrics.height),
            ),
            selection_bg,
        ));
        y += line_height;
    }
}

/// Reusable native rich-text GPUI element for preview/read-only surfaces
/// (HTML blocks, footnotes, callouts, captions) with built-in alignment and
/// pixel-exact per-wrapped-line selection highlighting.
pub(crate) struct UiRichText {
    text: SharedString,
    runs: Vec<TextRun>,
    font_size: Pixels,
    line_height: Pixels,
    align: TextAlign,
    selection_bg: Option<Hsla>,
}

impl UiRichText {
    pub fn new(
        text: impl Into<SharedString>,
        runs: Vec<TextRun>,
        font_size: Pixels,
        line_height: Pixels,
    ) -> Self {
        Self {
            text: text.into(),
            runs,
            font_size,
            line_height,
            align: TextAlign::Left,
            selection_bg: None,
        }
    }

    pub fn align(mut self, align: TextAlign) -> Self {
        self.align = align;
        self
    }

    pub fn selection_bg(mut self, bg: Option<Hsla>) -> Self {
        self.selection_bg = bg;
        self
    }
}

impl Element for UiRichText {
    type RequestLayoutState = Rc<RefCell<Vec<WrappedLine>>>;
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
        let shaped_out = Rc::new(RefCell::new(Vec::<WrappedLine>::new()));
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
        let mut y = bounds.origin.y;
        let box_w = bounds.size.width;
        let lines_ref = lines.borrow();

        for shape in lines_ref.iter() {
            let origin = point(bounds.origin.x, y);
            if let Some(bg) = self.selection_bg {
                paint_wrapped_line_full_selection(
                    shape,
                    origin,
                    box_w,
                    self.font_size,
                    self.line_height,
                    self.align,
                    bg,
                    window,
                );
            }
            let _ = shape.paint(origin, self.line_height, self.align, None, window, cx);
            y += shape.size(self.line_height).height.max(self.line_height);
        }
    }
}
