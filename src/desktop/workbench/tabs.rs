//! Tab lifecycle, active tab switching, focus/typewriter modes, and close/quit coordination.

use super::{Panel, TabState, Workbench};
use crate::desktop::writer::Writer;
use crate::preferences;
use crate::storage::FileSnapshot;
use gpui_kit::*;
use std::{path::PathBuf, sync::Arc};

impl Workbench {
    pub(in crate::desktop) fn add_tab(
        &mut self,
        name: String,
        source: String,
        file: Option<FileSnapshot>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let saved: Arc<str> = Arc::from(source.as_str());
        let entity = c.new(|c| Writer::new(source, self.p(), c));
        entity.update(c, |writer, _| {
            writer.prose_size = self.prose;
            writer.line_height_ratio = f32::from(self.prefs.line_height_x100) / 100.;
            writer.code_size = f32::from(self.prefs.code_size);
            writer.column = self.column;
            writer.table_auto_width = self.prefs.table_auto_width;
            writer.serif = self.serif;
            writer.prose_font = self.prefs.prose_font;
            writer.prose_font_family = self.prefs.prose_font_family.clone();
            writer.code_font_family = self.prefs.code_font_family.clone();
            writer.auto_pairs = self.prefs.auto_pairs;
            writer.prose.set_auto_pairs(self.prefs.auto_pairs);
            writer.tab_size = self.prefs.tab_size;
            writer.paragraph_focus = self.paragraph_focus;
            writer.typewriter = self.typewriter;
            writer.base_dir = file
                .as_ref()
                .and_then(|f| f.path.parent().map(PathBuf::from))
                .or_else(|| self.folder.clone());
            writer.image_cache = self.image_cache.clone();
            writer.load_remote_images = self.prefs.media.load_remote_images;
            writer.ai_enabled = self.prefs.ai.enabled;
            writer.ai_speech_enabled = self.prefs.ai.speech_enabled;
            writer.language = self.prefs.language;
        });
        let id = self.next_id;
        self.next_id += 1;
        let sub = c.subscribe_in(&entity, w, |s, writer_entity, event, w, c| {
            match event {
                crate::desktop::writer::Changed::Code(index) => {
                    s.open_code(*index, w, c);
                    return;
                }
                crate::desktop::writer::Changed::Link => {
                    s.open_link(w, c);
                    return;
                }
                crate::desktop::writer::Changed::EnterWriteMode => {
                    s.set_mode(false, false, w, c);
                    return;
                }
                crate::desktop::writer::Changed::AskAiSelection => {
                    if !s.ai_drawer_open {
                        s.toggle_ai_drawer(w, c);
                    }
                    s.attach_active_selection_to_chat(c);
                    return;
                }
                crate::desktop::writer::Changed::ReadOnlyHint => {
                    s.notice = Some(crate::i18n::t(s.prefs.language).readonly_typing_hint.into());
                    c.notify();
                    return;
                }
                crate::desktop::writer::Changed::OpenTarget(target) => {
                    s.open_link_target(target, w, c);
                    return;
                }
                crate::desktop::writer::Changed::ContextMenu(pos) => {
                    s.cancel_input(w, c);
                    s.panel_anchor = *pos;
                    s.panel_epoch = s.panel_epoch.wrapping_add(1);
                    s.panel = Some(Panel::ContextMenu);
                    w.focus(&s.panel_focus, c);
                    c.notify();
                    return;
                }
                crate::desktop::writer::Changed::PasteImage(payload) => {
                    s.insert_image_payload(payload.clone(), w, c);
                    return;
                }
                crate::desktop::writer::Changed::PasteImageFiles(paths) => {
                    for path in paths.clone() {
                        s.insert_image_file(path, w, c);
                    }
                    return;
                }
                crate::desktop::writer::Changed::PickImage => {
                    s.prompt_insert_image(w, c);
                    return;
                }
                crate::desktop::writer::Changed::Lightbox(content) => {
                    s.lightbox_zoom = 1.0;
                    s.lightbox_pan = (0.0, 0.0);
                    s.lightbox_drag = None;
                    s.show_panel(Panel::Lightbox(content.clone()), w, c);
                    return;
                }
                crate::desktop::writer::Changed::InlineAiRun {
                    generation,
                    extra_system,
                    messages,
                    temperature_cap,
                    abort,
                } => {
                    s.dispatch_writer_ai_stream(
                        crate::desktop::ai_actions::WriterAiJob {
                            writer: writer_entity.clone(),
                            generation: *generation,
                            extra_system: extra_system.clone(),
                            messages: messages.clone(),
                            temperature_cap: *temperature_cap,
                            abort: abort.clone(),
                            ghost_mode: false,
                        },
                        c,
                    );
                    return;
                }
                crate::desktop::writer::Changed::GhostContinueRun {
                    generation,
                    extra_system,
                    messages,
                    temperature_cap,
                    abort,
                } => {
                    s.dispatch_writer_ai_stream(
                        crate::desktop::ai_actions::WriterAiJob {
                            writer: writer_entity.clone(),
                            generation: *generation,
                            extra_system: extra_system.clone(),
                            messages: messages.clone(),
                            temperature_cap: *temperature_cap,
                            abort: abort.clone(),
                            ghost_mode: true,
                        },
                        c,
                    );
                    return;
                }
                crate::desktop::writer::Changed::SpeechError(err) => {
                    s.handle_speech_error(err, w, c);
                    return;
                }
                crate::desktop::writer::Changed::TocScroll(pos) => {
                    s.reveal_toc_heading(*pos, c);
                    c.notify();
                    return;
                }
                crate::desktop::writer::Changed::Selection => {
                    if s.search_open {
                        s.capture_search_scope(true, c);
                        if s.search_options.scoped {
                            s.find_matches(c);
                        }
                    }
                    return;
                }
                crate::desktop::writer::Changed::Text => {
                    if s.active_writer().is_some_and(|w| !w.read(c).read_only)
                        && s.panel.is_none()
                        && !s.search_open
                    {
                        s.typing_quiet = true;
                    }
                }
            }
            s.notice = None;
            if s.search_open {
                s.find_matches(c);
            }
            s.session_changed();
            c.notify();
        });
        self.tabs.push(TabState {
            id,
            name,
            writer: entity,
            path: file.as_ref().map(|f| f.path.clone()),
            file,
            saved,
            saving: false,
            recovered: false,
            conflict: false,
            external_disk_change: None,
            external_last_meta: None,
            autosave_failed_rev: None,
            _subscription: sub,
        });
        self.active = self.tabs.len() - 1;
        self.sync_graph_active_doc(c);
        self.tab_scroll.scroll_to_item(self.active);
        self.focus_writer(w, c);
        self.session_changed();
        c.notify();
    }
    pub(in crate::desktop) fn new_document(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.tabs.len() >= 100 {
            self.notice = Some(crate::i18n::t(self.prefs.language).notice_max_tabs.into());
            c.notify();
            return;
        }
        if !self.tabs.is_empty() {
            self.cancel_input(w, c);
        }
        let name = crate::i18n::t(self.prefs.language).untitled_md(self.next_id);
        self.add_tab(name, String::new(), None, w, c);
    }
    pub(in crate::desktop) fn cancel_input(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.typing_quiet = false;
        self.toc_narrow_open = false;
        self.toc_hover = false;
        self.view_export_submenu = false;
        self.view_recent_submenu = false;
        self.lightbox_drag = None;
        self.export_image_state = None;
        self.pending_failed_image = None;
        if let Some(writer) = self.active_writer() {
            writer.update(c, |writer, c| writer.cancel_composition(w, c));
        }
        self.panel = None;
        self.panel_highlight = None;
        self.font_picker = None;
        self.revert_language_preview(w, c);
        self.search_open = false;
        self.prose_search_scope = None;
        self.sync_writer_bubble_suppression(false, c);
        self.matches.clear();
        self.search_options.clear_scope();
    }
    pub(in crate::desktop) fn activate(
        &mut self,
        index: usize,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if index >= self.tabs.len() {
            return;
        }
        self.cancel_input(w, c);
        self.toc_collapsed.clear();
        self.active = index;
        self.sync_graph_active_doc(c);
        if let Some(path) = self.tabs.get(index).and_then(|t| t.path.clone()) {
            self.remember(&path, c);
        }
        self.session_changed();
        self.tab_scroll.scroll_to_item(index);
        self.focus_writer(w, c);
        c.notify();
    }
    pub(in crate::desktop) fn show_panel(
        &mut self,
        panel: Panel,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.cancel_input(w, c);
        self.panel_anchor = w.mouse_position();
        self.panel_highlight = None;
        self.view_export_submenu = false;
        self.view_recent_submenu = false;
        self.lightbox_drag = None;
        let is_settings = matches!(panel, Panel::Appearance);
        let is_recent_folders = matches!(panel, Panel::RecentFolders);
        let should_probe = matches!(panel, Panel::ShortcutsHelp | Panel::Appearance);
        self.panel = Some(panel);
        if should_probe {
            self.refresh_occupied_shortcuts();
        }
        if is_recent_folders {
            self.prune_missing_recent_folders(c);
        }
        if is_settings && !self.ephemeral {
            #[cfg(target_os = "windows")]
            {
                self.win_folder_menu_enabled =
                    markverse_win_jumplist::folder_context_menu_enabled();
            }
            self.load_s3_secret(w, c);
            self.load_ai_secrets_from_keyring(w, c);
        }
        w.focus(&self.panel_focus, c);
        c.notify();
    }
    pub(in crate::desktop) fn collapse_sidebar(&mut self) {
        self.sidebar = false;
        self.sidebar_resizing = false;
        self.sidebar_resize_hover = false;
        self.sidebar_resize_anchor = None;
    }
    pub(in crate::desktop) fn toggle_focus_mode(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.focus_mode = !self.focus_mode;
        if self.focus_mode {
            self.collapse_sidebar();
        }
        self.typing_quiet = false;
        self.persist_preferences(c);
        self.focus_writer(w, c);
        c.notify();
    }
    pub(in crate::desktop) fn dismiss(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.recording_shortcut.is_some() {
            self.recording_shortcut = None;
            self.shortcut_conflict = None;
            c.notify();
            return;
        }
        if self.font_picker.is_some() {
            self.font_picker = None;
            self.revert_language_preview(w, c);
            w.focus(&self.panel_focus, c);
            c.notify();
            return;
        }
        let had_overlay =
            self.panel.is_some() || self.search_open || self.toc_narrow_open || self.toc_hover;
        if !had_overlay && self.focus_mode {
            self.focus_mode = false;
            self.typing_quiet = false;
            self.persist_preferences(c);
            self.focus_writer(w, c);
            c.notify();
            return;
        }
        self.typing_quiet = false;
        self.toc_narrow_open = false;
        self.toc_hover = false;
        self.view_export_submenu = false;
        self.view_recent_submenu = false;
        self.lightbox_drag = None;
        self.export_image_state = None;
        self.pending_failed_image = None;
        self.save_and_exit = false;
        self.exit_after_checkpoint = false;
        self.discard_on_exit = false;
        self.quit_after_close = false;
        self.panel = None;
        self.panel_highlight = None;
        self.font_picker = None;
        self.revert_language_preview(w, c);
        self.search_open = false;
        self.prose_search_scope = None;
        self.sync_writer_bubble_suppression(false, c);
        self.matches.clear();
        self.search_options.clear_scope();
        self.focus_writer(w, c);
        c.notify();
    }
    pub(in crate::desktop) fn request_close(
        &mut self,
        index: usize,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if index >= self.tabs.len() {
            return;
        }
        if self.tabs[index].saving {
            return;
        }
        if self.tabs[index].dirty(c) {
            self.show_panel(
                Panel::Close {
                    index,
                    window: false,
                },
                w,
                c,
            );
        } else {
            self.remove_tab(index, w, c);
        }
    }
    pub(in crate::desktop) fn has_saving_or_dirty_tabs(&self, c: &App) -> bool {
        self.tabs.iter().any(|t| t.saving || t.dirty(c))
    }
    pub(in crate::desktop) fn has_persistent_journal(&self) -> bool {
        !self.ephemeral && self.journal.is_some()
    }
    pub(in crate::desktop) fn request_window_close(
        &mut self,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> bool {
        self.request_close_or_quit(false, w, c)
    }
    pub(in crate::desktop) fn request_quit_this_window(
        &mut self,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.request_close_or_quit(true, w, c) {
            self.close_this_window_or_quit(Some(w), c);
        }
    }
    pub(in crate::desktop) fn request_app_quit(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.has_saving_or_dirty_tabs(c) {
            self.request_quit_this_window(w, c);
            return;
        }
        let has_other_windows = crate::desktop::live_workbench_windows(c)
            .iter()
            .any(|(h, _)| *h != self.window_handle);
        if has_other_windows {
            c.spawn(async move |_, cx| {
                cx.update(crate::desktop::quit_application);
            })
            .detach();
            return;
        }
        self.request_quit_this_window(w, c);
    }
    pub(super) fn request_close_or_quit(
        &mut self,
        is_quit: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> bool {
        self.flush_window_bounds_before_close(w);
        if !is_quit
            && self.prefs.close_behavior == preferences::CloseBehavior::Minimize
            && c.windows().len() <= 1
            && !self.ephemeral
            && !self.exit_after_checkpoint
            && !self.save_and_exit
            && !self.discard_on_exit
        {
            crate::desktop::hide_to_tray_or_minimize(w, c);
            return false;
        }
        if self.tabs.iter().any(|t| t.saving) {
            self.notice = Some(
                crate::i18n::t(self.prefs.language)
                    .notice_saving_wait_close
                    .into(),
            );
            c.notify();
            return false;
        }
        self.quit_after_close = is_quit;
        if self.tabs.iter().any(|t| t.dirty(c)) {
            self.show_panel(Panel::Exit, w, c);
            false
        } else if self.ephemeral || self.journal.is_none() {
            true
        } else {
            self.keep_and_quit(w, c);
            false
        }
    }
    pub(super) fn remove_tab(&mut self, index: usize, w: &mut Window, c: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        self.panel = None;
        self.tabs.remove(index);
        self.session_changed();
        if self.tabs.is_empty() {
            self.active = 0;
            self.search_open = false;
            self.prose_search_scope = None;
            self.sync_writer_bubble_suppression(false, c);
            self.toc_narrow_open = false;
            self.toc_hover = false;
            self.focus_writer(w, c);
        } else {
            if index < self.active {
                self.active -= 1
            }
            self.active = self.active.min(self.tabs.len() - 1);
            self.focus_writer(w, c);
        }
        self.sync_graph_active_doc(c);
        c.notify();
    }
    pub(in crate::desktop) fn discard_close(
        &mut self,
        index: usize,
        all: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.remove_tab(index, w, c);
        if all && self.request_window_close(w, c) {
            w.remove_window();
        }
    }
    fn close_tabs_matching(
        &mut self,
        predicate: impl Fn(usize, &TabState, &App) -> bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let mut closed = 0usize;
        let mut skipped_dirty = 0usize;
        // Iterate in reverse so indices remain valid as tabs are removed.
        for i in (0..self.tabs.len()).rev() {
            let tab = &self.tabs[i];
            if !predicate(i, tab, c) {
                continue;
            }
            if tab.dirty(c) {
                skipped_dirty += 1;
                continue;
            }
            self.remove_tab(i, w, c);
            closed += 1;
        }
        self.panel = None;
        // Visually obvious batch closes need no noisy toast; only notify when
        // unsaved dirty tabs were intentionally kept safe.
        if skipped_dirty > 0 {
            self.notice = Some(
                crate::i18n::t(self.prefs.language).kept_dirty_tabs(skipped_dirty, closed > 0),
            );
        } else {
            self.notice = None;
        }
        c.notify();
    }
    pub(in crate::desktop) fn close_other_tabs(
        &mut self,
        keep_index: usize,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(keep_id) = self.tabs.get(keep_index).map(|t| t.id) else {
            return;
        };
        self.close_tabs_matching(|_, tab, _| tab.id != keep_id, w, c);
    }
    pub(in crate::desktop) fn close_tabs_right(
        &mut self,
        pivot_index: usize,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.close_tabs_matching(|i, _, _| i > pivot_index, w, c);
    }
    pub(in crate::desktop) fn close_clean_tabs(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.close_tabs_matching(|_, tab, cx| !tab.dirty(cx), w, c);
    }
    pub(in crate::desktop) fn autosave_dirty_tabs(
        &mut self,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let to_save: Vec<usize> = self
            .tabs
            .iter()
            .filter(|t| {
                let rev = t.writer.read(c).editor.document.revision();
                should_autosave_tab(
                    t.file.is_some(),
                    t.saving,
                    t.conflict,
                    t.recovered,
                    t.dirty(c),
                    rev,
                    t.autosave_failed_rev,
                )
            })
            .map(|t| t.id)
            .collect();
        for tab_id in to_save {
            self.write_document_inner(tab_id, None, None, true, w, c);
        }
    }
    pub(in crate::desktop) fn toggle_paragraph_focus(&mut self, c: &mut Context<Self>) {
        self.paragraph_focus = !self.paragraph_focus;
        for tab in &self.tabs {
            tab.writer.update(c, |writer, c| {
                writer.paragraph_focus = self.paragraph_focus;
                c.notify();
            });
        }
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn toggle_typewriter(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.typewriter = !self.typewriter;
        for tab in &self.tabs {
            tab.writer.update(c, |writer, c| {
                writer.typewriter = self.typewriter;
                if self.typewriter {
                    writer.reveal = true;
                }
                writer.changed(w, c);
            });
        }
        c.notify();
        self.persist_preferences(c);
    }
}

/// Pure eligibility check for idle autosave: skips untitled, saving, conflicted,
/// recovered, or clean tabs, and backs off after a failed autosave until the
/// document revision advances.
fn should_autosave_tab(
    has_file: bool,
    saving: bool,
    conflict: bool,
    recovered: bool,
    dirty: bool,
    current_rev: u64,
    failed_rev: Option<u64>,
) -> bool {
    has_file && !saving && !conflict && !recovered && dirty && failed_rev != Some(current_rev)
}

#[cfg(test)]
mod tests {
    use super::should_autosave_tab;

    #[test]
    fn autosave_backs_off_on_failed_revision_until_next_edit() {
        assert!(should_autosave_tab(
            true, false, false, false, true, 5, None
        ));
        // Same revision after failure must not retry in a 250ms loop.
        assert!(!should_autosave_tab(
            true,
            false,
            false,
            false,
            true,
            5,
            Some(5)
        ));
        // Editing to a new revision re-enables autosave.
        assert!(should_autosave_tab(
            true,
            false,
            false,
            false,
            true,
            6,
            Some(5)
        ));
        // Guard flags always suppress autosave.
        assert!(!should_autosave_tab(
            false, false, false, false, true, 6, None
        ));
        assert!(!should_autosave_tab(
            true, true, false, false, true, 6, None
        ));
        assert!(!should_autosave_tab(
            true, false, true, false, true, 6, None
        ));
        assert!(!should_autosave_tab(
            true, false, false, true, true, 6, None
        ));
        assert!(!should_autosave_tab(
            true, false, false, false, false, 6, None
        ));
    }
}
