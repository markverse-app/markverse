use super::{
    workbench::{Panel, Workbench},
    *,
};
use crate::{
    document::Selection,
    session::{self, Draft, Session},
};
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

fn recent_key_matches_path(entry_key: &str, target_key: &str) -> bool {
    if entry_key == target_key {
        return true;
    }
    let sep = if cfg!(target_os = "windows") {
        '\\'
    } else {
        '/'
    };
    let trimmed = target_key.trim_end_matches(sep);
    !trimmed.is_empty()
        && entry_key.starts_with(trimmed)
        && entry_key.as_bytes().get(trimmed.len()) == Some(&(sep as u8))
}

fn record_recent_folder(folders: &mut Vec<String>, raw_path: &str, move_to_front: bool) -> bool {
    let clean = super::normalize_recent_path(raw_path);
    if clean.is_empty() {
        return false;
    }
    let target_key = super::recent_path_key(&clean);
    let existing_idx = folders
        .iter()
        .position(|p| super::recent_path_key(p) == target_key);
    if existing_idx.is_some() && !move_to_front {
        return false;
    }
    if existing_idx == Some(0) && folders.first().is_some_and(|p| p == &clean) {
        return false;
    }
    folders.retain(|p| super::recent_path_key(p) != target_key);
    folders.insert(0, clean);
    *folders = super::dedup_recent_paths(std::mem::take(folders), 20);
    true
}

fn remove_recent_folder_entries(
    folders: &mut Vec<String>,
    raw_path: &str,
    include_descendants: bool,
) -> bool {
    let clean = super::normalize_recent_path(raw_path);
    if clean.is_empty() {
        return false;
    }
    let target_key = super::recent_path_key(&clean);
    let before = folders.len();
    folders.retain(|p| {
        let key = super::recent_path_key(p);
        if include_descendants {
            !recent_key_matches_path(&key, &target_key)
        } else {
            key != target_key
        }
    });
    folders.len() != before
}

fn update_recent_folders_on_rename(
    folders: &mut Vec<String>,
    old_raw: &str,
    new_raw: &str,
) -> bool {
    let clean_old = super::normalize_recent_path(old_raw);
    let clean_new = super::normalize_recent_path(new_raw);
    if clean_old.is_empty() || clean_new.is_empty() {
        return false;
    }
    let old_key = super::recent_path_key(&clean_old);
    let sep = if cfg!(target_os = "windows") {
        '\\'
    } else {
        '/'
    };
    let old_trimmed = old_key.trim_end_matches(sep);
    let new_trimmed = clean_new.trim_end_matches(sep);
    let mut changed = false;
    let mut updated = Vec::with_capacity(folders.len());
    for entry in std::mem::take(folders) {
        let clean_entry = super::normalize_recent_path(&entry);
        let entry_key = super::recent_path_key(&clean_entry);
        if entry_key == old_key {
            updated.push(clean_new.clone());
            changed = true;
        } else if recent_key_matches_path(&entry_key, &old_key) {
            let norm_entry = if cfg!(target_os = "windows") {
                clean_entry.replace('/', "\\")
            } else {
                clean_entry
            };
            if let Some(suffix) = norm_entry.get(old_trimmed.len()..) {
                updated.push(format!("{new_trimmed}{suffix}"));
                changed = true;
            } else {
                updated.push(entry);
            }
        } else {
            updated.push(entry);
        }
    }
    *folders = super::dedup_recent_paths(updated, 20);
    changed
}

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
    pub(super) fn recent_viewed_at(&self, raw_path: &str) -> Option<i64> {
        let key = super::recent_path_key(raw_path);
        self.recent_viewed_at
            .get(&key)
            .copied()
            .filter(|&ts| ts > 0)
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
        let now = now_unix_secs();
        if now > 0 {
            self.recent_viewed_at.insert(target_key, now);
        }
        let live_keys: HashSet<String> = self
            .recent
            .iter()
            .map(|p| super::recent_path_key(p))
            .collect();
        self.recent_viewed_at.retain(|k, _| live_keys.contains(k));
        self.session_changed();
        if !self.ephemeral {
            c.add_recent_document(Path::new(&clean));
            super::sync_os_jump_list(&self.recent, self.prefs.language, c);
        }
    }
    pub(super) fn remember_folder(&mut self, path: &Path, move_to_front: bool) {
        if record_recent_folder(
            &mut self.recent_folders,
            &path.to_string_lossy(),
            move_to_front,
        ) {
            self.session_changed();
        }
    }
    pub(super) fn forget_recent_folder(&mut self, path: &Path, c: &mut Context<Self>) {
        self.forget_recent_folder_inner(path, false, c);
    }
    pub(super) fn forget_recent_folder_tree(&mut self, path: &Path, c: &mut Context<Self>) {
        self.forget_recent_folder_inner(path, true, c);
    }
    fn forget_recent_folder_inner(
        &mut self,
        path: &Path,
        include_descendants: bool,
        c: &mut Context<Self>,
    ) {
        let changed = remove_recent_folder_entries(
            &mut self.recent_folders,
            &path.to_string_lossy(),
            include_descendants,
        );
        if changed {
            if matches!(self.panel, Some(Panel::RecentFolders)) {
                self.panel_highlight = self.panel_highlight.and_then(|idx| {
                    (!self.recent_folders.is_empty())
                        .then(|| idx.min(self.recent_folders.len() - 1))
                });
            }
            self.session_changed();
            c.notify();
        }
    }
    pub(super) fn clear_recent_folders(&mut self, c: &mut Context<Self>) {
        if self.recent_folders.is_empty() {
            return;
        }
        self.recent_folders.clear();
        if matches!(self.panel, Some(Panel::RecentFolders)) {
            self.panel_highlight = None;
        }
        self.session_changed();
        c.notify();
    }
    pub(super) fn rename_recent_folder(
        &mut self,
        old_path: &Path,
        new_path: &Path,
        c: &mut Context<Self>,
    ) {
        let changed = update_recent_folders_on_rename(
            &mut self.recent_folders,
            &old_path.to_string_lossy(),
            &new_path.to_string_lossy(),
        );
        if changed {
            self.session_changed();
            c.notify();
        }
    }
    pub(super) fn prune_missing_recent_folders(&mut self, c: &mut Context<Self>) {
        if self.ephemeral || self.recent_folders.is_empty() {
            return;
        }
        let snapshot = self.recent_folders.clone();
        let worker = c.background_executor().spawn(async move {
            snapshot
                .into_iter()
                .filter(|raw| !Path::new(raw).is_dir())
                .map(|raw| super::recent_path_key(&raw))
                .collect::<HashSet<String>>()
        });
        c.spawn(async move |this, c| {
            let missing = worker.await;
            if missing.is_empty() {
                return;
            }
            let _ = this.update(c, |s, c| {
                let before = s.recent_folders.len();
                s.recent_folders
                    .retain(|p| !missing.contains(&super::recent_path_key(p)));
                if s.recent_folders.len() != before {
                    s.session_changed();
                    c.notify();
                }
            });
        })
        .detach();
    }
    pub(super) fn forget_recent(&mut self, path: &Path, c: &mut Context<Self>) {
        let clean = super::normalize_recent_path(&path.to_string_lossy());
        let target_key = super::recent_path_key(&clean);
        let before = self.recent.len();
        self.recent.retain(|p| {
            let key = super::recent_path_key(p);
            !recent_key_matches_path(&key, &target_key)
        });
        self.recent_viewed_at
            .retain(|k, _| !recent_key_matches_path(k, &target_key));
        if self.recent.len() != before {
            self.session_changed();
            if !self.ephemeral {
                super::sync_os_jump_list(&self.recent, self.prefs.language, c);
            }
            c.notify();
        }
    }
    pub(super) fn clear_recent(&mut self, c: &mut Context<Self>) {
        if self.recent.is_empty() && self.recent_viewed_at.is_empty() {
            return;
        }
        self.recent.clear();
        self.recent_viewed_at.clear();
        self.session_changed();
        if !self.ephemeral {
            super::sync_os_jump_list(&self.recent, self.prefs.language, c);
        }
        self.notice = Some(
            crate::i18n::t(self.prefs.language)
                .clear_recent_history_notice
                .to_owned(),
        );
        c.notify();
    }
    pub(super) fn rename_recent(
        &mut self,
        old_path: &Path,
        new_path: &Path,
        c: &mut Context<Self>,
    ) {
        let clean_old = super::normalize_recent_path(&old_path.to_string_lossy());
        let clean_new = super::normalize_recent_path(&new_path.to_string_lossy());
        if clean_old.is_empty() || clean_new.is_empty() {
            return;
        }
        let old_key = super::recent_path_key(&clean_old);
        let sep = if cfg!(target_os = "windows") {
            '\\'
        } else {
            '/'
        };
        let old_trimmed = old_key.trim_end_matches(sep);
        let new_trimmed = clean_new.trim_end_matches(sep);
        let mut changed = false;
        let mut updated_recent = Vec::with_capacity(self.recent.len());
        for entry in std::mem::take(&mut self.recent) {
            let entry_key = super::recent_path_key(&entry);
            if entry_key == old_key {
                if let Some(ts) = self.recent_viewed_at.remove(&entry_key) {
                    self.recent_viewed_at
                        .insert(super::recent_path_key(&clean_new), ts);
                }
                updated_recent.push(clean_new.clone());
                changed = true;
            } else if recent_key_matches_path(&entry_key, &old_key) {
                let norm_entry = if cfg!(target_os = "windows") {
                    entry.replace('/', "\\")
                } else {
                    entry.clone()
                };
                if let Some(suffix) = norm_entry.get(old_trimmed.len()..) {
                    let next = format!("{new_trimmed}{suffix}");
                    if let Some(ts) = self.recent_viewed_at.remove(&entry_key) {
                        self.recent_viewed_at
                            .insert(super::recent_path_key(&next), ts);
                    }
                    updated_recent.push(next);
                    changed = true;
                } else {
                    updated_recent.push(entry);
                }
            } else {
                updated_recent.push(entry);
            }
        }
        self.recent = super::dedup_recent_paths(updated_recent, 20);
        if changed {
            self.session_changed();
            if !self.ephemeral {
                super::sync_os_jump_list(&self.recent, self.prefs.language, c);
            }
            c.notify();
        }
    }
    pub(super) fn prune_missing_recent(&mut self, c: &mut Context<Self>) {
        if self.ephemeral || self.recent.is_empty() {
            return;
        }
        let snapshot = self.recent.clone();
        let worker = c.background_executor().spawn(async move {
            snapshot
                .into_iter()
                .filter(|raw| !Path::new(raw).is_file())
                .map(|raw| super::recent_path_key(&raw))
                .collect::<HashSet<String>>()
        });
        c.spawn(async move |this, c| {
            let missing = worker.await;
            if missing.is_empty() {
                return;
            }
            let _ = this.update(c, |s, c| {
                let before = s.recent.len();
                s.recent
                    .retain(|p| !missing.contains(&super::recent_path_key(p)));
                s.recent_viewed_at.retain(|k, _| !missing.contains(k));
                if s.recent.len() != before {
                    s.session_changed();
                    if !s.ephemeral {
                        super::sync_os_jump_list(&s.recent, s.prefs.language, c);
                    }
                    c.notify();
                }
            });
        })
        .detach();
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
            session::Journal::load_with_fallback(path, previous).map(|(journal, mut state)| {
                state.recent.retain(|p| Path::new(p).is_file());
                state.recent_folders.retain(|p| Path::new(p).is_dir());
                let mut restored = Vec::new();
                let mut skipped_missing = 0usize;
                for doc in state.documents.iter().cloned() {
                    let r = session::restore(doc);
                    if r.file.is_none()
                        && !r.draft.dirty
                        && !r.draft.path.is_empty()
                        && r.draft.source.is_empty()
                    {
                        skipped_missing += 1;
                    } else {
                        restored.push(r);
                    }
                }
                (journal, state, restored, skipped_missing)
            })
        });
        c.spawn_in(w, async move |this, c| {
            let result = worker.await;
            let _ = this.update_in(c, |s, w, c| {
                s.session_loading = false;
                match result {
                    Ok((journal, state, restored, skipped_missing)) => {
                        if skipped_missing > 0 && s.notice.is_none() {
                            s.notice = Some(
                                crate::i18n::t(s.prefs.language)
                                    .recovery_skipped_missing_files(skipped_missing),
                            );
                        }
                        s.journal = Some(Arc::new(std::sync::Mutex::new(
                            session::OrderedJournal::new(journal),
                        )));
                        s.restoring = true;
                        let changed = s.session_generation > 0;
                        if !changed && !restored.is_empty() {
                            s.tabs.clear();
                        }
                        s.recent = super::dedup_recent_paths(state.recent, 20);
                        s.recent_folders = super::dedup_recent_paths(state.recent_folders, 20);
                        let live_keys: HashSet<String> =
                            s.recent.iter().map(|p| super::recent_path_key(p)).collect();
                        s.recent_viewed_at = state
                            .recent_viewed_at
                            .into_iter()
                            .filter_map(|(path, ts)| {
                                if ts <= 0 {
                                    return None;
                                }
                                let key = super::recent_path_key(&path);
                                live_keys.contains(&key).then_some((key, ts))
                            })
                            .collect();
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
                                    .and_then(|p| p.parent().map(std::path::PathBuf::from))
                                    .or_else(|| s.folder.clone());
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
                    let dirty = tab.dirty(c);
                    let (draft_source, draft_original) =
                        checkpoint_draft_sources(!path.is_empty(), dirty, &source, &tab.saved);
                    Draft {
                        id: tab.id.to_string(),
                        name,
                        path,
                        dirty,
                        source: draft_source,
                        original: draft_original,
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
            recent_viewed_at: self
                .recent
                .iter()
                .filter_map(|p| {
                    let ts = self.recent_viewed_at(p)?;
                    Some((p.clone(), ts))
                })
                .collect::<BTreeMap<_, _>>(),
            folder: self
                .folder
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            recent_folders: self.recent_folders.clone(),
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
        if (!cfg!(target_os = "macos")
            || self.prefs.close_behavior == crate::preferences::CloseBehavior::Quit)
            && c.windows().len() <= 1
        {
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
        self.flush_all_prose(c);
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
                        let was_exiting = s.exit_after_checkpoint || s.quit_after_close;
                        let has_dirty = s.tabs.iter().any(|tab| tab.dirty(c));
                        s.exit_after_checkpoint = false;
                        s.quit_after_close = false;
                        s.cancel_pending_update_install();
                        if was_exiting || has_dirty || refresh_if_valid {
                            s.panel = Some(Panel::Error(t.recovery_write_failed_dialog(&err_str)));
                            s.panel_focus_pending = true;
                        } else {
                            // Degrade gracefully when no unsaved edits are at risk (e.g. AV
                            // blocking first-time directory creation on empty startup).
                            s.notice = Some(t.recovery_not_backed_up(&err_str));
                        }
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
    pub(super) fn shutdown_checkpoint(&mut self, c: &mut Context<Self>) -> Task<()> {
        let journal = self.journal.clone();
        self.flush_all_prose(c);
        let state = self.session_snapshot(c);
        let generation = self.session_generation;
        let skip = self.ephemeral
            || self.session_error.is_some()
            || (self.exit_after_checkpoint && self.session_saved == generation);
        let (ai_history_root, ai_history_ops, ai_history_in_flight) =
            self.take_pending_ai_history_flush();
        c.background_executor().spawn(async move {
            if !skip
                && let Some(journal) = journal
                && let Ok(mut journal) = journal.lock()
                && let Err(error) = journal.write(generation, state)
            {
                eprintln!("MarkVerse: shutdown recovery failed: {error}");
            }
            if let Some(root) = ai_history_root
                && (ai_history_in_flight || !ai_history_ops.is_empty())
            {
                super::ai_history::flush_pending_ai_history_ops(root, ai_history_ops);
            }
        })
    }
}

/// Choose what `source` and `original` strings to persist in `session.json`.
/// Clean file-backed tabs reload directly from disk in `session::restore`, so
/// omitting their full text prevents large open files from exhausting the
/// 64 MiB recovery journal budget.
fn checkpoint_draft_sources(
    has_path: bool,
    dirty: bool,
    source: &str,
    saved: &str,
) -> (String, String) {
    if has_path && !dirty {
        (String::new(), String::new())
    } else {
        (source.to_owned(), saved.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        checkpoint_draft_sources, record_recent_folder, remove_recent_folder_entries,
        update_recent_folders_on_rename,
    };

    #[test]
    fn clean_file_backed_tabs_omit_full_text_from_recovery_checkpoint() {
        let big = "a".repeat(1024);
        assert_eq!(
            checkpoint_draft_sources(true, false, &big, &big),
            (String::new(), String::new())
        );
        // Dirty file-backed tabs preserve both current edits and original baseline.
        assert_eq!(
            checkpoint_draft_sources(true, true, "edited", "saved"),
            ("edited".into(), "saved".into())
        );
        // Untitled tabs (no path) always preserve their full content even when clean.
        assert_eq!(
            checkpoint_draft_sources(false, false, "scratch", ""),
            ("scratch".into(), String::new())
        );
    }

    #[test]
    fn record_recent_folder_deduplicates_moves_to_front_and_caps_at_20() {
        let mut folders = Vec::new();
        assert!(record_recent_folder(&mut folders, "/work/a", true));
        assert!(record_recent_folder(&mut folders, "/work/b", true));
        assert_eq!(folders, vec!["/work/b", "/work/a"]);

        // Quiet refresh preserves existing ordering
        assert!(!record_recent_folder(&mut folders, "/work/a", false));
        assert_eq!(folders, vec!["/work/b", "/work/a"]);

        // Explicit open promotes to front
        assert!(record_recent_folder(&mut folders, "/work/a", true));
        assert_eq!(folders, vec!["/work/a", "/work/b"]);

        // Already at front is a no-op
        assert!(!record_recent_folder(&mut folders, "/work/a", true));

        // Capped at 20 entries
        for i in 0..25 {
            record_recent_folder(&mut folders, &format!("/work/dir-{i}"), true);
        }
        assert_eq!(folders.len(), 20);
        assert_eq!(folders[0], "/work/dir-24");
    }

    #[test]
    fn remove_recent_folder_keeps_subfolders_unless_tree_delete() {
        let (parent, child, sibling) = if cfg!(target_os = "windows") {
            (r"D:\Work", r"D:\Work\notes", r"D:\Work2")
        } else {
            ("/work", "/work/notes", "/work2")
        };
        let mut folders = vec![parent.to_owned(), child.to_owned(), sibling.to_owned()];

        // Single-entry removal from menu must NOT wipe child folder entries
        assert!(remove_recent_folder_entries(&mut folders, parent, false));
        assert_eq!(folders, vec![child, sibling]);

        // Tree removal (when parent deleted on disk) removes parent and child, keeps sibling
        let mut folders_tree = vec![parent.to_owned(), child.to_owned(), sibling.to_owned()];
        assert!(remove_recent_folder_entries(
            &mut folders_tree,
            parent,
            true
        ));
        assert_eq!(folders_tree, vec![sibling]);
    }

    #[test]
    fn rename_recent_folder_updates_exact_and_descendants_without_touching_prefix_siblings() {
        let (old_dir, old_sub, sibling, new_dir, new_sub) = if cfg!(target_os = "windows") {
            (
                r"D:\Work\docs",
                r"D:\Work\docs\nested",
                r"D:\Work\docs2",
                r"D:\Work\handbook",
                r"D:\Work\handbook\nested",
            )
        } else {
            (
                "/work/docs",
                "/work/docs/nested",
                "/work/docs2",
                "/work/handbook",
                "/work/handbook/nested",
            )
        };
        let mut folders = vec![old_dir.to_owned(), old_sub.to_owned(), sibling.to_owned()];
        assert!(update_recent_folders_on_rename(
            &mut folders,
            old_dir,
            new_dir
        ));
        assert_eq!(folders, vec![new_dir, new_sub, sibling]);
    }
}
