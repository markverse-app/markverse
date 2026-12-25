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
        AbortHandle, AgentToolTrace, AiError, AiManager, ChatAttachment, ChatMessage, ChatRole,
        ContextKind, DiffRow, DocProposalOp, MAX_AGENT_TOOL_ROUNDS, OpenTabDoc, ProposalStatus,
        ProposalViewMode, StreamEvent, ToolContext, Usage, apply_selected_hunks, compute_line_diff,
        execute_tool_call_in_context, extract_insertable_markdown, load_workspace_style_guide,
        parse_assistant_reply_with_base, parse_tool_calls,
    },
    storage,
};
use gpui_kit::base::Disableable;
use gpui_kit::{
    component::{
        Sizable,
        button::{Button, ButtonVariants},
        scroll::ScrollableElement,
        spinner::Spinner,
    },
    prelude::*,
    *,
};
use std::{path::PathBuf, sync::mpsc};

pub(super) const AI_DRAWER_WIDTH_MIN: f32 = 300.0;
pub(super) const AI_DRAWER_WIDTH_DEFAULT: f32 = 360.0;
pub(super) const AI_DRAWER_WIDTH_MAX: f32 = 520.0;
pub(super) const AI_REVIEW_WIDTH_DEFAULT: f32 = 480.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChatApplyMode {
    ReplaceDocument,
    InsertAtCursor,
    ReplaceSelection,
    AppendToDocument,
    NewNote,
}

impl ChatApplyMode {
    fn from_proposal(op: DocProposalOp, has_selection: bool) -> Self {
        match op {
            DocProposalOp::ReplaceDoc => Self::ReplaceDocument,
            DocProposalOp::ReplaceSelection => {
                if has_selection {
                    Self::ReplaceSelection
                } else {
                    Self::InsertAtCursor
                }
            }
            DocProposalOp::InsertAtCursor => Self::InsertAtCursor,
            DocProposalOp::AppendDoc => Self::AppendToDocument,
        }
    }
}

impl Workbench {
    pub(super) fn toggle_ai_drawer(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if !self.prefs.ai.enabled {
            self.settings_tab = 4;
            self.show_panel(Panel::Appearance, w, c);
            return;
        }
        self.ai_drawer_open = !self.ai_drawer_open;
        if self.ai_drawer_open {
            // Mutually exclusive with the right-side Graph drawer.
            self.close_graph_view(c);
            // Narrow-window space discipline: keep at least ~460 DIP for prose.
            let vw = f32::from(w.viewport_size().width);
            if self.sidebar && vw - self.sidebar_width - self.ai_drawer_width < 460.0 {
                self.sidebar = false;
                self.sidebar_resizing = false;
                self.sidebar_resize_hover = false;
                self.sidebar_resize_anchor = None;
            }
            if self.ai_chat.attachments.is_empty() && !self.is_ai_doc_switch_pending() {
                self.attach_active_document_to_chat(c);
            }
            w.focus(&self.ai_chat_input.focus_handle(c), c);
        } else {
            self.ai_drawer_resizing = false;
            self.ai_drawer_resize_hover = false;
            self.ai_drawer_resize_anchor = None;
            self.ai_history.open = false;
            self.ai_context_picker_open = false;
            self.ai_model_picker_open = false;
            self.ai_send_picker_open = false;
            self.ai_review_pane = None;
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
        self.settings_tab = 4;
        self.show_panel(Panel::Appearance, w, c);
    }

    pub(super) fn clear_ai_chat(&mut self, c: &mut Context<Self>) {
        self.start_new_ai_chat_session(c);
    }

    pub(super) fn toggle_ai_review_pane(
        &mut self,
        turn_id: u64,
        mode: ProposalViewMode,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.ai_review_pane == Some((turn_id, mode)) {
            self.ai_review_pane = None;
        } else {
            self.ai_review_pane = Some((turn_id, mode));
            // Keep generous room for the editor + chat + review pane on smaller windows.
            let vw = f32::from(w.viewport_size().width);
            if self.sidebar
                && vw - self.sidebar_width - self.ai_drawer_width - AI_REVIEW_WIDTH_DEFAULT < 360.0
            {
                self.sidebar = false;
                self.sidebar_resizing = false;
                self.sidebar_resize_hover = false;
                self.sidebar_resize_anchor = None;
            }
        }
        c.notify();
    }

    pub(super) fn attach_active_document_to_chat(&mut self, c: &mut Context<Self>) {
        self.flush_active_prose(c);
        let Some(tab) = self.active_tab() else {
            return;
        };
        let content = tab.writer.read(c).editor.document.source().to_owned();
        if content.trim().is_empty() {
            return;
        }
        let tab_id = tab.id;
        let tab_path = tab.path.clone();
        let label = crate::i18n::t(self.prefs.language).ai_ctx_doc_label(&tab.name);
        self.ai_chat
            .attachments
            .retain(|a| a.kind != ContextKind::ActiveDocument);
        self.ai_chat.add_attachment(ChatAttachment {
            id: format!("tab:{tab_id}"),
            kind: ContextKind::ActiveDocument,
            label,
            path: tab_path,
            content,
        });
        c.notify();
    }

    /// Reconcile the auto-attached `ActiveDocument` chip against the live active tab.
    ///
    /// Runs O(1) at the top of `Workbench::render` (never calls `c.notify()`) so every tab
    /// transition — opening from Recent Files, Sidebar, Command Palette, switching tabs,
    /// closing all tabs to the Welcome screen, Save-As renaming, or changing UI language —
    /// stays 100% in sync while still honoring manual `×` dismissal on the current tab.
    pub(super) fn reconcile_ai_active_document(&mut self, c: &Context<Self>) {
        let lang = self.prefs.language;
        let Some(tab) = self.active_tab() else {
            if self.ai_last_active_tab.is_some()
                || self
                    .ai_chat
                    .attachments
                    .iter()
                    .any(|a| a.kind == ContextKind::ActiveDocument)
            {
                self.ai_chat
                    .attachments
                    .retain(|a| a.kind != ContextKind::ActiveDocument);
                self.ai_review_pane = None;
                self.ai_last_active_tab = None;
            }
            return;
        };

        let tab_id = tab.id;
        let tab_name = tab.name.clone();
        let tab_path = tab.path.clone();
        let has_content = !tab
            .writer
            .read(c)
            .editor
            .document
            .source()
            .trim()
            .is_empty();

        let prev = self.ai_last_active_tab.as_ref();
        let same_tab = prev.is_some_and(|(id, _, _, _)| *id == tab_id);
        let became_non_empty = prev.is_some_and(|(id, _, _, prev_non_empty)| {
            *id == tab_id && !*prev_non_empty && has_content
        });
        let same_meta = prev.is_some_and(|(id, name, l, prev_non_empty)| {
            *id == tab_id && name == &tab_name && *l == lang && *prev_non_empty == has_content
        });
        if same_meta {
            return;
        }

        if !same_tab && self.is_ai_doc_switch_pending() {
            // Do not silently overwrite the bound document context while the user
            // has not decided whether to switch/start a new session or stay here.
            self.ai_review_pane = None;
            return;
        }

        let label = crate::i18n::t(lang).ai_ctx_doc_label(&tab_name);
        if !same_tab || became_non_empty {
            let content = tab.writer.read(c).editor.document.source().to_owned();
            self.ai_chat
                .attachments
                .retain(|a| a.kind != ContextKind::ActiveDocument);
            if !same_tab {
                self.ai_review_pane = None;
            }
            if has_content {
                self.ai_chat.add_attachment(ChatAttachment {
                    id: format!("tab:{tab_id}"),
                    kind: ContextKind::ActiveDocument,
                    label,
                    path: tab_path,
                    content,
                });
            }
        } else if !has_content {
            self.ai_chat
                .attachments
                .retain(|a| a.kind != ContextKind::ActiveDocument);
        } else {
            // Same tab, but renamed (Save As) or UI language switched: update existing chip if present.
            for att in &mut self.ai_chat.attachments {
                if att.kind == ContextKind::ActiveDocument && att.id == format!("tab:{tab_id}") {
                    att.label = label.clone();
                    att.path = tab_path.clone();
                }
            }
        }
        self.ai_last_active_tab = Some((tab_id, tab_name, lang, has_content));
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
        let t = crate::i18n::t(self.prefs.language);
        if sel_md.trim().is_empty() {
            self.notice = Some(t.notice_ai_select_text_first.into());
            c.notify();
            return;
        }
        self.ai_chat.add_attachment(ChatAttachment {
            id: "selection".into(),
            kind: ContextKind::Selection,
            label: t.ai_ctx_selection.into(),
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
                        s.notice = Some(
                            crate::i18n::t(s.prefs.language).ai_ctx_read_failed(&e.to_string()),
                        );
                    }
                }
                c.notify();
            });
        })
        .detach();
    }

    pub(super) fn cancel_ai_chat(&mut self, c: &mut Context<Self>) {
        self.ai_chat_stream_gen = self.ai_chat_stream_gen.wrapping_add(1);
        if let Some(handle) = self.ai_chat_abort.take() {
            handle.abort();
        }
        let had_active = self.ai_chat_active_turn.is_some();
        if let Some(turn_id) = self.ai_chat_active_turn.take() {
            self.ai_chat.finish_turn(turn_id, None);
        }
        self.ai_chat_busy = false;
        if had_active {
            self.persist_active_ai_session(true, c);
        }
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
        if self.ai_speech.read(c).status().is_active() {
            self.ai_speech_base.clear();
            self.ai_speech.update(c, |st, c| st.cancel(c));
        }
        if user_text.is_empty() {
            return;
        }
        self.invalidate_pending_ai_history_load();
        self.ai_history.open = false;
        self.ai_context_picker_open = false;
        self.ai_model_picker_open = false;
        self.ai_send_picker_open = false;
        self.ai_chat_input.update(c, |st, c| st.set_value("", w, c));

        // If the user sends directly without clicking the switch banner, treat it as
        // "Stay here": dismiss the prompt for this (session, doc) pair so the following
        // `reconcile_ai_active_document` syncs the currently viewed document into context.
        if let Some(prompt) = self.ai_doc_switch_prompt() {
            self.ai_history
                .dismissed_docs
                .insert((prompt.session_id, prompt.current_doc_token));
        }

        // Refresh live content for any attached open tabs and snapshot all open tabs
        // so read-only workspace tools can inspect open/unsaved documents even without a folder.
        self.flush_all_prose(c);
        self.reconcile_ai_active_document(c);
        let open_tabs: Vec<OpenTabDoc> = self
            .tabs
            .iter()
            .map(|t| OpenTabDoc {
                name: t.name.clone(),
                path: t.path.clone(),
                content: t.writer.read(c).editor.document.source().to_owned(),
            })
            .collect();
        for att in &mut self.ai_chat.attachments {
            if let Some(tab) = self
                .tabs
                .iter()
                .enumerate()
                .find(|(_, t)| format!("tab:{}", t.id) == att.id)
                .map(|(idx, _)| &open_tabs[idx])
            {
                att.content = tab.content.clone();
            }
        }

        // Only expose disk tools when the user explicitly opened a workspace folder
        // (never implicitly expose a single file's parent directory such as `$HOME`).
        let workspace_root: Option<PathBuf> = self.folder.clone();
        let has_tools = workspace_root.is_some() || !open_tabs.is_empty();
        let tool_ctx = ToolContext {
            workspace_root,
            open_tabs,
        };
        self.ensure_active_ai_session_meta(&user_text);
        let (turn_id, mut extra_system, mut messages) = self
            .ai_chat
            .begin_turn_with_options(user_text, has_tools, None);
        self.persist_active_ai_session(true, c);
        let abort = AbortHandle::new();
        self.ai_chat_stream_gen = self.ai_chat_stream_gen.wrapping_add(1);
        let stream_gen = self.ai_chat_stream_gen;
        self.ai_chat_busy = true;
        self.ai_chat_abort = Some(abort.clone());
        self.ai_chat_active_turn = Some(turn_id);
        self.ai_chat_scroll.scroll_to_bottom();
        c.notify();

        enum Chunk {
            Delta(String),
            Reasoning(String),
            ToolTrace(AgentToolTrace),
            ResetContent,
            Done {
                usage: Option<Usage>,
                error: Option<String>,
            },
        }
        let (tx, rx) = mpsc::channel::<Chunk>();
        let ai_prefs = self.prefs.ai.clone();
        let secrets = self.effective_ai_secret_store(c);
        let worker_abort = abort.clone();

        c.background_executor()
            .spawn(async move {
                // Load optional workspace `.markverse/style.md` on the worker thread (zero UI-thread I/O).
                if let Some(root) = tool_ctx.workspace_root.as_deref()
                    && let Some(guide) = load_workspace_style_guide(root)
                {
                    extra_system.push_str("\n\n<editorial_style_guide>\n");
                    extra_system.push_str(&guide);
                    extra_system.push_str("\n</editorial_style_guide>");
                }

                let mgr = AiManager::new(ai_prefs, secrets);
                let mut total_usage = Usage::default();
                let mut err_msg: Option<String> = None;

                for round in 0..=MAX_AGENT_TOOL_ROUNDS {
                    if worker_abort.is_aborted() {
                        err_msg = Some(String::new());
                        break;
                    }
                    let mut round_reply = String::new();
                    let res = mgr.stream(
                        messages.clone(),
                        Some(&extra_system),
                        false,
                        None,
                        None,
                        &worker_abort,
                        &mut |ev| match ev {
                            StreamEvent::Delta(s) => {
                                round_reply.push_str(&s);
                                let _ = tx.send(Chunk::Delta(s));
                            }
                            StreamEvent::ReasoningDelta(s) => {
                                let _ = tx.send(Chunk::Reasoning(s));
                            }
                            StreamEvent::Done(_) => {}
                        },
                    );
                    match res {
                        Ok(round_usage) => total_usage.accumulate(round_usage),
                        Err(e) => {
                            err_msg = match e {
                                AiError::Cancelled => Some(String::new()),
                                other => Some(other.to_string()),
                            };
                            break;
                        }
                    }

                    // Fast-path: if no `<mv_tool .../>` calls were emitted, we are done in 1 round!
                    let tool_calls = if round < MAX_AGENT_TOOL_ROUNDS && has_tools {
                        parse_tool_calls(&round_reply)
                    } else {
                        Vec::new()
                    };
                    if tool_calls.is_empty() {
                        break;
                    }

                    let mut tool_results_xml = String::new();
                    for call in &tool_calls {
                        if worker_abort.is_aborted() {
                            break;
                        }
                        let exec = execute_tool_call_in_context(&tool_ctx, call);
                        let _ = tx.send(Chunk::ToolTrace(exec.trace));
                        if !tool_results_xml.is_empty() {
                            tool_results_xml.push('\n');
                        }
                        tool_results_xml.push_str(&exec.xml_result);
                    }
                    if worker_abort.is_aborted() {
                        err_msg = Some(String::new());
                        break;
                    }

                    messages.push(ChatMessage::assistant(round_reply));
                    messages.push(ChatMessage::user(format!(
                        "{tool_results_xml}\nNow continue and produce your final answer or edit proposal."
                    )));
                    let _ = tx.send(Chunk::ResetContent);
                }

                let _ = tx.send(Chunk::Done {
                    usage: (!total_usage.is_empty()).then_some(total_usage),
                    error: err_msg,
                });
            })
            .detach();

        let poll_abort = abort;
        c.spawn(async move |this, cx| {
            let mut finished = false;
            while !finished {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(24))
                    .await;
                if this.upgrade().is_none() {
                    poll_abort.abort();
                    break;
                }
                let mut delta_buf = String::new();
                let mut reason_buf = String::new();
                let mut traces_buf: Vec<AgentToolTrace> = Vec::new();
                let mut reset_content = false;
                let mut done_payload: Option<(Option<Usage>, Option<String>)> = None;
                loop {
                    match rx.try_recv() {
                        Ok(Chunk::Delta(s)) => delta_buf.push_str(&s),
                        Ok(Chunk::Reasoning(s)) => reason_buf.push_str(&s),
                        Ok(Chunk::ToolTrace(tr)) => traces_buf.push(tr),
                        Ok(Chunk::ResetContent) => {
                            delta_buf.clear();
                            reset_content = true;
                        }
                        Ok(Chunk::Done { usage, error }) => {
                            done_payload = Some((usage, error));
                            finished = true;
                            break;
                        }
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => {
                            done_payload = Some((None, None));
                            finished = true;
                            break;
                        }
                    }
                }
                if poll_abort.is_aborted() {
                    break;
                }
                let has_chunk = reset_content
                    || !traces_buf.is_empty()
                    || !delta_buf.is_empty()
                    || !reason_buf.is_empty();
                if has_chunk || done_payload.is_some() {
                    let stale = this
                        .update(cx, |s, c| {
                            if s.ai_chat_stream_gen != stream_gen
                                || s.ai_chat_active_turn != Some(turn_id)
                            {
                                return true;
                            }
                            if reset_content {
                                s.ai_chat.reset_turn_content(turn_id);
                            }
                            for tr in traces_buf {
                                s.ai_chat.push_tool_trace(turn_id, tr);
                            }
                            if !reason_buf.is_empty() {
                                s.ai_chat.push_delta(turn_id, &reason_buf, true);
                            }
                            if !delta_buf.is_empty() {
                                s.ai_chat.push_delta(turn_id, &delta_buf, false);
                            }
                            if let Some((usage, err)) = done_payload {
                                let clean_err = err.filter(|m| !m.is_empty());
                                s.ai_chat_busy = false;
                                s.ai_chat_abort = None;
                                s.ai_chat_active_turn = None;
                                if let Some(usage) = usage {
                                    s.ai_chat.record_turn_usage(turn_id, usage);
                                }
                                s.ai_chat.finish_turn(turn_id, clean_err);
                                s.persist_active_ai_session(true, c);
                            }
                            s.ai_chat_scroll.scroll_to_bottom();
                            c.notify();
                            false
                        })
                        .unwrap_or(true);
                    if stale {
                        poll_abort.abort();
                        break;
                    }
                }
            }
        })
        .detach();
    }

    pub(super) fn apply_chat_markdown(
        &mut self,
        turn_id: Option<u64>,
        reply: &str,
        already_clean: bool,
        mode: ChatApplyMode,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let md = if already_clean {
            reply.trim().to_owned()
        } else {
            extract_insertable_markdown(reply)
        };
        if md.is_empty() {
            return;
        }
        let t = crate::i18n::t(self.prefs.language);
        if mode == ChatApplyMode::NewNote {
            let name = t.untitled_md(self.tabs.len() + 1);
            self.add_tab(name, md, None, w, c);
            self.notice = Some(t.notice_ai_created_note.into());
            self.focus_writer(w, c);
            c.notify();
            return;
        }
        let Some(writer) = self.active_writer() else {
            self.notice = Some(t.notice_ai_need_doc.into());
            c.notify();
            return;
        };
        let read_only = writer.read(c).read_only;
        if read_only {
            self.notice = Some(t.notice_ai_preview_readonly.into());
            c.notify();
            return;
        }
        let prev_block_texts: Vec<String> = if mode == ChatApplyMode::ReplaceDocument {
            let wr = writer.read(c);
            if wr.is_prose_mode() {
                let doc = wr.prose.doc();
                (0..doc.child_count())
                    .map(|i| doc.child(i).text_content())
                    .collect()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };
        let applied = writer.update(c, |wr, c| {
            let pre_prose = wr.is_prose_mode().then(|| {
                let sel = wr.prose.selection();
                let start_block = wr.prose.top_block_index_at(sel.from()).unwrap_or(0);
                let prev_count = wr.prose.doc().child_count();
                let was_empty = wr.editor.document.source().trim().is_empty();
                (start_block, prev_count, was_empty)
            });
            let ok = if wr.is_prose_mode() {
                let sel = wr.prose.selection();
                match mode {
                    ChatApplyMode::ReplaceDocument => wr.prose.replace_markdown(&md),
                    ChatApplyMode::AppendToDocument => {
                        let existing = wr.editor.document.source().to_owned();
                        let combined = if existing.trim().is_empty() {
                            md.clone()
                        } else {
                            format!("{}\n\n{md}", existing.trim_end())
                        };
                        wr.prose.replace_markdown(&combined)
                    }
                    ChatApplyMode::ReplaceSelection if !sel.empty() => wr
                        .prose
                        .replace_range_with_markdown(sel.from(), sel.to(), &md),
                    _ => {
                        let head = sel.head();
                        wr.prose.replace_range_with_markdown(head, head, &md)
                    }
                }
            } else {
                match mode {
                    ChatApplyMode::ReplaceDocument => {
                        let end = wr.editor.text().len();
                        let _ = wr.editor.select(crate::document::Selection {
                            anchor: 0,
                            head: end,
                        });
                        wr.editor.insert(&md).is_ok()
                    }
                    ChatApplyMode::AppendToDocument => {
                        let existing = wr.editor.document.source().to_owned();
                        let combined = if existing.trim().is_empty() {
                            md.clone()
                        } else {
                            format!("{}\n\n{md}", existing.trim_end())
                        };
                        let end = wr.editor.text().len();
                        let _ = wr.editor.select(crate::document::Selection {
                            anchor: 0,
                            head: end,
                        });
                        wr.editor.insert(&combined).is_ok()
                    }
                    _ => wr.editor.insert(&md).is_ok(),
                }
            };
            if ok {
                if wr.is_prose_mode() {
                    let last_block = wr.prose.doc().child_count().saturating_sub(1);
                    let (start_b, end_b) = match (mode, pre_prose) {
                        (ChatApplyMode::ReplaceDocument, _) => {
                            let doc = wr.prose.doc();
                            let new_count = doc.child_count();
                            let mut first_diff = 0usize;
                            while first_diff < prev_block_texts.len()
                                && first_diff < new_count
                                && doc.child(first_diff).text_content()
                                    == prev_block_texts[first_diff]
                            {
                                first_diff += 1;
                            }
                            let mut prev_tail = prev_block_texts.len();
                            let mut new_tail = new_count;
                            while prev_tail > first_diff
                                && new_tail > first_diff
                                && doc.child(new_tail - 1).text_content()
                                    == prev_block_texts[prev_tail - 1]
                            {
                                prev_tail -= 1;
                                new_tail -= 1;
                            }
                            let s = first_diff.min(last_block);
                            let e = new_tail.saturating_sub(1).max(s).min(last_block);
                            (s, e)
                        }
                        (ChatApplyMode::AppendToDocument, Some((_, prev_count, was_empty))) => {
                            let start = if was_empty {
                                0
                            } else {
                                prev_count.min(last_block)
                            };
                            (start, last_block)
                        }
                        (_, Some((start_block, _, _))) => {
                            let head_block = wr
                                .prose
                                .top_block_index_at(wr.prose.selection().head())
                                .unwrap_or(start_block);
                            (start_block.min(head_block), head_block.max(start_block))
                        }
                        _ => (0, last_block),
                    };
                    wr.ai_settle_flash = Some((start_b, end_b, c.background_executor().now()));
                    if mode == ChatApplyMode::ReplaceDocument {
                        if start_b == 0 {
                            wr.prose.set_text_selection(0, 0);
                            wr.scroll.set_offset(point(px(0.), px(0.)));
                        } else if let Some((pos, _)) = wr.prose.top_block_bounds(start_b) {
                            wr.jump_to_heading(pos + 1, w, c);
                        }
                    }
                    wr.after_prose_edit(w, c);
                } else {
                    if mode == ChatApplyMode::ReplaceDocument {
                        let _ = wr
                            .editor
                            .select(crate::document::Selection { anchor: 0, head: 0 });
                        wr.scroll.set_offset(point(px(0.), px(0.)));
                    }
                    wr.caret_placed = true;
                    wr.changed(w, c);
                }
                wr.focus(w, c);
            }
            ok
        });
        if applied {
            if let Some(tid) = turn_id {
                if mode == ChatApplyMode::ReplaceDocument {
                    let total_hunks = self
                        .ai_chat
                        .turns
                        .iter()
                        .find(|tr| tr.id == tid)
                        .and_then(|tr| {
                            let base = tr.base_document.as_deref()?;
                            let parsed = parse_assistant_reply_with_base(
                                &tr.content,
                                Some(base),
                                tr.streaming,
                            );
                            let prop = parsed.proposal?;
                            Some(compute_line_diff(base, &prop.markdown).hunks.len())
                        })
                        .unwrap_or(0);
                    self.ai_chat
                        .mark_all_remaining_hunks_accepted(tid, total_hunks);
                } else {
                    self.ai_chat
                        .set_proposal_status(tid, ProposalStatus::Applied);
                }
                self.persist_active_ai_session(true, c);
            }
            self.notice = Some(match mode {
                ChatApplyMode::ReplaceDocument => t.notice_ai_replaced_doc.into(),
                ChatApplyMode::AppendToDocument => t.notice_ai_appended_doc.into(),
                ChatApplyMode::ReplaceSelection => t.notice_ai_replaced_selection.into(),
                _ => t.notice_ai_inserted_caret.into(),
            });
            c.notify();
        }
    }

    pub(super) fn undo_ai_chat_apply(
        &mut self,
        turn_id: u64,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(writer) = self.active_writer() else {
            return;
        };
        let restore_base = self
            .ai_chat
            .turns
            .iter()
            .find(|tr| tr.id == turn_id)
            .and_then(|tr| tr.base_document.clone());
        let undone = writer.update(c, |wr, c| {
            let changed = if let Some(ref base) = restore_base {
                // Restoring the exact pre-proposal snapshot cleanly reverts ALL accepted hunks
                // (even when 3+ hunks were applied one by one) in one undoable transaction.
                let ok = if wr.is_prose_mode() {
                    wr.prose.replace_markdown(base)
                } else {
                    let end = wr.editor.text().len();
                    let _ = wr.editor.select(crate::document::Selection {
                        anchor: 0,
                        head: end,
                    });
                    wr.editor.insert(base).is_ok()
                };
                if ok {
                    if wr.is_prose_mode() {
                        wr.after_prose_edit(w, c);
                    } else {
                        wr.changed(w, c);
                    }
                }
                ok
            } else if wr.is_prose_mode() {
                let ok = wr.prose.undo();
                if ok {
                    wr.after_prose_edit(w, c);
                }
                ok
            } else {
                wr.editor.undo();
                wr.changed(w, c);
                true
            };
            if changed {
                wr.focus(w, c);
            }
            changed
        });
        if undone {
            self.ai_chat
                .reset_proposal_hunk_decisions(turn_id, ProposalStatus::Pending);
            self.persist_active_ai_session(true, c);
            self.notice = Some(crate::i18n::t(self.prefs.language).notice_ai_undone.into());
            c.notify();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn set_single_ai_hunk_applied(
        &mut self,
        turn_id: u64,
        hunk_id: usize,
        apply: bool,
        total_hunks: usize,
        base: &str,
        proposed: &str,
        anchor: Option<(usize, String)>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let t = crate::i18n::t(self.prefs.language);
        let Some(writer) = self.active_writer() else {
            self.notice = Some(t.notice_ai_need_doc.into());
            c.notify();
            return;
        };
        if writer.read(c).read_only {
            self.notice = Some(t.notice_ai_preview_readonly.into());
            c.notify();
            return;
        }

        // Compute the cumulative accepted set after adding or removing `hunk_id`.
        let mut next_accepted: std::collections::HashSet<usize> = self
            .ai_chat
            .turns
            .iter()
            .find(|tr| tr.id == turn_id)
            .map(|tr| tr.accepted_hunks.clone())
            .unwrap_or_default();
        if apply {
            if !next_accepted.insert(hunk_id) {
                if let Some((line, ref hint)) = anchor {
                    self.reveal_ai_diff_location(line, Some(hint.as_str()), w, c);
                }
                return;
            }
        } else if !next_accepted.remove(&hunk_id) {
            return;
        }
        let excluded: std::collections::HashSet<usize> = (0..total_hunks)
            .filter(|id| !next_accepted.contains(id))
            .collect();
        let next_md = apply_selected_hunks(base, proposed, &excluded);

        let prev_block_texts: Vec<String> = {
            let wr = writer.read(c);
            if wr.is_prose_mode() {
                let doc = wr.prose.doc();
                (0..doc.child_count())
                    .map(|i| doc.child(i).text_content())
                    .collect()
            } else {
                Vec::new()
            }
        };

        let applied = writer.update(c, |wr, c| {
            let ok = if wr.is_prose_mode() {
                wr.prose.replace_markdown(&next_md)
            } else {
                let end = wr.editor.text().len();
                let _ = wr.editor.select(crate::document::Selection {
                    anchor: 0,
                    head: end,
                });
                wr.editor.insert(&next_md).is_ok()
            };
            if ok {
                if wr.is_prose_mode() {
                    let doc = wr.prose.doc();
                    let new_count = doc.child_count();
                    let last_block = new_count.saturating_sub(1);
                    let mut first_diff = 0usize;
                    while first_diff < prev_block_texts.len()
                        && first_diff < new_count
                        && doc.child(first_diff).text_content() == prev_block_texts[first_diff]
                    {
                        first_diff += 1;
                    }
                    let mut prev_tail = prev_block_texts.len();
                    let mut new_tail = new_count;
                    while prev_tail > first_diff
                        && new_tail > first_diff
                        && doc.child(new_tail - 1).text_content() == prev_block_texts[prev_tail - 1]
                    {
                        prev_tail -= 1;
                        new_tail -= 1;
                    }
                    let s_b = first_diff.min(last_block);
                    let e_b = new_tail.saturating_sub(1).max(s_b).min(last_block);
                    wr.ai_settle_flash = Some((s_b, e_b, c.background_executor().now()));
                    wr.after_prose_edit(w, c);
                    if let Some((pos, _)) = wr.prose.top_block_bounds(s_b) {
                        let viewport = wr.scroll.bounds();
                        let viewport_h = f32::from(viewport.size.height);
                        let pad_top = (viewport_h * 0.25).clamp(48.0, 180.0);
                        let block_bounds = {
                            let layout = wr.prose_layout.borrow();
                            layout
                                .top_blocks
                                .iter()
                                .find(|(b_idx, _)| *b_idx == s_b)
                                .map(|(_, b)| *b)
                                .or_else(|| layout.caret_bounds(pos + 1))
                        };
                        let est_y = wr.prose_layout.borrow().estimated_y_for_block(s_b);
                        if let Some(bounds) = block_bounds {
                            let cur_off = wr.scroll.offset();
                            let content_y = f32::from(bounds.top() - viewport.top() - cur_off.y);
                            wr.jump_to_top = false;
                            wr.reveal = false;
                            wr.start_smooth_scroll((content_y - pad_top).max(0.0), c);
                        } else if let Some(est_y) = est_y {
                            wr.jump_to_top = false;
                            wr.reveal = false;
                            wr.start_smooth_scroll((est_y - pad_top).max(0.0), c);
                        }
                    }
                } else {
                    wr.caret_placed = true;
                    wr.changed(w, c);
                    if let Some((line, ref hint)) = anchor {
                        wr.reveal_source_line(line, Some(hint.as_str()), w, c);
                    }
                }
            }
            ok
        });

        if applied {
            if apply {
                self.ai_chat.mark_proposal_hunk_accepted(turn_id, hunk_id);
                let all_handled = self
                    .ai_chat
                    .turns
                    .iter()
                    .find(|tr| tr.id == turn_id)
                    .is_some_and(|tr| {
                        (0..total_hunks).all(|id| {
                            tr.accepted_hunks.contains(&id) || tr.rejected_hunks.contains(&id)
                        })
                    });
                if all_handled {
                    self.ai_chat
                        .set_proposal_status(turn_id, ProposalStatus::Applied);
                }
            } else {
                self.ai_chat.unmark_proposal_hunk_accepted(turn_id, hunk_id);
            }
            self.persist_active_ai_session(true, c);
            c.notify();
        }
    }

    pub(super) fn reveal_ai_diff_location(
        &mut self,
        line_1based: usize,
        hint: Option<&str>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if let Some(writer) = self.active_writer() {
            writer.update(c, |wr, c| {
                wr.reveal_source_line(line_1based, hint, w, c);
            });
        }
    }

    pub(super) fn reject_ai_chat_proposal(
        &mut self,
        turn_id: u64,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        // If the user already accepted some individual hunks before clicking Reject on the
        // whole proposal, cleanly revert those partial edits back to `base_document`.
        let restore_base = self
            .ai_chat
            .turns
            .iter()
            .find(|tr| tr.id == turn_id)
            .filter(|tr| !tr.accepted_hunks.is_empty())
            .and_then(|tr| tr.base_document.clone());
        if let Some(base) = restore_base
            && let Some(writer) = self.active_writer()
            && !writer.read(c).read_only
        {
            writer.update(c, |wr, c| {
                if wr.is_prose_mode() {
                    if wr.prose.replace_markdown(&base) {
                        wr.after_prose_edit(w, c);
                    }
                } else {
                    let end = wr.editor.text().len();
                    let _ = wr.editor.select(crate::document::Selection {
                        anchor: 0,
                        head: end,
                    });
                    if wr.editor.insert(&base).is_ok() {
                        wr.changed(w, c);
                    }
                }
            });
        }
        self.ai_chat
            .reset_proposal_hunk_decisions(turn_id, ProposalStatus::Rejected);
        self.persist_active_ai_session(true, c);
        if self.ai_review_pane.is_some_and(|(id, _)| id == turn_id) {
            self.ai_review_pane = None;
        }
        self.notice = Some(
            crate::i18n::t(self.prefs.language)
                .notice_ai_rejected
                .into(),
        );
        c.notify();
    }

    /// Render the right-side collapsible AI Companion Chat Drawer.
    pub(super) fn ai_drawer_view(
        &self,
        drawer_inner_w: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.p();
        let fp = p.floating();
        let t = crate::i18n::t(self.prefs.language);
        let resolved_primary = self.prefs.ai.resolved_primary();
        let active_channel_id = resolved_primary
            .as_ref()
            .map(|(ch, _)| ch.id.clone())
            .unwrap_or_default();
        let active_model = resolved_primary
            .as_ref()
            .map(|(_, m)| m.clone())
            .unwrap_or_default();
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

        // ── Luminous Studio Header ──────────────────────────────────────────
        let header_title: SharedString = if self.ai_history.open {
            t.ai_history_title.into()
        } else if let Some(title) = self
            .ai_history
            .session_meta
            .as_ref()
            .map(|m| m.title.trim())
            .filter(|s| !s.is_empty())
        {
            title.to_owned().into()
        } else {
            t.ai_drawer_title.into()
        };
        let history_btn = button("ai-drawer-history", "history", t.ai_history_tip, p, cx)
            .compact()
            .quiet()
            .active(self.ai_history.open)
            .on_click(cx.listener(|s, _, w, c| s.toggle_ai_history_view(w, c)));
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
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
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
                            .child(
                                icon(if self.ai_history.open {
                                    "history"
                                } else {
                                    "sparkles"
                                })
                                .with_size(px(13.)),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.ink))
                            .child(header_title),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .flex_shrink_0()
                    .child(history_btn)
                    .child(
                        button("ai-drawer-new", "plus", t.ai_drawer_new_chat, p, cx)
                            .compact()
                            .quiet()
                            .on_click(cx.listener(|s, _, _, c| s.clear_ai_chat(c))),
                    )
                    .child(
                        button("ai-drawer-close", "close", t.ai_drawer_close_tip, p, cx)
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
            .gap(px(18.));

        if self.ai_chat.turns.is_empty() {
            let starters: [(&str, &str, &str, &str); 4] = [
                (
                    "sparkles",
                    t.ai_starter_1_title,
                    t.ai_starter_1_desc,
                    t.ai_starter_1_prompt,
                ),
                (
                    "edit",
                    t.ai_starter_2_title,
                    t.ai_starter_2_desc,
                    t.ai_starter_2_prompt,
                ),
                (
                    "task-list",
                    t.ai_starter_3_title,
                    t.ai_starter_3_desc,
                    t.ai_starter_3_prompt,
                ),
                (
                    "outline",
                    t.ai_starter_4_title,
                    t.ai_starter_4_desc,
                    t.ai_starter_4_prompt,
                ),
            ];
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
                                    .child(t.ai_drawer_welcome),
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
                                    .child(t.ai_drawer_privacy_note),
                            ),
                    )
                    .child(starter_cards)
                    .when(
                        self.prefs.ai.save_history && !self.ai_history.index.sessions.is_empty(),
                        |d| {
                            let mut recent_col = div()
                                .w_full()
                                .pt(px(4.))
                                .flex()
                                .flex_col()
                                .gap(px(5.))
                                .child(
                                    div()
                                        .w_full()
                                        .px(px(2.))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(rgb(p.muted))
                                                .child(t.ai_history_title),
                                        )
                                        .child(
                                            div()
                                                .id("ai-welcome-view-all-history")
                                                .cursor_pointer()
                                                .text_size(px(11.))
                                                .text_color(rgb(p.accent))
                                                .hover(move |s| s.opacity(0.8))
                                                .on_mouse_down(MouseButton::Left, |_, _, c| {
                                                    c.stop_propagation()
                                                })
                                                .on_click(cx.listener(|s, _, w, c| {
                                                    s.toggle_ai_history_view(w, c);
                                                }))
                                                .child(t.ai_history_filter_all),
                                        ),
                                );
                            for (idx, meta) in
                                self.ai_history.index.sessions.iter().take(3).enumerate()
                            {
                                let sid = meta.id.clone();
                                let title = if meta.title.trim().is_empty() {
                                    t.ai_history_untitled.to_owned()
                                } else {
                                    meta.title.clone()
                                };
                                recent_col = recent_col.child(
                                    div()
                                        .id(("ai-welcome-recent", idx))
                                        .w_full()
                                        .px(px(10.))
                                        .py(px(7.))
                                        .rounded(px(8.))
                                        .bg(rgb(p.paper))
                                        .border_1()
                                        .border_color(Hsla {
                                            a: 0.45,
                                            ..rgb(p.edge).into()
                                        })
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(rgb(p.hover)))
                                        .on_mouse_down(MouseButton::Left, |_, _, c| {
                                            c.stop_propagation()
                                        })
                                        .on_click(cx.listener(move |s, _, w, c| {
                                            s.open_ai_history_session(sid.clone(), w, c);
                                        }))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.))
                                                .child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .text_color(rgb(p.muted))
                                                        .child(icon("history").with_size(px(12.))),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_size(px(12.))
                                                        .text_color(rgb(p.ink))
                                                        .child(title),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_size(px(10.5))
                                                .text_color(rgb(p.muted))
                                                .child(t.ai_history_turns_badge(
                                                    meta.turn_count.max(1),
                                                )),
                                        ),
                                );
                            }
                            d.child(recent_col)
                        },
                    ),
            );
        } else {
            for turn in &self.ai_chat.turns {
                let turn_id = turn.id;
                match turn.role {
                    ChatRole::User => {
                        let max_bubble_w = (drawer_inner_w - 56.).clamp(180., 360.);
                        let mut bubble = div()
                            .max_w(px(max_bubble_w))
                            .px(px(12.))
                            .py(px(8.5))
                            .rounded(px(14.))
                            .rounded_br(px(4.))
                            .bg(p.accent_soft(if p.dark { 0.20 } else { 0.11 }))
                            .border_1()
                            .border_color(p.accent_soft(if p.dark { 0.38 } else { 0.24 }))
                            .flex()
                            .flex_col()
                            .gap(px(5.));
                        if !turn.attachment_labels.is_empty() {
                            let mut chips = div().flex().flex_wrap().justify_end().gap(px(4.));
                            for lbl in &turn.attachment_labels {
                                chips = chips.child(
                                    div()
                                        .px(px(6.))
                                        .py(px(1.5))
                                        .rounded(px(5.))
                                        .bg(rgb(p.paper))
                                        .border_1()
                                        .border_color(Hsla {
                                            a: 0.55,
                                            ..rgb(p.edge).into()
                                        })
                                        .text_size(px(10.5))
                                        .text_color(rgb(p.muted))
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
                        messages_col = messages_col
                            .child(div().w_full().pt(px(2.)).flex().justify_end().child(bubble));
                    }
                    ChatRole::Assistant | ChatRole::System => {
                        let mut card = div().w_full().flex().flex_col().gap(px(8.));

                        // 1. Collapsible reasoning trace (DeepSeek R1 / Qwen / Claude thinking)
                        // Borderless inline header matching the pre-token thinking row so
                        // waiting → reasoning → answer transitions without a card jump.
                        if !turn.reasoning.trim().is_empty() {
                            let is_still_thinking =
                                turn.streaming && turn.content.trim().is_empty();
                            card = card.child(
                                div()
                                    .w_full()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .id(("chat-reason-toggle", turn_id))
                                            .cursor_pointer()
                                            .px(px(2.))
                                            .flex()
                                            .items_center()
                                            .gap(px(6.))
                                            .text_size(px(12.))
                                            .text_color(rgb(p.muted))
                                            .hover(move |s| s.text_color(rgb(p.ink)))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |s, _, _, c| {
                                                    s.ai_chat.toggle_reasoning(turn_id);
                                                    c.notify();
                                                }),
                                            )
                                            .when(is_still_thinking, |d| {
                                                d.child(
                                                    Spinner::new()
                                                        .with_size(px(13.))
                                                        .color(rgb(p.accent).into()),
                                                )
                                            })
                                            .child(if is_still_thinking {
                                                t.ai_reasoning_thinking
                                            } else if turn.show_reasoning {
                                                t.ai_reasoning_hide
                                            } else {
                                                t.ai_reasoning_show
                                            })
                                            .child(
                                                icon(if turn.show_reasoning {
                                                    "chevron"
                                                } else {
                                                    "chevron-right"
                                                })
                                                .with_size(px(11.5)),
                                            ),
                                    )
                                    .when(turn.show_reasoning, |d| {
                                        d.child(
                                            div()
                                                .id(("chat-reason-body", turn_id))
                                                .ml(px(6.))
                                                .pl(px(10.))
                                                .border_l_2()
                                                .border_color(Hsla {
                                                    a: 0.6,
                                                    ..rgb(p.edge).into()
                                                })
                                                .max_h(px(220.))
                                                .overflow_y_scroll()
                                                .text_size(px(11.5))
                                                .line_height(relative(1.55))
                                                .text_color(rgb(p.muted))
                                                .child(turn.reasoning.trim().to_owned()),
                                        )
                                    }),
                            );
                        }

                        // 1.5 Transparent Read-Only Workspace Tool Traces (when agent researched local files)
                        if !turn.tool_traces.is_empty() {
                            let mut trace_col = div().w_full().flex().flex_col().gap(px(4.));
                            for tr in &turn.tool_traces {
                                let icon_name = match tr.tool.as_str() {
                                    "search_workspace" => "search",
                                    "list_files" => "folder",
                                    _ => "file",
                                };
                                let label = if tr.target.is_empty() {
                                    tr.tool.clone()
                                } else {
                                    format!("{} {}", tr.tool.replace('_', " "), tr.target)
                                };
                                trace_col = trace_col.child(
                                    div()
                                        .w_full()
                                        .px(px(9.))
                                        .py(px(4.))
                                        .rounded(px(7.))
                                        .bg(rgb(p.rail))
                                        .border_1()
                                        .border_color(Hsla {
                                            a: 0.42,
                                            ..rgb(p.edge).into()
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(6.))
                                        .text_size(px(11.))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(5.))
                                                .min_w_0()
                                                .flex_1()
                                                .text_color(rgb(p.muted))
                                                .child(
                                                    icon(icon_name).with_size(px(11.)).text_color(
                                                        rgb(if tr.ok { p.accent } else { p.muted }),
                                                    ),
                                                )
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .flex_1()
                                                        .overflow_hidden()
                                                        .whitespace_nowrap()
                                                        .text_ellipsis()
                                                        .child(label),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_size(px(10.5))
                                                .text_color(Hsla {
                                                    a: 0.78,
                                                    ..rgb(p.muted).into()
                                                })
                                                .child(tr.summary.clone()),
                                        ),
                                );
                            }
                            card = card.child(trace_col);
                        }

                        // 2. Parse dual-channel reply into conversational prose + structured `<mv_patch>`/`<mv_doc>` edit card
                        let parsed = parse_assistant_reply_with_base(
                            &turn.content,
                            turn.base_document.as_deref(),
                            turn.streaming,
                        );
                        let before_node = (!parsed.prose_before.is_empty()).then(|| {
                            preview_prose_engine.and_then(|e| {
                                cached_chat_markdown_preview(
                                    e,
                                    turn_id.wrapping_mul(4),
                                    &parsed.prose_before,
                                )
                            })
                        });
                        let after_node = (!parsed.prose_after.is_empty()).then(|| {
                            preview_prose_engine.and_then(|e| {
                                cached_chat_markdown_preview(
                                    e,
                                    turn_id.wrapping_mul(4).wrapping_add(2),
                                    &parsed.prose_after,
                                )
                            })
                        });

                        if let Some(node_opt) = before_node {
                            let rendered = match node_opt {
                                Some(node) => {
                                    render_markdown_preview_blocks(&node, p, 13.0, 1.58, cx)
                                }
                                None => div()
                                    .text_size(px(13.))
                                    .line_height(relative(1.58))
                                    .text_color(rgb(p.ink))
                                    .child(parsed.prose_before.clone())
                                    .into_any_element(),
                            };
                            card = card.child(div().w_full().px(px(2.)).child(rendered));
                        }

                        // 3. Conversational commentary (`改动说明` / `待你确认`) placed ABOVE the action card
                        if let Some(node_opt) = after_node {
                            let rendered = match node_opt {
                                Some(node) => {
                                    render_markdown_preview_blocks(&node, p, 13.0, 1.58, cx)
                                }
                                None => div()
                                    .text_size(px(13.))
                                    .line_height(relative(1.58))
                                    .text_color(rgb(p.ink))
                                    .child(parsed.prose_after.clone())
                                    .into_any_element(),
                            };
                            card = card.child(div().w_full().px(px(2.)).child(rendered));
                        }

                        // 4. Compact Document Edit Action Card at the BOTTOM of the turn
                        if let Some(proposal) = &parsed.proposal {
                            let op_label = match proposal.op {
                                DocProposalOp::ReplaceDoc => t.ai_proposal_replace_doc,
                                DocProposalOp::ReplaceSelection => t.ai_proposal_replace_sel,
                                DocProposalOp::InsertAtCursor => t.ai_proposal_insert,
                                DocProposalOp::AppendDoc => t.ai_proposal_append,
                            };
                            let lines = proposal.line_count();
                            let line_diff = if proposal.complete
                                && proposal.op == DocProposalOp::ReplaceDoc
                                && !proposal.markdown.is_empty()
                            {
                                turn.base_document
                                    .as_deref()
                                    .map(|base| compute_line_diff(base, &proposal.markdown))
                            } else {
                                None
                            };
                            let has_diff = line_diff.is_some();
                            let is_expanded = turn.proposal_view != ProposalViewMode::Collapsed;
                            let add_fg = if p.dark { 0x34d399 } else { 0x15803d };
                            let del_fg = if p.dark { 0xf87171 } else { 0xb91c1c };
                            let apply_mode =
                                ChatApplyMode::from_proposal(proposal.op, has_selection);
                            let prop_md_apply = if proposal.op == DocProposalOp::ReplaceDoc
                                && !turn.rejected_hunks.is_empty()
                                && let Some(base) = turn.base_document.as_deref()
                            {
                                apply_selected_hunks(base, &proposal.markdown, &turn.rejected_hunks)
                            } else {
                                proposal.markdown.clone()
                            };
                            let prop_md_insert = proposal.markdown.clone();
                            let prop_md_note = proposal.markdown.clone();
                            let prop_md_copy = proposal.markdown.clone();

                            let is_applied = turn.proposal_status == ProposalStatus::Applied;
                            let is_rejected = turn.proposal_status == ProposalStatus::Rejected;
                            let is_pending = turn.proposal_status == ProposalStatus::Pending;

                            let mut prop_card = div()
                                .w_full()
                                .rounded(px(10.))
                                .bg(rgb(p.paper))
                                .border_1()
                                .border_color(if is_applied {
                                    Hsla {
                                        a: 0.45,
                                        ..rgb(0x10b981).into()
                                    }
                                } else if is_rejected {
                                    Hsla {
                                        a: 0.55,
                                        ..rgb(p.edge).into()
                                    }
                                } else {
                                    p.accent_soft(if p.dark { 0.45 } else { 0.30 })
                                })
                                .overflow_hidden()
                                .flex()
                                .flex_col();

                            // Card Header
                            prop_card = prop_card.child(
                                div()
                                    .w_full()
                                    .px(px(10.))
                                    .py(px(8.))
                                    .bg(if is_applied {
                                        Hsla {
                                            a: if p.dark { 0.14 } else { 0.08 },
                                            ..rgb(0x10b981).into()
                                        }
                                    } else if is_rejected {
                                        rgb(p.rail).into()
                                    } else {
                                        p.accent_soft(if p.dark { 0.14 } else { 0.07 })
                                    })
                                    .border_b_1()
                                    .border_color(Hsla {
                                        a: 0.45,
                                        ..rgb(p.edge).into()
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.))
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .text_color(rgb(if is_applied {
                                                        0x10b981
                                                    } else if is_rejected {
                                                        p.muted
                                                    } else {
                                                        p.accent
                                                    }))
                                                    .child(if !proposal.complete {
                                                        Spinner::new()
                                                            .with_size(px(13.))
                                                            .color(rgb(p.accent).into())
                                                            .into_any_element()
                                                    } else {
                                                        icon(if is_applied {
                                                            "check"
                                                        } else if is_rejected {
                                                            "close"
                                                        } else {
                                                            "edit"
                                                        })
                                                        .with_size(px(13.))
                                                        .into_any_element()
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(p.ink))
                                                    .truncate()
                                                    .child(if !proposal.complete {
                                                        t.ai_proposal_generating
                                                    } else {
                                                        op_label
                                                    }),
                                            )
                                            .when_some(
                                                line_diff.as_ref().map(|d| (d.added, d.removed)),
                                                |d, (added, removed)| {
                                                    d.child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(4.))
                                                            .px(px(6.))
                                                            .py(px(1.))
                                                            .rounded_full()
                                                            .bg(rgb(p.rail))
                                                            .text_size(px(10.5))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .child(
                                                                div()
                                                                    .text_color(rgb(add_fg))
                                                                    .child(format!("+{added}")),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_color(rgb(del_fg))
                                                                    .child(format!("-{removed}")),
                                                            ),
                                                    )
                                                },
                                            )
                                            .when(line_diff.is_none() && lines > 0, |d| {
                                                d.child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .px(px(6.))
                                                        .py(px(1.))
                                                        .rounded_full()
                                                        .bg(rgb(p.rail))
                                                        .text_size(px(10.5))
                                                        .text_color(rgb(p.muted))
                                                        .child(t.ai_proposal_lines_badge(lines)),
                                                )
                                            }),
                                    )
                                    .when(
                                        proposal.complete && !proposal.markdown.is_empty(),
                                        |d| {
                                            let diff_active = self.ai_review_pane
                                                == Some((turn_id, ProposalViewMode::Diff));
                                            let preview_active = self.ai_review_pane
                                                == Some((turn_id, ProposalViewMode::Preview));
                                            d.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(2.))
                                                    .when(has_diff, |row| {
                                                        row.child(
                                                            div()
                                                                .id(("chat-prop-diff", turn_id))
                                                                .px(px(6.))
                                                                .py(px(2.))
                                                                .rounded(px(5.))
                                                                .cursor_pointer()
                                                                .bg(if diff_active {
                                                                    p.accent_soft(if p.dark {
                                                                        0.26
                                                                    } else {
                                                                        0.14
                                                                    })
                                                                } else {
                                                                    transparent_black()
                                                                })
                                                                .hover(move |s| s.bg(rgb(p.hover)))
                                                                .text_size(px(11.))
                                                                .font_weight(if diff_active {
                                                                    FontWeight::MEDIUM
                                                                } else {
                                                                    FontWeight::NORMAL
                                                                })
                                                                .text_color(rgb(if diff_active {
                                                                    p.accent
                                                                } else {
                                                                    p.muted
                                                                }))
                                                                .on_mouse_down(
                                                                    MouseButton::Left,
                                                                    cx.listener(
                                                                        move |s, _, w, c| {
                                                                            s.toggle_ai_review_pane(
                                                                        turn_id,
                                                                        ProposalViewMode::Diff,
                                                                        w,
                                                                        c,
                                                                    );
                                                                        },
                                                                    ),
                                                                )
                                                                .child(t.ai_proposal_diff),
                                                        )
                                                    })
                                                    .child(
                                                        div()
                                                            .id(("chat-prop-toggle", turn_id))
                                                            .px(px(6.))
                                                            .py(px(2.))
                                                            .rounded(px(5.))
                                                            .cursor_pointer()
                                                            .bg(if preview_active {
                                                                p.accent_soft(if p.dark {
                                                                    0.26
                                                                } else {
                                                                    0.14
                                                                })
                                                            } else {
                                                                transparent_black()
                                                            })
                                                            .hover(move |s| s.bg(rgb(p.hover)))
                                                            .text_size(px(11.))
                                                            .font_weight(if preview_active {
                                                                FontWeight::MEDIUM
                                                            } else {
                                                                FontWeight::NORMAL
                                                            })
                                                            .text_color(rgb(if preview_active {
                                                                p.accent
                                                            } else {
                                                                p.muted
                                                            }))
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(move |s, _, w, c| {
                                                                    s.toggle_ai_review_pane(
                                                                        turn_id,
                                                                        ProposalViewMode::Preview,
                                                                        w,
                                                                        c,
                                                                    );
                                                                }),
                                                            )
                                                            .child(t.ai_proposal_expand),
                                                    ),
                                            )
                                        },
                                    ),
                            );

                            // Summary or compact live snippet
                            if !proposal.summary.is_empty() {
                                prop_card = prop_card.child(
                                    div()
                                        .w_full()
                                        .px(px(10.))
                                        .pt(px(8.))
                                        .pb(if is_expanded || !proposal.complete {
                                            px(4.)
                                        } else {
                                            px(8.)
                                        })
                                        .text_size(px(12.))
                                        .line_height(relative(1.45))
                                        .text_color(rgb(p.ink))
                                        .child(proposal.summary.clone()),
                                );
                            } else if !is_expanded && !proposal.markdown.is_empty() {
                                let snippet: String = proposal
                                    .markdown
                                    .lines()
                                    .filter(|l| !l.trim().is_empty())
                                    .take(2)
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                if !snippet.is_empty() {
                                    prop_card = prop_card.child(
                                        div()
                                            .w_full()
                                            .px(px(10.))
                                            .py(px(7.))
                                            .text_size(px(11.5))
                                            .line_height(relative(1.45))
                                            .text_color(rgb(p.muted))
                                            .child(snippet),
                                    );
                                }
                            }

                            // Streaming tail preview, Unified Line Diff, or expanded Markdown preview
                            if !proposal.complete && !proposal.markdown.is_empty() {
                                let tail_lines: Vec<&str> = proposal
                                    .markdown
                                    .lines()
                                    .rev()
                                    .take(3)
                                    .collect::<Vec<_>>()
                                    .into_iter()
                                    .rev()
                                    .collect();
                                prop_card = prop_card.child(
                                    div()
                                        .w_full()
                                        .px(px(10.))
                                        .pb(px(8.))
                                        .text_size(px(11.5))
                                        .line_height(relative(1.45))
                                        .text_color(rgb(p.muted))
                                        .child(tail_lines.join("\n")),
                                );
                            }

                            // Card Action Footer
                            if proposal.complete && !proposal.markdown.is_empty() {
                                prop_card =
                                    prop_card.child(
                                        div()
                                            .w_full()
                                            .px(px(10.))
                                            .py(px(7.))
                                            .border_t_1()
                                            .border_color(Hsla {
                                                a: 0.42,
                                                ..rgb(p.edge).into()
                                            })
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(px(5.))
                                            .when(!is_read_only && is_pending, |d| {
                                                d.child(
                                                    UiButton::new(
                                                        ("chat-prop-apply", turn_id),
                                                        t.ai_proposal_apply,
                                                        p,
                                                    )
                                                    .scale(ButtonScale::Sm)
                                                    .tone(ButtonTone::Primary)
                                                    .icon("check")
                                                    .on_click(cx.listener(move |s, _, w, c| {
                                                        s.apply_chat_markdown(
                                                            Some(turn_id),
                                                            &prop_md_apply,
                                                            true,
                                                            apply_mode,
                                                            w,
                                                            c,
                                                        );
                                                    })),
                                                )
                                                .child(
                                                    UiButton::new(
                                                        ("chat-prop-reject", turn_id),
                                                        t.ai_proposal_reject,
                                                        p,
                                                    )
                                                    .scale(ButtonScale::Sm)
                                                    .tone(ButtonTone::Secondary)
                                                    .on_click(cx.listener(move |s, _, w, c| {
                                                        s.reject_ai_chat_proposal(turn_id, w, c);
                                                    })),
                                                )
                                                .when(!turn.accepted_hunks.is_empty(), |d| {
                                                    d.child(
                                                        UiButton::new(
                                                            ("chat-prop-partial-undo", turn_id),
                                                            t.ai_proposal_undo,
                                                            p,
                                                        )
                                                        .scale(ButtonScale::Sm)
                                                        .tone(ButtonTone::Secondary)
                                                        .icon("undo")
                                                        .on_click(cx.listener(move |s, _, w, c| {
                                                            s.undo_ai_chat_apply(turn_id, w, c);
                                                        })),
                                                    )
                                                })
                                                .when(
                                                    proposal.op == DocProposalOp::ReplaceDoc,
                                                    |d| {
                                                        d.child(
                                                            UiButton::new(
                                                                ("chat-prop-insert", turn_id),
                                                                t.ai_btn_insert,
                                                                p,
                                                            )
                                                            .scale(ButtonScale::Sm)
                                                            .tone(ButtonTone::Ghost)
                                                            .on_click(cx.listener(
                                                                move |s, _, w, c| {
                                                                    s.apply_chat_markdown(
                                                                Some(turn_id),
                                                                &prop_md_insert,
                                                                true,
                                                                ChatApplyMode::InsertAtCursor,
                                                                w,
                                                                c,
                                                            );
                                                                },
                                                            )),
                                                        )
                                                    },
                                                )
                                            })
                                            .when(is_applied, |d| {
                                                d.child(
                                                    div()
                                                        .px(px(7.))
                                                        .py(px(3.))
                                                        .rounded(px(6.))
                                                        .bg(Hsla {
                                                            a: if p.dark { 0.22 } else { 0.12 },
                                                            ..rgb(0x10b981).into()
                                                        })
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(4.))
                                                        .text_size(px(11.5))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(rgb(0x10b981))
                                                        .child(icon("check").with_size(px(11.5)))
                                                        .child(t.ai_proposal_applied),
                                                )
                                                .child(
                                                    UiButton::new(
                                                        ("chat-prop-undo", turn_id),
                                                        t.ai_proposal_undo,
                                                        p,
                                                    )
                                                    .scale(ButtonScale::Sm)
                                                    .tone(ButtonTone::Secondary)
                                                    .on_click(cx.listener(move |s, _, w, c| {
                                                        s.undo_ai_chat_apply(turn_id, w, c);
                                                    })),
                                                )
                                            })
                                            .when(is_rejected, |d| {
                                                d.child(
                                                    div()
                                                        .px(px(7.))
                                                        .py(px(3.))
                                                        .rounded(px(6.))
                                                        .bg(rgb(p.rail))
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(4.))
                                                        .text_size(px(11.5))
                                                        .text_color(rgb(p.muted))
                                                        .child(icon("close").with_size(px(11.)))
                                                        .child(t.ai_proposal_rejected),
                                                )
                                                .child(
                                                    UiButton::new(
                                                        ("chat-prop-restore", turn_id),
                                                        t.ai_proposal_restore,
                                                        p,
                                                    )
                                                    .scale(ButtonScale::Sm)
                                                    .tone(ButtonTone::Ghost)
                                                    .on_click(cx.listener(move |s, _, _, c| {
                                                        s.ai_chat.set_proposal_status(
                                                            turn_id,
                                                            ProposalStatus::Pending,
                                                        );
                                                        s.persist_active_ai_session(true, c);
                                                        c.notify();
                                                    })),
                                                )
                                            })
                                            .child(
                                                UiButton::new(
                                                    ("chat-prop-note", turn_id),
                                                    t.ai_btn_new_note,
                                                    p,
                                                )
                                                .scale(ButtonScale::Sm)
                                                .tone(ButtonTone::Ghost)
                                                .on_click(cx.listener(move |s, _, w, c| {
                                                    s.apply_chat_markdown(
                                                        None,
                                                        &prop_md_note,
                                                        true,
                                                        ChatApplyMode::NewNote,
                                                        w,
                                                        c,
                                                    );
                                                })),
                                            )
                                            .child({
                                                let key = format!("chat-prop-copy-{turn_id}");
                                                let copied = self.is_copied(&key);
                                                UiButton::new(
                                                    ("chat-prop-copy", turn_id),
                                                    if copied { t.copied } else { t.copy },
                                                    p,
                                                )
                                                .scale(ButtonScale::Sm)
                                                .tone(ButtonTone::Ghost)
                                                .icon(if copied { "check" } else { "copy" })
                                                .accent(copied)
                                                .on_click(cx.listener(move |s, _, _, c| {
                                                    c.write_to_clipboard(
                                                        ClipboardItem::new_string(
                                                            prop_md_copy.clone(),
                                                        ),
                                                    );
                                                    s.mark_copied(key.clone(), c);
                                                }))
                                            }),
                                    );
                            }

                            if is_pending && proposal.complete && self.ai_proposal_doc_mismatch() {
                                prop_card = prop_card.child(
                                    div()
                                        .w_full()
                                        .px(px(10.))
                                        .py(px(5.))
                                        .bg(p.accent_soft(if p.dark { 0.12 } else { 0.06 }))
                                        .border_t_1()
                                        .border_color(Hsla {
                                            a: 0.4,
                                            ..rgb(p.edge).into()
                                        })
                                        .text_size(px(11.))
                                        .text_color(rgb(p.muted))
                                        .child(t.ai_history_doc_mismatch_warn),
                                );
                            }

                            card = card.child(prop_card);
                        }

                        if parsed.prose_before.is_empty()
                            && parsed.proposal.is_none()
                            && parsed.prose_after.is_empty()
                            && turn.streaming
                            && turn.reasoning.trim().is_empty()
                        {
                            card = card.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .px(px(2.))
                                    .text_size(px(12.))
                                    .text_color(rgb(p.muted))
                                    .child(
                                        Spinner::new()
                                            .with_size(px(13.))
                                            .color(rgb(p.accent).into()),
                                    )
                                    .child(t.ai_streaming_placeholder),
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

                        // Quiet copy action for pure conversational replies (no `<mv_doc>` edit card).
                        if !turn.streaming
                            && parsed.proposal.is_none()
                            && !parsed.prose_before.trim().is_empty()
                        {
                            let reply_copy = parsed.prose_before.clone();
                            let key = format!("chat-copy-{turn_id}");
                            let copied = self.is_copied(&key);
                            card = card.child(
                                div().pt(px(2.)).flex().items_center().gap(px(4.)).child(
                                    UiButton::new(
                                        ("chat-copy", turn_id),
                                        if copied { t.copied } else { t.copy },
                                        p,
                                    )
                                    .scale(ButtonScale::Sm)
                                    .tone(ButtonTone::Ghost)
                                    .icon(if copied { "check" } else { "copy" })
                                    .accent(copied)
                                    .on_click(cx.listener(
                                        move |s, _, _, c| {
                                            c.write_to_clipboard(ClipboardItem::new_string(
                                                reply_copy.clone(),
                                            ));
                                            s.mark_copied(key.clone(), c);
                                        },
                                    )),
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
                        t.ai_ctx_selection.into(),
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
                    Some(t.active_badge.to_owned())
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
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(fp.muted))
                                    .child(t.ai_ctx_picker_title),
                            )
                            .child(
                                button("ctx-picker-close", "close", t.close, fp, cx)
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
                            .child(t.ai_ctx_chars_badge(&att.label, count)),
                    )
                    .child(
                        Button::new(("ai-ctx-rm", idx))
                            .cursor_pointer()
                            .ghost()
                            .size(px(16.))
                            .p(px(0.))
                            .rounded(px(4.))
                            .accessibility_label(t.ai_ctx_remove_aria)
                            .text_color(rgb(p.muted))
                            .child(icon("close").with_size(px(10.)))
                            .on_click(cx.listener(move |s, _, _, c| {
                                s.ai_chat.remove_attachment(&att_id);
                                c.notify();
                            })),
                    ),
            );
        }

        // ── Inline Upward Multi-Channel Model Switcher Popover ──────────────
        let model_picker = if self.ai_model_picker_open {
            let mut list = div()
                .id("ai-model-picker-list")
                .w_full()
                .max_h(px(240.))
                .overflow_y_scroll()
                .track_scroll(&self.ai_model_picker_scroll)
                .pr(px(8.))
                .flex()
                .flex_col()
                .gap(px(2.));

            let mut row_idx: usize = 0;
            let mut any_rendered = false;
            for ch in self.prefs.ai.channels.iter().filter(|c| c.enabled) {
                let mut ch_models = ch.models.clone();
                if ch.id == active_channel_id
                    && !active_model.is_empty()
                    && !ch_models.iter().any(|m| m == &active_model)
                {
                    ch_models.insert(0, active_model.clone());
                }
                if ch_models.is_empty() {
                    continue;
                }
                any_rendered = true;
                let ch_icon = ch.preset.icon_name();
                let ch_icon_color = super::assets::ai_preset_icon_color(ch.preset, fp.dark);
                list = list.child(
                    div()
                        .flex_shrink_0()
                        .pt(px(if row_idx == 0 { 2. } else { 6. }))
                        .pb(px(2.))
                        .px(px(6.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .text_color(rgb(ch_icon_color.unwrap_or(fp.ink)))
                                        .child(icon(ch_icon).with_size(px(12.5))),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(fp.muted))
                                        .truncate()
                                        .child(ch.display_name().to_owned()),
                                ),
                        )
                        .when(
                            !ch.display_name()
                                .eq_ignore_ascii_case(ch.protocol.short_label()),
                            |d| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(10.))
                                        .text_color(Hsla {
                                            a: 0.72,
                                            ..rgb(fp.muted).into()
                                        })
                                        .child(ch.protocol.short_label()),
                                )
                            },
                        ),
                );
                for model_name in ch_models {
                    let is_selected = ch.id == active_channel_id && model_name == active_model;
                    let row_bg: Hsla = if is_selected {
                        fp.accent_soft(if fp.dark { 0.18 } else { 0.09 })
                    } else {
                        transparent_black()
                    };
                    let chosen_ch = ch.id.clone();
                    let chosen_model = model_name.clone();
                    let display_model: String =
                        if ch.is_local_cli() && crate::ai::is_cli_default_model(&model_name) {
                            t.set_ai_cli_default_model.to_owned()
                        } else {
                            model_name.clone()
                        };
                    let idx = row_idx;
                    row_idx += 1;
                    list = list.child(
                        Button::new(("ai-model-opt", idx))
                            .cursor_pointer()
                            .ghost()
                            .w_full()
                            .h(px(30.))
                            .flex_shrink_0()
                            .px(px(8.))
                            .rounded(px(6.))
                            .justify_start()
                            .bg(row_bg)
                            .on_click(cx.listener(move |s, _, _, c| {
                                s.bind_ai_model(chosen_ch.clone(), chosen_model.clone(), false, c);
                                s.ai_model_picker_open = false;
                                c.notify();
                            }))
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(12.))
                                            .font_weight(if is_selected {
                                                FontWeight::MEDIUM
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(rgb(if is_selected {
                                                fp.accent
                                            } else {
                                                fp.ink
                                            }))
                                            .child(display_model),
                                    )
                                    .when(is_selected, |d| {
                                        d.child(
                                            div()
                                                .flex_shrink_0()
                                                .text_color(rgb(fp.accent))
                                                .child(icon("check").with_size(px(12.5))),
                                        )
                                    }),
                            ),
                    );
                }
            }

            if !any_rendered {
                list = list.child(
                    div()
                        .px(px(8.))
                        .py(px(10.))
                        .text_size(px(11.5))
                        .text_color(rgb(fp.muted))
                        .child(t.set_ai_no_channel_models),
                );
            }

            let header_label: SharedString = t.set_ai_sec_channels.into();

            Some(
                div()
                    .w_full()
                    .p(px(8.))
                    .rounded(px(10.))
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
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(fp.muted))
                                    .truncate()
                                    .child(header_label),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(2.))
                                    .child(
                                        button(
                                            "model-picker-settings",
                                            "settings",
                                            t.ai_drawer_config_tip,
                                            fp,
                                            cx,
                                        )
                                        .compact()
                                        .quiet()
                                        .on_click(
                                            cx.listener(|s, _, w, c| {
                                                s.ai_model_picker_open = false;
                                                s.open_ai_settings(w, c);
                                            }),
                                        ),
                                    )
                                    .child(
                                        button("model-picker-close", "close", t.close, fp, cx)
                                            .compact()
                                            .quiet()
                                            .on_click(cx.listener(|s, _, _, c| {
                                                s.ai_model_picker_open = false;
                                                c.notify();
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .on_scroll(|_, _, c| c.stop_propagation())
                            .child(list)
                            .vertical_scrollbar(&self.ai_model_picker_scroll),
                    ),
            )
        } else {
            None
        };

        let send_shortcut = if self.prefs.ai.enter_to_send {
            "↵"
        } else if cfg!(target_os = "macos") {
            "⌘↵"
        } else {
            "Ctrl+↵"
        };

        let send_picker = self.ai_send_picker_open.then(|| {
            let enter_selected = self.prefs.ai.enter_to_send;
            let opt_row =
                |id: &'static str, key_badge: &'static str, desc: &'static str, selected: bool| {
                    let row_bg: Hsla = if selected {
                        fp.accent_soft(if fp.dark { 0.18 } else { 0.09 })
                    } else {
                        transparent_black()
                    };
                    let hover_bg: Hsla = if selected {
                        fp.accent_soft(if fp.dark { 0.24 } else { 0.13 })
                    } else {
                        rgb(fp.hover).into()
                    };
                    div()
                        .id(id)
                        .w_full()
                        .px(px(9.))
                        .py(px(7.))
                        .rounded(px(6.))
                        .bg(row_bg)
                        .hover(move |s| s.bg(hover_bg))
                        .cursor_pointer()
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
                                .child(UiKbd::new(key_badge, fp).compact())
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(12.))
                                        .font_weight(if selected {
                                            FontWeight::MEDIUM
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(rgb(if selected { fp.accent } else { fp.ink }))
                                        .child(desc),
                                ),
                        )
                        .when(selected, |d| {
                            d.child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(rgb(fp.accent))
                                    .child(icon("check").with_size(px(12.5))),
                            )
                        })
                };
            let mod_badge = if cfg!(target_os = "macos") {
                "⌘↵"
            } else {
                "Ctrl+↵"
            };
            div()
                .w_full()
                .p(px(6.))
                .rounded(px(10.))
                .bg(rgb(fp.paper))
                .border_1()
                .border_color(rgb(fp.edge))
                .shadow_md()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    opt_row(
                        "ai-send-opt-enter",
                        "↵",
                        t.ai_send_mode_enter_tip,
                        enter_selected,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|s, _, _, c| {
                            s.prefs.ai.enter_to_send = true;
                            s.ai_send_picker_open = false;
                            s.ai_chat_input
                                .update(c, |st, c| st.set_submit_on_enter(true, c));
                            c.notify();
                            s.persist_preferences(c);
                        }),
                    ),
                )
                .child(
                    opt_row(
                        "ai-send-opt-mod-enter",
                        mod_badge,
                        t.ai_send_mode_mod_enter_tip,
                        !enter_selected,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|s, _, _, c| {
                            s.prefs.ai.enter_to_send = false;
                            s.ai_send_picker_open = false;
                            s.ai_chat_input
                                .update(c, |st, c| st.set_submit_on_enter(false, c));
                            c.notify();
                            s.persist_preferences(c);
                        }),
                    ),
                )
        });

        let composer = div()
            .id("ai-drawer-composer-zone")
            .w_full()
            .flex_shrink_0()
            .px(px(12.))
            .pb(px(12.))
            .pt(px(6.))
            .flex()
            .flex_col()
            .gap(px(8.))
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
                            .capture_key_down(cx.listener(|s, ev: &KeyDownEvent, _w, c| {
                                if ev.keystroke.key == "escape"
                                    && (s.ai_model_picker_open
                                        || s.ai_context_picker_open
                                        || s.ai_send_picker_open)
                                {
                                    c.stop_propagation();
                                    s.ai_model_picker_open = false;
                                    s.ai_context_picker_open = false;
                                    s.ai_send_picker_open = false;
                                    c.notify();
                                }
                            }))
                            .child(
                                UiTextArea::new("ai-chat-composer", &self.ai_chat_input, p)
                                    .height(66.)
                                    .aria_label(t.ai_chat_input_aria),
                            ),
                    )
                    .when(
                        self.prefs.ai.speech_enabled
                            && matches!(
                                self.ai_speech.read(cx).status(),
                                gpui_kit::component::speech::SpeechStatus::Recording
                                    | gpui_kit::component::speech::SpeechStatus::Stopping
                            ),
                        |d| {
                            d.child(
                                div().w_full().px(px(12.)).py(px(2.)).child(
                                    gpui_kit::component::speech::SpeechWaveform::new(
                                        &self.ai_speech,
                                    )
                                    .liquid()
                                    .large()
                                    .w_full(),
                                ),
                            )
                        },
                    )
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.))
                            .when_some(context_picker, |d, picker| {
                                let w_px = (drawer_inner_w - 44.).clamp(240., 340.);
                                d.child(
                                    deferred(
                                        div()
                                            .id("ai-context-picker-popover")
                                            .absolute()
                                            .bottom(px(34.))
                                            .left_0()
                                            .w(px(w_px))
                                            .occlude()
                                            .on_mouse_down(MouseButton::Left, |_, _, c| {
                                                c.stop_propagation()
                                            })
                                            .on_mouse_down_out(cx.listener(|s, _, _, c| {
                                                if s.ai_context_picker_open {
                                                    s.ai_context_picker_open = false;
                                                    c.stop_propagation();
                                                    c.notify();
                                                }
                                            }))
                                            .child(picker),
                                    )
                                    .with_priority(2),
                                )
                            })
                            .when_some(model_picker, |d, picker| {
                                let w_px = (drawer_inner_w - 44.).clamp(250., 350.);
                                d.child(
                                    deferred(
                                        div()
                                            .id("ai-model-picker-popover")
                                            .absolute()
                                            .bottom(px(34.))
                                            .left_0()
                                            .w(px(w_px))
                                            .occlude()
                                            .on_mouse_down(MouseButton::Left, |_, _, c| {
                                                c.stop_propagation()
                                            })
                                            .on_mouse_down_out(cx.listener(|s, _, _, c| {
                                                if s.ai_model_picker_open {
                                                    s.ai_model_picker_open = false;
                                                    c.stop_propagation();
                                                    c.notify();
                                                }
                                            }))
                                            .child(picker),
                                    )
                                    .with_priority(2),
                                )
                            })
                            .when_some(send_picker, |d, picker| {
                                d.child(
                                    deferred(
                                        div()
                                            .id("ai-send-picker-popover")
                                            .absolute()
                                            .bottom(px(34.))
                                            .right_0()
                                            .w(px(238.))
                                            .occlude()
                                            .on_mouse_down(MouseButton::Left, |_, _, c| {
                                                c.stop_propagation()
                                            })
                                            .on_mouse_down_out(cx.listener(|s, _, _, c| {
                                                if s.ai_send_picker_open {
                                                    s.ai_send_picker_open = false;
                                                    c.stop_propagation();
                                                    c.notify();
                                                }
                                            }))
                                            .child(picker),
                                    )
                                    .with_priority(2),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(
                                        Button::new("ai-ctx-trigger")
                                            .cursor_pointer()
                                            .ghost()
                                            .h(px(24.))
                                            .px(px(7.))
                                            .rounded_full()
                                            .flex_shrink_0()
                                            .tooltip(t.ai_ctx_picker_title)
                                            .bg(if self.ai_context_picker_open {
                                                p.accent_soft(if p.dark { 0.22 } else { 0.12 })
                                            } else {
                                                transparent_black()
                                            })
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(if self.ai_context_picker_open {
                                                p.accent
                                            } else {
                                                p.muted
                                            }))
                                            .child("@")
                                            .on_click(cx.listener(|s, _, _, c| {
                                                s.ai_context_picker_open =
                                                    !s.ai_context_picker_open;
                                                if s.ai_context_picker_open {
                                                    s.ai_model_picker_open = false;
                                                }
                                                c.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("ai-composer-model-pill")
                                            .cursor_pointer()
                                            .ghost()
                                            .min_w_0()
                                            .h(px(24.))
                                            .px(px(8.))
                                            .rounded_full()
                                            .bg(if self.ai_model_picker_open {
                                                p.accent_soft(if p.dark { 0.22 } else { 0.12 })
                                            } else {
                                                rgb(p.rail).into()
                                            })
                                            .border_1()
                                            .border_color(if self.ai_model_picker_open {
                                                p.accent_soft(if p.dark { 0.45 } else { 0.30 })
                                            } else {
                                                Hsla {
                                                    a: 0.55,
                                                    ..rgb(p.edge).into()
                                                }
                                            })
                                            .on_click(cx.listener(|s, _, _, c| {
                                                s.ai_model_picker_open = !s.ai_model_picker_open;
                                                if s.ai_model_picker_open {
                                                    s.ai_context_picker_open = false;
                                                    s.ai_send_picker_open = false;
                                                }
                                                c.notify();
                                            }))
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(5.))
                                                    .child({
                                                        let (pill_icon, pill_col) = resolved_primary
                                                            .as_ref()
                                                            .map(|(ch, _)| {
                                                                (
                                                                    ch.preset.icon_name(),
                                                                    super::assets::ai_preset_icon_color(
                                                                        ch.preset,
                                                                        p.dark,
                                                                    )
                                                                    .unwrap_or(p.ink),
                                                                )
                                                            })
                                                            .unwrap_or(("sparkles", p.accent));
                                                        div()
                                                            .flex_shrink_0()
                                                            .flex()
                                                            .items_center()
                                                            .text_color(rgb(pill_col))
                                                            .child(
                                                                icon(pill_icon)
                                                                    .with_size(px(12.)),
                                                            )
                                                    })
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .text_size(px(11.5))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(rgb(p.ink))
                                                            .truncate()
                                                            .child(
                                                                if resolved_primary
                                                                    .as_ref()
                                                                    .is_some_and(|(ch, m)| {
                                                                        ch.is_local_cli()
                                                                            && crate::ai::is_cli_default_model(m)
                                                                    })
                                                                {
                                                                    resolved_primary
                                                                        .as_ref()
                                                                        .map(|(ch, _)| {
                                                                            ch.display_name().to_owned()
                                                                        })
                                                                        .unwrap_or_else(|| {
                                                                            active_model.clone()
                                                                        })
                                                                } else {
                                                                    active_model.clone()
                                                                },
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .text_color(rgb(p.muted))
                                                            .child(
                                                                icon("chevron").with_size(px(10.)),
                                                            ),
                                                    ),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .child(
                                        div()
                                            .id("ai-send-key-toggle")
                                            .h(px(24.))
                                            .px(px(6.))
                                            .rounded(px(6.))
                                            .bg(if self.ai_send_picker_open {
                                                p.accent_soft(if p.dark { 0.22 } else { 0.12 })
                                            } else {
                                                rgb(p.rail).into()
                                            })
                                            .border_1()
                                            .border_color(if self.ai_send_picker_open {
                                                p.accent_soft(if p.dark { 0.45 } else { 0.30 })
                                            } else {
                                                Hsla {
                                                    a: 0.55,
                                                    ..rgb(p.edge).into()
                                                }
                                            })
                                            .hover(move |s| s.bg(rgb(p.hover)))
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .gap(px(3.))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|s, _, _, c| {
                                                    s.ai_send_picker_open = !s.ai_send_picker_open;
                                                    if s.ai_send_picker_open {
                                                        s.ai_model_picker_open = false;
                                                        s.ai_context_picker_open = false;
                                                    }
                                                    c.notify();
                                                }),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(rgb(p.muted))
                                                    .child(send_shortcut),
                                            )
                                            .child(
                                                div()
                                                    .text_color(rgb(p.muted))
                                                    .child(icon("chevron").with_size(px(9.))),
                                            ),
                                    )
                                    .when(self.prefs.ai.speech_enabled, |d| {
                                        d.child(
                                            gpui_kit::component::speech::SpeechButton::new(
                                                &self.ai_speech,
                                            )
                                            .small()
                                            .disabled(self.ai_chat_busy)
                                            .when(!self.ai_chat_busy, |b| b.cursor_pointer()),
                                        )
                                    })
                                    .child({
                                        let can_send =
                                            !self.ai_chat_input.read(cx).value().trim().is_empty();
                                        let is_primary = !self.ai_chat_busy && can_send;
                                        let btn_fg: Hsla = if is_primary {
                                            rgb(p.on_accent()).into()
                                        } else if self.ai_chat_busy {
                                            rgb(p.ink).into()
                                        } else {
                                            rgb(p.muted).into()
                                        };
                                        let send_btn = Button::new("ai-chat-send-btn")
                                            .h(px(28.))
                                            .px(px(12.))
                                            .rounded_full()
                                            .disabled(!self.ai_chat_busy && !can_send)
                                            .when(self.ai_chat_busy || can_send, |b| {
                                                b.cursor_pointer()
                                            });
                                        let send_btn = if is_primary {
                                            send_btn.primary()
                                        } else {
                                            send_btn.secondary()
                                        };
                                        send_btn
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
                                                        t.stop
                                                    } else {
                                                        t.send
                                                    }),
                                            )
                                            .on_click(cx.listener(|s, _, w, c| {
                                                s.send_ai_chat_message(None, w, c);
                                            }))
                                    }),
                            ),
                    ),
            );

        let drawer_root = div()
            .w(px((drawer_inner_w - 1.).max(260.)))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(rgb(p.rail))
            .child(header);

        if self.ai_history.open {
            drawer_root.child(
                div()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(self.ai_history_panel_view(cx)),
            )
        } else {
            let doc_switch_banner = self
                .ai_doc_switch_prompt()
                .map(|prompt| self.ai_doc_switch_banner_view(prompt, cx));
            drawer_root
                .children(doc_switch_banner)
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

    /// Render the spacious far-right AI Review Drawer (code-editor-style Diff & Markdown Preview)
    /// opened when the user clicks `对比改动` or `展开预览` on an AI edit card.
    pub(super) fn ai_review_drawer_view(
        &self,
        review_inner_w: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.p();
        let t = crate::i18n::t(self.prefs.language);

        let Some((turn_id, view_mode)) = self.ai_review_pane else {
            return div().into_any_element();
        };
        let Some(turn) = self.ai_chat.turns.iter().find(|tr| tr.id == turn_id) else {
            return div().into_any_element();
        };
        let parsed = parse_assistant_reply_with_base(
            &turn.content,
            turn.base_document.as_deref(),
            turn.streaming,
        );
        let Some(proposal) = parsed.proposal else {
            return div().into_any_element();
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
        let preview_node =
            if view_mode == ProposalViewMode::Preview && !proposal.markdown.is_empty() {
                active_writer.as_ref().and_then(|w| {
                    cached_chat_markdown_preview(
                        &w.prose,
                        turn_id.wrapping_mul(4).wrapping_add(1),
                        &proposal.markdown,
                    )
                })
            } else {
                None
            };

        let line_diff = if proposal.op == DocProposalOp::ReplaceDoc && !proposal.markdown.is_empty()
        {
            turn.base_document
                .as_deref()
                .map(|base| compute_line_diff(base, &proposal.markdown))
        } else {
            None
        };
        let effective_mode = if view_mode == ProposalViewMode::Diff && line_diff.is_none() {
            ProposalViewMode::Preview
        } else {
            view_mode
        };

        let add_fg = if p.dark { 0x34d399 } else { 0x15803d };
        let del_fg = if p.dark { 0xf87171 } else { 0xb91c1c };
        let add_bg = Hsla {
            a: if p.dark { 0.16 } else { 0.11 },
            ..rgb(0x10b981).into()
        };
        let del_bg = Hsla {
            a: if p.dark { 0.17 } else { 0.10 },
            ..rgb(0xef4444).into()
        };

        let apply_mode = ChatApplyMode::from_proposal(proposal.op, has_selection);
        let total_hunks = line_diff.as_ref().map_or(0, |d| d.hunks.len());
        let accepted_hunks = total_hunks.saturating_sub(turn.rejected_hunks.len());
        let applied_hunks = turn.accepted_hunks.len();
        let remaining_hunks = total_hunks.saturating_sub(applied_hunks + turn.rejected_hunks.len());
        let prop_md_apply = if proposal.op == DocProposalOp::ReplaceDoc
            && !turn.rejected_hunks.is_empty()
            && let Some(base) = turn.base_document.as_deref()
        {
            apply_selected_hunks(base, &proposal.markdown, &turn.rejected_hunks)
        } else {
            proposal.markdown.clone()
        };
        let apply_label: String = if total_hunks > 1
            && (applied_hunks > 0 || !turn.rejected_hunks.is_empty())
            && remaining_hunks > 0
        {
            format!("{} ({remaining_hunks}/{total_hunks})", t.ai_proposal_apply)
        } else {
            t.ai_proposal_apply.to_owned()
        };
        let can_apply_hunks = total_hunks == 0 || (accepted_hunks > 0 && remaining_hunks > 0);
        let is_applied = turn.proposal_status == ProposalStatus::Applied;
        let is_pending = turn.proposal_status == ProposalStatus::Pending;

        // ── Review Drawer Header ────────────────────────────────────────────
        let is_diff = effective_mode == ProposalViewMode::Diff;
        let header = div()
            .h(px(46.))
            .flex_shrink_0()
            .px(px(12.))
            .bg(rgb(p.rail))
            .border_b_1()
            .border_color(Hsla {
                a: 0.48,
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
                        // Segmented Diff / Preview tabs
                        div()
                            .h(px(26.))
                            .p(px(2.))
                            .rounded(px(7.))
                            .bg(rgb(p.paper))
                            .border_1()
                            .border_color(Hsla {
                                a: 0.55,
                                ..rgb(p.edge).into()
                            })
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .when(line_diff.is_some(), |tabs| {
                                tabs.child(
                                    div()
                                        .id("ai-review-tab-diff")
                                        .h_full()
                                        .px(px(9.))
                                        .rounded(px(5.))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .bg(if is_diff {
                                            p.accent_soft(if p.dark { 0.24 } else { 0.14 })
                                        } else {
                                            transparent_black()
                                        })
                                        .text_size(px(11.5))
                                        .font_weight(if is_diff {
                                            FontWeight::MEDIUM
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(rgb(if is_diff { p.accent } else { p.muted }))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |s, _, _, c| {
                                                s.ai_review_pane =
                                                    Some((turn_id, ProposalViewMode::Diff));
                                                c.notify();
                                            }),
                                        )
                                        .child(t.ai_proposal_diff),
                                )
                            })
                            .child(
                                div()
                                    .id("ai-review-tab-preview")
                                    .h_full()
                                    .px(px(9.))
                                    .rounded(px(5.))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .bg(if !is_diff {
                                        p.accent_soft(if p.dark { 0.24 } else { 0.14 })
                                    } else {
                                        transparent_black()
                                    })
                                    .text_size(px(11.5))
                                    .font_weight(if !is_diff {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(rgb(if !is_diff { p.accent } else { p.muted }))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |s, _, _, c| {
                                            s.ai_review_pane =
                                                Some((turn_id, ProposalViewMode::Preview));
                                            c.notify();
                                        }),
                                    )
                                    .child(t.ai_proposal_expand),
                            ),
                    )
                    .when_some(
                        line_diff.as_ref().map(|d| (d.added, d.removed)),
                        |d, (added, removed)| {
                            d.child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .px(px(7.))
                                    .py(px(2.))
                                    .rounded_full()
                                    .bg(rgb(p.paper))
                                    .border_1()
                                    .border_color(Hsla {
                                        a: 0.45,
                                        ..rgb(p.edge).into()
                                    })
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(div().text_color(rgb(add_fg)).child(format!("+{added}")))
                                    .child(
                                        div().text_color(rgb(del_fg)).child(format!("-{removed}")),
                                    ),
                            )
                        },
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .flex_shrink_0()
                    .when(!is_read_only && is_pending && proposal.complete, |d| {
                        d.when(applied_hunks > 0, |d| {
                            d.child(
                                UiButton::new("ai-review-partial-undo", t.ai_proposal_undo, p)
                                    .scale(ButtonScale::Sm)
                                    .tone(ButtonTone::Secondary)
                                    .icon("undo")
                                    .on_click(cx.listener(move |s, _, w, c| {
                                        s.undo_ai_chat_apply(turn_id, w, c);
                                    })),
                            )
                        })
                        .child(
                            UiButton::new("ai-review-reject", t.ai_proposal_reject, p)
                                .scale(ButtonScale::Sm)
                                .tone(ButtonTone::Secondary)
                                .on_click(cx.listener(move |s, _, w, c| {
                                    s.reject_ai_chat_proposal(turn_id, w, c);
                                })),
                        )
                        .when(can_apply_hunks, |d| {
                            d.child(
                                UiButton::new("ai-review-apply", apply_label, p)
                                    .scale(ButtonScale::Sm)
                                    .tone(ButtonTone::Primary)
                                    .icon("check")
                                    .on_click(cx.listener(move |s, _, w, c| {
                                        s.apply_chat_markdown(
                                            Some(turn_id),
                                            &prop_md_apply,
                                            true,
                                            apply_mode,
                                            w,
                                            c,
                                        );
                                    })),
                            )
                        })
                    })
                    .when(is_applied, |d| {
                        d.child(
                            UiButton::new("ai-review-undo", t.ai_proposal_undo, p)
                                .scale(ButtonScale::Sm)
                                .tone(ButtonTone::Secondary)
                                .on_click(cx.listener(move |s, _, w, c| {
                                    s.undo_ai_chat_apply(turn_id, w, c);
                                })),
                        )
                    })
                    .child(
                        button("ai-review-close", "close", t.close, p, cx)
                            .compact()
                            .quiet()
                            .on_click(cx.listener(|s, _, _, c| {
                                s.ai_review_pane = None;
                                c.notify();
                            })),
                    ),
            );

        // ── Optional Summary Bar ────────────────────────────────────────────
        let summary_bar = (!proposal.summary.is_empty()).then(|| {
            div()
                .w_full()
                .flex_shrink_0()
                .px(px(14.))
                .py(px(8.))
                .bg(Hsla {
                    a: if p.dark { 0.45 } else { 0.55 },
                    ..rgb(p.rail).into()
                })
                .border_b_1()
                .border_color(Hsla {
                    a: 0.40,
                    ..rgb(p.edge).into()
                })
                .text_size(px(12.))
                .line_height(relative(1.45))
                .text_color(rgb(p.muted))
                .child(proposal.summary.clone())
        });

        // ── Full-Height Scrollable Diff or Preview Body ─────────────────────
        let body = if is_diff && let Some(diff) = &line_diff {
            let mut diff_rows = div()
                .id(("ai-review-diff-scroll", turn_id))
                .size_full()
                .overflow_y_scroll()
                .py(px(6.))
                .flex()
                .flex_col();

            if diff.rows.is_empty() {
                diff_rows = diff_rows.child(
                    div()
                        .w_full()
                        .py(px(32.))
                        .text_center()
                        .text_size(px(12.5))
                        .text_color(rgb(p.muted))
                        .child(t.ai_diff_no_changes),
                );
            } else {
                // Pre-collect the first source line + text snippet for each hunk so clicking
                // a hunk header or toggling Accept/Reject glides the editor right to that spot.
                let mut hunk_anchors: std::collections::HashMap<usize, (usize, String)> =
                    std::collections::HashMap::new();
                let mut active_hunk: Option<usize> = None;
                for row in &diff.rows {
                    match row {
                        DiffRow::HunkHeader { hunk_id, .. } => {
                            active_hunk = Some(*hunk_id);
                        }
                        DiffRow::Removed {
                            hunk_id,
                            old_line,
                            text,
                        } => {
                            hunk_anchors
                                .entry(*hunk_id)
                                .or_insert_with(|| (*old_line, text.clone()));
                        }
                        DiffRow::Context { old_line, text, .. } => {
                            if let Some(hid) = active_hunk {
                                hunk_anchors
                                    .entry(hid)
                                    .or_insert_with(|| (*old_line, text.clone()));
                            }
                        }
                        DiffRow::Added {
                            hunk_id,
                            new_line,
                            text,
                        } => {
                            hunk_anchors
                                .entry(*hunk_id)
                                .or_insert_with(|| (*new_line, text.clone()));
                        }
                        DiffRow::Separator(_) => {
                            active_hunk = None;
                        }
                    }
                }
                for row in &diff.rows {
                    match row {
                        DiffRow::HunkHeader {
                            hunk_id,
                            added,
                            removed,
                        } => {
                            let hid = *hunk_id;
                            let is_accepted = turn.accepted_hunks.contains(&hid);
                            let is_skipped = turn.rejected_hunks.contains(&hid);
                            let can_toggle =
                                (is_pending || is_accepted) && proposal.complete && !is_read_only;
                            let header_anchor = hunk_anchors.get(&hid).cloned();
                            let reject_anchor = header_anchor.clone();
                            let accept_anchor = header_anchor.clone();
                            let revert_anchor = header_anchor.clone();
                            let accept_base = turn.base_document.clone();
                            let revert_base = turn.base_document.clone();
                            let accept_proposed = proposal.markdown.clone();
                            let revert_proposed = proposal.markdown.clone();
                            diff_rows = diff_rows.child(
                                div()
                                    .id(("ai-diff-hunk-header", hid))
                                    .w_full()
                                    .mt(px(6.))
                                    .px(px(10.))
                                    .py(px(4.))
                                    .cursor_pointer()
                                    .bg(Hsla {
                                        a: if p.dark { 0.65 } else { 0.72 },
                                        ..rgb(p.rail).into()
                                    })
                                    .hover(move |s| s.bg(rgb(p.hover)))
                                    .border_t_1()
                                    .border_color(Hsla {
                                        a: 0.36,
                                        ..rgb(p.edge).into()
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |s, _, w, c| {
                                            if let Some((line, ref hint)) = header_anchor {
                                                s.reveal_ai_diff_location(
                                                    line,
                                                    Some(hint.as_str()),
                                                    w,
                                                    c,
                                                );
                                            }
                                        }),
                                    )
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.))
                                            .text_size(px(10.5))
                                            .child(
                                                div()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(rgb(p.muted))
                                                    .child(format!("#{}", hid + 1)),
                                            )
                                            .when(*added > 0, |d| {
                                                d.child(
                                                    div()
                                                        .text_color(rgb(add_fg))
                                                        .child(format!("+{added}")),
                                                )
                                            })
                                            .when(*removed > 0, |d| {
                                                d.child(
                                                    div()
                                                        .text_color(rgb(del_fg))
                                                        .child(format!("-{removed}")),
                                                )
                                            }),
                                    )
                                    .when(can_toggle, |d| {
                                        if is_accepted {
                                            let mut row = div().flex().items_center().gap(px(5.));
                                            row = row.child(
                                                div()
                                                    .id(("ai-diff-hunk-accepted", hid))
                                                    .h(px(20.))
                                                    .px(px(7.))
                                                    .rounded_full()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(3.))
                                                    .text_size(px(10.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .bg(Hsla {
                                                        a: if p.dark { 0.22 } else { 0.14 },
                                                        ..rgb(add_fg).into()
                                                    })
                                                    .text_color(rgb(add_fg))
                                                    .child(icon("check").with_size(px(10.)))
                                                    .child(t.ai_proposal_applied),
                                            );
                                            if let Some(base_str) = revert_base.clone() {
                                                row = row.child(
                                                    div()
                                                        .id(("ai-diff-hunk-revert", hid))
                                                        .h(px(20.))
                                                        .px(px(7.))
                                                        .rounded_full()
                                                        .cursor_pointer()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(3.))
                                                        .text_size(px(10.5))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .bg(rgb(p.paper))
                                                        .border_1()
                                                        .border_color(Hsla {
                                                            a: 0.45,
                                                            ..rgb(p.edge).into()
                                                        })
                                                        .text_color(rgb(p.muted))
                                                        .hover(move |s| {
                                                            s.bg(rgb(p.hover))
                                                                .text_color(rgb(p.ink))
                                                        })
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |s, _, w, c| {
                                                                c.stop_propagation();
                                                                s.set_single_ai_hunk_applied(
                                                                    turn_id,
                                                                    hid,
                                                                    false,
                                                                    total_hunks,
                                                                    &base_str,
                                                                    &revert_proposed,
                                                                    revert_anchor.clone(),
                                                                    w,
                                                                    c,
                                                                );
                                                            }),
                                                        )
                                                        .child(icon("undo").with_size(px(10.)))
                                                        .child(t.ai_proposal_undo),
                                                );
                                            }
                                            d.child(row)
                                        } else {
                                            let mut actions =
                                                div().flex().items_center().gap(px(5.));
                                            if !is_skipped
                                                && let Some(base_str) = accept_base.clone()
                                            {
                                                actions = actions.child(
                                                    div()
                                                        .id(("ai-diff-hunk-accept", hid))
                                                        .h(px(20.))
                                                        .px(px(7.))
                                                        .rounded_full()
                                                        .cursor_pointer()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(3.))
                                                        .text_size(px(10.5))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .bg(p.accent_soft(if p.dark {
                                                            0.24
                                                        } else {
                                                            0.14
                                                        }))
                                                        .border_1()
                                                        .border_color(p.accent_soft(0.35))
                                                        .text_color(rgb(p.accent))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |s, _, w, c| {
                                                                c.stop_propagation();
                                                                s.set_single_ai_hunk_applied(
                                                                    turn_id,
                                                                    hid,
                                                                    true,
                                                                    total_hunks,
                                                                    &base_str,
                                                                    &accept_proposed,
                                                                    accept_anchor.clone(),
                                                                    w,
                                                                    c,
                                                                );
                                                            }),
                                                        )
                                                        .child(icon("check").with_size(px(10.)))
                                                        .child(t.inline_ai_accept),
                                                );
                                            }
                                            actions = actions.child(
                                                div()
                                                    .id(("ai-diff-hunk-toggle", hid))
                                                    .h(px(20.))
                                                    .px(px(7.))
                                                    .rounded_full()
                                                    .cursor_pointer()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(3.))
                                                    .text_size(px(10.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .bg(rgb(p.paper))
                                                    .border_1()
                                                    .border_color(Hsla {
                                                        a: 0.45,
                                                        ..rgb(p.edge).into()
                                                    })
                                                    .text_color(rgb(p.muted))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |s, _, w, c| {
                                                            c.stop_propagation();
                                                            s.ai_chat
                                                                .toggle_proposal_hunk(turn_id, hid);
                                                            s.persist_active_ai_session(true, c);
                                                            if let Some((line, ref hint)) =
                                                                reject_anchor
                                                            {
                                                                s.reveal_ai_diff_location(
                                                                    line,
                                                                    Some(hint.as_str()),
                                                                    w,
                                                                    c,
                                                                );
                                                            }
                                                            c.notify();
                                                        }),
                                                    )
                                                    .child(icon("close").with_size(px(10.)))
                                                    .child(if is_skipped {
                                                        t.ai_proposal_rejected
                                                    } else {
                                                        t.ai_proposal_reject
                                                    }),
                                            );
                                            d.child(actions)
                                        }
                                    }),
                            );
                        }
                        DiffRow::Separator(n) => {
                            diff_rows = diff_rows.child(
                                div()
                                    .w_full()
                                    .my(px(4.))
                                    .py(px(4.))
                                    .px(px(12.))
                                    .bg(rgb(p.rail))
                                    .border_y_1()
                                    .border_color(Hsla {
                                        a: 0.35,
                                        ..rgb(p.edge).into()
                                    })
                                    .text_center()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.muted))
                                    .child(t.ai_diff_hidden_lines(*n)),
                            );
                        }
                        DiffRow::Context {
                            old_line,
                            new_line,
                            text,
                        } => {
                            diff_rows = diff_rows.child(
                                div()
                                    .w_full()
                                    .px(px(10.))
                                    .py(px(2.))
                                    .flex()
                                    .items_start()
                                    .gap(px(8.))
                                    .text_size(px(12.))
                                    .line_height(relative(1.5))
                                    .child(
                                        div()
                                            .w(px(26.))
                                            .flex_shrink_0()
                                            .text_right()
                                            .text_size(px(10.5))
                                            .text_color(Hsla {
                                                a: 0.55,
                                                ..rgb(p.muted).into()
                                            })
                                            .child(old_line.to_string()),
                                    )
                                    .child(
                                        div()
                                            .w(px(26.))
                                            .flex_shrink_0()
                                            .text_right()
                                            .text_size(px(10.5))
                                            .text_color(Hsla {
                                                a: 0.55,
                                                ..rgb(p.muted).into()
                                            })
                                            .child(new_line.to_string()),
                                    )
                                    .child(div().w(px(12.)).flex_shrink_0().child(" "))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_color(rgb(p.muted))
                                            .child(text.clone()),
                                    ),
                            );
                        }
                        DiffRow::Removed {
                            hunk_id,
                            old_line,
                            text,
                        } => {
                            let skipped = turn.rejected_hunks.contains(hunk_id);
                            diff_rows = diff_rows.child(
                                div()
                                    .w_full()
                                    .px(px(10.))
                                    .py(px(2.))
                                    .bg(del_bg)
                                    .when(skipped, |d| d.opacity(0.42))
                                    .flex()
                                    .items_start()
                                    .gap(px(8.))
                                    .text_size(px(12.))
                                    .line_height(relative(1.5))
                                    .child(
                                        div()
                                            .w(px(26.))
                                            .flex_shrink_0()
                                            .text_right()
                                            .text_size(px(10.5))
                                            .text_color(rgb(del_fg))
                                            .child(old_line.to_string()),
                                    )
                                    .child(div().w(px(26.)).flex_shrink_0().child(" "))
                                    .child(
                                        div()
                                            .w(px(12.))
                                            .flex_shrink_0()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(del_fg))
                                            .child("-"),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_color(rgb(p.ink))
                                            .child(text.clone()),
                                    ),
                            );
                        }
                        DiffRow::Added {
                            hunk_id,
                            new_line,
                            text,
                        } => {
                            let skipped = turn.rejected_hunks.contains(hunk_id);
                            diff_rows = diff_rows.child(
                                div()
                                    .w_full()
                                    .px(px(10.))
                                    .py(px(2.))
                                    .bg(add_bg)
                                    .when(skipped, |d| d.opacity(0.42))
                                    .flex()
                                    .items_start()
                                    .gap(px(8.))
                                    .text_size(px(12.))
                                    .line_height(relative(1.5))
                                    .child(div().w(px(26.)).flex_shrink_0().child(" "))
                                    .child(
                                        div()
                                            .w(px(26.))
                                            .flex_shrink_0()
                                            .text_right()
                                            .text_size(px(10.5))
                                            .text_color(rgb(add_fg))
                                            .child(new_line.to_string()),
                                    )
                                    .child(
                                        div()
                                            .w(px(12.))
                                            .flex_shrink_0()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(add_fg))
                                            .child("+"),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_color(rgb(p.ink))
                                            .child(text.clone()),
                                    ),
                            );
                        }
                    }
                }
            }
            diff_rows.into_any_element()
        } else {
            let rendered = match preview_node {
                Some(node) => render_markdown_preview_blocks(&node, p, 14.0, 1.65, cx),
                None => div()
                    .text_size(px(13.5))
                    .line_height(relative(1.65))
                    .text_color(rgb(p.ink))
                    .child(proposal.markdown.clone())
                    .into_any_element(),
            };
            div()
                .id(("ai-review-preview-scroll", turn_id))
                .size_full()
                .overflow_y_scroll()
                .px(px(18.))
                .py(px(16.))
                .child(rendered)
                .into_any_element()
        };

        div()
            .w(px((review_inner_w - 1.).max(300.)))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(rgb(p.paper))
            .child(header)
            .children(summary_bar)
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }
}

fn cached_chat_markdown_preview(
    engine: &crate::prose_engine::ProseEngine,
    turn_id: u64,
    content: &str,
) -> Option<crate::rich_editor::model::Node> {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::hash::{Hash, Hasher};
    const MAX_ENTRIES: usize = 64;

    type CacheEntry = (u64, usize, Option<crate::rich_editor::model::Node>);

    thread_local! {
        static CACHE: RefCell<HashMap<u64, CacheEntry>> = RefCell::new(HashMap::new());
    }

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    content.hash(&mut hasher);
    let content_hash = hasher.finish();
    let content_len = content.len();

    CACHE.with(|cell| {
        let mut map = cell.borrow_mut();
        if let Some((h, len, node)) = map.get(&turn_id)
            && *h == content_hash
            && *len == content_len
        {
            return node.clone();
        }
        let parsed = engine.parse_markdown_preview(content);
        if !map.contains_key(&turn_id) && map.len() >= MAX_ENTRIES {
            map.clear();
        }
        map.insert(turn_id, (content_hash, content_len, parsed.clone()));
        parsed
    })
}
