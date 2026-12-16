//! Inline AI staging bar and Ghost Ink continuation session controllers on `Writer`.

use super::{Changed, Writer};
use gpui_kit::{prelude::*, *};

impl Writer {
    /// Open the in-editor Inline AI staging bar on the current selection, enclosing block,
    /// or an explicit `block_override` (e.g. from the left gutter wand button).
    /// Defaults to Spotlight input mode (keyboard-triggered `Ctrl+K` / `/ai`).
    pub(in crate::desktop) fn open_inline_ai(
        &mut self,
        block_override: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_inline_ai_mode(block_override, true, window, cx);
    }

    /// Modality-adaptive entry for the Magic Wand:
    /// - `open_input = false`: pointer-first compact one-click spell pill (gutter wand / selection bubble)
    /// - `open_input = true`: keyboard-first single-line Spotlight command capsule (`Ctrl+K`)
    pub(in crate::desktop) fn open_inline_ai_mode(
        &mut self,
        block_override: Option<usize>,
        open_input: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_inline_ai_inner(block_override, None, open_input, window, cx);
    }

    /// Open inline AI scoped specifically to ONE direct item (`item_index`, draggable `unit_index`)
    /// inside a list (`bulletList` / `orderedList` / `taskList`), rather than selecting the entire list.
    pub(in crate::desktop) fn open_inline_ai_for_list_item(
        &mut self,
        block_index: usize,
        item_index: usize,
        unit_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_inline_ai_inner(
            Some(block_index),
            Some((block_index, item_index, unit_index)),
            false,
            window,
            cx,
        );
    }

    fn open_inline_ai_inner(
        &mut self,
        block_override: Option<usize>,
        list_item_override: Option<(usize, usize, usize)>,
        open_input: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only || !self.ai_enabled || !self.is_prose_mode() {
            return;
        }
        self.caret_placed = true;
        self.slash = None;
        self.selected_image = None;
        self.dismiss_ghost_ink(cx);
        if let Some(prev) = self.inline_ai.as_mut() {
            prev.cancel_inflight();
        }
        let sel = self.prose.selection();
        let (start_block_index, block_index, selection_range, original_text) =
            if let Some((b_idx, item_idx, _)) = list_item_override {
                let md = self
                    .prose
                    .list_item_markdown(b_idx, item_idx)
                    .unwrap_or_default();
                (b_idx, b_idx, None, md)
            } else if let Some(b_idx) = block_override {
                let md = self.prose.top_block_markdown(b_idx).unwrap_or_default();
                (b_idx, b_idx, None, md)
            } else if !sel.empty() {
                let start_b = self
                    .prose
                    .top_block_index_at(sel.from())
                    .or_else(|| self.prose.top_block_index_at(sel.to()))
                    .unwrap_or(0);
                let end_b = self
                    .prose
                    .top_block_index_at(sel.to())
                    .or_else(|| self.prose.top_block_index_at(sel.from()))
                    .unwrap_or(start_b);
                let (mut lo_b, mut hi_b) = (start_b.min(end_b), start_b.max(end_b));
                // Trim invisible leading/trailing empty paragraphs from multi-block
                // selections (e.g. Ctrl+A when a trailing empty paragraph sits below a
                // list or code block) so the AI highlight and command bar anchor snugly
                // on real content instead of an empty blank row.
                let doc = self.prose.doc();
                let is_empty_para = |idx: usize| -> bool {
                    idx < doc.child_count() && {
                        let node = doc.child(idx);
                        node.ty().name() == "paragraph" && node.content().size() == 0
                    }
                };
                while hi_b > lo_b && is_empty_para(hi_b) {
                    hi_b -= 1;
                }
                while lo_b < hi_b && is_empty_para(lo_b) {
                    lo_b += 1;
                }
                // If the user selected a single block and only whitespace / full-width
                // indentation sits outside the selection, upgrade to whole-block rewrite
                // so dirty leading spaces (e.g. `\u{3000}`, `&emsp;`) get cleaned up!
                if lo_b == hi_b
                    && self
                        .prose
                        .selection_prefix_suffix(sel.from(), sel.to())
                        .is_none()
                {
                    let md = self.prose.top_block_markdown(lo_b).unwrap_or_default();
                    (lo_b, lo_b, None, md)
                } else {
                    let sel_md = self.prose.selected_markdown();
                    (lo_b, hi_b, Some((sel.from(), sel.to())), sel_md)
                }
            } else {
                let b_idx = self.prose.top_block_index_at(sel.head()).unwrap_or(0);
                let md = self.prose.top_block_markdown(b_idx).unwrap_or_default();
                (b_idx, b_idx, None, md)
            };
        let (before, after) = self
            .prose
            .surrounding_context_range(start_block_index, block_index);
        let meta = crate::ai::DocumentMeta {
            title: self.prose.document_title(),
            breadcrumb: self.prose.heading_breadcrumb(start_block_index),
            target_kind: self.prose.target_kind_for(
                start_block_index,
                block_index,
                selection_range,
                &original_text,
            ),
        };
        let locked_h: f32 = {
            let layout = self.prose_layout.borrow();
            (start_block_index..=block_index)
                .filter_map(|i| layout.measured_heights.get(i).copied())
                .filter(|&h| h > 1.0)
                .sum()
        };
        let block_specs = if list_item_override.is_some() {
            Vec::new()
        } else {
            self.prose.build_block_specs(start_block_index, block_index)
        };
        self.ai_generation = self.ai_generation.wrapping_add(1);
        let mut session = crate::ai::InlineAiSession::new(
            block_index,
            selection_range,
            original_text,
            before,
            after,
            self.ai_generation,
        )
        .with_start_block(start_block_index)
        .with_meta(meta)
        .with_block_specs(block_specs)
        .with_locked_height(locked_h);
        if let Some((_, item_idx, unit_idx)) = list_item_override {
            session = session.with_list_item(unit_idx, item_idx);
        }
        let t = crate::i18n::t(self.language);
        let placeholder = if session.is_draft() {
            t.inline_ai_ph_draft
        } else {
            t.inline_ai_ph_edit
        };
        if self.inline_ai_prompt.is_none() {
            let input = cx.new(|c| {
                gpui_kit::component::input::TextareaState::new(window, c)
                    .placeholder(placeholder)
                    .soft_wrap(true)
                    .auto_grow(1, 5)
                    .submit_on_enter(true)
            });
            let sub = cx.subscribe_in(
                &input,
                window,
                |s, _, ev: &gpui_kit::component::input::InputEvent, w, c| match ev {
                    gpui_kit::component::input::InputEvent::PressEnter { shift: false, .. } => {
                        s.submit_inline_ai_input(w, c);
                    }
                    gpui_kit::component::input::InputEvent::Change => {
                        c.notify();
                    }
                    _ => {}
                },
            );
            self.inline_ai_prompt = Some(input);
            self.inline_ai_prompt_sub = Some(sub);
        } else if let Some(input) = &self.inline_ai_prompt {
            input.update(cx, |st, c| {
                st.set_value("", window, c);
                st.set_placeholder(placeholder, window, c);
            });
        }
        if self.inline_ai_speech.is_none() {
            let speech = cx.new(gpui_kit::component::speech::SpeechState::new);
            let sub = cx.subscribe_in(
                &speech,
                window,
                |s, _, ev: &gpui_kit::component::speech::SpeechEvent, w, c| {
                    use gpui_kit::component::speech::SpeechEvent;
                    let merge = |base: &str, spoken: &str| -> String {
                        let spoken = spoken.trim();
                        if base.is_empty() {
                            return spoken.to_owned();
                        }
                        if spoken.is_empty() {
                            return base.to_owned();
                        }
                        let needs_space = base
                            .chars()
                            .last()
                            .is_some_and(|ch| ch.is_ascii_alphanumeric())
                            && spoken
                                .chars()
                                .next()
                                .is_some_and(|ch| ch.is_ascii_alphanumeric());
                        if needs_space {
                            format!("{base} {spoken}")
                        } else {
                            format!("{base}{spoken}")
                        }
                    };
                    let end_pos = |text: &str| {
                        let mut line = 0u32;
                        let mut tail = text;
                        for (i, ch) in text.char_indices() {
                            if ch == '\n' {
                                line += 1;
                                tail = &text[i + 1..];
                            }
                        }
                        gpui_kit::component::input::Position::new(line, tail.chars().count() as u32)
                    };
                    match ev {
                        SpeechEvent::Started => {
                            s.inline_ai_speech_base = s
                                .inline_ai_prompt
                                .as_ref()
                                .map(|i| i.read(c).value().to_string())
                                .unwrap_or_default();
                            c.notify();
                        }
                        SpeechEvent::Partial(text) => {
                            let merged = merge(&s.inline_ai_speech_base, text.as_ref());
                            let pos = end_pos(&merged);
                            if let Some(input) = &s.inline_ai_prompt {
                                input.update(c, |st, c| {
                                    st.set_value(&merged, w, c);
                                    st.set_cursor_position(pos, w, c);
                                });
                            }
                            c.notify();
                        }
                        SpeechEvent::Final(text) => {
                            let base = std::mem::take(&mut s.inline_ai_speech_base);
                            let merged = merge(&base, text.as_ref());
                            let pos = end_pos(&merged);
                            if let Some(input) = &s.inline_ai_prompt {
                                input.update(c, |st, c| {
                                    st.set_value(&merged, w, c);
                                    st.set_cursor_position(pos, w, c);
                                });
                            }
                            c.notify();
                        }
                        SpeechEvent::Cancelled => {
                            let base = std::mem::take(&mut s.inline_ai_speech_base);
                            let pos = end_pos(&base);
                            if let Some(input) = &s.inline_ai_prompt {
                                input.update(c, |st, c| {
                                    st.set_value(&base, w, c);
                                    st.set_cursor_position(pos, w, c);
                                });
                            }
                            c.notify();
                        }
                        SpeechEvent::Error(err) => {
                            s.inline_ai_speech_base.clear();
                            c.emit(super::Changed::SpeechError(err.clone()));
                            c.notify();
                        }
                    }
                },
            );
            self.inline_ai_speech = Some(speech);
            self.inline_ai_speech_sub = Some(sub);
        } else if let Some(speech) = &self.inline_ai_speech
            && speech.read(cx).status().is_active()
        {
            self.inline_ai_speech_base.clear();
            speech.update(cx, |st, c| st.cancel(c));
        }
        self.inline_ai = Some(session);
        self.inline_ai_input_open = true;
        self.inline_ai_refine_open = false;
        self.inline_ai_diff_open = false;
        self.inline_ai_morph = None;
        self.inline_ai_refine_morph = None;
        if let Some(input) = &self.inline_ai_prompt {
            window.focus(&input.focus_handle(cx), cx);
        }
        let _ = open_input;
        cx.notify();
    }

    pub(in crate::desktop) fn inline_ai_morph_t(&self, cx: &App) -> f32 {
        let rest = if self.inline_ai_input_open { 1.0 } else { 0.0 };
        let Some((started, from, to)) = self.inline_ai_morph else {
            return rest;
        };
        if cx.reduce_motion() {
            return to;
        }
        let u = (cx
            .background_executor()
            .now()
            .saturating_duration_since(started)
            .as_secs_f32()
            / 0.34)
            .clamp(0.0, 1.0);
        // Graceful cubic ease-out: smooth launch, unhurried settle.
        let eased = 1.0 - (1.0 - u).powi(3);
        from + (to - from) * eased
    }

    pub(in crate::desktop) fn inline_ai_refine_morph_t(&self, cx: &App) -> f32 {
        let rest = if self.inline_ai_refine_open { 1.0 } else { 0.0 };
        let Some((started, from, to)) = self.inline_ai_refine_morph else {
            return rest;
        };
        if cx.reduce_motion() {
            return to;
        }
        let u = (cx
            .background_executor()
            .now()
            .saturating_duration_since(started)
            .as_secs_f32()
            / 0.34)
            .clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - u).powi(3);
        from + (to - from) * eased
    }

    pub(in crate::desktop) fn set_inline_ai_refine_open(
        &mut self,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cur = self.inline_ai_refine_morph_t(cx);
        let target = if open { 1.0 } else { 0.0 };
        self.inline_ai_refine_open = open;
        self.inline_ai_refine_morph = if cx.reduce_motion() {
            None
        } else {
            Some((cx.background_executor().now(), cur, target))
        };
        if open {
            if let Some(input) = &self.inline_ai_prompt {
                input.update(cx, |st, c| st.set_value("", window, c));
                window.focus(&input.focus_handle(cx), cx);
            }
        } else {
            self.focus(window, cx);
        }
        cx.notify();
    }

    pub(in crate::desktop) fn submit_inline_ai_action(
        &mut self,
        action: crate::ai::InlineAiAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let label = action.label_zh().to_owned();
        if let Some(session) = self.inline_ai.as_mut() {
            session.temperature_cap = action.temperature_cap();
        }
        self.submit_inline_ai_with_label(action.directive(), Some(label), window, cx);
    }

    /// One-click AI fix for a Mermaid code block that failed strict parsing.
    /// Reuses the standard Inline AI streaming + diff review flow with a low
    /// temperature cap so the user can inspect and accept/reject or undo in one step.
    pub(in crate::desktop) fn fix_mermaid_with_ai(
        &mut self,
        node_pos: usize,
        error: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only || !self.ai_enabled || !self.is_prose_mode() {
            return;
        }
        let Some(block_index) = self.prose.top_block_index_at(node_pos.saturating_add(1)) else {
            return;
        };
        self.open_inline_ai_mode(Some(block_index), false, window, cx);
        if let Some(session) = self.inline_ai.as_mut() {
            session.temperature_cap = Some(0.2);
        }
        let label = match self.language {
            crate::preferences::UiLanguage::ZhCn => "AI 修复 Mermaid",
            crate::preferences::UiLanguage::ZhTw => "AI 修復 Mermaid",
            crate::preferences::UiLanguage::Ja => "AI で Mermaid を修正",
            crate::preferences::UiLanguage::Ko => "AI로 Mermaid 수정",
            crate::preferences::UiLanguage::En => "AI Fix Mermaid",
        };
        let instruction = format!(
            "Fix the Mermaid syntax error in this ```mermaid code block. \
             Preserve all original labels, node names, language, and diagram intent. \
             Output ONLY the corrected fenced ```mermaid code block with no extra commentary.\n\
             Parser error: {error}"
        );
        self.submit_inline_ai_with_label(instruction, Some(label.to_owned()), window, cx);
    }

    pub(in crate::desktop) fn submit_inline_ai(
        &mut self,
        instruction: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.submit_inline_ai_with_label(instruction, None, window, cx);
    }

    fn submit_inline_ai_with_label(
        &mut self,
        instruction: String,
        display_label: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let trimmed = instruction.trim().to_owned();
        if trimmed.is_empty() {
            return;
        }
        let Some(session) = self.inline_ai.as_mut() else {
            return;
        };
        let (extra_system, messages) = session.build_messages(&trimmed);
        let temperature_cap = session.temperature_cap;
        self.ai_generation = self.ai_generation.wrapping_add(1);
        let generation = self.ai_generation;
        let abort = crate::ai::AbortHandle::new();
        session.generation = generation;
        if let Some(label) = display_label {
            session.begin_thinking_with_label(trimmed, label, abort.clone());
        } else {
            session.begin_thinking(trimmed, abort.clone());
        }
        self.inline_ai_refine_open = false;
        self.inline_ai_diff_open = false;
        if let Some(input) = &self.inline_ai_prompt {
            input.update(cx, |st, c| st.set_value("", window, c));
        }
        self.focus(window, cx);
        cx.emit(Changed::InlineAiRun {
            generation,
            extra_system,
            messages,
            temperature_cap,
            abort,
        });
        cx.notify();
    }

    pub(in crate::desktop) fn submit_inline_ai_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(input) = self.inline_ai_prompt.clone() else {
            return;
        };
        let text = input.read(cx).value().trim().to_owned();
        if let Some(speech) = &self.inline_ai_speech
            && speech.read(cx).status().is_active()
        {
            self.inline_ai_speech_base.clear();
            speech.update(cx, |st, c| st.cancel(c));
        }
        if !text.is_empty() {
            self.submit_inline_ai(text, window, cx);
        } else if let Some(is_draft) = self.inline_ai.as_ref().map(|s| s.is_draft()) {
            // Pressing Enter or clicking the primary button with an empty input
            // triggers autonomous Agent optimization (or smart drafting on empty blocks).
            let action = if is_draft {
                crate::ai::InlineAiAction::Draft
            } else {
                crate::ai::InlineAiAction::AutoOptimize
            };
            self.submit_inline_ai_action(action, window, cx);
        }
    }

    pub(in crate::desktop) fn retry_inline_ai(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((inst, label)) = self
            .inline_ai
            .as_ref()
            .map(|s| (s.instruction.clone(), s.display_label.clone()))
        else {
            return;
        };
        if !inst.trim().is_empty() {
            if let Some(s) = self.inline_ai.as_mut() {
                s.phase = crate::ai::InlineAiPhase::Prompting;
            }
            let lbl = (!label.is_empty()).then_some(label);
            self.submit_inline_ai_with_label(inst, lbl, window, cx);
        }
    }

    pub(in crate::desktop) fn toggle_inline_ai_diff(&mut self, cx: &mut Context<Self>) {
        self.inline_ai_diff_open = !self.inline_ai_diff_open;
        cx.notify();
    }

    pub(in crate::desktop) fn accept_inline_ai(
        &mut self,
        append: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let Some(mut session) = self.inline_ai.take() else {
            return;
        };
        self.inline_ai_input_open = false;
        self.inline_ai_refine_open = false;
        self.inline_ai_diff_open = false;
        session.cancel_inflight();
        let md = session.commit_markdown();
        if md.is_empty() && session.edit_ops.is_empty() {
            self.focus(window, cx);
            cx.notify();
            return;
        }
        let settled_block = if append {
            if md.is_empty() {
                None
            } else {
                self.prose
                    .insert_markdown_after_block(session.block_index, &md)
            }
        } else if let Some(item_idx) = session.target_item_index {
            if !md.is_empty() {
                self.prose
                    .replace_list_item_with_markdown(session.block_index, item_idx, &md)
            } else {
                None
            }
        } else if !session.edit_ops.is_empty() {
            self.prose
                .apply_edit_ops(&session.edit_ops, session.selection_range)
        } else if let Some((from, to)) = session.selection_range {
            if !md.is_empty() && self.prose.replace_range_with_markdown(from, to, &md) {
                Some(session.block_index)
            } else {
                None
            }
        } else if !md.is_empty() {
            self.prose.replace_top_block_range_with_markdown(
                session.start_block_index,
                session.block_index,
                &md,
            )
        } else {
            None
        };
        if let Some(b_idx) = settled_block {
            let start_b = session.start_block_index.min(b_idx);
            let end_b = self
                .prose
                .top_block_index_at(self.prose.selection().head())
                .unwrap_or(b_idx)
                .max(b_idx);
            let now = cx.background_executor().now();
            self.ai_settle_flash = Some((start_b, end_b, now));
            self.after_prose_edit(window, cx);
            self.ai_settled_capsule = Some((end_b, now));
        } else {
            cx.notify();
        }
        self.focus(window, cx);
    }

    pub(in crate::desktop) fn dismiss_inline_ai(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(speech) = &self.inline_ai_speech
            && speech.read(cx).status().is_active()
        {
            self.inline_ai_speech_base.clear();
            speech.update(cx, |st, c| st.cancel(c));
        }
        if let Some(mut session) = self.inline_ai.take() {
            session.cancel_inflight();
            self.inline_ai_input_open = false;
            self.inline_ai_refine_open = false;
            self.focus(window, cx);
            cx.notify();
        }
    }

    pub(in crate::desktop) fn on_inline_ai_delta(
        &mut self,
        generation: u64,
        delta: &str,
        reasoning: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.inline_ai.as_mut()
            && session.generation == generation
        {
            if reasoning {
                session.push_reasoning(delta);
            } else {
                session.push_delta(delta);
            }
            cx.notify();
        }
    }

    pub(in crate::desktop) fn on_inline_ai_finish(
        &mut self,
        generation: u64,
        err: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.inline_ai.as_mut()
            && session.generation == generation
        {
            match err {
                Some(msg) => session.fail(msg),
                None => session.finish_stream(),
            }
            cx.notify();
        }
    }

    /// Trigger quiet Ghost Ink continuation (`Alt+\`) at the current caret position.
    pub(in crate::desktop) fn trigger_ghost_continue(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only || !self.ai_enabled || !self.is_prose_mode() {
            return;
        }
        self.caret_placed = true;
        self.slash = None;
        self.selected_image = None;
        self.dismiss_inline_ai(window, cx);
        self.dismiss_ghost_ink(cx);

        let caret_pos = self.prose.selection().head();
        let block_index = self.prose.top_block_index_at(caret_pos).unwrap_or(0);
        let (before_blocks, after_blocks) = self.prose.surrounding_context(block_index);
        let (before_in_block, after_in_block) = self.prose.cursor_split_in_block(caret_pos);
        let before = if before_blocks.is_empty() {
            before_in_block
        } else if before_in_block.is_empty() {
            before_blocks
        } else {
            format!("{before_blocks}\n\n{before_in_block}")
        };
        let after = if after_in_block.is_empty() {
            after_blocks
        } else if after_blocks.is_empty() {
            after_in_block
        } else {
            format!("{after_in_block}\n\n{after_blocks}")
        };
        if before.trim().is_empty() {
            return;
        }
        let meta = crate::ai::DocumentMeta {
            title: self.prose.document_title(),
            breadcrumb: self.prose.heading_breadcrumb(block_index),
            target_kind: crate::ai::TargetKind::Paragraph,
        };
        let (extra_system, messages) =
            crate::ai::GhostInkSession::build_continuation_messages_with_meta(
                &meta, &before, &after,
            );
        self.ai_generation = self.ai_generation.wrapping_add(1);
        let generation = self.ai_generation;
        let abort = crate::ai::AbortHandle::new();
        self.ghost_ink = Some(
            crate::ai::GhostInkSession::new(caret_pos, block_index, abort.clone(), generation)
                .with_context(before, after),
        );
        cx.emit(Changed::GhostContinueRun {
            generation,
            extra_system,
            messages,
            temperature_cap: Some(crate::ai::GHOST_CONTINUE_TEMPERATURE_CAP),
            abort,
        });
        cx.notify();
    }

    pub(in crate::desktop) fn accept_ghost_ink(
        &mut self,
        all: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let Some(mut ghost) = self.ghost_ink.take() else {
            return;
        };
        let chunk = if all {
            ghost.cancel();
            std::mem::take(&mut ghost.text)
        } else {
            let next = ghost.take_next_sentence().unwrap_or_default();
            if !ghost.text.is_empty() || ghost.streaming || ghost.thinking {
                let inserted_u16 = crate::rich_editor::model::utf16_len(&next);
                ghost.caret_pos = ghost.caret_pos.saturating_add(inserted_u16);
                self.ghost_ink = Some(ghost);
            } else {
                ghost.cancel();
            }
            next
        };
        if !chunk.is_empty() {
            let pos = self.prose.selection().head();
            if self.prose.insert_ghost_ink_at(pos, &chunk) {
                let start_b = self.prose.top_block_index_at(pos).unwrap_or(0);
                let end_b = self
                    .prose
                    .top_block_index_at(self.prose.selection().head())
                    .unwrap_or(start_b)
                    .max(start_b);
                self.ai_settle_flash = Some((start_b, end_b, cx.background_executor().now()));
                self.after_prose_edit(window, cx);
                return;
            }
        }
        cx.notify();
    }

    pub(in crate::desktop) fn dismiss_ghost_ink(&mut self, cx: &mut Context<Self>) {
        if let Some(mut ghost) = self.ghost_ink.take() {
            ghost.cancel();
            cx.notify();
        }
    }

    pub(in crate::desktop) fn on_ghost_ink_delta(
        &mut self,
        generation: u64,
        delta: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(ghost) = self.ghost_ink.as_mut()
            && ghost.generation == generation
        {
            ghost.push_delta(delta);
            cx.notify();
        }
    }

    pub(in crate::desktop) fn on_ghost_ink_finish(
        &mut self,
        generation: u64,
        err: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(ghost) = self.ghost_ink.as_mut()
            && ghost.generation == generation
        {
            if err.is_some() || ghost.text.trim().is_empty() {
                self.ghost_ink = None;
            } else {
                ghost.finish();
            }
            cx.notify();
        }
    }
}
