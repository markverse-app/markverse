//! Persistent collapsible right-side AI Companion Chat Drawer (`Ctrl+J` / `⌘J`)
//! with transparent `@` multi-file/selection context chips, live Markdown streaming,
//! collapsible reasoning trace, and reviewable single-undo document insertion actions.

use super::{
    assets::icon,
    prose_view::render_markdown_preview_blocks,
    ui::{ButtonScale, ButtonTone, FeedbackTone, UiButton, UiInlineNotice, UiKbd, UiTextArea},
    views::button,
    workbench::{Panel, Workbench},
};
use crate::{
    ai::{
        AbortHandle, AiError, AiManager, ChatAttachment, ChatRole, ContextKind, StreamEvent,
        ai_preset, extract_insertable_markdown,
    },
    preferences::UiLanguage,
    storage,
};
use gpui_kit::base::Disableable;
use gpui_kit::{
    component::{
        Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        scroll::ScrollableElement,
    },
    prelude::*,
    *,
};
use std::{path::PathBuf, sync::mpsc};

pub(super) const AI_DRAWER_WIDTH_MIN: f32 = 300.0;
pub(super) const AI_DRAWER_WIDTH_DEFAULT: f32 = 360.0;
pub(super) const AI_DRAWER_WIDTH_MAX: f32 = 520.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChatApplyMode {
    InsertAtCursor,
    ReplaceSelection,
    NewNote,
}

impl Workbench {
    pub(super) fn toggle_ai_drawer(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if !self.prefs.ai.enabled {
            self.settings_tab = 5;
            self.show_panel(Panel::Appearance, w, c);
            return;
        }
        self.ai_drawer_open = !self.ai_drawer_open;
        if self.ai_drawer_open {
            // Narrow-window space discipline: keep at least ~460 DIP for prose.
            let vw = f32::from(w.viewport_size().width);
            if self.sidebar && vw - self.sidebar_width - self.ai_drawer_width < 460.0 {
                self.sidebar = false;
                self.sidebar_resizing = false;
                self.sidebar_resize_hover = false;
                self.sidebar_resize_anchor = None;
            }
            w.focus(&self.ai_chat_input.focus_handle(c), c);
        } else {
            self.ai_drawer_resizing = false;
            self.ai_drawer_resize_hover = false;
            self.ai_drawer_resize_anchor = None;
            self.ai_context_picker_open = false;
            self.focus_writer(w, c);
        }
        c.notify();
    }

    pub(super) fn finish_ai_drawer_resize(&mut self, c: &mut Context<Self>) {
        if !self.ai_drawer_resizing {
            return;
        }
        self.ai_drawer_resizing = false;
        self.ai_drawer_resize_anchor = None;
        self.ai_drawer_width = self
            .ai_drawer_width
            .round()
            .clamp(AI_DRAWER_WIDTH_MIN, AI_DRAWER_WIDTH_MAX);
        c.notify();
    }

    pub(super) fn open_ai_settings(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.settings_tab = 5;
        self.show_panel(Panel::Appearance, w, c);
    }

    pub(super) fn clear_ai_chat(&mut self, c: &mut Context<Self>) {
        self.cancel_ai_chat(c);
        self.ai_chat.clear();
        self.ai_context_picker_open = false;
        self.attach_active_document_to_chat(c);
        c.notify();
    }

    pub(super) fn attach_active_document_to_chat(&mut self, c: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let content = tab.writer.read(c).editor.document.source().to_owned();
        if content.trim().is_empty() {
            return;
        }
        let label = format!("当前文档 · {}", tab.name);
        self.ai_chat.add_attachment(ChatAttachment {
            id: format!("tab:{}", tab.id),
            kind: ContextKind::ActiveDocument,
            label,
            path: tab.path.clone(),
            content,
        });
        c.notify();
    }

    pub(super) fn attach_active_selection_to_chat(&mut self, c: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let tab_path = tab.path.clone();
        let writer = tab.writer.read(c);
        let sel_md = if writer.uses_prose_canvas() {
            writer.prose.selected_markdown()
        } else {
            let r = writer.editor.selection().range();
            writer.editor.text().get(r).unwrap_or_default().to_owned()
        };
        if sel_md.trim().is_empty() {
            self.notice = Some("请先在文档中选中一段文字".into());
            c.notify();
            return;
        }
        self.ai_chat.add_attachment(ChatAttachment {
            id: "selection".into(),
            kind: ContextKind::Selection,
            label: "当前选区".into(),
            path: tab_path,
            content: sel_md,
        });
        self.ai_context_picker_open = false;
        c.notify();
    }

    pub(super) fn attach_tab_to_chat(&mut self, tab_idx: usize, c: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(tab_idx) else {
            return;
        };
        let content = tab.writer.read(c).editor.document.source().to_owned();
        self.ai_chat.add_attachment(ChatAttachment {
            id: format!("tab:{}", tab.id),
            kind: if tab_idx == self.active {
                ContextKind::ActiveDocument
            } else {
                ContextKind::File
            },
            label: tab.name.clone(),
            path: tab.path.clone(),
            content,
        });
        self.ai_context_picker_open = false;
        c.notify();
    }

    pub(super) fn attach_workspace_file_to_chat(
        &mut self,
        path: PathBuf,
        label: String,
        c: &mut Context<Self>,
    ) {
        self.ai_context_picker_open = false;
        let id = format!("file:{}", path.display());
        let p_clone = path.clone();
        let worker = c
            .background_executor()
            .spawn(async move { storage::open_bounded(&p_clone, 512 * 1024) });
        c.spawn(async move |this, cx| {
            let res = worker.await;
            let _ = this.update(cx, |s, c| {
                match res {
                    Ok(snap) => {
                        s.ai_chat.add_attachment(ChatAttachment {
                            id,
                            kind: ContextKind::File,
                            label,
                            path: Some(path),
                            content: snap.source.to_string(),
                        });
                    }
                    Err(e) => {
                        s.notice = Some(format!("读取上下文文件失败：{e}"));
                    }
                }
                c.notify();
            });
        })
        .detach();
    }

    pub(super) fn cancel_ai_chat(&mut self, c: &mut Context<Self>) {
        if let Some(handle) = self.ai_chat_abort.take() {
            handle.abort();
        }
        if let Some(turn_id) = self.ai_chat_active_turn.take() {
            self.ai_chat.finish_turn(turn_id, None);
        }
        self.ai_chat_busy = false;
        c.notify();
    }

    pub(super) fn send_ai_chat_message(
        &mut self,
        prompt_override: Option<String>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.ai_chat_busy {
            self.cancel_ai_chat(c);
            return;
        }
        let user_text = match prompt_override {
            Some(p) => p.trim().to_owned(),
            None => self.ai_chat_input.read(c).value().trim().to_owned(),
        };
        if user_text.is_empty() {
            return;
        }
        self.ai_context_picker_open = false;
        self.ai_chat_input.update(c, |st, c| st.set_value("", w, c));

        // Refresh live content for any attached open tabs before sending so context is never stale.
        let live_tabs: Vec<(String, String)> = self
            .tabs
            .iter()
            .map(|t| {
                (
                    format!("tab:{}", t.id),
                    t.writer.read(c).editor.document.source().to_owned(),
                )
            })
            .collect();
        for att in &mut self.ai_chat.attachments {
            if let Some((_, fresh)) = live_tabs.iter().find(|(id, _)| *id == att.id) {
                att.content = fresh.clone();
            }
        }

        let (turn_id, extra_system, messages) = self.ai_chat.begin_turn(user_text);
        let abort = AbortHandle::new();
        self.ai_chat_busy = true;
        self.ai_chat_abort = Some(abort.clone());
        self.ai_chat_active_turn = Some(turn_id);
        self.ai_chat_scroll.scroll_to_bottom();
        c.notify();

        enum Chunk {
            Delta(String),
            Reasoning(String),
            Done(Option<String>),
        }
        let (tx, rx) = mpsc::channel::<Chunk>();
        let ai_prefs = self.prefs.ai.clone();
        let secrets = self.effective_ai_secret_store(c);
        let worker_abort = abort.clone();

        c.background_executor()
            .spawn(async move {
                let mgr = AiManager::new(ai_prefs, secrets);
                let res = mgr.stream(
                    messages,
                    Some(&extra_system),
                    false,
                    None,
                    None,
                    &worker_abort,
                    &mut |ev| match ev {
                        StreamEvent::Delta(s) => {
                            let _ = tx.send(Chunk::Delta(s));
                        }
                        StreamEvent::ReasoningDelta(s) => {
                            let _ = tx.send(Chunk::Reasoning(s));
                        }
                        StreamEvent::Done(_) => {}
                    },
                );
                let err_msg = match res {
                    Ok(_) => None,
                    Err(AiError::Cancelled) => Some(String::new()),
                    Err(e) => Some(e.to_string()),
                };
                let _ = tx.send(Chunk::Done(err_msg));
            })
            .detach();

        c.spawn(async move |this, cx| {
            let mut finished = false;
            while !finished {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(24))
                    .await;
                let mut delta_buf = String::new();
                let mut reason_buf = String::new();
                let mut done_err: Option<Option<String>> = None;
                loop {
                    match rx.try_recv() {
                        Ok(Chunk::Delta(s)) => delta_buf.push_str(&s),
                        Ok(Chunk::Reasoning(s)) => reason_buf.push_str(&s),
                        Ok(Chunk::Done(err)) => {
                            done_err = Some(err);
                            finished = true;
                            break;
                        }
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => {
                            done_err = Some(None);
                            finished = true;
                            break;
                        }
                    }
                }
                if !delta_buf.is_empty() || !reason_buf.is_empty() {
                    let _ = this.update(cx, |s, c| {
                        if !reason_buf.is_empty() {
                            s.ai_chat.push_delta(turn_id, &reason_buf, true);
                        }
                        if !delta_buf.is_empty() {
                            s.ai_chat.push_delta(turn_id, &delta_buf, false);
                        }
                        s.ai_chat_scroll.scroll_to_bottom();
                        c.notify();
                    });
                }
                if let Some(err) = done_err {
                    let clean_err = err.filter(|m| !m.is_empty());
                    let _ = this.update(cx, |s, c| {
                        if s.ai_chat_active_turn == Some(turn_id) {
                            s.ai_chat_busy = false;
                            s.ai_chat_abort = None;
                            s.ai_chat_active_turn = None;
                        }
                        s.ai_chat.finish_turn(turn_id, clean_err);
                        s.ai_chat_scroll.scroll_to_bottom();
                        c.notify();
                    });
                }
            }
        })
        .detach();
    }

    pub(super) fn apply_chat_markdown(
        &mut self,
        reply: &str,
        mode: ChatApplyMode,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let md = extract_insertable_markdown(reply);
        if md.is_empty() {
            return;
        }
        if mode == ChatApplyMode::NewNote {
            let name = format!("未命名 {}.md", self.tabs.len() + 1);
            self.add_tab(name, md, None, w, c);
            self.notice = Some("已根据 AI 回复新建文档".into());
            self.focus_writer(w, c);
            c.notify();
            return;
        }
        let Some(writer) = self.active_writer() else {
            self.notice = Some("请先新建或打开文档再插入内容".into());
            c.notify();
            return;
        };
        let read_only = writer.read(c).read_only;
        if read_only {
            self.notice = Some("预览模式下禁止写入原稿，请先切换到写作模式".into());
            c.notify();
            return;
        }
        let applied = writer.update(c, |wr, c| {
            let ok = if wr.is_prose_mode() {
                let sel = wr.prose.selection();
                match mode {
                    ChatApplyMode::ReplaceSelection if !sel.empty() => wr
                        .prose
                        .replace_range_with_markdown(sel.from(), sel.to(), &md),
                    _ => {
                        let head = sel.head();
                        wr.prose.replace_range_with_markdown(head, head, &md)
                    }
                }
            } else {
                wr.editor.insert(&md).is_ok()
            };
            if ok {
                if wr.is_prose_mode() {
                    let b_idx = wr
                        .prose
                        .top_block_index_at(wr.prose.selection().head())
                        .unwrap_or(0);
                    wr.ai_settle_flash = Some((b_idx, c.background_executor().now()));
                    wr.after_prose_edit(w, c);
                } else {
                    wr.caret_placed = true;
                    wr.changed(w, c);
                }
                wr.focus(w, c);
            }
            ok
        });
        if applied {
            self.notice = Some(match mode {
                ChatApplyMode::ReplaceSelection => "已替换当前选区（Ctrl+Z 可单步撤销）".into(),
                _ => "已插入到文档光标处（Ctrl+Z 可单步撤销）".into(),
            });
            c.notify();
        }
    }

    /// Render the right-side collapsible AI Companion Chat Drawer.
    pub(super) fn ai_drawer_view(
        &self,
        drawer_inner_w: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.p();
        let fp = p.floating();
        let en = self.prefs.language == UiLanguage::En;
        let preset = ai_preset(self.prefs.ai.preset);
        let active_model = if self.prefs.ai.model.trim().is_empty() {
            preset.default_model
        } else {
            self.prefs.ai.model.trim()
        };
        let active_writer = self.active_writer().map(|w| w.read(cx));
        let is_read_only = active_writer.as_ref().is_none_or(|w| w.read_only);
        let has_selection = active_writer.as_ref().is_some_and(|w| {
            if w.uses_prose_canvas() {
                !w.prose.selection().empty()
            } else {
                !w.editor.selection().range().is_empty()
            }
        });
        let preview_prose_engine = active_writer.as_ref().map(|w| &w.prose);

        let active_tab_id = self
            .active_tab()
            .map(|t| format!("tab:{}", t.id))
            .unwrap_or_default();
        let active_doc_attached =
            !active_tab_id.is_empty() && self.ai_chat.has_attachment(&active_tab_id);

        // ── Luminous Studio Header ──────────────────────────────────────────
        let header = div()
            .h(px(46.))
            .flex_shrink_0()
            .px(px(14.))
            .border_b_1()
            .border_color(Hsla {
                a: 0.45,
                ..rgb(p.edge).into()
            })
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_w_0()
                    .child(
                        // Glowing accent orb emblem
                        div()
                            .size(px(24.))
                            .flex_shrink_0()
                            .rounded(px(7.))
                            .bg(p.accent_soft(if p.dark { 0.22 } else { 0.13 }))
                            .border_1()
                            .border_color(p.accent_soft(if p.dark { 0.42 } else { 0.28 }))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(rgb(p.accent))
                            .child(icon("sparkles").with_size(px(13.))),
                    )
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.ink))
                            .child(if en { "AI Studio" } else { "AI 伴写" }),
                    )
                    .child(
                        Button::new("ai-drawer-model-pill")
                            .h(px(23.))
                            .px(px(8.))
                            .rounded_full()
                            .tooltip(if en {
                                "Configure AI model & provider"
                            } else {
                                "点击切换模型或配置 API Key"
                            })
                            .custom(
                                ButtonCustomVariant::new(cx)
                                    .color(rgb(p.paper).into())
                                    .foreground(rgb(p.muted).into())
                                    .hover(rgb(p.hover).into())
                                    .active(rgb(p.pressed).into()),
                            )
                            .bg(rgb(p.paper))
                            .border_1()
                            .border_color(Hsla {
                                a: 0.65,
                                ..rgb(p.edge).into()
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .child(div().size(px(6.)).rounded_full().bg(rgb(
                                        if self.ai_chat_busy {
                                            p.accent
                                        } else {
                                            0x10b981
                                        },
                                    )))
                                    .child(
                                        div()
                                            .max_w(px(116.))
                                            .text_size(px(11.))
                                            .text_color(rgb(p.ink))
                                            .text_ellipsis()
                                            .child(active_model.to_owned()),
                                    )
                                    .child(
                                        div()
                                            .text_color(rgb(p.muted))
                                            .child(icon("chevron").with_size(px(10.))),
                                    ),
                            )
                            .on_click(cx.listener(|s, _, w, c| s.open_ai_settings(w, c))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .flex_shrink_0()
                    .child(
                        button(
                            "ai-drawer-new",
                            "plus",
                            if en { "New chat" } else { "新建对话" },
                            p,
                            cx,
                        )
                        .compact()
                        .quiet()
                        .on_click(cx.listener(|s, _, _, c| s.clear_ai_chat(c))),
                    )
                    .child(
                        button(
                            "ai-drawer-close",
                            "close",
                            if en {
                                "Close drawer"
                            } else {
                                "收起 AI 抽屉"
                            },
                            p,
                            cx,
                        )
                        .compact()
                        .quiet()
                        .on_click(cx.listener(|s, _, w, c| s.toggle_ai_drawer(w, c))),
                    ),
            );

        // ── Conversation Timeline ───────────────────────────────────────────
        let mut messages_col = div()
            .id("ai-chat-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.ai_chat_scroll)
            .px(px(14.))
            .py(px(14.))
            .flex()
            .flex_col()
            .gap(px(14.));

        if self.ai_chat.turns.is_empty() {
            let starters: [(&str, &str, &str, &str); 4] = if en {
                [
                    (
                        "sparkles",
                        "Distill key insights",
                        "Condense core arguments & takeaways",
                        "请帮我提炼当前文档的核心观点与结构摘要。",
                    ),
                    (
                        "edit",
                        "Refine logic & clarity",
                        "Tighten flow, catch gaps & polish phrasing",
                        "请检查当前文档的逻辑衔接与表达，给出具体改进建议。",
                    ),
                    (
                        "task-list",
                        "Extract action items",
                        "Turn discussion into a Markdown checklist",
                        "请从当前文档中提取清晰的待办清单（使用 Markdown 任务列表格式）。",
                    ),
                    (
                        "outline",
                        "Expand structure",
                        "Draft a crisp outline or next section",
                        "请结合当前文档脉络，帮我梳理结构大纲并给出下一节写作建议。",
                    ),
                ]
            } else {
                [
                    (
                        "sparkles",
                        "提炼核心要点",
                        "浓缩长文脉络、论点与关键结论",
                        "请帮我提炼当前文档的核心观点与结构摘要。",
                    ),
                    (
                        "edit",
                        "润色逻辑与表达",
                        "检查衔接断层，给出精炼改写建议",
                        "请检查当前文档的逻辑衔接与表达，给出具体改进建议。",
                    ),
                    (
                        "task-list",
                        "提取行动待办",
                        "自动梳理为可勾选的 Markdown 清单",
                        "请从当前文档中提取清晰的待办清单（使用 Markdown 任务列表格式）。",
                    ),
                    (
                        "outline",
                        "续写与大纲构思",
                        "顺着当前思路规划下一章节与要点",
                        "请结合当前文档脉络，帮我梳理结构大纲并给出下一节写作建议。",
                    ),
                ]
            };
            let mut starter_cards = div().w_full().flex().flex_col().gap(px(8.));
            for (idx, (ic, title, desc, prompt)) in starters.into_iter().enumerate() {
                let prompt_owned = prompt.to_owned();
                starter_cards = starter_cards.child(
                    div()
                        .id(("ai-starter", idx))
                        .w_full()
                        .px(px(11.))
                        .py(px(10.))
                        .rounded(px(11.))
                        .bg(rgb(p.paper))
                        .border_1()
                        .border_color(Hsla {
                            a: 0.58,
                            ..rgb(p.edge).into()
                        })
                        .cursor_pointer()
                        .hover(move |s| {
                            s.border_color(p.accent_soft(if p.dark { 0.62 } else { 0.45 }))
                                .bg(p.accent_soft(if p.dark { 0.10 } else { 0.05 }))
                        })
                        .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                        .on_click(cx.listener(move |s, _, w, c| {
                            if s.ai_chat.attachments.is_empty() {
                                s.attach_active_document_to_chat(c);
                            }
                            s.send_ai_chat_message(Some(prompt_owned.clone()), w, c);
                        }))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(
                            div()
                                .size(px(30.))
                                .flex_shrink_0()
                                .rounded(px(8.))
                                .bg(p.accent_soft(if p.dark { 0.18 } else { 0.10 }))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(p.accent))
                                .child(icon(ic).with_size(px(14.5))),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(p.ink))
                                        .truncate()
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.muted))
                                        .truncate()
                                        .child(desc),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(Hsla {
                                    a: 0.55,
                                    ..rgb(p.muted).into()
                                })
                                .child(icon("chevron-right").with_size(px(12.))),
                        ),
                );
            }
            messages_col = messages_col.child(
                div()
                    .w_full()
                    .pt(px(26.))
                    .px(px(2.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(18.))
                    .child(
                        // Centered Hero Aura + Editorial Welcome
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                // Concentric luminous aura rings
                                div()
                                    .size(px(58.))
                                    .rounded_full()
                                    .bg(p.accent_soft(if p.dark { 0.10 } else { 0.07 }))
                                    .border_1()
                                    .border_color(p.accent_soft(if p.dark { 0.22 } else { 0.14 }))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        div()
                                            .size(px(40.))
                                            .rounded_full()
                                            .bg(p.accent_soft(if p.dark { 0.22 } else { 0.14 }))
                                            .border_1()
                                            .border_color(p.accent_soft(if p.dark {
                                                0.48
                                            } else {
                                                0.32
                                            }))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_color(rgb(p.accent))
                                            .child(icon("sparkles").with_size(px(19.))),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(15.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.ink))
                                    .text_center()
                                    .child(if en {
                                        "What shall we refine today?"
                                    } else {
                                        "今天想一起打磨什么？"
                                    }),
                            )
                            .child(
                                div()
                                    .px(px(10.))
                                    .py(px(3.))
                                    .rounded_full()
                                    .bg(rgb(p.paper))
                                    .border_1()
                                    .border_color(Hsla {
                                        a: 0.55,
                                        ..rgb(p.edge).into()
                                    })
                                    .text_size(px(11.))
                                    .text_color(rgb(p.muted))
                                    .child(if en {
                                        "Local-first · Only reads @ attached notes"
                                    } else {
                                        "本地隐私优先 · 仅读取 @ 显式挂载的上下文"
                                    }),
                            ),
                    )
                    .child(starter_cards),
            );
        } else {
            for turn in &self.ai_chat.turns {
                let turn_id = turn.id;
                match turn.role {
                    ChatRole::User => {
                        let mut bubble = div()
                            .w_full()
                            .px(px(11.))
                            .py(px(9.))
                            .rounded(px(10.))
                            .bg(rgb(p.paper))
                            .border_1()
                            .border_color(Hsla {
                                a: 0.72,
                                ..rgb(p.edge).into()
                            })
                            .flex()
                            .flex_col()
                            .gap(px(6.));
                        if !turn.attachment_labels.is_empty() {
                            let mut chips = div().flex().flex_wrap().gap(px(4.));
                            for lbl in &turn.attachment_labels {
                                chips = chips.child(
                                    div()
                                        .px(px(6.))
                                        .py(px(2.))
                                        .rounded(px(5.))
                                        .bg(p.accent_soft(if p.dark { 0.18 } else { 0.10 }))
                                        .text_size(px(10.5))
                                        .text_color(rgb(p.accent))
                                        .child(format!("@{lbl}")),
                                );
                            }
                            bubble = bubble.child(chips);
                        }
                        bubble = bubble.child(
                            div()
                                .text_size(px(13.))
                                .line_height(relative(1.55))
                                .text_color(rgb(p.ink))
                                .child(turn.content.clone()),
                        );
                        messages_col = messages_col.child(bubble);
                    }
                    ChatRole::Assistant | ChatRole::System => {
                        let mut card = div().w_full().flex().flex_col().gap(px(6.));

                        // Collapsible reasoning trace (DeepSeek R1 / Claude thinking)
                        if !turn.reasoning.trim().is_empty() {
                            card = card.child(
                                div()
                                    .w_full()
                                    .rounded(px(8.))
                                    .bg(rgb(p.paper))
                                    .border_1()
                                    .border_color(Hsla {
                                        a: 0.55,
                                        ..rgb(p.edge).into()
                                    })
                                    .px(px(9.))
                                    .py(px(6.))
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .id(("chat-reason-toggle", turn_id))
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.))
                                            .text_size(px(11.))
                                            .text_color(rgb(p.muted))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |s, _, _, c| {
                                                    s.ai_chat.toggle_reasoning(turn_id);
                                                    c.notify();
                                                }),
                                            )
                                            .child(
                                                icon(if turn.show_reasoning {
                                                    "chevron"
                                                } else {
                                                    "chevron-right"
                                                })
                                                .with_size(px(11.)),
                                            )
                                            .child(if turn.show_reasoning {
                                                "收起思考过程"
                                            } else {
                                                "展开思考过程"
                                            }),
                                    )
                                    .when(turn.show_reasoning, |d| {
                                        d.child(
                                            div()
                                                .text_size(px(11.5))
                                                .line_height(relative(1.5))
                                                .text_color(rgb(p.muted))
                                                .child(turn.reasoning.clone()),
                                        )
                                    }),
                            );
                        }

                        if !turn.content.is_empty() {
                            let rendered = match preview_prose_engine
                                .and_then(|e| e.parse_markdown_preview(&turn.content))
                            {
                                Some(node) => {
                                    render_markdown_preview_blocks(&node, p, 13.0, 1.58, cx)
                                }
                                None => div()
                                    .text_size(px(13.))
                                    .line_height(relative(1.58))
                                    .text_color(rgb(p.ink))
                                    .child(turn.content.clone())
                                    .into_any_element(),
                            };
                            card = card.child(div().w_full().px(px(2.)).child(rendered));
                        } else if turn.streaming {
                            card = card.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .px(px(2.))
                                    .text_size(px(12.))
                                    .text_color(rgb(p.muted))
                                    .child(icon("sparkles").with_size(px(13.)))
                                    .child("正在思索并流式生成…"),
                            );
                        }

                        if let Some(err) = &turn.error {
                            card = card.child(UiInlineNotice::new(
                                ("chat-turn-err", turn_id),
                                FeedbackTone::Error,
                                err.clone(),
                                p,
                            ));
                        }

                        // Reviewable single-undo action bar on completed assistant replies
                        if !turn.streaming && !turn.content.trim().is_empty() {
                            let reply_insert = turn.content.clone();
                            let reply_replace = turn.content.clone();
                            let reply_note = turn.content.clone();
                            let reply_copy = turn.content.clone();
                            card = card.child(
                                div()
                                    .pt(px(2.))
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(4.))
                                    .when(!is_read_only, |d| {
                                        d.child(
                                            UiButton::new(
                                                ("chat-insert", turn_id),
                                                if en { "Insert" } else { "插入光标" },
                                                p,
                                            )
                                            .scale(ButtonScale::Sm)
                                            .tone(ButtonTone::Secondary)
                                            .on_click(
                                                cx.listener(move |s, _, w, c| {
                                                    s.apply_chat_markdown(
                                                        &reply_insert,
                                                        ChatApplyMode::InsertAtCursor,
                                                        w,
                                                        c,
                                                    );
                                                }),
                                            ),
                                        )
                                        .when(
                                            has_selection,
                                            |d| {
                                                d.child(
                                                    UiButton::new(
                                                        ("chat-replace", turn_id),
                                                        if en { "Replace" } else { "替换选区" },
                                                        p,
                                                    )
                                                    .scale(ButtonScale::Sm)
                                                    .tone(ButtonTone::Secondary)
                                                    .on_click(cx.listener(move |s, _, w, c| {
                                                        s.apply_chat_markdown(
                                                            &reply_replace,
                                                            ChatApplyMode::ReplaceSelection,
                                                            w,
                                                            c,
                                                        );
                                                    })),
                                                )
                                            },
                                        )
                                    })
                                    .child(
                                        UiButton::new(
                                            ("chat-new-note", turn_id),
                                            if en { "New Note" } else { "新建笔记" },
                                            p,
                                        )
                                        .scale(ButtonScale::Sm)
                                        .tone(ButtonTone::Ghost)
                                        .on_click(
                                            cx.listener(move |s, _, w, c| {
                                                s.apply_chat_markdown(
                                                    &reply_note,
                                                    ChatApplyMode::NewNote,
                                                    w,
                                                    c,
                                                );
                                            }),
                                        ),
                                    )
                                    .child(
                                        UiButton::new(
                                            ("chat-copy", turn_id),
                                            if en { "Copy" } else { "复制" },
                                            p,
                                        )
                                        .scale(ButtonScale::Sm)
                                        .tone(ButtonTone::Ghost)
                                        .icon("copy")
                                        .on_click(
                                            cx.listener(move |s, _, _, c| {
                                                c.write_to_clipboard(ClipboardItem::new_string(
                                                    reply_copy.clone(),
                                                ));
                                                s.notice = Some("已复制 AI 回复".into());
                                                c.notify();
                                            }),
                                        ),
                                    ),
                            );
                        }

                        messages_col = messages_col.child(card);
                    }
                }
            }
        }

        // ── Inline `@` Multi-File Context Picker ────────────────────────────
        let context_picker = if self.ai_context_picker_open {
            let picker_row = |id: ElementId,
                              icon_name: &'static str,
                              label: String,
                              hint: Option<String>,
                              attached: bool| {
                let row_bg: Hsla = if attached {
                    fp.accent_soft(if fp.dark { 0.16 } else { 0.08 })
                } else {
                    transparent_black()
                };
                let hover_bg: Hsla = if attached {
                    fp.accent_soft(if fp.dark { 0.22 } else { 0.12 })
                } else {
                    rgb(fp.hover).into()
                };
                div()
                    .id(id)
                    .w_full()
                    .h(px(30.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .bg(row_bg)
                    .hover(move |s| s.bg(hover_bg))
                    .active(move |s| s.bg(rgb(fp.pressed)))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .size(px(14.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(rgb(if attached { fp.accent } else { fp.muted }))
                            .child(icon(icon_name).with_size(px(13.5))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.5))
                            .font_weight(if attached {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(rgb(fp.ink))
                            .child(label),
                    )
                    .when_some(hint, |d, h| {
                        d.child(
                            div()
                                .flex_shrink_0()
                                .max_w(px(72.))
                                .truncate()
                                .text_size(px(11.))
                                .text_color(rgb(fp.muted))
                                .child(h),
                        )
                    })
                    .when(attached, |d| {
                        d.child(
                            div()
                                .size(px(14.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(fp.accent))
                                .child(icon("check").with_size(px(13.))),
                        )
                    })
            };

            let mut list = div()
                .id("ai-ctx-picker-list")
                .max_h(px(196.))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(2.));

            // 1. Current Selection
            if has_selection {
                list = list.child(
                    picker_row(
                        ElementId::from("ctx-add-selection"),
                        "edit",
                        if en {
                            "Current selection".into()
                        } else {
                            "当前选区".into()
                        },
                        None,
                        false,
                    )
                    .on_click(cx.listener(|s, _, _, c| s.attach_active_selection_to_chat(c))),
                );
            }
            // 2. Open Tabs
            for (t_idx, tab) in self.tabs.iter().enumerate() {
                let tid = format!("tab:{}", tab.id);
                let attached = self.ai_chat.has_attachment(&tid);
                let hint = if t_idx == self.active {
                    Some(if en { "Active" } else { "当前" }.to_owned())
                } else {
                    None
                };
                list = list.child(
                    picker_row(
                        ElementId::from(("ctx-add-tab", t_idx)),
                        "file",
                        tab.name.clone(),
                        hint,
                        attached,
                    )
                    .on_click(cx.listener(move |s, _, _, c| s.attach_tab_to_chat(t_idx, c))),
                );
            }
            // 3. Workspace Folder Markdown Files (bounded first 24)
            let mut shown_files = 0usize;
            for (f_idx, entry) in self.files.iter().enumerate() {
                if entry.directory || shown_files >= 24 {
                    continue;
                }
                let path = entry.path.clone();
                let label = entry.name.clone();
                let fid = format!("file:{}", path.display());
                let attached = self.ai_chat.has_attachment(&fid);
                let parent_hint = path
                    .parent()
                    .and_then(|d| d.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .filter(|name| {
                        self.folder
                            .as_ref()
                            .and_then(|f| f.file_name())
                            .map(|n| n.to_string_lossy())
                            .as_deref()
                            != Some(name.as_str())
                    });
                shown_files += 1;
                list = list.child(
                    picker_row(
                        ElementId::from(("ctx-add-file", f_idx)),
                        "file",
                        label.clone(),
                        parent_hint,
                        attached,
                    )
                    .on_click(cx.listener(move |s, _, _, c| {
                        s.attach_workspace_file_to_chat(path.clone(), label.clone(), c);
                    })),
                );
            }

            Some(
                div()
                    .w_full()
                    .p(px(8.))
                    .rounded(px(9.))
                    .bg(rgb(fp.paper))
                    .border_1()
                    .border_color(rgb(fp.edge))
                    .shadow_md()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(div().text_size(px(11.)).text_color(rgb(fp.muted)).child(
                                if en {
                                    "Attach context (@)"
                                } else {
                                    "添加对话上下文（@）"
                                },
                            ))
                            .child(
                                button("ctx-picker-close", "close", "关闭", fp, cx)
                                    .compact()
                                    .quiet()
                                    .on_click(cx.listener(|s, _, _, c| {
                                        s.ai_context_picker_open = false;
                                        c.notify();
                                    })),
                            ),
                    )
                    .child(list),
            )
        } else {
            None
        };

        // ── Context Chips + Composer Footer ─────────────────────────────────
        let mut chips_bar = div().w_full().flex().flex_wrap().items_center().gap(px(5.));
        for (idx, att) in self.ai_chat.attachments.iter().enumerate() {
            let att_id = att.id.clone();
            let count = att.char_count();
            chips_bar = chips_bar.child(
                div()
                    .id(("ai-ctx-chip", idx))
                    .h(px(22.))
                    .pl(px(7.))
                    .pr(px(4.))
                    .rounded(px(6.))
                    .bg(rgb(p.paper))
                    .border_1()
                    .border_color(Hsla {
                        a: 0.78,
                        ..rgb(p.edge).into()
                    })
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(11.))
                    .text_color(rgb(p.ink))
                    .child(
                        div()
                            .max_w(px(150.))
                            .text_ellipsis()
                            .child(format!("{} ({count}字)", att.label)),
                    )
                    .child(
                        Button::new(("ai-ctx-rm", idx))
                            .size(px(16.))
                            .p(px(0.))
                            .rounded(px(4.))
                            .accessibility_label("移除上下文")
                            .custom(
                                ButtonCustomVariant::new(cx)
                                    .color(transparent_black())
                                    .foreground(rgb(p.muted).into())
                                    .hover(rgb(p.hover).into())
                                    .active(rgb(p.pressed).into()),
                            )
                            .bg(transparent_black())
                            .child(icon("close").with_size(px(10.)))
                            .on_click(cx.listener(move |s, _, _, c| {
                                s.ai_chat.remove_attachment(&att_id);
                                c.notify();
                            })),
                    ),
            );
        }

        let send_shortcut = if cfg!(target_os = "macos") {
            "⌘↵"
        } else {
            "Ctrl+↵"
        };

        let composer = div()
            .w_full()
            .flex_shrink_0()
            .px(px(12.))
            .pb(px(12.))
            .pt(px(6.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(context_picker)
            .child(
                // Unified floating studio composer card (Cursor / Claude style)
                div()
                    .w_full()
                    .p(px(10.))
                    .rounded(px(14.))
                    .bg(rgb(p.paper))
                    .border_1()
                    .border_color(if self.ai_chat_busy {
                        p.accent_soft(if p.dark { 0.62 } else { 0.45 })
                    } else {
                        Hsla {
                            a: 0.72,
                            ..rgb(p.edge).into()
                        }
                    })
                    .shadow_sm()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .when(!self.ai_chat.attachments.is_empty(), |d| d.child(chips_bar))
                    .child(
                        div()
                            .on_key_down(cx.listener(|s, ev: &KeyDownEvent, w, c| {
                                let mod_pressed = ev.keystroke.modifiers.control
                                    || ev.keystroke.modifiers.platform;
                                if mod_pressed && ev.keystroke.key == "enter" {
                                    c.stop_propagation();
                                    s.send_ai_chat_message(None, w, c);
                                }
                            }))
                            .child(
                                UiTextArea::new("ai-chat-composer", &self.ai_chat_input, p)
                                    .height(66.)
                                    .aria_label("AI 对话输入"),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(
                                        UiButton::new(
                                            "ai-ctx-trigger",
                                            if en { "@ Context" } else { "@ 上下文" },
                                            p,
                                        )
                                        .scale(ButtonScale::Sm)
                                        .tone(if self.ai_context_picker_open {
                                            ButtonTone::Secondary
                                        } else {
                                            ButtonTone::Ghost
                                        })
                                        .on_click(
                                            cx.listener(|s, _, _, c| {
                                                s.ai_context_picker_open =
                                                    !s.ai_context_picker_open;
                                                c.notify();
                                            }),
                                        ),
                                    )
                                    .when(!active_doc_attached, |d| {
                                        d.child(
                                            UiButton::new(
                                                "ai-quick-attach-doc",
                                                if en { "+ Doc" } else { "+ 当前文档" },
                                                p,
                                            )
                                            .scale(ButtonScale::Sm)
                                            .tone(ButtonTone::Ghost)
                                            .on_click(
                                                cx.listener(|s, _, _, c| {
                                                    s.attach_active_document_to_chat(c);
                                                }),
                                            ),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(UiKbd::new(send_shortcut, p).compact())
                                    .child({
                                        let can_send =
                                            !self.ai_chat_input.read(cx).value().trim().is_empty();
                                        let (btn_bg, btn_fg, btn_hover, btn_active) =
                                            if self.ai_chat_busy {
                                                (
                                                    Hsla::from(rgb(p.hover)),
                                                    Hsla::from(rgb(p.ink)),
                                                    Hsla::from(rgb(p.pressed)),
                                                    Hsla::from(rgb(p.pressed)),
                                                )
                                            } else if can_send {
                                                (
                                                    Hsla::from(rgb(p.accent)),
                                                    Hsla::from(rgb(0xffffff)),
                                                    Hsla {
                                                        a: 0.88,
                                                        ..rgb(p.accent).into()
                                                    },
                                                    Hsla::from(rgb(p.accent)),
                                                )
                                            } else {
                                                (
                                                    Hsla::from(rgb(p.hover)),
                                                    Hsla::from(rgb(p.muted)),
                                                    Hsla::from(rgb(p.hover)),
                                                    Hsla::from(rgb(p.hover)),
                                                )
                                            };
                                        Button::new("ai-chat-send-btn")
                                            .h(px(28.))
                                            .px(px(12.))
                                            .rounded_full()
                                            .bg(btn_bg)
                                            .disabled(!self.ai_chat_busy && !can_send)
                                            .custom(
                                                ButtonCustomVariant::new(cx)
                                                    .color(btn_bg)
                                                    .foreground(btn_fg)
                                                    .hover(btn_hover)
                                                    .active(btn_active),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(5.))
                                                    .text_size(px(12.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(btn_fg)
                                                    .child(
                                                        icon(if self.ai_chat_busy {
                                                            "close"
                                                        } else {
                                                            "sparkles"
                                                        })
                                                        .with_size(px(12.5)),
                                                    )
                                                    .child(if self.ai_chat_busy {
                                                        if en { "Stop" } else { "停止" }
                                                    } else if en {
                                                        "Send"
                                                    } else {
                                                        "发送"
                                                    }),
                                            )
                                            .on_click(cx.listener(|s, _, w, c| {
                                                s.send_ai_chat_message(None, w, c);
                                            }))
                                    }),
                            ),
                    ),
            );

        div()
            .w(px((drawer_inner_w - 1.).max(260.)))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(rgb(p.rail))
            .child(header)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(messages_col)
                    .vertical_scrollbar(&self.ai_chat_scroll),
            )
            .child(composer)
    }
}
