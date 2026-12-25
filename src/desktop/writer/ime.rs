//! Native IME / text-input protocol (`EntityInputHandler`) for `Writer`.

use super::source_surface::selection_rects;
use super::{Changed, Writer};
use crate::document::{Selection, utf16_to_byte};
use gpui_kit::{prelude::*, *};
use std::ops::Range;

impl EntityInputHandler for Writer {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        if self.is_prose_mode() {
            let (_, _, text) = self.prose.active_textblock_snapshot()?;
            let s = utf16_to_byte(&text, range.start, false);
            let e = utf16_to_byte(&text, range.end, true);
            let s_u16 = text[..s].encode_utf16().count();
            let e_u16 = text[..e].encode_utf16().count();
            *actual = Some(s_u16..e_u16);
            return Some(text[s..e].to_owned());
        }
        let range = self.editor.byte_range(range);
        *actual = Some(self.editor.utf16_range(range.clone()));
        Some(self.editor.text()[range].to_owned())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        if self.is_prose_mode() {
            let (start, end, _) = self.prose.active_textblock_snapshot()?;
            let sel = self.prose.selection();
            let from = sel.from().clamp(start, end) - start;
            let to = sel.to().clamp(start, end) - start;
            return Some(UTF16Selection {
                range: from..to,
                reversed: sel.anchor() > sel.head(),
            });
        }
        let s = self.editor.selection();
        Some(UTF16Selection {
            range: self.editor.utf16_range(s.range()),
            reversed: s.anchor > s.head,
        })
    }
    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.caret_placed = true;
        if self.is_prose_mode() {
            if let Some((start, end, _)) = self.prose.active_textblock_snapshot() {
                let a = (start + range.start).min(end);
                let b = (start + range.end).min(end);
                let cur = self.prose.selection();
                if cur.anchor() != a || cur.head() != b {
                    self.prose.set_text_selection(a, b);
                    self.prose_overlay_dirty = true;
                    self.changed(window, cx);
                }
            }
            return;
        }
        let range = self.editor.byte_range(range);
        let _ = self.editor.select_native(Selection {
            anchor: range.start,
            head: range.end,
        });
        self.changed(window, cx);
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        if self.is_prose_mode() {
            let (_, _, text) = self.prose.active_textblock_snapshot()?;
            return Some(text.encode_utf16().count());
        }
        Some(self.editor.text().encode_utf16().count())
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        if self.is_prose_mode() {
            let pre = self.prose.preedit()?;
            let (start, end, _) = self.prose.active_textblock_snapshot()?;
            let from = pre.from.clamp(start, end) - start;
            let to = pre.to.clamp(start, end) - start;
            return Some(from..to);
        }
        self.editor
            .marked_range()
            .map(|r| self.editor.utf16_range(r))
    }
    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_prose_mode() {
            self.prose.cancel_preedit();
            if self.slash_resume {
                self.slash = Some(0);
                self.slash_resume = false;
            }
            self.changed(window, cx);
            return;
        }
        let _ = self.editor.commit_composition(None);
        if self.slash_resume {
            self.slash = Some(0);
            self.slash_resume = false;
        }
        self.changed(window, cx);
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            if !text.is_empty() {
                cx.emit(Changed::ReadOnlyHint);
            }
            return;
        }
        self.caret_placed = true;
        self.selected_image = None;
        self.table_multi_select = None;
        if let Some(mut ghost) = self.ghost_ink.take() {
            ghost.cancel();
        }
        // Typing while the compact Magic Wand spell pill is open seamlessly expands it
        // into the single-line Spotlight input capsule with the first keystroke preserved.
        if !text.is_empty()
            && !self.inline_ai_input_open
            && matches!(
                self.inline_ai.as_ref().map(|s| &s.phase),
                Some(crate::ai::InlineAiPhase::Prompting)
            )
        {
            let cur = self.inline_ai_morph_t(cx);
            self.inline_ai_input_open = true;
            self.inline_ai_morph = if cx.reduce_motion() {
                None
            } else {
                Some((cx.background_executor().now(), cur, 1.0))
            };
            if let Some(input) = &self.inline_ai_prompt {
                let initial = text.to_owned();
                input.update(cx, |st, c| st.set_value(initial, window, c));
                window.focus(&input.focus_handle(cx), cx);
            }
            cx.notify();
            return;
        }
        if self.is_prose_mode() {
            let trigger = text == "/" && self.prose.can_open_slash();
            let had_preedit = self.prose.preedit().is_some();
            if had_preedit {
                self.prose.commit_preedit(text);
            } else {
                if let Some(r) = range
                    && let Some((start, end, _)) = self.prose.active_textblock_snapshot()
                {
                    let a = (start + r.start).min(end);
                    let b = (start + r.end).min(end);
                    let cur = self.prose.selection();
                    if cur.anchor() != a || cur.head() != b {
                        self.prose.set_text_selection(a, b);
                    }
                }
                self.prose.set_auto_pairs(self.auto_pairs);
                self.prose.insert_text(text);
            }
            if trigger || self.slash_resume || self.slash.is_some() {
                self.slash = Some(0);
            }
            self.slash_resume = false;
            if self.slash.is_some() {
                self.slash_scroll.scroll_to_item(0);
            }
            self.after_prose_edit(window, cx);
            return;
        }
        let now = std::time::Instant::now();
        let before = self.editor.document.selection();
        let revision = self.editor.document.revision();
        let typing = range.is_none()
            && self.editor.marked_range().is_none()
            && !text.is_empty()
            && !text.contains(['\r', '\n']);
        let group = typing
            && before.range().is_empty()
            && self.last_typing.is_some_and(|(time, version, head)| {
                now.duration_since(time).as_millis() < 750
                    && version == revision
                    && head == before.head
            });
        let trigger = text == "/" && self.editor.can_open_slash();
        let range = range.map(|r| self.editor.byte_range(r));
        let _ = self.editor.replace_native(range, text);
        if group {
            self.editor.document.coalesce_typing();
        }
        self.last_typing = typing.then_some((
            now,
            self.editor.document.revision(),
            self.editor.document.selection().head,
        ));
        if trigger || self.slash_resume || self.slash.is_some() {
            self.slash = Some(0)
        }
        self.slash_resume = false;
        if self.slash.is_some() {
            self.slash_scroll.scroll_to_item(0);
        }
        self.changed(window, cx);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            if !text.is_empty() {
                cx.emit(Changed::ReadOnlyHint);
            }
            return;
        }
        self.caret_placed = true;
        if self.is_prose_mode() {
            if let Some(r) = range
                && self.prose.preedit().is_none()
                && let Some((start, end, _)) = self.prose.active_textblock_snapshot()
            {
                let a = (start + r.start).min(end);
                let b = (start + r.end).min(end);
                let cur = self.prose.selection();
                if cur.anchor() != a || cur.head() != b {
                    self.prose.set_text_selection(a, b);
                }
            }
            self.prose.set_preedit(text);
            self.slash_resume |= self.slash.is_some();
            self.slash = None;
            self.changed(window, cx);
            return;
        }
        let range = range.map(|r| self.editor.byte_range(r));
        let selection =
            selected.map(|r| utf16_to_byte(text, r.start, false)..utf16_to_byte(text, r.end, true));
        let _ = self.editor.mark(range, text, selection);
        self.slash_resume |= self.slash.is_some();
        self.slash = None;
        self.changed(window, cx);
    }
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let fallback = || Bounds::new(bounds.origin, size(px(1.5), px(22.)));
        if self.is_prose_mode() {
            let target = if let Some((start, end, _)) = self.prose.active_textblock_snapshot() {
                if let Some(pre) = self.prose.preedit() {
                    let req = (start + range.start).clamp(start, end);
                    req.clamp(pre.from, pre.to)
                } else if range.start > 0 || range.end > 0 {
                    (start + range.start).clamp(start, end)
                } else {
                    self.prose.selection().head()
                }
            } else {
                self.prose.selection().head()
            };
            return self
                .prose_layout
                .borrow()
                .ime_bounds_for_pos(target, self.caret_downstream)
                .or_else(|| Some(fallback()));
        }
        let range = self.editor.byte_range(range);
        self.caret(range.start).or_else(|| Some(fallback()))
    }
    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        if self.is_prose_mode() {
            let sel = self.prose.selection();
            return self
                .prose_layout
                .borrow()
                .selection_rects(sel.from(), sel.to());
        }
        selection_rects(&self.layout, self.editor.byte_range(range))
    }
    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        if self.is_prose_mode() {
            let pos = self.prose_layout.borrow().pos_at(point)?;
            let (start, _, _) = self.prose.active_textblock_snapshot()?;
            return Some(pos.saturating_sub(start));
        }
        let at = self.hit(point);
        Some(self.editor.utf16_range(at..at).start)
    }
}
