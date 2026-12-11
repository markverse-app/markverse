//! Ambient paper shimmer, settle sweep, ink pulse, and feathered streaming text effects for Inline AI.

use crate::desktop::assets::icon;
use crate::desktop::theme::Palette;
use crate::desktop::writer::Writer;
use gpui_kit::{component::Sizable, prelude::*, *};

/// Brief in-place settled capsule anchored below the last edited block after
/// accepting an inline AI rewrite: `✓ 已应用 · 撤销 Ctrl+Z` with a subtle
/// draining progress hairline. Yields immediately to any new edit.
pub(super) fn render_ai_settled_capsule(
    started: std::time::Instant,
    p: Palette,
    cx: &mut Context<Writer>,
) -> AnyElement {
    let elapsed = cx
        .background_executor()
        .now()
        .saturating_duration_since(started)
        .as_secs_f32();
    let total = 3.6_f32;
    let remaining = (1.0 - elapsed / total).clamp(0.0, 1.0);
    let fade = if elapsed > total - 0.35 {
        ((total - elapsed) / 0.35).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let fp = p.floating();
    let t = crate::i18n::current();
    let ok_rgb = if fp.dark { 0x4ade80 } else { 0x15803d };
    let undo_kbd = if cfg!(target_os = "macos") {
        "⌘Z"
    } else {
        "Ctrl+Z"
    };

    div()
        .w_full()
        .mt(px(4.))
        .mb(px(4.))
        .flex()
        .items_center()
        .opacity(fade)
        .child(
            div()
                .id("inline-ai-settled-capsule")
                .relative()
                .overflow_hidden()
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(32.))
                .pl(px(11.))
                .pr(px(8.))
                .rounded_full()
                .bg(rgb(fp.paper))
                .border_1()
                .border_color(Hsla {
                    a: 0.72,
                    ..rgb(fp.edge).into()
                })
                .shadow_md()
                .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(fp.ink))
                        .child(
                            div()
                                .text_color(rgb(ok_rgb))
                                .child(icon("check").with_size(px(13.))),
                        )
                        .child(t.ai_proposal_applied),
                )
                .child(div().w(px(1.)).h(px(14.)).bg(Hsla {
                    a: 0.65,
                    ..rgb(fp.edge).into()
                }))
                .child(
                    div()
                        .id("inline-ai-settled-undo")
                        .cursor_pointer()
                        .px(px(6.))
                        .py(px(3.))
                        .rounded(px(6.))
                        .hover(move |s| s.bg(rgb(fp.hover)))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .text_size(px(12.))
                        .text_color(rgb(fp.muted))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|w, _, window, cx| {
                                cx.stop_propagation();
                                w.ai_settled_capsule = None;
                                if w.prose.undo() {
                                    w.after_prose_edit(window, cx);
                                } else {
                                    cx.notify();
                                }
                                w.focus(window, cx);
                            }),
                        )
                        .child(t.ai_proposal_undo)
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(Hsla {
                                    a: 0.72,
                                    ..rgb(fp.muted).into()
                                })
                                .child(undo_kbd),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .bottom(px(0.))
                        .left(px(0.))
                        .h(px(1.5))
                        .w(relative(remaining))
                        .bg(fp.accent_soft(if fp.dark { 0.72 } else { 0.55 })),
                ),
        )
        .into_any_element()
}

/// Stage 1 · Unified Breathing Container + Continuous Left Flowing Rail +
/// GPU Linear-Gradient Silk Shimmer (zero per-line jaggedness, zero vertical slice banding).
pub(super) fn render_soft_paper_shimmer(
    p: Palette,
    elapsed_secs: f32,
    has_prev: bool,
    has_next: bool,
    block_offset: usize,
    total_blocks: usize,
    reduced_motion: bool,
) -> AnyElement {
    let veil_a = if p.dark { 0.36 } else { 0.44 };
    let wash_a = if p.dark { 0.055 } else { 0.036 };
    let top_off = if has_prev { -5. } else { -4. };
    let bot_off = if has_next { -5. } else { -4. };

    if reduced_motion {
        let mut box_el = div()
            .absolute()
            .top(px(top_off))
            .bottom(px(bot_off))
            .left(px(-10.))
            .right(px(-10.))
            .bg(Hsla {
                a: veil_a,
                ..rgb(p.paper).into()
            })
            .child(div().absolute().inset_0().bg(p.accent_soft(wash_a)))
            .child(
                div()
                    .absolute()
                    .top(px(if has_prev { -4. } else { 3. }))
                    .bottom(px(if has_next { -4. } else { 3. }))
                    .left(px(0.))
                    .w(px(2.5))
                    .bg(p.accent_soft(if p.dark { 0.70 } else { 0.55 })),
            );
        if !has_prev {
            box_el = box_el.rounded_t(px(8.));
        }
        if !has_next {
            box_el = box_el.rounded_b(px(8.));
        }
        return box_el.into_any_element();
    }

    // Smooth 1.85s cycle with gentle sine-eased glide.
    let raw_phase = (elapsed_secs % 1.85) / 1.85;
    let phase = 0.5 - 0.5 * (raw_phase * std::f32::consts::PI).cos();
    let rail_phase = (elapsed_secs % 1.85) / 1.85;
    let accent = p.accent;
    let paper = p.paper;
    let sheen_peak = if p.dark { 0.095 } else { 0.068 };
    let rail_base_a = if p.dark { 0.24 } else { 0.18 };
    let rail_glow_a = if p.dark { 0.90 } else { 0.78 };
    let total_f = (total_blocks.max(1)) as f32;
    let blk_start = (block_offset as f32) / total_f;
    let blk_end = ((block_offset + 1) as f32) / total_f;

    let mut container = div()
        .absolute()
        .top(px(top_off))
        .bottom(px(bot_off))
        .left(px(-10.))
        .right(px(-10.))
        .overflow_hidden()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    // 1. Calm frosted paper veil (recedes original text to ~55% while AI reads).
                    window.paint_quad(fill(
                        bounds,
                        Hsla {
                            a: veil_a,
                            ..rgb(paper).into()
                        },
                    ));
                    // 2. Whisper-light unified warm tint across the entire bounding box.
                    window.paint_quad(fill(
                        bounds,
                        Hsla {
                            a: wash_a,
                            ..rgb(accent).into()
                        },
                    ));
                    // 3. Seamless GPU-interpolated diagonal silk sheen (2 adjacent linear_gradient quads).
                    let w = f32::from(bounds.size.width).max(1.0);
                    let band_w = (w * 0.48).clamp(160.0, 320.0);
                    let half_w = band_w * 0.5;
                    let center = -half_w + (w + band_w) * phase;
                    let clear = Hsla {
                        a: 0.0,
                        ..rgb(accent).into()
                    };
                    let peak = Hsla {
                        a: sheen_peak,
                        ..rgb(accent).into()
                    };
                    let lx0 = (center - half_w).max(0.0);
                    let lx1 = center.clamp(0.0, w);
                    if lx1 > lx0 {
                        let left_rect = Bounds::new(
                            point(bounds.origin.x + px(lx0), bounds.origin.y),
                            size(px(lx1 - lx0), bounds.size.height),
                        );
                        window.paint_quad(fill(
                            left_rect,
                            linear_gradient(
                                108.0,
                                linear_color_stop(clear, 0.0),
                                linear_color_stop(peak, 1.0),
                            ),
                        ));
                    }
                    let rx0 = center.clamp(0.0, w);
                    let rx1 = (center + half_w).min(w);
                    if rx1 > rx0 {
                        let right_rect = Bounds::new(
                            point(bounds.origin.x + px(rx0), bounds.origin.y),
                            size(px(rx1 - rx0), bounds.size.height),
                        );
                        window.paint_quad(fill(
                            right_rect,
                            linear_gradient(
                                108.0,
                                linear_color_stop(peak, 0.0),
                                linear_color_stop(clear, 1.0),
                            ),
                        ));
                    }
                    // 4. Continuous left vertical filament + traveling GPU light pulse across all blocks.
                    let rail_y0 = if has_prev { 0.0 } else { 4.0 };
                    let rail_y1 = f32::from(bounds.size.height) - if has_next { 0.0 } else { 4.0 };
                    let rail_h = (rail_y1 - rail_y0).max(2.0);
                    let rail_rect = Bounds::new(
                        point(bounds.origin.x, bounds.origin.y + px(rail_y0)),
                        size(px(2.5), px(rail_h)),
                    );
                    window.paint_quad(fill(
                        rail_rect,
                        Hsla {
                            a: rail_base_a,
                            ..rgb(accent).into()
                        },
                    ));
                    // Traveling luminous highlight segment along the continuous vertical rail.
                    let pulse_span = 0.34_f32;
                    let pulse_center = -pulse_span * 0.5 + (1.0 + pulse_span) * rail_phase;
                    let p0 = pulse_center - pulse_span * 0.5;
                    let p1 = pulse_center + pulse_span * 0.5;
                    let overlap_lo = p0.max(blk_start);
                    let overlap_hi = p1.min(blk_end);
                    if overlap_hi > overlap_lo {
                        let blk_span = (blk_end - blk_start).max(0.001);
                        let local_lo = ((overlap_lo - blk_start) / blk_span).clamp(0.0, 1.0);
                        let local_hi = ((overlap_hi - blk_start) / blk_span).clamp(0.0, 1.0);
                        let local_mid =
                            ((pulse_center - blk_start) / blk_span).clamp(local_lo, local_hi);
                        let y_top = rail_y0 + rail_h * local_lo;
                        let y_mid = rail_y0 + rail_h * local_mid;
                        let y_bot = rail_y0 + rail_h * local_hi;
                        let glow = Hsla {
                            a: rail_glow_a,
                            ..rgb(accent).into()
                        };
                        let rail_clear = Hsla {
                            a: 0.0,
                            ..rgb(accent).into()
                        };
                        if y_mid > y_top + 0.5 {
                            let top_seg = Bounds::new(
                                point(bounds.origin.x, bounds.origin.y + px(y_top)),
                                size(px(2.5), px(y_mid - y_top)),
                            );
                            window.paint_quad(fill(
                                top_seg,
                                linear_gradient(
                                    180.0,
                                    linear_color_stop(rail_clear, 0.0),
                                    linear_color_stop(glow, 1.0),
                                ),
                            ));
                        }
                        if y_bot > y_mid + 0.5 {
                            let bot_seg = Bounds::new(
                                point(bounds.origin.x, bounds.origin.y + px(y_mid)),
                                size(px(2.5), px(y_bot - y_mid)),
                            );
                            window.paint_quad(fill(
                                bot_seg,
                                linear_gradient(
                                    180.0,
                                    linear_color_stop(glow, 0.0),
                                    linear_color_stop(rail_clear, 1.0),
                                ),
                            ));
                        }
                    }
                },
            )
            .size_full(),
        );
    if !has_prev {
        container = container.rounded_t(px(8.));
    }
    if !has_next {
        container = container.rounded_b(px(8.));
    }
    container.into_any_element()
}

/// One-shot GPU luminous sweep that glides left-to-right across newly rewritten
/// text as it settles onto the paper (`duration` seconds, then fully transparent).
pub(super) fn render_settle_sweep_once(
    p: Palette,
    elapsed_secs: f32,
    duration_secs: f32,
    reduced_motion: bool,
) -> Option<AnyElement> {
    if reduced_motion || elapsed_secs >= duration_secs {
        return None;
    }
    let t = (elapsed_secs / duration_secs).clamp(0.0, 1.0);
    let progress = 1.0 - (1.0 - t).powi(3);
    let fade = (1.0 - t).powf(0.8);
    let accent = p.accent;
    let peak_a = (if p.dark { 0.11 } else { 0.075 }) * fade;
    Some(
        div()
            .absolute()
            .top(px(-2.))
            .bottom(px(-2.))
            .left(px(-6.))
            .right(px(-6.))
            .rounded(px(6.))
            .overflow_hidden()
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let w = f32::from(bounds.size.width).max(1.0);
                        let band_w = (w * 0.45).clamp(140.0, 260.0);
                        let half_w = band_w * 0.5;
                        let center = -half_w + (w + band_w) * progress;
                        let clear = Hsla {
                            a: 0.0,
                            ..rgb(accent).into()
                        };
                        let peak = Hsla {
                            a: peak_a,
                            ..rgb(accent).into()
                        };
                        let lx0 = (center - half_w).max(0.0);
                        let lx1 = center.clamp(0.0, w);
                        if lx1 > lx0 {
                            let rect = Bounds::new(
                                point(bounds.origin.x + px(lx0), bounds.origin.y),
                                size(px(lx1 - lx0), bounds.size.height),
                            );
                            window.paint_quad(fill(
                                rect,
                                linear_gradient(
                                    108.0,
                                    linear_color_stop(clear, 0.0),
                                    linear_color_stop(peak, 1.0),
                                ),
                            ));
                        }
                        let rx0 = center.clamp(0.0, w);
                        let rx1 = (center + half_w).min(w);
                        if rx1 > rx0 {
                            let rect = Bounds::new(
                                point(bounds.origin.x + px(rx0), bounds.origin.y),
                                size(px(rx1 - rx0), bounds.size.height),
                            );
                            window.paint_quad(fill(
                                rect,
                                linear_gradient(
                                    108.0,
                                    linear_color_stop(peak, 0.0),
                                    linear_color_stop(clear, 1.0),
                                ),
                            ));
                        }
                    },
                )
                .size_full(),
            )
            .into_any_element(),
    )
}

/// GPU-painted 3-dot ink pulse (Thinking) / 3-bar ink equalizer (Streaming)
/// indicator inside the floating AI loading capsule.
pub(super) fn render_ink_pulse_indicator(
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
pub(super) fn render_shimmer_text(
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
pub(super) fn render_capsule_edge_shimmer(p: Palette, elapsed_secs: f32) -> AnyElement {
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
pub(super) fn build_feathered_streaming_text(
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
