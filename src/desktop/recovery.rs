use super::{
    workbench::{Panel, Workbench},
    *,
};
use crate::{
    document::Selection,
    session::{self, Draft, Session},
};
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

impl Workbench {
    pub(super) fn session_changed(&mut self) {
        if self.ephemeral || self.restoring {
            return;
        }
        if self.exit_after_checkpoint {
            self.quit_after_close = false;
        }
        self.exit_after_checkpoint = false;
        self.discard_on_exit = false;
        self.session_generation = self.session_generation.saturating_add(1);
        self.session_last_change = Instant::now();
        self.session_first_change
            .get_or_insert(self.session_last_change);
    }
    pub(super) fn remember(&mut self, path: &Path, c: &App) {
        let clean = super::normalize_recent_path(&path.to_string_lossy());
        if clean.is_empty() {
            return;
        }
        let target_key = super::recent_path_key(&clean);
        self.recent
            .retain(|p| super::recent_path_key(p) != target_key);
        self.recent.insert(0, clean.clone());
        self.recent = super::dedup_recent_paths(std::mem::take(&mut self.recent), 20);
        self.session_changed();
        if !self.ephemeral {
            c.add_recent_document(Path::new(&clean));
            super::sync_os_jump_list(&self.recent, self.prefs.language, c);
        }
    }
    pub(super) fn load_session(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(path) = session::path() else {
            self.session_loading = false;
            self.session_error = Some(
                crate::i18n::t(self.prefs.language)
                    .err_recovery_no_dir
                    .into(),
            );
            return;
        };
        let worker = c.background_executor().spawn(async move {
            let previous = session::legacy_path().filter(|p| p.is_file()).or_else(|| {
                path.parent()
                    .and_then(|p| p.parent())
                    .map(|p| p.join("session.json"))
            });
            session::Journal::load_with_fallback(path, previous).map(|(journal, state)| {
                let restored = state
                    .documents
                    .iter()
                    .cloned()
                    .map(session::restore)
                    .collect::<Vec<_>>();
                (journal, state, restored)
            })
        });
        c.spawn_in(w, async move |this, c| {
            let result = worker.await;
            let _ = this.update_in(c, |s, w, c| {
                s.session_loading = false;
                match result {
                    Ok((journal, state, restored)) => {
                        s.journal = Some(Arc::new(std::sync::Mutex::new(
                            session::OrderedJournal::new(journal),
                        )));
                        s.restoring = true;
                        let changed = s.session_generation > 0;
                        if !changed && !restored.is_empty() {
                            s.tabs.clear();
                        }
                        s.recent = super::dedup_recent_paths(state.recent, 20);
                        if !changed {
                            s.sidebar = state.sidebar;
                            s.outline = state.outline;
                        }
                        let mut active = s.active;
                        for restored in restored {
                            let d = restored.draft;
                            let duplicate_path = !d.path.is_empty()
                                && s.tabs.iter().any(|t| {
                                    t.path.as_ref().is_some_and(|p| {
                                        #[cfg(target_os = "windows")]
                                        {
                                            p.to_string_lossy().eq_ignore_ascii_case(&d.path)
                                        }
                                        #[cfg(not(target_os = "windows"))]
                                        {
                                            p.to_string_lossy() == d.path
                                        }
                                    })
                                });
                            if duplicate_path {
                                let same_source = s.tabs.iter().any(|t| {
                                    t.path.as_ref().is_some_and(|p| {
                                        #[cfg(target_os = "windows")]
                                        {
                                            p.to_string_lossy().eq_ignore_ascii_case(&d.path)
                                        }
                                        #[cfg(not(target_os = "windows"))]
                                        {
                                            p.to_string_lossy() == d.path
                                        }
                                    }) && t.writer.read(c).editor.document.source() == d.source
                                });
                                // Never create two tabs sharing the same disk path (which fails
                                // Session::validate on the next checkpoint). Skip clean/identical
                                // duplicates; preserve a divergent dirty draft as a detached copy.
                                if !d.dirty || same_source {
                                    continue;
                                }
                                let copy_name =
                                    crate::i18n::t(s.prefs.language).recovered_draft_name(&d.name);
                                s.add_tab(copy_name, d.source.clone(), None, w, c);
                                let i = s.tabs.len() - 1;
                                s.tabs[i].saved = Arc::from(d.original);
                                s.tabs[i].recovered = true;
                                s.tabs[i].conflict = true;
                                continue;
                            }
                            if s.prefs.startup_behavior
                                == crate::preferences::StartupBehavior::BlankPage
                                && !d.dirty
                            {
                                continue;
                            }
                            s.add_tab(d.name, d.source.clone(), restored.file, w, c);
                            let i = s.tabs.len() - 1;
                            s.tabs[i].saved = Arc::from(d.original);
                            // add_tab keeps the successfully opened canonical
                            // path. Do not replace it with a legacy journal's
                            // non-verbatim Windows spelling and reopen a duplicate.
                            if s.tabs[i].path.is_none() {
                                s.tabs[i].path = (!d.path.is_empty()).then(|| d.path.into());
                            }
                            s.tabs[i].recovered = d.dirty;
                            s.tabs[i].conflict = restored.conflict;
                            s.tabs[i].writer.update(c, |writer, c| {
                                let text = writer.editor.document.source();
                                let boundary = |at: usize| {
                                    let mut at = at.min(text.len());
                                    while !text.is_char_boundary(at) {
                                        at -= 1;
                                    }
                                    at
                                };
                                let selection = Selection {
                                    anchor: boundary(d.anchor),
                                    head: boundary(d.head),
                                };
                                let _ = writer.editor.document.select(selection);
                                writer.mode(d.source_mode, d.reading, w, c);
                                writer.base_dir = s.tabs[i]
                                    .path
                                    .as_ref()
                                    .and_then(|p| p.parent().map(std::path::PathBuf::from));
                                let scroll_y = if d.scroll.is_finite() {
                                    d.scroll.max(0.)
                                } else {
                                    0.
                                };
                                writer.scroll.set_offset(point(px(0.), px(-scroll_y)));
                                c.notify();
                            });
                            if !changed && state.active == d.id {
                                active = i;
                            }
                        }
                        s.active = if s.tabs.is_empty() {
                            0
                        } else {
                            active.min(s.tabs.len() - 1)
                        };
                        s.restoring = false;
                        s.session_changed();
                        if !s.ephemeral {
                            super::sync_os_jump_list(&s.recent, s.prefs.language, c);
                        }
                        s.focus_writer(w, c);
                        if !state.folder.is_empty() && s.folder.is_none() {
                            s.load_folder_quiet(state.folder.into(), w, c);
                        }
                    }
                    Err(error) => {
                        s.session_error = Some(
                            crate::i18n::t(s.prefs.language)
                                .recovery_not_loaded(&error.to_string()),
                        )
                    }
                }
                c.notify();
            });
        })
        .detach();
    }
    fn session_snapshot(&self, c: &App) -> Session {
        let mut seen_paths = std::collections::HashSet::new();
        Session {
            documents: self
                .tabs
                .iter()
                .map(|tab| {
                    let writer = tab.writer.read(c);
                    let snapshot = writer.editor.snapshot();
                    let source = snapshot.source.to_string();
                    let selection = writer.editor.document.selection();
                    let clamp_boundary = |at: usize| {
                        let mut at = at.min(source.len());
                        while !source.is_char_boundary(at) {
                            at -= 1;
                        }
                        at
                    };
                    let anchor = clamp_boundary(selection.anchor);
                    let head = clamp_boundary(selection.head);
                    let mut path = tab
                        .path
                        .as_ref()
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    if path.contains('\0') || (!path.is_empty() && !seen_paths.insert(path.clone()))
                    {
                        path.clear();
                    }
                    let name = if tab.name.trim().is_empty() {
                        crate::i18n::t(self.prefs.language).untitled_md(tab.id)
                    } else {
                        tab.name.clone()
                    };
                    let raw_scroll = f32::from(-writer.scroll.offset().y);
                    let scroll = if raw_scroll.is_finite() {
                        raw_scroll.max(0.)
                    } else {
                        0.
                    };
                    Draft {
                        id: tab.id.to_string(),
                        name,
                        path,
                        dirty: tab.dirty(c),
                        source,
                        original: tab.saved.to_string(),
                        revision: snapshot.revision,
                        anchor,
                        head,
                        scroll,
                        source_mode: writer.editor.source_mode(),
                        reading: writer.read_only,
                    }
                })
                .collect(),
            active: self
                .tabs
                .get(self.active)
                .map(|t| t.id.to_string())
                .unwrap_or_default(),
            recent: self.recent.clone(),
            folder: self
                .folder
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            sidebar: self.sidebar,
            outline: self.outline,
            ..Session::default()
        }
    }
    pub(super) fn close_this_window_or_quit(
        &self,
        window: Option<&mut Window>,
        c: &mut Context<Self>,
    ) {
        let has_other_windows = super::live_workbench_windows(c)
            .iter()
            .any(|(h, _)| *h != self.window_handle);
        if self.quit_after_close {
            if !has_other_windows {
                c.quit();
                return;
            }
            let handle = self.window_handle;
            super::unregister_workbench_window(handle);
            let removed = if let Some(w) = window {
                w.remove_window();
                true
            } else {
                false
            };
            c.spawn(async move |_, cx| {
                if !removed {
                    let _ = cx.update_window(handle, |_, w, _| w.remove_window());
                }
                cx.update(super::quit_application);
            })
            .detach();
            return;
        }
        if !cfg!(target_os = "macos") && c.windows().len() <= 1 {
            c.quit();
            return;
        }
        super::unregister_workbench_window(self.window_handle);
        if let Some(w) = window {
            w.remove_window();
        } else {
            let handle = self.window_handle;
            c.spawn(async move |_, cx| {
                let _ = cx.update_window(handle, |_, w, _| w.remove_window());
            })
            .detach();
        }
    }
    fn finish_exit_or_install(&mut self, window: Option<&mut Window>, c: &mut Context<Self>) {
        if !self.launch_pending_update_and_quit(c) {
            self.close_this_window_or_quit(window, c);
        }
    }
    pub(super) fn checkpoint_due(&mut self, c: &mut Context<Self>) {
        if self.exit_after_checkpoint
            && self.session_saved == self.session_generation
            && !self.preferences_writing
            && self.session_error.is_none()
            && !self.session_loading
            && !self.session_writing
        {
            self.finish_exit_or_install(None, c);
            return;
        }
        if self.ephemeral
            || self.session_loading
            || self.session_writing
            || self.session_error.is_some()
            || self.session_generation == self.session_saved
        {
            return;
        }
        if self.exit_after_checkpoint
            || self.session_last_change.elapsed() >= Duration::from_millis(750)
            || self
                .session_first_change
                .is_some_and(|t| t.elapsed() >= Duration::from_secs(5))
        {
            self.checkpoint(c);
        }
    }
    fn checkpoint(&mut self, c: &mut Context<Self>) {
        self.checkpoint_with_refresh(false, c);
    }
    fn checkpoint_with_refresh(&mut self, refresh_if_valid: bool, c: &mut Context<Self>) {
        let Some(journal) = self.journal.clone() else {
            return;
        };
        let mut state = self.session_snapshot(c);
        let generation = self.session_generation;
        if self.discard_on_exit {
            state.documents.retain(|d| !d.path.is_empty());
            for draft in &mut state.documents {
                draft.source = draft.original.clone();
                draft.dirty = false;
                draft.anchor = 0;
                draft.head = 0;
            }
        }
        self.session_writing = true;
        let err_closing = crate::i18n::t(self.prefs.language).err_recovery_closing;
        let worker = c.background_executor().spawn(async move {
            let mut guard = journal
                .lock()
                .map_err(|_| std::io::Error::other(err_closing))?;
            if refresh_if_valid {
                guard.refresh_if_valid()?;
            }
            guard.write(generation, state)
        });
        c.spawn(async move |this, c| {
            let result = worker.await;
            let _ = this.update(c, |s, c| {
                s.session_writing = false;
                match result {
                    Ok(()) => {
                        s.session_saved = generation;
                        if s.session_generation == generation {
                            s.session_first_change = None;
                        }
                        s.checkpoint_due(c);
                    }
                    Err(error) => {
                        let t = crate::i18n::t(s.prefs.language);
                        let err_str = error.to_string();
                        s.session_error = Some(t.recovery_not_backed_up(&err_str));
                        s.exit_after_checkpoint = false;
                        s.quit_after_close = false;
                        s.cancel_pending_update_install();
                        s.panel = Some(Panel::Error(t.recovery_write_failed_dialog(&err_str)));
                        s.panel_focus_pending = true;
                    }
                }
                c.notify();
            });
        })
        .detach();
    }
    pub(super) fn keep_and_quit(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.ephemeral {
            self.finish_exit_or_install(Some(w), c);
            return;
        }
        if self.journal.is_none() {
            if self.tabs.iter().all(|tab| !tab.dirty(c)) {
                self.finish_exit_or_install(Some(w), c);
                return;
            }
            self.quit_after_close = false;
            self.cancel_pending_update_install();
            self.show_panel(
                Panel::Error(
                    crate::i18n::t(self.prefs.language)
                        .err_recovery_secondary_window
                        .into(),
                ),
                w,
                c,
            );
            return;
        }
        if self.session_loading {
            self.quit_after_close = false;
            self.cancel_pending_update_install();
            self.notice = Some(
                crate::i18n::t(self.prefs.language)
                    .notice_recovery_loading
                    .into(),
            );
            c.notify();
            return;
        }
        if let Some(error) = self.session_error.clone() {
            // A corrupt/unwritable journal must not trap an already-saved
            // workspace. Keep that journal intact and allow an ordinary exit.
            if self.tabs.iter().all(|tab| !tab.dirty(c)) && !self.preferences_writing {
                self.finish_exit_or_install(Some(w), c);
                return;
            }
            self.quit_after_close = false;
            self.cancel_pending_update_install();
            self.show_panel(
                Panel::Error(
                    crate::i18n::t(self.prefs.language).recovery_cannot_exit_draft(&error),
                ),
                w,
                c,
            );
            return;
        }
        self.panel = None;
        self.session_changed();
        self.exit_after_checkpoint = true;
        self.checkpoint_due(c);
        c.notify();
    }
    pub(super) fn discard_and_quit(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.ephemeral || self.journal.is_none() {
            self.finish_exit_or_install(Some(w), c);
            return;
        }
        // Keep live buffers intact until the final journal write succeeds.
        if self.session_error.is_some() || self.session_loading {
            self.keep_and_quit(w, c);
            return;
        }
        self.panel = None;
        self.session_changed();
        self.exit_after_checkpoint = true;
        self.discard_on_exit = true;
        self.checkpoint_due(c);
        c.notify();
    }
    pub(super) fn save_next_and_quit(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.save_and_exit = true;
        if let Some(index) = self.tabs.iter().position(|t| t.dirty(c)) {
            self.active = index;
            self.save(false, None, w, c);
        } else {
            self.save_and_exit = false;
            self.keep_and_quit(w, c);
        }
    }
    pub(super) fn retry_checkpoint(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.journal.is_none() {
            return;
        }
        self.session_error = None;
        self.panel = None;
        self.session_changed();
        self.checkpoint_with_refresh(true, c);
        self.focus_writer(w, c);
        c.notify();
    }
    pub(super) fn shutdown_checkpoint(&self, c: &mut Context<Self>) -> Task<()> {
        let journal = self.journal.clone();
        let state = self.session_snapshot(c);
        let generation = self.session_generation;
        let skip = self.ephemeral
            || self.session_error.is_some()
            || (self.exit_after_checkpoint && self.session_saved == generation);
        c.background_executor().spawn(async move {
            if !skip
                && let Some(journal) = journal
                && let Ok(mut journal) = journal.lock()
                && let Err(error) = journal.write(generation, state)
            {
                eprintln!("MarkVerse: shutdown recovery failed: {error}");
            }
        })
    }
}
