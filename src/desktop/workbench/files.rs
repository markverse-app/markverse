//! File open/save I/O, folder loading, file-tree navigation, rename/delete, and external change watching.

use super::{Panel, Workbench, default_user_dir, notice_looks_like_error};
use crate::{preferences, storage};
use gpui_kit::*;
use std::{path::PathBuf, sync::Arc};

impl Workbench {
    pub(in crate::desktop) fn prompt_open(
        &mut self,
        folder: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let t = crate::i18n::t(self.prefs.language);
        if self.ephemeral {
            self.notice = Some(t.notice_preview_in_memory.into());
            c.notify();
            return;
        }
        self.cancel_input(w, c);
        let receiver = c.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: !folder,
            prompt: Some(
                if folder {
                    t.prompt_open_folder
                } else {
                    t.prompt_open_markdown
                }
                .into(),
            ),
        });
        c.spawn_in(w, async move |this, c| match receiver.await {
            Ok(Ok(Some(paths))) => {
                let _ = this.update_in(c, |s, w, c| {
                    if folder {
                        if let Some(path) = paths.first() {
                            s.load_folder(path.clone(), w, c)
                        }
                    } else {
                        for path in paths {
                            s.open_path(path, w, c)
                        }
                    }
                });
            }
            Ok(Err(error)) => {
                let _ = this.update_in(c, |s, w, c| {
                    s.show_panel(Panel::Error(error.to_string()), w, c)
                });
            }
            _ => {}
        })
        .detach();
    }
    pub(in crate::desktop) fn open_path(
        &mut self,
        path: PathBuf,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.open_path_inner(path, false, false, w, c);
    }
    pub(in crate::desktop) fn open_path_from_sidebar(
        &mut self,
        path: PathBuf,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.open_path_inner(path, false, true, w, c);
    }
    pub(in crate::desktop) fn open_external_path(
        &mut self,
        path: PathBuf,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.open_path_inner(path, true, false, w, c);
    }
    fn open_path_inner(
        &mut self,
        path: PathBuf,
        external_open: bool,
        keep_sidebar_focus: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.ephemeral {
            return;
        }
        let requested_path = path.clone();
        let worker = c
            .background_executor()
            .spawn(async move { storage::open(&path) });
        c.spawn_in(w, async move |this, c| {
            let result = worker.await;
            let _ = this.update_in(c, |s, w, c| match result {
                Ok(file) => {
                    if let Some(index) = s.tabs.iter().position(|t| {
                        t.path.as_ref().is_some_and(|p| {
                            #[cfg(target_os = "windows")]
                            {
                                p.to_string_lossy()
                                    .eq_ignore_ascii_case(&file.path.to_string_lossy())
                            }
                            #[cfg(not(target_os = "windows"))]
                            {
                                p == &file.path
                            }
                        })
                    }) {
                        s.activate(index, w, c);
                        if keep_sidebar_focus {
                            w.focus(&s.file_tree_focus, c);
                        }
                        if external_open
                            && s.prefs.open_in_preview
                            && s.active_writer().is_some_and(|wr| wr.read(c).read_only)
                        {
                            s.collapse_sidebar();
                            c.notify();
                        }
                        return;
                    }
                    let name = file
                        .path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    let source = file.source.to_string();
                    if s.tabs.len() >= 100 {
                        s.notice = Some(crate::i18n::t(s.prefs.language).notice_max_tabs.into());
                        c.notify();
                        return;
                    }
                    // Replace a single pristine blank untitled tab, OR in single-document
                    // mode (`!multi_tab`) replace the active tab if it has no unsaved edits.
                    let replace_blank = s.tabs.len() == 1
                        && s.tabs[0].path.is_none()
                        && !s.tabs[0].dirty(c)
                        && s.tabs[0].writer.read(c).editor.document.source().is_empty();
                    let replace_single = !s.prefs.multi_tab
                        && !s.tabs.is_empty()
                        && s.tabs.get(s.active).is_some_and(|t| !t.dirty(c));
                    s.remember(&file.path, c);
                    s.cancel_input(w, c);
                    if replace_blank {
                        s.tabs.clear();
                    } else if replace_single {
                        s.tabs.remove(s.active);
                    }
                    s.add_tab(name, source, Some(file), w, c);
                    if keep_sidebar_focus {
                        w.focus(&s.file_tree_focus, c);
                    }
                    // Only external opens (Explorer/Finder double-click or drag-drop)
                    // honor `open_in_preview`; in-app sidebar/workspace opens stay editable.
                    if external_open
                        && s.prefs.open_in_preview
                        && let Some(writer) = s.active_writer()
                    {
                        writer.update(c, |writer, c| writer.mode(false, true, w, c));
                        s.collapse_sidebar();
                    }
                }
                Err(error) => {
                    if error.kind() == std::io::ErrorKind::NotFound {
                        let req_key =
                            crate::desktop::recent_path_key(&requested_path.to_string_lossy());
                        let was_recent = s
                            .recent
                            .iter()
                            .any(|p| crate::desktop::recent_path_key(p) == req_key);
                        if was_recent {
                            s.forget_recent(&requested_path, c);
                            let name = requested_path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| crate::storage::display_path(&requested_path));
                            s.notice =
                                Some(crate::i18n::t(s.prefs.language).notice_recent_missing(&name));
                            c.notify();
                            return;
                        }
                    }
                    s.show_panel(
                        Panel::Error(
                            crate::i18n::t(s.prefs.language).open_doc_error(&error.to_string()),
                        ),
                        w,
                        c,
                    );
                }
            });
        })
        .detach();
    }
    fn sync_untitled_tab_base_dirs(&self, c: &mut Context<Self>) {
        for tab in &self.tabs {
            if tab.path.is_none() {
                let folder = self.folder.clone();
                tab.writer.update(c, |writer, c| {
                    if writer.base_dir != folder {
                        writer.base_dir = folder;
                        c.notify();
                    }
                });
            }
        }
    }

    pub(in crate::desktop) fn close_folder(&mut self, c: &mut Context<Self>) {
        if self.folder.is_none() && self.files.is_empty() && !self.loading {
            return;
        }
        self.folder_generation += 1;
        self.loading = false;
        self.folder = None;
        self.sync_graph_folder(c);
        self.sync_untitled_tab_base_dirs(c);
        self.files.clear();
        self.collapsed.clear();
        self.notice = Some(
            crate::i18n::t(self.prefs.language)
                .close_folder_notice
                .to_owned(),
        );
        self.session_changed();
        c.notify();
    }

    pub(in crate::desktop) fn load_folder(
        &mut self,
        path: PathBuf,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.load_folder_inner(path, true, None, w, c);
    }
    pub(in crate::desktop) fn load_folder_quiet(
        &mut self,
        path: PathBuf,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.load_folder_inner(path, false, None, w, c);
    }
    fn load_folder_inner(
        &mut self,
        path: PathBuf,
        reveal: bool,
        moved_to: Option<PathBuf>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.ephemeral {
            return;
        }
        self.folder_generation += 1;
        let generation = self.folder_generation;
        self.loading = reveal;
        self.prune_missing_recent(c);
        self.prune_missing_recent_folders(c);
        c.notify();
        let copy = path.clone();
        let prune_empty = self.prefs.prune_empty_dirs;
        let show_hidden = self.prefs.show_hidden_dirs;
        let worker = c.background_executor().spawn(async move {
            // Use the same canonical path as storage::open, including Windows short names.
            let root = std::fs::canonicalize(copy)?;
            storage::list_folder_with_options(&root, prune_empty, show_hidden)
                .map(|files| (root, files))
        });
        c.spawn_in(w, async move |this, c| {
            let result = worker.await;
            let _ = this.update_in(c, |s, w, c| {
                if generation != s.folder_generation {
                    return;
                }
                s.loading = false;
                match result {
                    Ok((path, files)) => {
                        if let Some(dest) = moved_to {
                            s.collapsed.retain(|dir| !dest.starts_with(dir));
                        } else {
                            // Start with subfolders tidily collapsed, but keep ancestor
                            // folders of the currently active document expanded.
                            s.collapsed.clear();
                            let active_path_key = s
                                .tabs
                                .get(s.active)
                                .and_then(|t| t.path.as_ref())
                                .map(|ap| crate::desktop::recent_path_key(&ap.to_string_lossy()));
                            for entry in &files {
                                if entry.directory {
                                    let mut dir_key = crate::desktop::recent_path_key(
                                        &entry.path.to_string_lossy(),
                                    );
                                    if !dir_key.ends_with(std::path::MAIN_SEPARATOR) {
                                        dir_key.push(std::path::MAIN_SEPARATOR);
                                    }
                                    let is_ancestor = active_path_key
                                        .as_deref()
                                        .is_some_and(|ak| ak.starts_with(&dir_key));
                                    if !is_ancestor {
                                        s.collapsed.insert(entry.path.clone());
                                    }
                                }
                            }
                        }
                        s.files = files;
                        s.remember_folder(&path, reveal);
                        s.folder = Some(path);
                        s.sync_graph_folder(c);
                        s.sync_untitled_tab_base_dirs(c);
                        if reveal {
                            s.sidebar = true;
                            s.outline = false;
                        }
                        s.session_changed();
                    }
                    Err(error) => {
                        if matches!(
                            error.kind(),
                            std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                        ) {
                            let req_key = crate::desktop::recent_path_key(&path.to_string_lossy());
                            let was_recent = s
                                .recent_folders
                                .iter()
                                .any(|p| crate::desktop::recent_path_key(p) == req_key);
                            if was_recent {
                                s.forget_recent_folder_tree(&path, c);
                                let name = path
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .filter(|n| !n.is_empty())
                                    .unwrap_or_else(|| crate::storage::display_path(&path));
                                s.notice = Some(
                                    crate::i18n::t(s.prefs.language)
                                        .notice_recent_folder_missing(&name),
                                );
                                c.notify();
                                return;
                            }
                        }
                        if reveal {
                            s.show_panel(
                                Panel::Error(
                                    crate::i18n::t(s.prefs.language)
                                        .read_folder_error(&error.to_string()),
                                ),
                                w,
                                c,
                            )
                        }
                    }
                }
                c.notify();
            });
        })
        .detach();
    }
    pub(in crate::desktop) fn save(
        &mut self,
        save_as: bool,
        close: Option<(usize, bool)>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let index = close.map_or(self.active, |c| c.0);
        if self.ephemeral {
            self.notice = Some(
                crate::i18n::t(self.prefs.language)
                    .notice_preview_no_disk_write
                    .into(),
            );
            c.notify();
            return;
        }
        if index >= self.tabs.len() {
            return;
        }
        if self.tabs[index].saving {
            return;
        }
        let id = self.tabs[index].id;
        if save_as || self.tabs[index].file.is_none() {
            let directory = self.tabs[index]
                .file
                .as_ref()
                .and_then(|f| f.path.parent())
                .map(PathBuf::from)
                .or_else(|| self.folder.clone())
                .unwrap_or_else(default_user_dir);
            let receiver = c.prompt_for_new_path(&directory, Some(&self.tabs[index].name));
            c.spawn_in(w, async move |this, c| match receiver.await {
                Ok(Ok(Some(path))) => {
                    let _ = this.update_in(c, |s, w, c| {
                        s.write_document(id, Some(path), close.map(|c| c.1), w, c)
                    });
                }
                Ok(Err(error)) => {
                    let _ = this.update_in(c, |s, w, c| {
                        s.save_and_exit = false;
                        s.quit_after_close = false;
                        s.show_panel(Panel::Error(error.to_string()), w, c)
                    });
                }
                _ => {
                    let _ = this.update_in(c, |s, w, c| {
                        s.save_and_exit = false;
                        s.quit_after_close = false;
                        s.focus_writer(w, c);
                        c.notify();
                    });
                }
            })
            .detach();
        } else {
            self.write_document(id, None, close.map(|c| c.1), w, c);
        }
    }
    /// Save all dirty file-backed open tabs silently in parallel (VS Code / Zed
    /// style). Untitled drafts are never auto-named or spammed with Save-As
    /// dialogs; instead a quiet notice reports how many untitled drafts remain,
    /// except when there are no file-backed dirty tabs and exactly one untitled
    /// draft (which opens a single Save-As prompt for convenience).
    pub(in crate::desktop) fn save_all(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.ephemeral {
            self.notice = Some(
                crate::i18n::t(self.prefs.language)
                    .notice_preview_no_disk_write
                    .into(),
            );
            c.notify();
            return;
        }
        let mut backed_ids = Vec::new();
        let mut untitled_indices = Vec::new();
        for (idx, tab) in self.tabs.iter().enumerate() {
            if !tab.dirty(c) || tab.saving {
                continue;
            }
            if tab.file.is_some() {
                backed_ids.push(tab.id);
            } else {
                untitled_indices.push(idx);
            }
        }
        let saved_count = backed_ids.len();
        let untitled_count = untitled_indices.len();
        for id in backed_ids {
            self.write_document(id, None, None, w, c);
        }
        if saved_count == 0 && untitled_count == 1 {
            self.activate(untitled_indices[0], w, c);
            self.save(true, None, w, c);
            return;
        }
        if saved_count > 0 || untitled_count > 0 {
            self.notice = Some(
                crate::i18n::t(self.prefs.language).save_all_notice(saved_count, untitled_count),
            );
        }
        self.focus_writer(w, c);
        c.notify();
    }
    pub(super) fn write_document(
        &mut self,
        id: usize,
        path: Option<PathBuf>,
        close: Option<bool>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.write_document_inner(id, path, close, false, w, c);
    }
    pub(super) fn write_document_inner(
        &mut self,
        id: usize,
        path: Option<PathBuf>,
        close: Option<bool>,
        is_autosave: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(index) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        if index >= self.tabs.len() {
            return;
        }
        if self.tabs[index].saving {
            return;
        }
        self.tabs[index].saving = true;
        self.tabs[index]
            .writer
            .update(c, |writer, _| writer.flush_prose_to_editor());
        c.notify();
        let snapshot = self.tabs[index].writer.read(c).editor.snapshot();
        let snapshot_rev = snapshot.revision;
        let file = self.tabs[index].file.clone();
        let payload: Arc<str> = self
            .prefs
            .line_ending
            .resolve_for_save(snapshot.source.clone(), file.is_none());
        let normalized_line_endings = payload.as_ref() != snapshot.source.as_ref();
        let err_no_path = crate::i18n::t(self.prefs.language).err_no_save_path;
        let worker = c.background_executor().spawn(async move {
            if let Some(path) = path {
                storage::save_as(&path, payload)
            } else if let Some(existing) = file {
                storage::save(&existing, payload)
            } else {
                Err(std::io::Error::other(err_no_path))
            }
        });
        c.spawn_in(w, async move |this, c| {
            let result = worker.await;
            let _ = this.update_in(c, |s, w, c| {
                let Some(index) = s.tabs.iter().position(|t| t.id == id) else {
                    return;
                };
                s.tabs[index].saving = false;
                match result {
                    Ok(file) => {
                        if normalized_line_endings {
                            s.tabs[index].writer.update(c, |writer, _| {
                                if writer.editor.document.revision() == snapshot_rev {
                                    let (start, old_end, new_end) = crate::document::changed_span(
                                        writer.editor.document.source(),
                                        &file.source,
                                    );
                                    writer.editor.cancel_composition();
                                    let _ = writer
                                        .editor
                                        .document
                                        .replace(start..old_end, &file.source[start..new_end]);
                                    writer.editor.reproject();
                                    writer.sync_line_endings_from_source();
                                }
                            });
                        }
                        let prev_path = s.tabs[index].path.clone();
                        s.tabs[index].saved = file.source.clone();
                        let saved_name = file
                            .path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned();
                        s.tabs[index].name = saved_name.clone();
                        s.tabs[index].file = Some(file);
                        s.tabs[index].path = s.tabs[index].file.as_ref().map(|f| f.path.clone());
                        let base = s.tabs[index]
                            .path
                            .as_ref()
                            .and_then(|p| p.parent().map(PathBuf::from));
                        s.tabs[index]
                            .writer
                            .update(c, |writer, _| writer.base_dir = base);
                        s.tabs[index].recovered = false;
                        s.tabs[index].conflict = false;
                        s.tabs[index].external_disk_change = None;
                        s.tabs[index].external_last_meta = None;
                        s.tabs[index].autosave_failed_rev = None;
                        if let Some(path) = s.tabs[index].path.clone() {
                            s.remember(&path, c);
                            s.sync_ai_session_bound_doc_on_save(
                                id,
                                prev_path.as_deref(),
                                &path,
                                &saved_name,
                                false,
                                c,
                            );
                            if let Some(dir) = s.folder.clone() {
                                let saved_key =
                                    crate::desktop::recent_path_key(&path.to_string_lossy());
                                let mut root_key =
                                    crate::desktop::recent_path_key(&dir.to_string_lossy());
                                if !root_key.ends_with(std::path::MAIN_SEPARATOR) {
                                    root_key.push(std::path::MAIN_SEPARATOR);
                                }
                                if saved_key.starts_with(&root_key) {
                                    let already_listed = s.files.iter().any(|f| {
                                        !f.directory
                                            && crate::desktop::recent_path_key(
                                                &f.path.to_string_lossy(),
                                            ) == saved_key
                                    });
                                    if !already_listed || prev_path.as_ref() != Some(&path) {
                                        s.load_folder_quiet(dir, w, c);
                                    }
                                }
                            }
                        }
                        s.session_changed();
                        if let Some(all) = close {
                            if !s.tabs[index].dirty(c) {
                                s.discard_close(index, all, w, c);
                            } else {
                                s.show_panel(Panel::Close { index, window: all }, w, c);
                            }
                        }
                        if s.save_and_exit {
                            s.save_next_and_quit(w, c);
                        }
                    }
                    Err(error) => {
                        s.save_and_exit = false;
                        s.quit_after_close = false;
                        let msg =
                            crate::i18n::t(s.prefs.language).save_failed_error(&error.to_string());
                        if is_autosave {
                            s.tabs[index].autosave_failed_rev = Some(snapshot_rev);
                            s.notice = Some(msg);
                        } else {
                            s.tabs[index].autosave_failed_rev = None;
                            s.show_panel(Panel::Error(msg), w, c);
                        }
                    }
                }
                c.notify();
            });
        })
        .detach();
    }
    pub(in crate::desktop) fn visible_folder_file_indices(&self, cx: &App) -> Vec<usize> {
        let query = self.folder_filter.read(cx).value().trim().to_lowercase();
        let mut out = Vec::new();
        for (index, file) in self.files.iter().enumerate() {
            if !query.is_empty() {
                let rel = self
                    .folder
                    .as_ref()
                    .and_then(|root| file.path.strip_prefix(root).ok())
                    .unwrap_or(&file.path);
                if !rel.to_string_lossy().to_lowercase().contains(&query) {
                    continue;
                }
            }
            if query.is_empty()
                && self
                    .collapsed
                    .iter()
                    .any(|dir| dir != &file.path && file.path.starts_with(dir))
            {
                continue;
            }
            out.push(index);
        }
        out
    }

    pub(in crate::desktop) fn handle_file_tree_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        #[cfg(target_os = "macos")]
        let is_copy_shortcut = key.eq_ignore_ascii_case("c")
            && mods.platform
            && !mods.control
            && !mods.alt
            && !mods.shift;
        #[cfg(not(target_os = "macos"))]
        let is_copy_shortcut = key.eq_ignore_ascii_case("c")
            && mods.control
            && !mods.platform
            && !mods.alt
            && !mods.shift;

        if is_copy_shortcut {
            c.stop_propagation();
            let visible = self.visible_folder_file_indices(c);
            if let Some(pos) = self.file_tree_cursor
                && let Some(&file_idx) = visible.get(pos)
                && let Some(file) = self.files.get(file_idx)
                && !file.directory
            {
                self.copy_file_to_clipboard(file.path.clone(), c);
            } else {
                self.copy_active_file_to_clipboard(c);
            }
            return;
        }

        let visible = self.visible_folder_file_indices(c);
        if visible.is_empty() {
            return;
        }
        match key {
            "down" => {
                let next = match self.file_tree_cursor {
                    Some(cur) => (cur + 1).min(visible.len() - 1),
                    None => 0,
                };
                self.file_tree_cursor = Some(next);
                c.stop_propagation();
                c.notify();
            }
            "up" => {
                let next = match self.file_tree_cursor {
                    Some(cur) => cur.saturating_sub(1),
                    None => visible.len() - 1,
                };
                self.file_tree_cursor = Some(next);
                c.stop_propagation();
                c.notify();
            }
            "right" => {
                if let Some(pos) = self.file_tree_cursor
                    && let Some(&file_idx) = visible.get(pos)
                    && let Some(file) = self.files.get(file_idx)
                    && file.directory
                    && self.collapsed.remove(&file.path)
                {
                    c.stop_propagation();
                    c.notify();
                }
            }
            "left" => {
                if let Some(pos) = self.file_tree_cursor
                    && let Some(&file_idx) = visible.get(pos)
                    && let Some(file) = self.files.get(file_idx)
                    && file.directory
                    && self.collapsed.insert(file.path.clone())
                {
                    c.stop_propagation();
                    c.notify();
                }
            }
            "enter" | "space" => {
                if let Some(pos) = self.file_tree_cursor
                    && let Some(&file_idx) = visible.get(pos)
                    && let Some(file) = self.files.get(file_idx).cloned()
                {
                    c.stop_propagation();
                    if file.directory {
                        if !self.collapsed.remove(&file.path) {
                            self.collapsed.insert(file.path);
                        }
                        c.notify();
                    } else {
                        self.open_path(file.path, w, c);
                    }
                }
            }
            _ => {}
        }
    }
    pub(in crate::desktop) fn open_new_file(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            self.new_document(w, c);
            return;
        };
        self.open_new_file_in(folder, w, c);
    }
    pub(in crate::desktop) fn open_new_file_in(
        &mut self,
        parent: PathBuf,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.cancel_input(w, c);
        self.entry_error = None;
        self.new_file_name
            .update(c, |input, c| input.set_value("", w, c));
        self.panel = Some(Panel::NewFile(parent));
        w.focus(&self.new_file_name.focus_handle(c), c);
        c.notify();
    }
    pub(in crate::desktop) fn open_document_menu(
        &mut self,
        id: usize,
        pos: Point<Pixels>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.cancel_input(w, c);
        self.panel_anchor = pos;
        self.panel_epoch = self.panel_epoch.wrapping_add(1);
        self.panel_highlight = None;
        self.panel = Some(Panel::Document(id));
        w.focus(&self.panel_focus, c);
        c.notify();
    }
    pub(in crate::desktop) fn open_sidebar_menu(
        &mut self,
        path: PathBuf,
        directory: bool,
        pos: Point<Pixels>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.cancel_input(w, c);
        self.panel_anchor = pos;
        self.panel_epoch = self.panel_epoch.wrapping_add(1);
        self.panel_highlight = None;
        self.panel = Some(Panel::SidebarFile { path, directory });
        w.focus(&self.panel_focus, c);
        c.notify();
    }
    pub(in crate::desktop) fn open_new_folder(
        &mut self,
        parent: PathBuf,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.entry_error = None;
        self.new_file_name
            .update(c, |input, c| input.set_value("", w, c));
        self.panel = Some(Panel::NewFolder(parent));
        w.focus(&self.new_file_name.focus_handle(c), c);
        c.notify();
    }
    pub(in crate::desktop) fn confirm_new_folder(
        &mut self,
        parent: PathBuf,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let raw = self.new_file_name.read(c).value().trim().to_owned();
        let t = crate::i18n::t(self.prefs.language);
        if raw.is_empty()
            || raw == "."
            || raw == ".."
            || raw.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        {
            self.entry_error = Some(t.err_invalid_folder_name.into());
            c.notify();
            return;
        }
        let target = parent.join(&raw);
        if target.exists() {
            self.entry_error = Some(t.err_folder_exists.into());
            c.notify();
            return;
        }
        match std::fs::create_dir(&target) {
            Ok(()) => {
                self.collapsed.remove(&parent);
                self.panel = None;
                self.entry_error = None;
                self.notice = Some(t.folder_created(&raw));
                if let Some(root) = self.folder.clone() {
                    self.load_folder(root, w, c);
                }
                self.focus_writer(w, c);
            }
            Err(err) => {
                self.entry_error = Some(t.folder_create_failed(&err.to_string()));
                c.notify();
            }
        }
    }
    fn rebind_document_path(
        &mut self,
        old_path: &std::path::Path,
        new_path: &std::path::Path,
        final_name: &str,
        c: &mut Context<Self>,
    ) {
        let old_key = crate::desktop::recent_path_key(&old_path.to_string_lossy());
        let old_prefix = format!("{}/", old_key.trim_end_matches('/'));
        let mut renamed_tab_id = None;
        for tab in &mut self.tabs {
            let Some(cur_path) = tab.path.clone() else {
                continue;
            };
            let cur_key = crate::desktop::recent_path_key(&cur_path.to_string_lossy());
            if cur_key == old_key {
                renamed_tab_id = Some(tab.id);
                tab.path = Some(new_path.to_owned());
                tab.name = final_name.to_owned();
                if let Some(f) = &mut tab.file {
                    f.path = new_path.to_owned();
                }
                let base = new_path.parent().map(PathBuf::from);
                tab.writer.update(c, |wr, _| wr.base_dir = base);
            } else if cur_key.starts_with(&old_prefix) {
                let updated = if let Ok(rel) = cur_path.strip_prefix(old_path) {
                    new_path.join(rel)
                } else {
                    let clean_cur =
                        crate::desktop::normalize_recent_path(&cur_path.to_string_lossy());
                    let rel = clean_cur
                        .get(old_prefix.len()..)
                        .unwrap_or(&cur_key[old_prefix.len()..]);
                    new_path.join(rel)
                };
                tab.path = Some(updated.clone());
                if let Some(f) = &mut tab.file {
                    f.path = updated.clone();
                }
                let base = updated.parent().map(PathBuf::from);
                tab.writer.update(c, |wr, _| wr.base_dir = base);
            }
        }
        self.rename_recent(old_path, new_path, c);
        self.rename_recent_folder(old_path, new_path, c);
        self.sync_ai_session_bound_doc_on_save(
            renamed_tab_id.unwrap_or(usize::MAX),
            Some(old_path),
            new_path,
            final_name,
            true,
            c,
        );
    }

    pub(in crate::desktop) fn move_tree_document(
        &mut self,
        source: &std::path::Path,
        folder: &std::path::Path,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(root) = self.folder.clone() else {
            return;
        };
        if self.ephemeral
            || self.loading
            || source.parent() == Some(folder)
            || !self.files.iter().any(|f| !f.directory && f.path == source)
            || (folder != root && !self.files.iter().any(|f| f.directory && f.path == folder))
        {
            return;
        }
        let Some(name) = source.file_name() else {
            return;
        };
        let key = |p: &std::path::Path| crate::desktop::recent_path_key(&p.to_string_lossy());
        let old_key = key(source);
        let new_key = key(&folder.join(name));
        let t = crate::i18n::t(self.prefs.language);
        if self
            .tabs
            .iter()
            .any(|tab| tab.path.as_deref().is_some_and(|p| key(p) == new_key))
        {
            self.notice = Some(t.move_failed(t.err_target_exists));
            c.notify();
            return;
        }
        let tab = self
            .tabs
            .iter_mut()
            .find(|tab| tab.path.as_deref().is_some_and(|p| key(p) == old_key));
        if tab.as_ref().is_some_and(|tab| tab.saving) {
            self.notice = Some(t.status_saving.into());
            c.notify();
            return;
        }
        // Interlock with autosave, close and the external change watcher.
        let id = tab.map(|tab| {
            tab.saving = true;
            tab.id
        });
        let old = source.to_owned();
        let dest = folder.to_owned();
        let generation = self.folder_generation;
        let worker = c.background_executor().spawn(async move {
            let result = storage::move_document(&root, &old, &dest);
            (old, dest, result)
        });
        c.spawn_in(w, async move |this, c| {
            let (old, dest, result) = worker.await;
            let _ = this.update_in(c, |s, w, c| {
                if let Some(tab) = s.tabs.iter_mut().find(|tab| Some(tab.id) == id) {
                    tab.saving = false;
                }
                match result {
                    Ok(path) => {
                        let name = path.file_name().unwrap().to_string_lossy();
                        s.rebind_document_path(&old, &path, &name, c);
                        if generation == s.folder_generation
                            && let Some(root) = s.folder.clone()
                        {
                            s.file_tree_cursor = None;
                            s.sec_folder_collapsed = false;
                            s.load_folder_inner(root, false, Some(dest), w, c);
                        }
                        s.session_changed();
                    }
                    Err(error) => {
                        let t = crate::i18n::t(s.prefs.language);
                        s.notice = Some(if error.kind() == std::io::ErrorKind::AlreadyExists {
                            t.move_failed(t.err_target_exists)
                        } else {
                            t.move_failed(&error.to_string())
                        });
                    }
                }
                c.notify();
            });
        })
        .detach();
    }

    pub(in crate::desktop) fn open_rename_file(
        &mut self,
        path: PathBuf,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let current = if !path.is_dir() && path.extension().is_some() {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        } else {
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        };
        self.entry_error = None;
        self.new_file_name
            .update(c, |input, c| input.set_value(&current, w, c));
        self.panel = Some(Panel::RenameFile(path));
        w.focus(&self.new_file_name.focus_handle(c), c);
        c.notify();
    }
    pub(in crate::desktop) fn confirm_rename_file(
        &mut self,
        old_path: PathBuf,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let t = crate::i18n::t(self.prefs.language);
        let raw = self.new_file_name.read(c).value().trim().to_owned();
        if raw.is_empty() || raw.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
            self.entry_error = Some(t.err_invalid_name.into());
            c.notify();
            return;
        }
        let Some(parent) = old_path.parent() else {
            return;
        };
        let final_name = if !old_path.is_dir()
            && let Some(ext) = old_path.extension().and_then(|e| e.to_str())
        {
            let suffix = format!(".{ext}");
            let stem = if raw
                .to_ascii_lowercase()
                .ends_with(&suffix.to_ascii_lowercase())
                && raw.len() > suffix.len()
            {
                &raw[..raw.len() - suffix.len()]
            } else {
                raw.as_str()
            };
            let stem = stem.trim();
            if stem.is_empty() {
                self.entry_error = Some(t.err_invalid_name.into());
                c.notify();
                return;
            }
            format!("{stem}.{ext}")
        } else {
            raw
        };
        let new_path = parent.join(&final_name);
        if new_path == old_path {
            self.dismiss(w, c);
            return;
        }
        let old_key = crate::desktop::recent_path_key(&old_path.to_string_lossy());
        let sep = std::path::MAIN_SEPARATOR;
        let old_prefix = format!("{}{sep}", old_key.trim_end_matches(sep));
        if self.tabs.iter().any(|tab| {
            tab.saving
                && tab.path.as_ref().is_some_and(|p| {
                    let k = crate::desktop::recent_path_key(&p.to_string_lossy());
                    k == old_key || k.starts_with(&old_prefix)
                })
        }) {
            self.entry_error = Some(t.notice_saving_wait_close.into());
            c.notify();
            return;
        }
        let is_case_only_rename = old_path
            .to_string_lossy()
            .eq_ignore_ascii_case(&new_path.to_string_lossy());
        let old_c = old_path.clone();
        let new_c = new_path.clone();
        let err_exists = t.err_target_exists;
        let worker = c.background_executor().spawn(async move {
            if !is_case_only_rename && new_c.try_exists()? {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    err_exists,
                ));
            }
            if !is_case_only_rename && old_c.is_file() {
                match std::fs::hard_link(&old_c, &new_c) {
                    Ok(()) => return std::fs::remove_file(&old_c),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::AlreadyExists,
                            err_exists,
                        ));
                    }
                    Err(_) => {
                        // Cross-device or filesystem without hard links: re-check then rename.
                        if new_c.try_exists()? {
                            return Err(std::io::Error::new(
                                std::io::ErrorKind::AlreadyExists,
                                err_exists,
                            ));
                        }
                    }
                }
            }
            std::fs::rename(&old_c, &new_c)
        });
        c.spawn_in(w, async move |this, c| {
            let result = worker.await;
            let _ = this.update_in(c, |s, w, c| match result {
                Ok(()) => {
                    s.rebind_document_path(&old_path, &new_path, &final_name, c);
                    s.panel = None;
                    s.entry_error = None;
                    s.notice = Some(crate::i18n::t(s.prefs.language).renamed_to(&final_name));
                    if let Some(dir) = s.folder.clone() {
                        s.load_folder_quiet(dir, w, c);
                    }
                    s.session_changed();
                    s.focus_writer(w, c);
                    c.notify();
                }
                Err(error) => {
                    s.entry_error =
                        Some(crate::i18n::t(s.prefs.language).rename_failed(&error.to_string()));
                    c.notify();
                }
            });
        })
        .detach();
    }
    pub(in crate::desktop) fn open_custom_themes_folder(&mut self, cx: &mut Context<Self>) {
        let t = crate::i18n::t(self.prefs.language);
        if self.ephemeral {
            self.notice = Some(t.notice_preview_no_themes_dir.into());
            cx.notify();
            return;
        }
        let Some(dir) = crate::preferences::themes_dir() else {
            self.notice = Some(t.notice_no_config_dir.into());
            cx.notify();
            return;
        };
        if let Err(err) = std::fs::create_dir_all(&dir) {
            self.notice = Some(t.create_themes_dir_failed(&err.to_string()));
            cx.notify();
            return;
        }
        let sample = dir.join("nord-paper.toml.example");
        if !sample.exists() {
            let template = r##"# Rename this file to `nord-paper.toml` and restart MarkVerse to load it.
id = "nord-paper"
name = "北欧纸"
name_en = "Nord Paper"

[light]
paper = "#f7f9fc"
rail = "#ecf0f6"
ink = "#2e3440"
accent = "#5e81ac"

[dark]
paper = "#2e3440"
rail = "#252a34"
ink = "#eceff4"
accent = "#88c0d0"
"##;
            let _ = std::fs::write(&sample, template);
        }
        self.reveal_in_file_manager(&dir);
    }

    pub(in crate::desktop) fn reveal_in_file_manager(&self, path: &std::path::Path) {
        let is_dir = path.is_dir();
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt as _;
            let clean = crate::storage::display_path(path).replace('/', "\\");
            if is_dir {
                let _ = std::process::Command::new("explorer").arg(&clean).spawn();
            } else {
                let _ = std::process::Command::new("explorer")
                    .raw_arg(format!("/select,\"{clean}\""))
                    .spawn();
            }
        }
        #[cfg(target_os = "macos")]
        {
            let display = crate::storage::display_path(path);
            if is_dir {
                let _ = std::process::Command::new("open").arg(&display).spawn();
            } else {
                let _ = std::process::Command::new("open")
                    .args(["-R", &display])
                    .spawn();
            }
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            let target = if is_dir {
                path
            } else {
                path.parent().unwrap_or(path)
            };
            let _ = std::process::Command::new("xdg-open").arg(target).spawn();
        }
    }

    /// Copy a local file onto the OS native file clipboard (`CF_HDROP` on Windows,
    /// `NSPasteboard` file URL on macOS, `text/uri-list` on Linux) so users can paste
    /// the file directly into WeChat, DingTalk, Feishu, Slack, Finder, or Explorer.
    pub(in crate::desktop) fn copy_file_to_clipboard(
        &mut self,
        path: PathBuf,
        c: &mut Context<Self>,
    ) {
        let worker = c
            .background_executor()
            .spawn(async move { write_os_file_clipboard(&path) });
        c.spawn(async move |this, cx| {
            let res = worker.await;
            let _ = this.update(cx, |s, c| {
                let t = crate::i18n::t(s.prefs.language);
                s.notice = Some(match res {
                    Ok(()) => t.notice_copied_file.into(),
                    Err(err) => t.notice_copy_file_failed(&err),
                });
                c.notify();
            });
        })
        .detach();
    }

    /// Copy the currently active saved document file to the OS file clipboard.
    pub(in crate::desktop) fn copy_active_file_to_clipboard(&mut self, c: &mut Context<Self>) {
        let Some(path) = self.active_tab().and_then(|t| t.path.clone()) else {
            self.notice = Some(
                crate::i18n::t(self.prefs.language)
                    .notice_save_before_copy_file
                    .into(),
            );
            c.notify();
            return;
        };
        self.copy_file_to_clipboard(path, c);
    }

    pub(in crate::desktop) fn confirm_delete_file(
        &mut self,
        path: PathBuf,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.tabs.iter().any(|t| {
            t.saving
                && t.path
                    .as_deref()
                    .is_some_and(|p| path_matches_target(p, &path))
        }) {
            self.notice = Some(
                crate::i18n::t(self.prefs.language)
                    .notice_saving_wait_close
                    .into(),
            );
            c.notify();
            return;
        }
        let target = path.clone();
        let worker = c
            .background_executor()
            .spawn(async move { storage::move_to_trash(&target) });
        c.spawn_in(w, async move |this, c| {
            let result = worker.await;
            let _ = this.update_in(c, |s, w, c| match result {
                Ok(()) => {
                    let mut clean_to_close = Vec::new();
                    let mut kept_dirty_draft = false;
                    for (idx, tab) in s.tabs.iter_mut().enumerate() {
                        match classify_delete_disposition(tab.path.as_deref(), &path, tab.dirty(c))
                        {
                            DeleteTabDisposition::Keep => {}
                            DeleteTabDisposition::DetachToConflictDraft => {
                                // Never discard unsaved user edits when trashing the backing file/folder:
                                // detach the tab as a conflict draft so the user can still Save As.
                                tab.file = None;
                                tab.path = None;
                                tab.conflict = true;
                                kept_dirty_draft = true;
                            }
                            DeleteTabDisposition::Close => {
                                clean_to_close.push(idx);
                            }
                        }
                    }
                    for idx in clean_to_close.into_iter().rev() {
                        s.discard_close(idx, false, w, c);
                    }
                    s.forget_recent(&path, c);
                    s.forget_recent_folder_tree(&path, c);
                    s.panel = None;
                    let fname = path.file_name().unwrap_or_default().to_string_lossy();
                    let t = crate::i18n::t(s.prefs.language);
                    s.notice = Some(if kept_dirty_draft {
                        t.deleted_file_kept_draft(&fname)
                    } else {
                        t.deleted_file(&fname)
                    });
                    if let Some(dir) = s.folder.clone() {
                        s.load_folder_quiet(dir, w, c);
                    }
                    c.notify();
                }
                Err(error) => {
                    s.show_panel(
                        Panel::Error(
                            crate::i18n::t(s.prefs.language).delete_file_failed(&error.to_string()),
                        ),
                        w,
                        c,
                    );
                }
            });
        })
        .detach();
    }
    pub(in crate::desktop) fn create_folder_file(
        &mut self,
        parent: PathBuf,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let raw = self.new_file_name.read(c).value().trim().to_owned();
        if raw.is_empty() || raw.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
            self.entry_error = Some(
                crate::i18n::t(self.prefs.language)
                    .err_invalid_file_name
                    .into(),
            );
            c.notify();
            return;
        }
        let filename = if raw.ends_with(".md") || raw.ends_with(".markdown") {
            raw
        } else {
            format!("{raw}.md")
        };
        let target = parent.join(&filename);
        let initial: Arc<str> = Arc::from("");
        let worker = c
            .background_executor()
            .spawn(async move { storage::create(&target, initial) });
        c.spawn_in(w, async move |this, c| {
            let result = worker.await;
            let _ = this.update_in(c, |s, w, c| match result {
                Ok(snapshot) => {
                    s.panel = None;
                    s.entry_error = None;
                    let name = snapshot
                        .path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    let source = snapshot.source.to_string();
                    s.remember(&snapshot.path, c);
                    s.add_tab(name, source, Some(snapshot), w, c);
                    if let Some(dir) = s.folder.clone() {
                        s.load_folder(dir, w, c);
                    }
                }
                Err(error) => {
                    s.entry_error = Some(
                        crate::i18n::t(s.prefs.language).create_file_failed(&error.to_string()),
                    );
                    c.notify();
                }
            });
        })
        .detach();
    }
    pub(in crate::desktop) fn open_link_target(
        &mut self,
        target: &str,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let trimmed = target.trim();
        if trimmed.is_empty() {
            return;
        }
        // External web / mailto links open in the OS default browser.
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("http://")
            || lower.starts_with("https://")
            || lower.starts_with("mailto:")
        {
            c.open_url(trimmed);
            return;
        }
        // 0. Same-document footnote jump (`^id` from `[^id]`)
        if let Some(fn_id) = trimmed.strip_prefix('^') {
            if let Some(writer) = self.active_writer()
                && let Some(pos) = writer.read(c).prose.find_footnote_definition(fn_id)
            {
                writer.update(c, |writer, c| writer.jump_to_heading(pos, w, c));
                self.reveal_toc_heading(pos, c);
                self.focus_writer(w, c);
                c.notify();
            } else {
                self.notice = Some(crate::i18n::t(self.prefs.language).footnote_not_found(fn_id));
                c.notify();
            }
            return;
        }
        // 1. Same-document heading jump (`#Heading` or `[[#Heading]]`)
        if let Some(heading_query) = trimmed.strip_prefix('#') {
            let hit = self.active_writer().and_then(|writer| {
                let headings = writer.read(c).prose.headings();
                crate::markdown::resolve_heading_anchor(&headings, heading_query)
            });
            if let Some(pos) = hit
                && let Some(writer) = self.active_writer()
            {
                writer.update(c, |writer, c| writer.jump_to_heading(pos, w, c));
                self.reveal_toc_heading(pos, c);
                self.focus_writer(w, c);
                c.notify();
            } else {
                self.notice =
                    Some(crate::i18n::t(self.prefs.language).heading_not_found(heading_query));
                c.notify();
            }
            return;
        }
        // 2. Local Markdown file or Obsidian `[[page]]` / `[[page#heading]]`
        let file_part = trimmed.split('#').next().unwrap_or(trimmed).trim();
        let file_part = file_part.split('?').next().unwrap_or(file_part).trim();
        if file_part.is_empty() {
            return;
        }
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(base_dir) = self
            .active_tab()
            .and_then(|tab| tab.path.as_ref())
            .and_then(|p| p.parent())
        {
            candidates.push(storage::join_relative_path(
                base_dir,
                std::path::Path::new(file_part),
            ));
            if !file_part.ends_with(".md") && !file_part.ends_with(".markdown") {
                candidates.push(storage::join_relative_path(
                    base_dir,
                    std::path::Path::new(&format!("{file_part}.md")),
                ));
            }
        }
        if let Some(folder) = &self.folder {
            candidates.push(storage::join_relative_path(
                folder,
                std::path::Path::new(file_part),
            ));
            if !file_part.ends_with(".md") && !file_part.ends_with(".markdown") {
                candidates.push(storage::join_relative_path(
                    folder,
                    std::path::Path::new(&format!("{file_part}.md")),
                ));
            }
        }
        let mut resolved = candidates.into_iter().find(|p| p.is_file());
        if resolved.is_none() {
            let want_lower = file_part
                .trim_end_matches(".md")
                .trim_end_matches(".markdown")
                .to_lowercase();
            resolved = self
                .files
                .iter()
                .filter(|e| !e.directory)
                .find(|e| {
                    let stem = e
                        .path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase();
                    let rel = self
                        .folder
                        .as_ref()
                        .and_then(|root| e.path.strip_prefix(root).ok())
                        .map(|p| p.to_string_lossy().replace('\\', "/").to_lowercase())
                        .unwrap_or_else(|| e.name.to_lowercase());
                    stem == want_lower || rel == want_lower || rel == format!("{want_lower}.md")
                })
                .map(|e| e.path.clone());
        }
        if let Some(path) = resolved {
            self.open_path(path, w, c);
        } else {
            self.notice = Some(crate::i18n::t(self.prefs.language).target_doc_not_found(file_part));
            c.notify();
        }
    }
    pub(in crate::desktop) fn keep_current_over_external(
        &mut self,
        id: usize,
        c: &mut Context<Self>,
    ) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id)
            && let Some(fresh) = tab.external_disk_change.take()
        {
            tab.saved = fresh.source.clone();
            tab.file = Some(fresh);
            tab.conflict = false;
            tab.autosave_failed_rev = None;
            self.session_changed();
            c.notify();
        }
    }
    pub(super) fn start_external_file_watcher(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let mut last_notice_seen: Option<(String, std::time::Instant)> = None;
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(2500))
                    .await;
                // Auto-dismiss transient toasts (~2.5s for info/success, ~5s for errors)
                // and run optional idle autosave for named, clean-conflict dirty tabs.
                let _ = this.update_in(cx, |s, _w, c| {
                    match s.notice.as_deref() {
                        Some(msg) => {
                            let is_error = notice_looks_like_error(msg);
                            let ttl = if is_error {
                                std::time::Duration::from_secs(5)
                            } else {
                                std::time::Duration::from_millis(2400)
                            };
                            match &last_notice_seen {
                                Some((prev, since)) if prev == msg && since.elapsed() >= ttl => {
                                    s.notice = None;
                                    last_notice_seen = None;
                                    c.notify();
                                }
                                Some((prev, _)) if prev == msg => {}
                                _ => {
                                    last_notice_seen =
                                        Some((msg.to_owned(), std::time::Instant::now()));
                                }
                            }
                        }
                        None => {
                            last_notice_seen = None;
                        }
                    }
                    // Idle autosave runs in the 250ms `_checkpoint` loop for crisp ~1.2s responsiveness.
                });
                type WatchTarget = (
                    usize,
                    PathBuf,
                    Arc<str>,
                    u64,
                    Option<(Option<std::time::SystemTime>, u64)>,
                );
                let targets: Vec<WatchTarget> = match this.read_with(cx, |s, c| {
                    s.tabs
                        .iter()
                        .filter_map(|t| {
                            if t.saving {
                                return None;
                            }
                            let file = t.file.as_ref()?;
                            let rev = t.writer.read(c).editor.document.revision();
                            Some((
                                t.id,
                                file.path.clone(),
                                file.source.clone(),
                                rev,
                                t.external_last_meta,
                            ))
                        })
                        .collect()
                }) {
                    Ok(v) => v,
                    Err(_) => break,
                };
                if targets.is_empty() {
                    continue;
                }
                let changed = cx
                    .background_executor()
                    .spawn(async move {
                        let mut updates = Vec::new();
                        for (id, path, last_disk, rev, last_meta) in targets {
                            let Ok(meta) = std::fs::metadata(&path) else {
                                continue;
                            };
                            let cur_meta = (meta.modified().ok(), meta.len());
                            if last_meta == Some(cur_meta) {
                                continue;
                            }
                            if let Ok(fresh) = storage::open(&path) {
                                let disk_changed = fresh.source != last_disk;
                                updates.push((
                                    id,
                                    path,
                                    cur_meta,
                                    if disk_changed { Some(fresh) } else { None },
                                    last_disk,
                                    rev,
                                ));
                            }
                        }
                        updates
                    })
                    .await;
                if changed.is_empty() {
                    continue;
                }
                let ok = this.update_in(cx, |s, w, c| {
                    let mut should_notify = false;
                    for (id, path, cur_meta, fresh_opt, last_disk, rev) in changed {
                        let Some(idx) = s.tabs.iter().position(|t| t.id == id) else {
                            continue;
                        };
                        if s.tabs[idx].saving {
                            continue;
                        }
                        // Reject stale disk reads if a save finished while the
                        // watcher worker was reading the previous disk bytes.
                        if !s.tabs[idx]
                            .file
                            .as_ref()
                            .is_some_and(|f| f.path == path && f.source == last_disk)
                        {
                            continue;
                        }
                        s.tabs[idx].external_last_meta = Some(cur_meta);
                        let Some(fresh) = fresh_opt else {
                            continue;
                        };
                        let cur_rev = s.tabs[idx].writer.read(c).editor.document.revision();
                        if s.prefs.external_change_policy
                            == preferences::ExternalChangePolicy::AutoReload
                            && !s.tabs[idx].dirty(c)
                            && cur_rev == rev
                        {
                            let name = s.tabs[idx].name.clone();
                            s.tabs[idx].writer.update(c, |writer, c| {
                                writer.cancel_composition(w, c);
                                let saved_scroll = writer.scroll.offset();
                                let (start, old_end, new_end) = crate::document::changed_span(
                                    writer.editor.document.source(),
                                    &fresh.source,
                                );
                                let _ = writer
                                    .editor
                                    .document
                                    .replace(start..old_end, &fresh.source[start..new_end]);
                                writer.editor.reproject();
                                writer.replace_prose_from_source();
                                writer.changed(w, c);
                                writer.reveal = false;
                                writer.scroll_anim = None;
                                writer.scroll.set_offset(saved_scroll);
                            });
                            s.tabs[idx].saved = fresh.source.clone();
                            s.tabs[idx].file = Some(fresh);
                            s.tabs[idx].conflict = false;
                            s.tabs[idx].external_disk_change = None;
                            s.notice =
                                Some(crate::i18n::t(s.prefs.language).external_synced(&name));
                            should_notify = true;
                        } else {
                            s.tabs[idx].conflict = true;
                            let already_prompting = s.tabs[idx]
                                .external_disk_change
                                .as_ref()
                                .is_some_and(|d| d.source == fresh.source);
                            if !already_prompting {
                                let name = s.tabs[idx].name.clone();
                                s.tabs[idx].external_disk_change = Some(fresh);
                                s.notice = Some(
                                    crate::i18n::t(s.prefs.language)
                                        .external_modified_notice(&name),
                                );
                                should_notify = true;
                            }
                        }
                    }
                    if should_notify {
                        c.notify();
                    }
                });
                if ok.is_err() {
                    break;
                }
            }
        })
        .detach();
    }
}

/// Write a local file onto the OS native file clipboard so it can be pasted directly
/// into WeChat, DingTalk, Feishu, Slack, Finder, or Windows Explorer.
fn write_os_file_clipboard(path: &std::path::Path) -> Result<(), String> {
    if !path.exists() {
        return Err("File not found on disk".into());
    }
    #[cfg(target_os = "windows")]
    {
        markverse_win_jumplist::copy_file_to_clipboard(path)
    }
    #[cfg(target_os = "macos")]
    {
        let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let output = std::process::Command::new("osascript")
            .args([
                "-e",
                "on run argv",
                "-e",
                "set the clipboard to (POSIX file (item 1 of argv))",
                "-e",
                "end run",
                "--",
            ])
            .arg(&resolved)
            .output()
            .map_err(|e| format!("osascript failed: {e}"))?;
        if output.status.success() {
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            Err(if stderr.is_empty() {
                "osascript exited with error".into()
            } else {
                stderr
            })
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        use std::io::Write as _;
        let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let uri = url::Url::from_file_path(&resolved)
            .map(|u| u.to_string())
            .map_err(|_| "Invalid file path for file:// URI".to_owned())?;
        let payload = format!("{uri}\r\n");

        let try_tool = |cmd: &str, args: &[&str]| -> Result<(), String> {
            let mut child = std::process::Command::new(cmd)
                .args(args)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .map_err(|e| e.to_string())?;
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(payload.as_bytes());
            }
            let status = child.wait().map_err(|e| e.to_string())?;
            if status.success() {
                Ok(())
            } else {
                Err(format!("{cmd} exited with {status}"))
            }
        };

        try_tool("wl-copy", &["--type", "text/uri-list"])
            .or_else(|_| try_tool("xclip", &["-selection", "clipboard", "-t", "text/uri-list"]))
            .map_err(|_| "Install wl-copy (Wayland) or xclip (X11) to copy files".to_owned())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DeleteTabDisposition {
    Keep,
    Close,
    DetachToConflictDraft,
}

/// Returns `true` when `tab_path` is the exact `target_path` or a descendant
/// inside `target_path` (normalized with platform separators and case rules).
pub(in crate::desktop) fn path_matches_target(
    tab_path: &std::path::Path,
    target_path: &std::path::Path,
) -> bool {
    let target_key = crate::desktop::recent_path_key(&target_path.to_string_lossy());
    if target_key.is_empty() {
        return false;
    }
    let sep = std::path::MAIN_SEPARATOR;
    let target_prefix = format!("{}{sep}", target_key.trim_end_matches(sep));
    let tab_key = crate::desktop::recent_path_key(&tab_path.to_string_lossy());
    tab_key == target_key || tab_key.starts_with(&target_prefix)
}

fn classify_delete_disposition(
    tab_path: Option<&std::path::Path>,
    target_path: &std::path::Path,
    dirty: bool,
) -> DeleteTabDisposition {
    let Some(path) = tab_path else {
        return DeleteTabDisposition::Keep;
    };
    if !path_matches_target(path, target_path) {
        return DeleteTabDisposition::Keep;
    }
    if dirty {
        DeleteTabDisposition::DetachToConflictDraft
    } else {
        DeleteTabDisposition::Close
    }
}

#[cfg(test)]
mod tests {
    use super::{DeleteTabDisposition, classify_delete_disposition};
    use std::path::Path;

    #[test]
    fn delete_protection_preserves_dirty_tabs_and_matches_folder_subpaths_safely() {
        let target_file = Path::new("/vault/notes/todo.md");
        assert_eq!(
            classify_delete_disposition(Some(target_file), target_file, false),
            DeleteTabDisposition::Close
        );
        assert_eq!(
            classify_delete_disposition(Some(target_file), target_file, true),
            DeleteTabDisposition::DetachToConflictDraft
        );
        assert_eq!(
            classify_delete_disposition(None, target_file, true),
            DeleteTabDisposition::Keep
        );

        let target_dir = Path::new("/vault/notes");
        assert_eq!(
            classify_delete_disposition(Some(Path::new("/vault/notes/sub/a.md")), target_dir, true),
            DeleteTabDisposition::DetachToConflictDraft
        );
        assert_eq!(
            classify_delete_disposition(
                Some(Path::new("/vault/notes/sub/b.md")),
                target_dir,
                false
            ),
            DeleteTabDisposition::Close
        );
        // Sibling directory sharing a string prefix must NOT be matched.
        assert_eq!(
            classify_delete_disposition(Some(Path::new("/vault/notes2/a.md")), target_dir, false),
            DeleteTabDisposition::Keep
        );

        #[cfg(target_os = "windows")]
        {
            assert!(super::path_matches_target(
                Path::new(r"C:\Vault\Notes\Sub\Doc.md"),
                Path::new("c:/vault/notes")
            ));
            assert!(!super::path_matches_target(
                Path::new(r"C:\Vault\Notes2\Doc.md"),
                Path::new(r"C:\Vault\Notes")
            ));
        }
    }
}
