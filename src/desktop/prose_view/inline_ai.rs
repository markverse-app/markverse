//! Anchored Inline AI panel (Prompting / Thinking / Diff Preview / Review) and Ghost Ink overlay.

use super::ai_effects::{
    build_feathered_streaming_text, render_capsule_edge_shimmer, render_ink_pulse_indicator,
    render_settle_sweep_once, render_shimmer_text,
};
use super::preview::render_markdown_preview_blocks;
use crate::ai::{GhostInkSession, InlineAiAction, InlineAiPhase, InlineAiSession};
use crate::desktop::assets::icon;
use crate::desktop::theme::Palette;
use crate::desktop::ui::{ButtonScale, ButtonTone, FeedbackTone, UiButton, UiInlineNotice};
use crate::desktop::writer::Writer;
use gpui_kit::{component::Sizable, prelude::*, *};

/// Anchored Inline AI Panel (Stages 1–3): Prompting / Thinking / Live Rich-Block Diff
/// Preview / Reviewing / L1 Error capsule, aligned cleanly with the prose column.
pub(super) fn render_inline_ai_panel(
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
            let diff_orig = session.diff_original_text();
            let segs = crate::ai::compute_inline_diff(&diff_orig, &commit_text);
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
                        .w(px(348.))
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
                        .child(div().flex_shrink_0().child(render_ink_pulse_indicator(
                            fp,
                            elapsed,
                            !is_thinking,
                            reduced,
                        )))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .child(render_shimmer_text(status_text, fp, elapsed, reduced)),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .w(px(36.))
                                .text_right()
                                .text_size(px(11.))
                                .text_color(Hsla {
                                    a: 0.72,
                                    ..rgb(fp.muted).into()
                                })
                                .child(timer_text),
                        )
                        .child(div().flex_shrink_0().child(hairline()))
                        .child(
                            div()
                                .id("inline-ai-stop")
                                .h(px(24.))
                                .px(px(8.))
                                .flex_shrink_0()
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
            let t = crate::i18n::current();
            let est_label_w = |s: &str| -> f32 {
                s.chars()
                    .map(|ch| if ch.is_ascii() { 7.4 } else { 12.6 })
                    .sum()
            };
            let actions_w: f32 = {
                // Accept (px 12*2 + icon 12 + gap 5) + Retry (px 9*2 + icon 11.5 + gap 4)
                // + Refine (px 9*2 + icon 11 + gap 4) + Reject (px 9*2 + icon 11 + gap 4)
                // + optional Append (px 10*2) & Diff (px 9*2) + hairline + gaps + shell px(6)*2.
                let mut w = 14.0
                    + (41.0 + est_label_w(t.inline_ai_accept))
                    + (33.5 + est_label_w(t.inline_ai_retry_variant))
                    + (33.0 + est_label_w(t.inline_ai_refine))
                    + (33.0 + est_label_w(t.ai_proposal_reject))
                    + 20.0;
                if !session.is_draft() {
                    w += (20.0 + est_label_w(t.inline_ai_append))
                        + (18.0 + est_label_w(t.inline_ai_diff))
                        + 6.0;
                }
                w.max(if session.is_draft() { 296.0 } else { 392.0 })
            };
            let refine_w: f32 = actions_w.max(456.0);
            let capsule_w = actions_w + (refine_w - actions_w) * rt;
            let act_stage_w = actions_w - 14.0;
            let refine_stage_w = refine_w - 14.0;
            let act_alpha = (1.0 - rt * 1.55).clamp(0.0, 1.0);
            let ref_alpha = ((rt - 0.12) / 0.88).clamp(0.0, 1.0);

            let build_actions = |fixed_w: Option<f32>, cx: &mut Context<Writer>| {
                div()
                    .when_some(fixed_w, |d, w| d.w(px(w)).flex_shrink_0())
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(4.))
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
                                    .hover(move |s| {
                                        s.bg(rgb(fp.hover)).text_color(rgb(fp.danger()))
                                    })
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
                                    .child(icon("close").with_size(px(11.)))
                                    .child(crate::i18n::current().ai_proposal_reject),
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
                .when(is_morphing || rt > 0.001, |d| d.w(px(capsule_w)))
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
                shell = shell.child(div().mt(px(1.)).child(build_actions(None, cx)));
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
                            .child(build_actions(Some(act_stage_w), cx)),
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
pub(super) fn render_ghost_ink_overlay(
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
