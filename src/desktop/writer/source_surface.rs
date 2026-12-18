//! Virtualized GPUI `Element` (`Surface`) and Markdown syntax highlighter for Source Mode.

use super::{Row, SOURCE_VIRTUALIZE_THRESHOLD, Writer};
use crate::desktop::theme::Palette;
use crate::markdown::Block;
use gpui_kit::{component::ActiveTheme, prelude::*, *};
use std::{cell::RefCell, ops::Range, rc::Rc};

pub(super) struct Surface {
    pub(super) writer: Entity<Writer>,
}
impl Element for Surface {
    type RequestLayoutState = Rc<RefCell<Vec<Row>>>;
    type PrepaintState = Vec<Row>;
    fn id(&self) -> Option<ElementId> {
        Some("writing-surface".into())
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let rows = Rc::new(RefCell::new(vec![]));
        let output = rows.clone();
        let writer = self.writer.clone();
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let id = window.request_measured_layout(style, move |known, available, window, cx| {
            let width = known
                .width
                .unwrap_or_else(|| match available.width {
                    AvailableSpace::Definite(w) => w,
                    _ => px(720.),
                })
                .max(px(80.));
            let view = writer.read(cx);
            let text = view.editor.text();
            let source_mode = view.editor.source_mode();
            let projection = view.editor.projection();
            let sel_head = view.editor.selection().head;
            let doc_head = view.editor.document.selection().head;
            let active_table = if source_mode {
                None
            } else {
                view.editor.table_at(doc_head)
            };
            let focus_range = if view.paragraph_focus && !text.is_empty() {
                let clamped = sel_head.min(text.len());
                let mut f_start = 0usize;
                for (pos, _) in text[..clamped].match_indices("\n\n") {
                    f_start = pos + 2;
                }
                let f_end = text[clamped..]
                    .find("\n\n")
                    .map_or(text.len(), |i| clamped + i);
                Some(f_start..f_end)
            } else {
                None
            };
            let mut top = px(0.);
            let mut start = 0;
            let mut prev_code = false;
            let mut prev_table: Option<usize> = None;
            let mut shaped = vec![];
            let source_lines: Vec<&str> = text.split('\n').collect();
            let total_source_lines = source_lines.len();
            let source_virt = source_mode && total_source_lines > SOURCE_VIRTUALIZE_THRESHOLD;
            let (sv_win_top, sv_win_bot) = if source_virt {
                let font_px = view.code_size.clamp(12., 18.);
                let line_h_px = font_px * 1.62;
                let line_w_px = (f32::from(width) - 52.0).max(40.0);
                let chars_per_line = (line_w_px / (font_px * 0.58)).max(12.0);
                let metrics = (font_px, f32::from(width).round());
                let mut sv = view.source_virtual.borrow_mut();
                sv.reconcile(metrics, total_source_lines);
                for (i, line) in source_lines.iter().enumerate() {
                    if sv.line_heights[i] <= 0.0 {
                        let wraps = ((line.chars().count().max(1) as f32) / chars_per_line)
                            .ceil()
                            .max(1.0);
                        sv.line_heights[i] = wraps * line_h_px;
                    }
                }
                let view_h = f32::from(view.scroll.bounds().size.height).max(900.0);
                let mut scroll_y = f32::from(-view.scroll.offset().y).max(0.0);
                let overscan = (view_h * 1.25).max(1000.0);
                // If caret reveal targets a line outside the current virtualized window
                // (e.g. Ctrl+Home / Ctrl+End / PageUp / PageDown), jump scroll immediately
                // before shaping so the destination lines render on this frame.
                if view.reveal {
                    let mut byte_acc = 0usize;
                    let mut caret_line = total_source_lines.saturating_sub(1);
                    for (idx, line) in source_lines.iter().enumerate() {
                        if sel_head <= byte_acc + line.len() {
                            caret_line = idx;
                            break;
                        }
                        byte_acc += line.len() + 1;
                    }
                    let target_y: f32 = sv.line_heights[..caret_line].iter().sum();
                    if target_y < (scroll_y - overscan * 0.5).max(0.0)
                        || target_y > scroll_y + view_h + overscan * 0.5
                    {
                        scroll_y = (target_y - view_h * 0.35).max(0.0);
                        view.scroll.set_offset(point(px(0.), px(-scroll_y)));
                    }
                }
                sv.last_virtual_scroll_y = scroll_y;
                ((scroll_y - overscan).max(0.0), scroll_y + view_h + overscan)
            } else {
                let mut sv = view.source_virtual.borrow_mut();
                sv.total_lines = if source_mode { total_source_lines } else { 0 };
                (0.0_f32, f32::MAX)
            };
            for (line_idx, line) in source_lines.into_iter().enumerate() {
                if source_virt {
                    let est_h = view.source_virtual.borrow().line_heights[line_idx];
                    let top_f = f32::from(top);
                    let contains_caret = sel_head >= start && sel_head <= start + line.len();
                    if !contains_caret && (top_f + est_h < sv_win_top || top_f > sv_win_bot) {
                        top += px(est_h);
                        start += line.len() + 1;
                        continue;
                    }
                }
                let heading = view.editor.heading_at(start);
                let block = view.editor.block_at(start);
                let code = matches!(block, Block::Code { .. });
                let src_start = projection.source_offset(start).unwrap_or(usize::MAX);
                let table_index = if !source_mode {
                    projection
                        .syntax
                        .tables
                        .iter()
                        .position(|t| t.full.start <= src_start && src_start < t.full.end)
                } else {
                    None
                };
                let image_index = if !source_mode
                    && table_index.is_none()
                    && matches!(block, Block::Paragraph)
                    && heading == 0
                {
                    let src_end = projection
                        .source_offset(start + line.len())
                        .unwrap_or(src_start);
                    projection
                        .syntax
                        .images
                        .iter()
                        .position(|img| img.full.start == src_start && img.full.end == src_end)
                } else {
                    None
                };
                if prev_code && !code {
                    top += px(14.);
                }
                if prev_table.is_some() && prev_table != table_index {
                    top += px(14.);
                }
                if let Some(ti) = table_index
                    && prev_table != Some(ti)
                {
                    top += if active_table == Some(ti) {
                        px(42.)
                    } else {
                        px(10.)
                    };
                }
                let thematic_break = !source_mode
                    && table_index.is_none()
                    && image_index.is_none()
                    && matches!(block, Block::Paragraph)
                    && heading == 0
                    && is_thematic_break(line);
                let gutter = if source_mode {
                    px(52.)
                } else {
                    match &block {
                        Block::List { depth, .. } => px(36. + *depth as f32 * 24.),
                        Block::Quote { depth } => px(16. + (*depth).saturating_sub(1) as f32 * 20.),
                        Block::Code { .. } => px(16.),
                        _ => px(0.),
                    }
                };
                let line_width =
                    (width - gutter - if code { px(16.) } else { px(0.) }).max(px(40.));
                if matches!(block, Block::Code { first: true, .. }) {
                    top += px(48.);
                } else if start > 0 && heading > 0 && !source_mode {
                    top += match heading {
                        1 => px(16.),
                        2 => px(14.),
                        3 => px(10.),
                        _ => px(6.),
                    };
                }
                let table_visual = table_index.is_some() && table_index != active_table;
                let image_visual =
                    image_index.is_some() && !(sel_head >= start && sel_head <= start + line.len());
                let font_size = if source_mode {
                    px(view.code_size.clamp(
                        f32::from(crate::typography::CODE_SIZE_MIN),
                        f32::from(crate::typography::CODE_SIZE_MAX),
                    ))
                } else {
                    px(view.prose_size
                        * if code || table_index.is_some() {
                            crate::typography::INLINE_CODE_SCALE
                        } else if heading > 0 {
                            crate::typography::heading_metrics(heading).scale
                        } else {
                            1.
                        })
                };
                let line_height = if source_mode {
                    font_size * crate::typography::CODE_BLOCK_LINE_HEIGHT
                } else if let (Some(ti), true) = (table_index, table_visual) {
                    let t = &projection.syntax.tables[ti];
                    if t.head.start <= src_start && src_start < t.head.end {
                        px(40.)
                    } else if t.delimiter.start <= src_start && src_start < t.delimiter.end {
                        px(1.)
                    } else {
                        px(38.)
                    }
                } else if image_visual {
                    px(220.)
                } else if matches!(block, Block::List { task: Some(_), .. }) {
                    px((view.prose_size * 1.85).max(34.))
                } else if thematic_break {
                    px(28.)
                } else if line.is_empty() && !text.is_empty() && !code {
                    px(view.prose_size * 0.85)
                } else if code || table_index.is_some() {
                    font_size * view.line_height_ratio
                } else if heading > 0 {
                    font_size
                        * match heading {
                            1 => 1.28,
                            2 => 1.32,
                            _ => 1.38,
                        }
                } else {
                    font_size * view.line_height_ratio
                };
                let effective_prose_font =
                    if view.serif && view.prose_font == crate::preferences::ProseFont::System {
                        crate::preferences::ProseFont::Serif
                    } else {
                        view.prose_font
                    };
                let use_code_font = source_mode || code || table_index.is_some();
                let mut font = font(if use_code_font {
                    crate::desktop::theme::resolve_code_font(&view.code_font_family, cx)
                } else {
                    crate::desktop::theme::resolve_prose_font(
                        effective_prose_font,
                        &view.prose_font_family,
                        &view.code_font_family,
                        cx,
                    )
                });
                font.fallbacks = if use_code_font {
                    crate::desktop::theme::prose_font_fallbacks(
                        crate::preferences::ProseFont::Mono,
                        cx,
                    )
                } else {
                    crate::desktop::theme::prose_font_fallbacks_for(
                        effective_prose_font,
                        &view.prose_font_family,
                        cx,
                    )
                };
                if use_code_font {
                    font.features = crate::desktop::theme::code_font_features(view.code_ligatures);
                }
                if heading > 0 {
                    font.weight = FontWeight::SEMIBOLD;
                }
                let shown: SharedString = if text.is_empty() {
                    match heading {
                        1 => crate::i18n::current().fmt_h1,
                        2 => crate::i18n::current().fmt_h2,
                        3 => crate::i18n::current().fmt_h3,
                        4..=6 => crate::i18n::current().ph_heading,
                        _ => crate::i18n::current().ph_legacy_empty,
                    }
                    .into()
                } else if line.is_empty() {
                    " ".into()
                } else {
                    line.to_owned().into()
                };
                let task_done = matches!(
                    block,
                    Block::List {
                        task: Some((_, true)),
                        ..
                    }
                );
                let is_quote = matches!(block, Block::Quote { .. });
                let dimmed = focus_range
                    .as_ref()
                    .is_some_and(|r| start + line.len() < r.start || start > r.end);
                let mut base_color: Hsla = if text.is_empty() {
                    Hsla {
                        a: 0.65,
                        ..rgb(view.palette.muted).into()
                    }
                } else if task_done {
                    rgb(view.palette.muted).into()
                } else if is_quote {
                    Hsla {
                        a: 0.82,
                        ..rgb(view.palette.ink).into()
                    }
                } else {
                    rgb(view.palette.ink).into()
                };
                if dimmed {
                    base_color.a *= 0.26;
                }
                let base_run = TextRun {
                    len: shown.len(),
                    font,
                    color: base_color,
                    background_color: None,
                    underline: None,
                    strikethrough: if task_done && !line.is_empty() {
                        Some(StrikethroughStyle {
                            thickness: px(1.),
                            color: Some(base_color),
                        })
                    } else {
                        None
                    },
                };
                let mut runs = Vec::new();
                if !line.is_empty() {
                    if source_mode {
                        runs = source_markdown_runs(line, &base_run, view.palette, dimmed);
                    } else if let Block::Code { index, .. } = &block {
                        let mut cursor = start;
                        for (range, color, bold, italic) in
                            view.code_tokens(*index, start..start + line.len())
                        {
                            if range.start > cursor {
                                let mut gap = base_run.clone();
                                gap.len = range.start - cursor;
                                runs.push(gap);
                            }
                            let mut run = base_run.clone();
                            run.len = range.len();
                            let mut c: Hsla = rgb(color).into();
                            if dimmed {
                                c.a *= 0.26;
                            }
                            run.color = c;
                            if bold {
                                run.font.weight = FontWeight::BOLD;
                            }
                            if italic {
                                run.font.style = FontStyle::Italic;
                            }
                            runs.push(run);
                            cursor = range.end;
                        }
                        if cursor > start && cursor < start + line.len() {
                            let mut tail = base_run.clone();
                            tail.len = start + line.len() - cursor;
                            runs.push(tail);
                        }
                    }
                    if runs.is_empty() {
                        for (range, style) in view.editor.styled_ranges(start..start + line.len()) {
                            let mut run = base_run.clone();
                            run.len = range.len();
                            if style.bold {
                                run.font.weight = FontWeight::BOLD;
                            }
                            if style.italic {
                                run.font.style = FontStyle::Italic;
                            }
                            if style.code {
                                run.font = gpui_kit::font(cx.theme().mono_font_family.clone());
                                let mut c: Hsla = rgb(view.palette.accent).into();
                                if dimmed {
                                    c.a *= 0.26;
                                }
                                run.color = c;
                                run.background_color = Some(Hsla {
                                    a: if dimmed { 0.2 } else { 0.72 },
                                    ..rgb(view.palette.hover).into()
                                });
                            }
                            if style.math {
                                run.font = gpui_kit::font(cx.theme().mono_font_family.clone());
                                let mut c: Hsla = rgb(view.palette.accent).into();
                                if dimmed {
                                    c.a *= 0.26;
                                }
                                run.color = c;
                                run.background_color = Some(Hsla {
                                    a: if dimmed { 0.15 } else { 0.45 },
                                    ..rgb(view.palette.hover).into()
                                });
                            }
                            if style.link.is_some() {
                                let mut c: Hsla = rgb(view.palette.accent).into();
                                if dimmed {
                                    c.a *= 0.26;
                                }
                                run.color = c;
                                run.underline = Some(UnderlineStyle {
                                    thickness: px(1.),
                                    color: Some(Hsla {
                                        a: if dimmed { 0.18 } else { 0.55 },
                                        ..rgb(view.palette.accent).into()
                                    }),
                                    wavy: false,
                                });
                            }
                            if style.strike {
                                run.strikethrough = Some(StrikethroughStyle {
                                    thickness: px(1.),
                                    color: None,
                                });
                            }
                            runs.push(run);
                        }
                    }
                }
                if runs.is_empty() {
                    runs.push(base_run.clone());
                }
                let marker = if let Block::List {
                    marker, task: None, ..
                } = &block
                {
                    if marker.is_empty() {
                        None
                    } else {
                        let mut run = base_run.clone();
                        run.len = marker.len();
                        let mut mc: Hsla = rgb(view.palette.muted).into();
                        if dimmed {
                            mc.a *= 0.26;
                        }
                        run.color = mc;
                        window
                            .text_system()
                            .shape_text(
                                marker.clone().into(),
                                px(view.prose_size),
                                &[run],
                                None,
                                None,
                            )
                            .ok()
                            .and_then(|v| v.into_iter().next())
                            .map(Rc::new)
                    }
                } else {
                    None
                };
                if let Ok(lines) =
                    window
                        .text_system()
                        .shape_text(shown, font_size, &runs, Some(line_width), None)
                {
                    let mut line_total_h = 0.0_f32;
                    for shape in lines {
                        let height = if table_visual || image_visual {
                            line_height
                        } else {
                            shape.size(line_height).height
                        };
                        line_total_h += f32::from(height);
                        shaped.push(Row {
                            range: start..start + line.len(),
                            shape: Rc::new(shape),
                            origin: point(gutter, top),
                            height,
                            line_height,
                            font_size,
                            block: block.clone(),
                            marker: marker.clone(),
                            width: line_width,
                            thematic_break,
                            table_index,
                            image_index,
                            line_no: source_mode.then_some(line_idx + 1),
                        });
                        top += height;
                    }
                    if source_virt && line_total_h > 0.0 {
                        let mut sv = view.source_virtual.borrow_mut();
                        if line_idx < sv.line_heights.len() {
                            sv.line_heights[line_idx] = line_total_h;
                        }
                    }
                }
                prev_code = code;
                prev_table = table_index;
                start += line.len() + 1;
            }
            if prev_code || prev_table.is_some() {
                top += px(14.);
            }
            *output.borrow_mut() = shaped;
            size(width, top.max(px(40.)))
        });
        (id, rows)
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        _window: &mut Window,
        cx: &mut App,
    ) -> Vec<Row> {
        let mut rows = state.borrow().clone();
        for row in &mut rows {
            row.origin += bounds.origin;
        }
        self.writer.update(cx, |writer, cx| {
            let controls_changed = writer.layout.len() != rows.len()
                || writer.layout.iter().zip(&rows).any(|(a, b)| {
                    a.origin != b.origin
                        || a.height != b.height
                        || a.width != b.width
                        || a.block != b.block
                        || a.table_index != b.table_index
                        || a.image_index != b.image_index
                });
            writer.layout = rows.clone();
            writer.bounds = bounds;
            // Child controls use the measured text geometry. Schedule their
            // next frame immediately after reflow rather than waiting for blink.
            if controls_changed {
                cx.notify();
            }
            if writer.reveal {
                if let Some(caret) = writer.caret(writer.editor.selection().head) {
                    let viewport = writer.scroll.bounds();
                    let current_offset = writer.scroll.offset();
                    let max_y = f32::from(writer.scroll.max_offset().y).abs();
                    let caret_content_y =
                        f32::from(caret.top() - viewport.top() - current_offset.y);
                    let view_h = f32::from(viewport.size.height);
                    let old_scroll = f32::from(-current_offset.y).max(0.0);
                    let mut new_scroll = None;
                    if writer.typewriter {
                        let target_y = (caret_content_y - view_h * 0.42).clamp(0.0, max_y);
                        writer.start_smooth_scroll(target_y, cx);
                    } else if view_h > 40.0 {
                        let margin_top = 36.0_f32;
                        let margin_bottom = (view_h * 0.22).clamp(48.0, 120.0);
                        let caret_h = f32::from(caret.size.height);
                        if caret_content_y < old_scroll + margin_top {
                            new_scroll = Some((caret_content_y - margin_top).clamp(0.0, max_y));
                        } else if caret_content_y + caret_h > old_scroll + view_h - margin_bottom {
                            new_scroll = Some(
                                (caret_content_y + caret_h - view_h + margin_bottom)
                                    .clamp(0.0, max_y),
                            );
                        }
                    }
                    if let Some(target_y) = new_scroll {
                        writer.scroll.set_offset(point(px(0.), px(-target_y)));
                        if writer.source_virtual.borrow().is_virtualized()
                            && (target_y - old_scroll).abs() >= 120.0
                        {
                            cx.notify();
                        }
                    }
                }
                writer.reveal = false;
            }
        });
        rows
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        rows: &mut Vec<Row>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let writer = self.writer.read(cx);
        let focus = writer.focus.clone();
        let selection = writer.editor.selection();
        let sel_range = selection.range();
        let p = writer.palette;
        let caret = writer.caret(selection.head);
        let marked = writer.editor.marked_range();
        let caret_visible =
            writer.caret_placed && writer.blink_on && !writer.read_only && focus.is_focused(window);
        let read_only = writer.read_only;
        let source_mode = writer.editor.source_mode();
        let active_table = if source_mode {
            None
        } else {
            writer
                .editor
                .table_at(writer.editor.document.selection().head)
        };

        if source_mode {
            // Subtle vertical gutter hairline separating line numbers from source text
            window.paint_quad(fill(
                Bounds::new(
                    point(bounds.left() + px(40.), bounds.top()),
                    size(px(1.), bounds.size.height),
                ),
                Hsla {
                    a: if p.dark { 0.45 } else { 0.55 },
                    ..rgb(p.edge).into()
                },
            ));
            let gutter_font = gpui_kit::font(cx.theme().mono_font_family.clone());
            let gutter_size = px((writer.code_size - 2.0).clamp(10.5, 13.0));
            for row in rows.iter() {
                let is_active =
                    selection.head >= row.range.start && selection.head <= row.range.end;
                if is_active {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(bounds.left() + px(42.), row.origin.y),
                            size((bounds.size.width - px(42.)).max(px(0.)), row.height),
                        ),
                        p.accent_soft(if p.dark { 0.10 } else { 0.055 }),
                    ));
                }
                if let Some(no) = row.line_no {
                    let num_str: SharedString = no.to_string().into();
                    let num_color: Hsla = if is_active {
                        rgb(p.accent).into()
                    } else {
                        Hsla {
                            a: if p.dark { 0.52 } else { 0.58 },
                            ..rgb(p.muted).into()
                        }
                    };
                    let run = TextRun {
                        len: num_str.len(),
                        font: gutter_font.clone(),
                        color: num_color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    if let Ok(shaped) = window.text_system().shape_text(
                        num_str,
                        gutter_size,
                        &[run],
                        Some(px(34.)),
                        None,
                    ) && let Some(line_shape) = shaped.into_iter().next()
                    {
                        let _ = line_shape.paint(
                            point(bounds.left(), row.origin.y),
                            row.line_height,
                            TextAlign::Right,
                            None,
                            window,
                            cx,
                        );
                    }
                }
            }
        }

        // Paint unified rounded cards for contiguous code blocks & active editable tables
        let mut i = 0;
        while i < rows.len() {
            if let Block::Code { index, .. } = rows[i].block {
                let first_origin = rows[i].origin;
                let card_width = rows[i].width + px(32.);
                let mut end = i;
                while end + 1 < rows.len()
                    && matches!(rows[end + 1].block, Block::Code { index: next, .. } if next == index)
                {
                    end += 1;
                }
                let card_top = first_origin.y - px(46.);
                let card_bottom = rows[end].origin.y + rows[end].height + px(12.);
                let card_bounds = Bounds::new(
                    point(first_origin.x - px(16.), card_top),
                    size(card_width, card_bottom - card_top),
                );
                window.paint_quad(quad(
                    card_bounds,
                    Corners::all(px(10.)),
                    rgb(p.rail),
                    Edges::all(px(1.)),
                    rgb(p.edge),
                    BorderStyle::Solid,
                ));
                window.paint_quad(fill(
                    Bounds::new(
                        point(card_bounds.left() + px(1.), card_top + px(36.)),
                        size(card_width - px(2.), px(1.)),
                    ),
                    Hsla {
                        a: 0.7,
                        ..rgb(p.edge).into()
                    },
                ));
                i = end + 1;
            } else if let Some(ti) = rows[i].table_index
                && active_table == Some(ti)
            {
                let first_origin = rows[i].origin;
                let width = rows[i].width;
                let mut end = i;
                while end + 1 < rows.len() && rows[end + 1].table_index == Some(ti) {
                    end += 1;
                }
                let card_top = first_origin.y - px(6.);
                let card_bottom = rows[end].origin.y + rows[end].height + px(8.);
                window.paint_quad(quad(
                    Bounds::new(
                        point(first_origin.x - px(10.), card_top),
                        size(width + px(20.), card_bottom - card_top),
                    ),
                    Corners::all(px(10.)),
                    rgb(p.rail),
                    Edges::all(px(1.)),
                    Hsla {
                        a: 0.65,
                        ..rgb(p.accent).into()
                    },
                    BorderStyle::Solid,
                ));
                i = end + 1;
            } else {
                i += 1;
            }
        }

        for row in rows.iter() {
            if let Block::Quote { depth } = row.block {
                for level in 0..depth {
                    window.paint_quad(quad(
                        Bounds::new(
                            point(
                                bounds.origin.x + px(level as f32 * 20.),
                                row.origin.y + px(2.),
                            ),
                            size(px(2.5), (row.height - px(4.)).max(px(2.))),
                        ),
                        Corners::all(px(1.25)),
                        Hsla {
                            a: 0.42,
                            ..rgb(p.accent).into()
                        },
                        Edges::default(),
                        transparent_black(),
                        BorderStyle::Solid,
                    ));
                }
            }
            if row.thematic_break {
                let caret_inside = selection.head >= row.range.start
                    && selection.head <= row.range.end
                    || (!sel_range.is_empty()
                        && sel_range.start <= row.range.end
                        && sel_range.end >= row.range.start);
                if !caret_inside {
                    let rule_y = row.origin.y + row.height / 2.;
                    window.paint_quad(fill(
                        Bounds::new(point(row.origin.x, rule_y), size(row.width, px(1.))),
                        rgb(p.edge),
                    ));
                }
            }
            if let Some(marker) = &row.marker {
                let _ = marker.paint(
                    row.origin - point(px(26.), px(0.)),
                    row.line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
        }
        if !read_only {
            window.handle_input(
                &focus,
                ElementInputHandler::new(bounds, self.writer.clone()),
                cx,
            );
        }
        {
            let writer = self.writer.read(cx);
            let active_search_range = writer
                .search_active_match
                .and_then(|idx| writer.search_matches.get(idx));
            let selection_is_active_search = active_search_range
                .is_some_and(|r| r.start == sel_range.start && r.end == sel_range.end);
            if !selection_is_active_search {
                for rect in selection_rects(rows, sel_range.clone()) {
                    window.paint_quad(fill(rect, p.selection_bg()));
                }
            }
            if !writer.search_matches.is_empty()
                && let (Some(first_row), Some(last_row)) = (rows.first(), rows.last())
            {
                let vis_start = first_row.range.start;
                let vis_end = last_row.range.end;
                let first_idx = writer
                    .search_matches
                    .partition_point(|r| r.end <= vis_start);
                for (offset, m) in writer.search_matches[first_idx..].iter().enumerate() {
                    if m.start >= vis_end {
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
                    let (border_widths, border_color) = if is_active {
                        (Edges::all(px(1.)), p.search_active_match_border())
                    } else {
                        (Edges::default(), transparent_black())
                    };
                    for rect in selection_rects(rows, m.clone()) {
                        let padded = Bounds::new(
                            point(rect.origin.x - px(1.), rect.origin.y),
                            size(rect.size.width + px(2.), rect.size.height),
                        );
                        window.paint_quad(quad(
                            padded,
                            Corners::all(px(3.)),
                            bg,
                            border_widths,
                            border_color,
                            BorderStyle::Solid,
                        ));
                    }
                }
            }
        }
        for row in rows.iter() {
            if row.table_index.is_some() && row.table_index != active_table {
                continue;
            }
            if row.image_index.is_some()
                && !(selection.head >= row.range.start && selection.head <= row.range.end)
            {
                continue;
            }
            if row.thematic_break {
                let caret_inside = selection.head >= row.range.start
                    && selection.head <= row.range.end
                    || (!sel_range.is_empty()
                        && sel_range.start <= row.range.end
                        && sel_range.end >= row.range.start);
                if !caret_inside {
                    continue;
                }
            }
            let _ = row.shape.paint(
                row.origin,
                row.line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
        if let Some(marked) = marked {
            for rect in selection_rects(rows, marked) {
                window.paint_quad(fill(
                    Bounds::new(
                        point(rect.left(), rect.bottom() - px(2.)),
                        size(rect.size.width, px(1.)),
                    ),
                    rgb(p.accent),
                ));
            }
        }
        if sel_range.is_empty()
            && caret_visible
            && let Some(caret) = caret
        {
            window.paint_quad(fill(caret, rgb(p.accent)));
        }
    }
}

fn source_markdown_runs(line: &str, base: &TextRun, p: Palette, dimmed: bool) -> Vec<TextRun> {
    let tint = |hex: u32, alpha: f32| {
        let mut c: Hsla = rgb(hex).into();
        c.a = if dimmed { alpha * 0.26 } else { alpha };
        c
    };
    let make_run = |len: usize, color: Hsla, weight: Option<FontWeight>, italic: bool| {
        let mut r = base.clone();
        r.len = len;
        r.color = color;
        if let Some(w) = weight {
            r.font.weight = w;
        }
        if italic {
            r.font.style = FontStyle::Italic;
        }
        r
    };

    let bytes = line.as_bytes();
    let indent = bytes
        .iter()
        .take_while(|&&b| b == b' ' || b == b'\t')
        .count();
    let rest = &line[indent..];

    // 1. ATX Headings (`# Title`)
    let hashes = rest.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) && rest.as_bytes().get(hashes) == Some(&b' ') {
        let prefix_len = indent + hashes + 1;
        let mut out = vec![make_run(
            prefix_len,
            tint(p.muted, 0.65),
            Some(FontWeight::SEMIBOLD),
            false,
        )];
        if line.len() > prefix_len {
            out.push(make_run(
                line.len() - prefix_len,
                tint(p.accent, 0.96),
                Some(FontWeight::SEMIBOLD),
                false,
            ));
        }
        return out;
    }

    // 2. Code fences (``` / ~~~)
    if rest.starts_with("```") || rest.starts_with("~~~") {
        let fence_ch = rest.as_bytes()[0];
        let fence_len = rest.bytes().take_while(|&b| b == fence_ch).count();
        let split = indent + fence_len;
        let mut out = vec![make_run(split, tint(p.accent, 0.90), None, false)];
        if line.len() > split {
            out.push(make_run(
                line.len() - split,
                tint(p.muted, 0.85),
                None,
                true,
            ));
        }
        return out;
    }

    // 3. Blockquotes (`> `)
    if rest.starts_with('>') {
        let mut q = 0usize;
        while q < rest.len() && matches!(rest.as_bytes()[q], b'>' | b' ') {
            q += 1;
        }
        let split = indent + q;
        let mut out = vec![make_run(split, tint(p.accent, 0.85), None, false)];
        if line.len() > split {
            out.push(make_run(
                line.len() - split,
                tint(p.muted, 0.92),
                None,
                false,
            ));
        }
        return out;
    }

    // 4. Table rows (`| ... |`)
    if rest.starts_with('|') {
        let is_delim = rest
            .bytes()
            .all(|b| matches!(b, b'|' | b'-' | b':' | b' ' | b'\t'));
        if is_delim {
            return vec![make_run(line.len(), tint(p.muted, 0.58), None, false)];
        }
        let mut out = Vec::new();
        let mut cur = 0usize;
        for (i, ch) in line.char_indices() {
            if ch == '|' {
                if i > cur {
                    out.push(make_run(i - cur, base.color, None, false));
                }
                out.push(make_run(1, tint(p.muted, 0.62), None, false));
                cur = i + 1;
            }
        }
        if cur < line.len() {
            out.push(make_run(line.len() - cur, base.color, None, false));
        }
        return out;
    }

    // 5. List / task markers (`- [ ] `, `- `, `1. `) + inline syntax highlights
    let mut out = Vec::new();
    let mut cursor = 0usize;
    let marker_len = if let Some(after) = rest
        .strip_prefix("- [ ] ")
        .or_else(|| rest.strip_prefix("- [x] "))
        .or_else(|| rest.strip_prefix("- [X] "))
        .or_else(|| rest.strip_prefix("* [ ] "))
        .or_else(|| rest.strip_prefix("* [x] "))
    {
        Some(rest.len() - after.len())
    } else if rest.starts_with("- ") || rest.starts_with("* ") || rest.starts_with("+ ") {
        Some(2)
    } else {
        let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digits > 0
            && rest.as_bytes().get(digits) == Some(&b'.')
            && rest.as_bytes().get(digits + 1) == Some(&b' ')
        {
            Some(digits + 2)
        } else {
            None
        }
    };
    if let Some(mlen) = marker_len {
        let split = indent + mlen;
        out.push(make_run(
            split,
            tint(p.accent, 0.88),
            Some(FontWeight::MEDIUM),
            false,
        ));
        cursor = split;
    }

    // Inline scan for `<html ...>`, `` `code` ``, `**bold**`, `[label](url)`
    let tag_color = tint(if p.dark { 0x7EB8DA } else { 0x2E6B8A }, 0.92);
    let code_color = tint(p.accent, 0.95);
    let link_color = tint(p.accent, 0.90);
    let muted_punct = tint(p.muted, 0.72);
    let mut i = cursor;
    while i < bytes.len() {
        if bytes[i] == b'`'
            && let Some(rel_end) = line[i + 1..].find('`')
        {
            let end = i + 1 + rel_end + 1;
            if i > cursor {
                out.push(make_run(i - cursor, base.color, None, false));
            }
            let mut r = make_run(end - i, code_color, None, false);
            r.background_color = Some(Hsla {
                a: if dimmed { 0.18 } else { 0.55 },
                ..rgb(p.hover).into()
            });
            out.push(r);
            cursor = end;
            i = end;
            continue;
        }
        if bytes[i] == b'<'
            && bytes
                .get(i + 1)
                .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'/')
            && let Some(rel_end) = line[i + 1..].find('>')
        {
            let end = i + 1 + rel_end + 1;
            if i > cursor {
                out.push(make_run(i - cursor, base.color, None, false));
            }
            out.push(make_run(end - i, tag_color, None, false));
            cursor = end;
            i = end;
            continue;
        }
        if i + 3 < bytes.len()
            && bytes[i] == b'*'
            && bytes[i + 1] == b'*'
            && let Some(rel_end) = line[i + 2..].find("**")
        {
            let end = i + 2 + rel_end + 2;
            if i > cursor {
                out.push(make_run(i - cursor, base.color, None, false));
            }
            out.push(make_run(2, muted_punct, None, false));
            if rel_end > 0 {
                out.push(make_run(rel_end, base.color, Some(FontWeight::BOLD), false));
            }
            out.push(make_run(2, muted_punct, None, false));
            cursor = end;
            i = end;
            continue;
        }
        if bytes[i] == b'['
            && let Some(rel_mid) = line[i + 1..].find("](")
            && let Some(rel_close) = line[i + 1 + rel_mid + 2..].find(')')
        {
            let mid = i + 1 + rel_mid;
            let end = mid + 2 + rel_close + 1;
            if i > cursor {
                out.push(make_run(i - cursor, base.color, None, false));
            }
            out.push(make_run(mid + 1 - i, link_color, None, false));
            out.push(make_run(end - (mid + 1), muted_punct, None, false));
            cursor = end;
            i = end;
            continue;
        }
        // Advance to next UTF-8 char boundary
        let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
        i += ch_len;
    }
    if cursor < line.len() {
        out.push(make_run(line.len() - cursor, base.color, None, false));
    }
    out
}

fn is_thematic_break(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.len() < 3 {
        return false;
    }
    let mut marker: Option<char> = None;
    let mut count = 0usize;
    for ch in trimmed.chars() {
        if ch == ' ' || ch == '\t' {
            continue;
        }
        if !matches!(ch, '-' | '*' | '_') {
            return false;
        }
        match marker {
            None => marker = Some(ch),
            Some(m) if m != ch => return false,
            _ => {}
        }
        count += 1;
    }
    count >= 3
}

pub(super) fn selection_rects(rows: &[Row], range: Range<usize>) -> Vec<Bounds<Pixels>> {
    if range.is_empty() {
        return vec![];
    }
    let mut rects = vec![];
    for row in rows {
        let start = range.start.max(row.range.start);
        let end = range.end.min(row.range.end);
        if start > end || range.end <= row.range.start || range.start > row.range.end {
            continue;
        }
        let a = row
            .shape
            .position_for_index(start - row.range.start, row.line_height)
            .unwrap_or_default();
        let b = row
            .shape
            .position_for_index(end - row.range.start, row.line_height)
            .unwrap_or_default();
        let mut y = a.y;
        while y <= b.y {
            let x = if y == a.y { a.x } else { px(0.) };
            let right = if y == b.y { b.x } else { row.shape.width() };
            rects.push(Bounds::new(
                row.origin + point(x, y),
                size((right - x).max(px(2.)), row.line_height),
            ));
            y += row.line_height;
        }
    }
    rects
}
