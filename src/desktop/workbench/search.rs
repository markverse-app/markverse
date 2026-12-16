//! In-document search/replace, link/code entry modal, and folder-wide search.

use super::{Panel, Workbench};
use gpui_kit::*;
use std::path::PathBuf;

impl Workbench {
    pub(super) fn sync_writer_bubble_suppression(&self, suppress: bool, c: &mut Context<Self>) {
        for tab in &self.tabs {
            tab.writer.update(c, |writer, c| {
                let mut changed = false;
                if writer.suppress_bubble != suppress {
                    writer.suppress_bubble = suppress;
                    changed = true;
                }
                if !suppress
                    && (!writer.search_matches.is_empty() || writer.search_active_match.is_some())
                {
                    writer.search_matches.clear();
                    writer.search_active_match = None;
                    changed = true;
                }
                if changed {
                    c.notify();
                }
            });
        }
    }
    pub(super) fn sync_writer_search_highlights(&self, c: &mut Context<Self>) {
        let active_id = self.active_tab().map(|t| t.id);
        let active_idx = if self.search_open && !self.matches.is_empty() {
            Some(self.match_index.min(self.matches.len().saturating_sub(1)))
        } else {
            None
        };
        for tab in &self.tabs {
            let is_active = self.search_open && Some(tab.id) == active_id;
            let next_matches = if is_active {
                self.matches.clone()
            } else {
                Vec::new()
            };
            let next_active = if is_active { active_idx } else { None };
            tab.writer.update(c, |writer, c| {
                if writer.search_matches != next_matches
                    || writer.search_active_match != next_active
                {
                    writer.search_matches = next_matches;
                    writer.search_active_match = next_active;
                    c.notify();
                }
            });
        }
    }
    pub(super) fn capture_search_scope(&mut self, only_if_non_empty: bool, c: &Context<Self>) {
        let Some(entity) = self.active_writer() else {
            return;
        };
        let writer = entity.read(c);
        if writer.uses_prose_canvas() {
            let sel = writer.prose.selection();
            if !sel.empty() {
                self.prose_search_scope = Some(sel.from()..sel.to());
            } else if !only_if_non_empty {
                self.prose_search_scope = None;
            }
        } else {
            let range = writer.editor.document.selection().range();
            if !range.is_empty() || !only_if_non_empty {
                self.search_options
                    .begin(writer.editor.document.source(), range);
            }
        }
    }
    pub(in crate::desktop) fn open_search(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.cancel_input(w, c);
        if self.active_writer().is_none() {
            return;
        }
        self.capture_search_scope(false, c);
        self.search_open = true;
        self.sync_writer_bubble_suppression(true, c);
        self.find_matches(c);
        self.reveal_match(w, c);
        w.focus(&self.search.focus_handle(c), c);
        c.notify();
    }
    pub(in crate::desktop) fn open_replace(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.open_search(w, c);
        self.replace_open = true;
        c.notify();
    }
    pub(super) fn find_matches(&mut self, c: &mut Context<Self>) {
        let query = self.search.read(c).value();
        let Some(writer) = self.active_writer() else {
            self.matches.clear();
            self.match_index = 0;
            self.sync_writer_search_highlights(c);
            return;
        };
        let prose_canvas = writer.read(c).uses_prose_canvas();
        let outcome = if prose_canvas {
            let scope = if self.search_options.scoped {
                self.prose_search_scope.clone()
            } else {
                None
            };
            writer.read(c).prose.find_visual_matches_in_scope(
                &self.search_options,
                query.as_str(),
                scope,
            )
        } else {
            let source = writer.read(c).editor.document.source();
            self.search_options.reconcile(source);
            self.search_options.matches(source, query.as_str())
        };
        match outcome {
            Ok(matches) => {
                self.matches = matches;
                self.search_error = None;
            }
            Err(error) => {
                self.matches.clear();
                self.search_error = Some(error);
            }
        }
        self.match_index = self.match_index.min(self.matches.len().saturating_sub(1));
        self.sync_writer_search_highlights(c);
        c.notify();
    }
    pub(super) fn reveal_match(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if let Some(range) = self.matches.get(self.match_index).cloned()
            && let Some(writer) = self.active_writer()
        {
            writer.update(c, |writer, c| {
                if writer.uses_prose_canvas() {
                    writer.prose.set_text_selection(range.start, range.end);
                    writer.caret_placed = true;
                    writer.reveal = true;
                    c.notify();
                } else {
                    writer.select_source(range, w, c);
                }
            });
        }
    }
    pub(in crate::desktop) fn next_match(
        &mut self,
        forward: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.matches.is_empty() {
            return;
        }
        self.match_index = if forward {
            (self.match_index + 1) % self.matches.len()
        } else {
            (self.match_index + self.matches.len() - 1) % self.matches.len()
        };
        self.sync_writer_search_highlights(c);
        self.reveal_match(w, c);
        c.notify();
    }
    pub(in crate::desktop) fn replace_match(
        &mut self,
        all: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(entity) = self.active_writer() else {
            return;
        };
        if self.matches.is_empty() || entity.read(c).read_only {
            return;
        }
        let replacement = self.replace.read(c).value().to_string();
        if entity.read(c).is_prose_mode() {
            let targets: Vec<std::ops::Range<usize>> = if all {
                self.matches.clone()
            } else if let Some(r) = self.matches.get(self.match_index).cloned() {
                vec![r]
            } else {
                return;
            };
            entity.update(c, |writer, c| {
                if writer.prose.replace_visual_matches(&targets, &replacement) {
                    writer.after_prose_edit(w, c);
                }
            });
            self.find_matches(c);
            return;
        }
        let result = self.search_options.replacement(
            entity.read(c).editor.document.source(),
            self.search.read(c).value().as_str(),
            &replacement,
            (!all).then_some(self.match_index),
        );
        let (range, replacement) = match result {
            Ok(Some(edit)) => edit,
            Ok(None) => return,
            Err(error) => {
                self.search_error = Some(error);
                c.notify();
                return;
            }
        };
        entity.update(c, |writer, c| {
            writer.editor.cancel_composition();
            let _ = writer.editor.document.replace(range, &replacement);
            writer.editor.reproject();
            writer.select_source(writer.editor.document.selection().range(), w, c);
        });
        self.find_matches(c);
    }
    pub(in crate::desktop) fn toggle_search_option(
        &mut self,
        index: usize,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        match index {
            0 => self.search_options.case = !self.search_options.case,
            1 => self.search_options.words = !self.search_options.words,
            2 => self.search_options.regex = !self.search_options.regex,
            _ => {
                self.search_options.scoped = !self.search_options.scoped;
                if self.search_options.scoped {
                    self.capture_search_scope(true, c);
                }
            }
        }
        self.find_matches(c);
        self.reveal_match(w, c);
    }
    pub(in crate::desktop) fn open_link(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(entity) = self.active_writer() else {
            return;
        };
        if entity.read(c).read_only {
            return;
        }
        self.cancel_input(w, c);
        let writer = entity.read(c);
        let anchor = writer.active_link_anchor_point();
        let (range, label, url, existing) = if writer.is_prose_mode() {
            if let Some((start, end, text, href)) = writer.prose.active_link_info() {
                (start..end, text, href, true)
            } else {
                let sel = writer.prose.selection();
                let range = sel.from()..sel.to();
                let label = writer.prose.selected_text();
                (range, label, String::new(), false)
            }
        } else {
            let selection = writer.editor.document.selection();
            let mut range = selection.range();
            let mut label = writer.editor.document.source()[range.clone()].to_owned();
            let mut url = String::new();
            let mut existing = false;
            if let Some(link) = writer.editor.projection().syntax.inlines.iter().find(|i| {
                i.style.link.is_some() && i.full.start <= range.start && range.end <= i.full.end
            }) {
                range = link.full.clone();
                label = writer.editor.document.source()[link.body.clone()].to_owned();
                url = link.style.link.clone().unwrap_or_default();
                existing = true;
            }
            (range, label, url, existing)
        };
        let Some(tab_id) = self.active_tab().map(|t| t.id) else {
            return;
        };
        let panel = Panel::Link {
            tab: tab_id,
            revision: writer.editor.document.revision(),
            range,
            existing,
        };
        self.entry_label.update(c, |s, c| s.set_value(label, w, c));
        self.entry_value.update(c, |s, c| s.set_value(url, w, c));
        self.entry_error = None;
        self.show_panel(panel, w, c);
        if let Some(pt) = anchor {
            self.panel_anchor = pt;
        }
        if existing {
            w.focus(&self.entry_label.focus_handle(c), c);
        } else {
            w.focus(&self.entry_value.focus_handle(c), c);
        }
    }
    pub(in crate::desktop) fn open_code(
        &mut self,
        index: usize,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(entity) = self.active_writer() else {
            return;
        };
        let writer = entity.read(c);
        if writer.read_only {
            return;
        }
        let value = if writer.is_prose_mode() {
            let Some(lang) = writer.prose.code_language_at(index) else {
                return;
            };
            lang
        } else {
            let Some(code) = writer.editor.projection().syntax.codes.get(index) else {
                return;
            };
            code.language.clone()
        };
        let Some(tab_id) = self.active_tab().map(|t| t.id) else {
            return;
        };
        let panel = Panel::Code {
            tab: tab_id,
            revision: writer.editor.document.revision(),
            index,
        };
        self.entry_value.update(c, |s, c| s.set_value(value, w, c));
        self.entry_error = None;
        self.show_panel(panel, w, c);
        w.focus(&self.entry_value.focus_handle(c), c);
    }
    pub(in crate::desktop) fn apply_entry(
        &mut self,
        remove: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(panel) = self.panel.clone() else {
            return;
        };
        let label = self.entry_label.read(c).value().to_string();
        let value = self.entry_value.read(c).value().trim().to_string();
        self.entry_label_invalid = matches!(panel, Panel::Link { .. })
            && (label.trim().is_empty() || label.contains(['\n', '\r']) || label.len() > 4096);
        let (tab, revision) = match &panel {
            Panel::Link { tab, revision, .. } | Panel::Code { tab, revision, .. } => {
                (*tab, *revision)
            }
            _ => return,
        };
        let Some(entity) = self.active_writer() else {
            return;
        };
        let t = crate::i18n::t(self.prefs.language);
        if self.active_tab().is_none_or(|t| t.id != tab)
            || entity.read(c).editor.document.revision() != revision
        {
            self.entry_error = Some(t.err_doc_changed_reopen.into());
            c.notify();
            return;
        }
        let result = entity.update(c, |writer, c| {
            let is_prose = writer.is_prose_mode();
            match panel {
                Panel::Code { index, .. } => {
                    if is_prose {
                        let lang = value.trim();
                        let valid = lang.len() <= 64
                            && lang.chars().all(|ch| {
                                ch.is_ascii_alphanumeric()
                                    || matches!(ch, '-' | '_' | '+' | '.' | '#')
                            });
                        if !valid {
                            return Err(t.err_invalid_code_lang.to_owned());
                        }
                        writer.prose.set_code_language(index, lang);
                        writer.after_prose_edit(w, c);
                        return Ok(());
                    } else {
                        writer.editor.code_language(index, value.trim())?;
                    }
                }
                Panel::Link { range, .. } => {
                    if label.trim().is_empty() || label.contains(['\n', '\r']) || label.len() > 4096
                    {
                        return Err(t.err_invalid_link_label.to_owned());
                    }
                    let lower = value.to_ascii_lowercase();
                    if !remove
                        && (value.trim().is_empty()
                            || value.contains(['\n', '\r', '\0', '<', '>'])
                            || lower.starts_with("javascript:")
                            || lower.starts_with("data:")
                            || value.len() > 8192)
                    {
                        return Err(t.err_invalid_link_url.to_owned());
                    }
                    if is_prose {
                        writer.prose.set_text_selection(range.start, range.end);
                        if remove {
                            writer
                                .prose
                                .run_command("unsetLink", serde_json::Value::Null);
                        } else {
                            let current_sel = writer.prose.selected_text();
                            if current_sel != label {
                                let start = range.start;
                                writer.prose.insert_text(&label);
                                let end = start + label.encode_utf16().count();
                                writer.prose.set_text_selection(start, end);
                            }
                            writer.prose.run_command(
                                "setLink",
                                serde_json::json!({ "href": value.trim() }),
                            );
                        }
                        writer.after_prose_edit(w, c);
                        return Ok(());
                    }
                    let label = label
                        .replace('\\', "\\\\")
                        .replace('[', "\\[")
                        .replace(']', "\\]");
                    let text = if remove {
                        label.clone()
                    } else {
                        format!("[{label}](<{}>)", value.trim())
                    };
                    let start = range.start + usize::from(!remove);
                    writer
                        .editor
                        .document
                        .replace_and_select(
                            range,
                            &text,
                            crate::document::Selection {
                                anchor: start,
                                head: start + label.len(),
                            },
                        )
                        .map_err(|e| e.to_string())?;
                    writer.editor.reproject();
                }
                _ => return Ok(()),
            }
            writer.changed(w, c);
            Ok(())
        });
        if let Err(error) = result {
            self.entry_error = Some(error);
            c.notify();
        } else {
            self.dismiss(w, c);
        }
    }
    pub(in crate::desktop) fn open_folder_search(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.cancel_input(w, c);
        self.panel_highlight = Some(0);
        self.command_scroll.set_offset(point(px(0.), px(0.)));
        self.panel = Some(Panel::FolderSearch);
        w.focus(&self.folder_search_query.focus_handle(c), c);
        self.run_folder_search(w, c);
        c.notify();
    }
    pub(in crate::desktop) fn run_folder_search(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let query = self.folder_search_query.read(c).value().trim().to_string();
        self.folder_search_gen = self.folder_search_gen.wrapping_add(1);
        let search_gen = self.folder_search_gen;
        self.panel_highlight = Some(0);
        self.command_scroll.set_offset(point(px(0.), px(0.)));
        if query.is_empty() {
            self.folder_search_results.clear();
            self.folder_search_loading = false;
            c.notify();
            return;
        }
        let files: Vec<PathBuf> = self
            .files
            .iter()
            .filter(|e| !e.directory)
            .map(|e| e.path.clone())
            .collect();
        if files.is_empty() {
            self.folder_search_results.clear();
            self.folder_search_loading = false;
            c.notify();
            return;
        }
        self.folder_search_loading = true;
        c.notify();
        let worker = c
            .background_executor()
            .spawn(async move { crate::search::search_folder(&files, &query, 200) });
        c.spawn_in(w, async move |this, c| {
            let results = worker.await;
            let _ = this.update(c, |s, c| {
                if s.folder_search_gen != search_gen {
                    return;
                }
                s.folder_search_results = results;
                s.folder_search_loading = false;
                s.panel_highlight = (!s.folder_search_results.is_empty()).then_some(0);
                c.notify();
            });
        })
        .detach();
    }
    pub(in crate::desktop) fn open_highlighted_folder_match(
        &mut self,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let idx = self.panel_highlight.unwrap_or(0);
        if let Some(hit) = self.folder_search_results.get(idx).cloned() {
            self.open_folder_match(hit, w, c);
        }
    }
    pub(in crate::desktop) fn open_folder_match(
        &mut self,
        hit: crate::search::FolderMatch,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let query = self.folder_search_query.read(c).value().trim().to_string();
        self.panel = None;
        self.open_path(hit.path, w, c);
        if !query.is_empty() {
            self.search
                .update(c, |input, c| input.set_value(&query, w, c));
        }
        c.notify();
    }
}
