//! Preferences setters, theme/appearance/font pickers, language preview, tray sync, and shortcut recording.

use super::{FontPickerTarget, GLOBAL_HOTKEY_RECORD_ID, Workbench};
use crate::desktop::theme::{all_theme_families, family_index};
use crate::preferences::{
    self, AppearanceMode, LineEndingPref, Preferences, ProseFont, UiLanguage,
};
use gpui_kit::*;
use std::path::PathBuf;

impl Workbench {
    pub(super) fn apply_loaded_preferences(
        &mut self,
        prefs: Preferences,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.palette = family_index(&prefs.theme);
        crate::media::set_media_language(prefs.language);
        if !self.ephemeral {
            crate::desktop::set_windows_quicklook_enabled(prefs.windows_quicklook);
        }
        self.prose = f32::from(prefs.prose);
        self.column = f32::from(prefs.column);
        self.sidebar_width = f32::from(prefs.sidebar_width.clamp(
            preferences::SIDEBAR_WIDTH_MIN,
            preferences::SIDEBAR_WIDTH_MAX,
        ));
        self.toc_width = f32::from(
            prefs
                .toc_width
                .clamp(preferences::TOC_WIDTH_MIN, preferences::TOC_WIDTH_MAX),
        );
        self.serif = prefs.serif || prefs.prose_font == ProseFont::Serif;
        self.follow_system = prefs.appearance == AppearanceMode::System;
        self.dark = match prefs.appearance {
            AppearanceMode::Light => false,
            AppearanceMode::Dark => true,
            AppearanceMode::System => matches!(
                w.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        self.paragraph_focus = prefs.paragraph_focus;
        self.focus_mode = prefs.focus_mode;
        self.typewriter = prefs.typewriter;
        self.toc_pinned = prefs.toc_auto_open;
        let enter_to_send = prefs.ai.enter_to_send;
        self.prefs = prefs;
        self.ai_chat_input
            .update(c, |st, c| st.set_submit_on_enter(enter_to_send, c));
        let p = self.p();
        p.apply_with_typography(
            Some(w),
            f32::from(self.prefs.ui_scale),
            &self.prefs.ui_font,
            &self.prefs.code_font_family,
            c,
        );
        crate::desktop::apply_menus(self.prefs.language, c);
        crate::desktop::apply_custom_shortcuts(&self.prefs.shortcuts, c);
        self.sync_tray_state();
        self.sync_language_placeholders(w, c);
        self.sync_media_inputs_from_prefs(w, c);
        self.sync_ai_inputs_from_prefs(w, c);
        self.sync_writers_preferences(c);
        // Retroactively apply `open_in_preview` to clean file-backed tabs opened
        // during startup before async preferences finished loading.
        if self.prefs.open_in_preview {
            for tab in &self.tabs {
                if tab.path.is_some() && !tab.dirty(c) {
                    let writer = tab.writer.clone();
                    writer.update(c, |writer, c| {
                        if !writer.read_only && !writer.editor.source_mode() {
                            writer.mode(false, true, w, c);
                        }
                    });
                }
            }
        }
    }
    pub(super) fn apply_active_palette(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let p = self.p();
        p.apply_with_typography(
            Some(w),
            f32::from(self.prefs.ui_scale),
            &self.prefs.ui_font,
            &self.prefs.code_font_family,
            c,
        );
        for tab in &self.tabs {
            tab.writer.update(c, |writer, c| {
                writer.palette = p;
                c.notify();
            });
        }
        if let Some(gv) = &self.graph_view {
            gv.update(c, |g, c| g.set_palette(p, c));
        }
        c.notify();
    }
    pub(in crate::desktop) fn sync_writers_preferences(&mut self, c: &mut Context<Self>) {
        let p = self.p();
        let lh = f32::from(self.prefs.line_height_x100) / 100.;
        let code_size = f32::from(self.prefs.code_size);
        let code_ligatures = self.prefs.code_ligatures;
        let prose_font = self.prefs.prose_font;
        let prose_font_family = self.prefs.prose_font_family.clone();
        let code_font_family = self.prefs.code_font_family.clone();
        let auto_pairs = self.prefs.auto_pairs;
        let tab_size = self.prefs.tab_size;
        let load_remote_images = self.prefs.media.load_remote_images;
        let ai_enabled = self.prefs.ai.enabled;
        let ai_speech_enabled = self.prefs.ai.speech_enabled;
        let language = self.prefs.language;
        for tab in &self.tabs {
            tab.writer.update(c, |writer, c| {
                writer.palette = p;
                writer.prose_size = self.prose;
                writer.line_height_ratio = lh;
                writer.code_size = code_size;
                writer.code_ligatures = code_ligatures;
                writer.ai_enabled = ai_enabled;
                writer.ai_speech_enabled = ai_speech_enabled;
                writer.language = language;
                writer.column = self.column;
                writer.table_auto_width = self.prefs.table_auto_width;
                writer.serif = self.serif;
                writer.prose_font = prose_font;
                writer.prose_font_family = prose_font_family.clone();
                writer.code_font_family = code_font_family.clone();
                writer.auto_pairs = auto_pairs;
                writer.prose.set_auto_pairs(auto_pairs);
                writer.tab_size = tab_size;
                writer.paragraph_focus = self.paragraph_focus;
                writer.typewriter = self.typewriter;
                writer.load_remote_images = load_remote_images;
                c.notify();
            });
        }
    }
    pub fn set_palette(&mut self, index: usize, w: &mut Window, c: &mut Context<Self>) {
        let families = all_theme_families();
        self.palette = index.min(families.len().saturating_sub(1));
        self.prefs.theme = families[self.palette].id.into();
        self.apply_active_palette(w, c);
        self.persist_preferences(c);
    }
    pub fn set_appearance(&mut self, mode: AppearanceMode, w: &mut Window, c: &mut Context<Self>) {
        self.prefs.appearance = mode;
        self.prefs.system = mode == AppearanceMode::System;
        self.follow_system = self.prefs.system;
        self.dark = match mode {
            AppearanceMode::Light => false,
            AppearanceMode::Dark => true,
            AppearanceMode::System => matches!(
                w.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        self.apply_active_palette(w, c);
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn set_ui_scale(
        &mut self,
        scale: u8,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.prefs.ui_scale = scale.clamp(
            crate::typography::UI_SCALE_MIN,
            crate::typography::UI_SCALE_MAX,
        );
        self.p().apply_with_typography(
            Some(w),
            f32::from(self.prefs.ui_scale),
            &self.prefs.ui_font,
            &self.prefs.code_font_family,
            c,
        );
        c.notify();
        self.persist_preferences(c);
    }
    /// Step the interface text scale by `delta` UI scale points
    /// (one mouse-wheel notch with `Ctrl` held, or the settings stepper).
    pub(in crate::desktop) fn nudge_ui_scale(
        &mut self,
        delta: f32,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let next = (f32::from(self.prefs.ui_scale) + delta).round().clamp(
            f32::from(crate::typography::UI_SCALE_MIN),
            f32::from(crate::typography::UI_SCALE_MAX),
        ) as u8;
        if next != self.prefs.ui_scale {
            self.set_ui_scale(next, w, c);
        }
    }
    pub(in crate::desktop) fn reset_ui_scale(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.set_ui_scale(crate::typography::UI_SCALE_DEFAULT, w, c);
    }
    pub(in crate::desktop) fn toggle_code_ligatures(&mut self, c: &mut Context<Self>) {
        self.prefs.code_ligatures = !self.prefs.code_ligatures;
        self.sync_writers_preferences(c);
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn toggle_font_picker(
        &mut self,
        target: FontPickerTarget,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.font_picker == Some(target) {
            self.font_picker = None;
            self.revert_language_preview(w, c);
        } else {
            self.revert_language_preview(w, c);
            self.font_picker = Some(target);
            self.font_picker_highlight = None;
            self.font_picker_scroll.set_offset(point(px(0.), px(0.)));
            self.font_search.update(c, |input, c| {
                input.set_value("", w, c);
            });
            w.focus(&self.font_search.focus_handle(c), c);
        }
        c.notify();
    }
    pub(in crate::desktop) fn step_font_picker(
        &mut self,
        delta: isize,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(target) = self.font_picker else {
            return;
        };
        let count = self.font_picker_option_count(target, c);
        if count == 0 {
            return;
        }
        let next = match self.font_picker_highlight {
            None => {
                if delta < 0 {
                    count - 1
                } else {
                    0
                }
            }
            Some(cur) => {
                if delta < 0 {
                    if cur == 0 { count - 1 } else { cur - 1 }
                } else {
                    (cur + 1) % count
                }
            }
        };
        self.font_picker_highlight = Some(next);
        // Gently keep highlighted row visible inside the popover list
        let est_y = (next as f32) * 33.0;
        let cur = f32::from(-self.font_picker_scroll.offset().y).max(0.0);
        if est_y < cur {
            self.font_picker_scroll
                .set_offset(point(px(0.), px(-est_y)));
        } else if est_y + 40.0 > cur + 220.0 {
            self.font_picker_scroll
                .set_offset(point(px(0.), px(-(est_y + 40.0 - 220.0))));
        }
        if target == FontPickerTarget::Language
            && let Some(lang) = self.highlighted_language_option(c)
        {
            self.preview_language_hover(lang, w, c);
            return;
        }
        c.notify();
    }
    pub(in crate::desktop) fn set_ui_font(
        &mut self,
        family: String,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.prefs.ui_font = family;
        self.font_picker = None;
        self.p().apply_with_typography(
            Some(w),
            f32::from(self.prefs.ui_scale),
            &self.prefs.ui_font,
            &self.prefs.code_font_family,
            c,
        );
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn set_prose_font_family(
        &mut self,
        preset: ProseFont,
        family: String,
        c: &mut Context<Self>,
    ) {
        self.prefs.prose_font = preset;
        self.prefs.prose_font_family = family;
        self.serif = self.prefs.prose_font_family.is_empty() && preset == ProseFont::Serif;
        self.prefs.serif = self.serif;
        self.font_picker = None;
        self.sync_writers_preferences(c);
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn set_code_font_family(
        &mut self,
        family: String,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.prefs.code_font_family = family;
        self.font_picker = None;
        self.p().apply_with_typography(
            Some(w),
            f32::from(self.prefs.ui_scale),
            &self.prefs.ui_font,
            &self.prefs.code_font_family,
            c,
        );
        self.sync_writers_preferences(c);
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn sync_language_placeholders(
        &mut self,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let t = crate::i18n::t(self.prefs.language);
        self.search
            .update(c, |i, c| i.set_placeholder(t.ph_search, w, c));
        self.replace
            .update(c, |i, c| i.set_placeholder(t.ph_replace, w, c));
        self.entry_label
            .update(c, |i, c| i.set_placeholder(t.ph_entry_label, w, c));
        self.entry_value
            .update(c, |i, c| i.set_placeholder(t.ph_entry_value, w, c));
        self.folder_filter
            .update(c, |i, c| i.set_placeholder(t.ph_folder_filter, w, c));
        self.recent_filter
            .update(c, |i, c| i.set_placeholder(t.ph_recent_filter, w, c));
        self.command_query
            .update(c, |i, c| i.set_placeholder(t.ph_command_query, w, c));
        self.folder_search_query
            .update(c, |i, c| i.set_placeholder(t.ph_folder_search, w, c));
        self.new_file_name
            .update(c, |i, c| i.set_placeholder(t.ph_new_file_name, w, c));
        self.font_search
            .update(c, |i, c| i.set_placeholder(t.ph_font_search, w, c));
        self.media_custom_dir
            .update(c, |i, c| i.set_placeholder(t.ph_media_custom_dir, w, c));
        self.s3_bucket
            .update(c, |i, c| i.set_placeholder(t.ph_s3_bucket, w, c));
        self.s3_public_domain
            .update(c, |i, c| i.set_placeholder(t.ph_s3_public_domain, w, c));
        self.s3_secret_key
            .update(c, |i, c| i.set_placeholder(t.ph_secret_keychain, w, c));
        self.ai_channel_name
            .update(c, |i, c| i.set_placeholder(t.set_ai_channel_name_ph, w, c));
        self.ai_api_key
            .update(c, |i, c| i.set_placeholder(t.ph_secret_keychain, w, c));
        self.ai_system_prompt
            .update(c, |i, c| i.set_placeholder(t.ph_ai_system_prompt, w, c));
        self.ai_chat_input
            .update(c, |i, c| i.set_placeholder(t.ph_ai_chat_input, w, c));
        self.ai_history
            .search
            .update(c, |i, c| i.set_placeholder(t.ai_history_search_ph, w, c));
    }
    pub(in crate::desktop) fn committed_language(&self) -> UiLanguage {
        self.language_before_preview.unwrap_or(self.prefs.language)
    }
    pub(in crate::desktop) fn preview_language_hover(
        &mut self,
        lang: UiLanguage,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.language_before_preview.is_none() {
            self.language_before_preview = Some(self.prefs.language);
        }
        if self.prefs.language != lang {
            self.prefs.language = lang;
            crate::i18n::set_locale(lang);
            self.sync_language_placeholders(w, c);
            self.sync_writers_preferences(c);
            c.notify();
        }
    }
    pub(in crate::desktop) fn revert_language_preview(
        &mut self,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if let Some(orig) = self.language_before_preview.take()
            && self.prefs.language != orig
        {
            self.prefs.language = orig;
            crate::i18n::set_locale(orig);
            self.sync_language_placeholders(w, c);
            self.sync_writers_preferences(c);
            c.notify();
        }
    }
    pub(in crate::desktop) fn set_language(
        &mut self,
        lang: UiLanguage,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.language_before_preview = None;
        self.prefs.language = lang;
        crate::media::set_media_language(lang);
        crate::desktop::apply_menus(lang, c);
        if !self.ephemeral {
            crate::desktop::sync_os_jump_list(&self.recent, lang, c);
            self.sync_tray_state();
        }
        self.sync_language_placeholders(w, c);
        self.sync_writers_preferences(c);
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn set_line_height(&mut self, lh_x100: u16, c: &mut Context<Self>) {
        self.prefs.line_height_x100 = lh_x100;
        self.sync_writers_preferences(c);
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn resize_code(&mut self, delta: i8, c: &mut Context<Self>) {
        let next = (i16::from(self.prefs.code_size) + i16::from(delta)).clamp(12, 18) as u8;
        self.prefs.code_size = next;
        self.sync_writers_preferences(c);
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn toggle_open_in_preview(&mut self, c: &mut Context<Self>) {
        self.prefs.open_in_preview = !self.prefs.open_in_preview;
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn toggle_toc_auto_open(&mut self, c: &mut Context<Self>) {
        self.prefs.toc_auto_open = !self.prefs.toc_auto_open;
        self.toc_pinned = self.prefs.toc_auto_open;
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn toggle_toc_in_sidebar(&mut self, c: &mut Context<Self>) {
        self.prefs.toc_in_sidebar = !self.prefs.toc_in_sidebar;
        if self.prefs.toc_in_sidebar {
            self.toc_hover = false;
            self.toc_narrow_open = false;
        }
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn toggle_hide_md_ext(&mut self, c: &mut Context<Self>) {
        self.prefs.hide_md_ext = !self.prefs.hide_md_ext;
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn toggle_prune_empty_dirs(
        &mut self,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.prefs.prune_empty_dirs = !self.prefs.prune_empty_dirs;
        if let Some(dir) = self.folder.clone() {
            self.load_folder_quiet(dir, w, c);
        }
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn toggle_show_hidden_dirs(
        &mut self,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.prefs.show_hidden_dirs = !self.prefs.show_hidden_dirs;
        if let Some(dir) = self.folder.clone() {
            self.load_folder_quiet(dir, w, c);
        }
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn toggle_auto_quiet_chrome(&mut self, c: &mut Context<Self>) {
        self.prefs.auto_quiet_chrome = !self.prefs.auto_quiet_chrome;
        if !self.prefs.auto_quiet_chrome {
            self.typing_quiet = false;
        }
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn toggle_auto_pairs(&mut self, c: &mut Context<Self>) {
        self.prefs.auto_pairs = !self.prefs.auto_pairs;
        self.sync_writers_preferences(c);
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn set_tab_size(&mut self, size: u8, c: &mut Context<Self>) {
        self.prefs.tab_size = if size == 4 { 4 } else { 2 };
        self.sync_writers_preferences(c);
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn set_line_ending(
        &mut self,
        ending: LineEndingPref,
        c: &mut Context<Self>,
    ) {
        self.prefs.line_ending = ending;
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn reset_preferences(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let defaults = Preferences::default();
        self.apply_loaded_preferences(defaults, w, c);
        if let Some(dir) = self.folder.clone() {
            self.load_folder_quiet(dir, w, c);
        }
        self.notice = Some(
            crate::i18n::t(self.prefs.language)
                .notice_settings_reset
                .into(),
        );
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn resize_prose(&mut self, delta: f32, c: &mut Context<Self>) {
        self.prose = (self.prose + delta).clamp(14., 24.);
        for t in &self.tabs {
            t.writer.update(c, |w, c| {
                w.prose_size = self.prose;
                c.notify();
            });
        }
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn reset_prose_size(&mut self, c: &mut Context<Self>) {
        self.prose = 16.0;
        for t in &self.tabs {
            t.writer.update(c, |w, c| {
                w.prose_size = self.prose;
                c.notify();
            });
        }
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn set_column(&mut self, column: f32, c: &mut Context<Self>) {
        self.column = column;
        for t in &self.tabs {
            t.writer.update(c, |w, c| {
                w.column = column;
                c.notify();
            });
        }
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn set_table_auto_width(
        &mut self,
        auto_width: bool,
        c: &mut Context<Self>,
    ) {
        if self.prefs.table_auto_width == auto_width {
            return;
        }
        self.prefs.table_auto_width = auto_width;
        for t in &self.tabs {
            t.writer.update(c, |w, c| {
                w.table_auto_width = auto_width;
                c.notify();
            });
        }
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn toggle_show_recent_docs(&mut self, c: &mut Context<Self>) {
        self.prefs.show_recent_docs = !self.prefs.show_recent_docs;
        c.notify();
        self.persist_preferences(c);
    }
    pub(in crate::desktop) fn finish_toc_resize(&mut self, c: &mut Context<Self>) {
        if !self.toc_resizing {
            return;
        }
        self.toc_resizing = false;
        self.toc_resize_anchor = None;
        let rounded = self.toc_width.round().clamp(
            f32::from(preferences::TOC_WIDTH_MIN),
            f32::from(preferences::TOC_WIDTH_MAX),
        ) as u16;
        self.toc_width = f32::from(rounded);
        if self.prefs.toc_width != rounded {
            self.prefs.toc_width = rounded;
            self.persist_preferences(c);
        }
        c.notify();
    }
    pub(in crate::desktop) fn finish_sidebar_resize(&mut self, c: &mut Context<Self>) {
        if !self.sidebar_resizing {
            return;
        }
        self.sidebar_resizing = false;
        self.sidebar_resize_anchor = None;
        let rounded = self.sidebar_width.round().clamp(
            f32::from(preferences::SIDEBAR_WIDTH_MIN),
            f32::from(preferences::SIDEBAR_WIDTH_MAX),
        ) as u16;
        self.sidebar_width = f32::from(rounded);
        if self.prefs.sidebar_width != rounded {
            self.prefs.sidebar_width = rounded;
            self.persist_preferences(c);
        }
        c.notify();
    }
    pub(in crate::desktop) fn set_mode(
        &mut self,
        source: bool,
        read_only: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.typing_quiet = false;
        self.panel = None;
        let Some(writer) = self.active_writer() else {
            c.notify();
            return;
        };
        let load_err = writer.update(c, |writer, c| {
            writer.mode(source, read_only, w, c);
            if !source {
                writer.prose.load_error().map(str::to_owned)
            } else {
                None
            }
        });
        if let Some(err) = load_err {
            self.notice = Some(crate::i18n::t(self.prefs.language).visual_parse_fallback(&err));
        }
        c.notify();
    }
    pub(in crate::desktop) fn set_autosave(&mut self, on: bool, c: &mut Context<Self>) {
        self.prefs.autosave = on;
        c.notify();
        self.persist_preferences(c);
    }

    pub(in crate::desktop) fn set_autosave_on_blur(&mut self, on: bool, c: &mut Context<Self>) {
        self.prefs.autosave_on_blur = on;
        c.notify();
        self.persist_preferences(c);
    }

    pub(in crate::desktop) fn set_startup_behavior(
        &mut self,
        behavior: preferences::StartupBehavior,
        c: &mut Context<Self>,
    ) {
        self.prefs.startup_behavior = behavior;
        c.notify();
        self.persist_preferences(c);
    }

    pub(in crate::desktop) fn set_close_behavior(
        &mut self,
        behavior: preferences::CloseBehavior,
        c: &mut Context<Self>,
    ) {
        self.prefs.close_behavior = behavior;
        self.sync_tray_state();
        c.notify();
        self.persist_preferences(c);
    }

    pub(in crate::desktop) fn sync_tray_state(&mut self) {
        if self.ephemeral {
            return;
        }
        match crate::desktop::sync_tray_from_prefs(&self.prefs) {
            Ok(()) => self.global_hotkey_error = None,
            Err(_) => {
                let t = crate::i18n::t(self.prefs.language);
                self.global_hotkey_error = Some(t.set_global_hotkey_conflict.into());
            }
        }
    }

    pub(in crate::desktop) fn set_global_hotkey_enabled(
        &mut self,
        enabled: bool,
        c: &mut Context<Self>,
    ) {
        self.prefs.global_hotkey_enabled = enabled;
        self.sync_tray_state();
        c.notify();
        self.persist_preferences(c);
    }

    pub(in crate::desktop) fn reset_global_hotkey(&mut self, c: &mut Context<Self>) {
        self.prefs.global_hotkey = preferences::DEFAULT_GLOBAL_HOTKEY.into();
        self.recording_shortcut = None;
        self.shortcut_conflict = None;
        self.sync_tray_state();
        c.notify();
        self.persist_preferences(c);
    }

    pub(in crate::desktop) fn new_document_from_tray(
        &mut self,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.new_document(w, c);
    }
    pub(in crate::desktop) fn open_document_from_tray(
        &mut self,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.prompt_open(false, w, c);
    }
    pub(in crate::desktop) fn open_settings_from_tray(
        &mut self,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.show_panel(super::Panel::Appearance, w, c);
    }

    #[cfg(target_os = "windows")]
    pub(in crate::desktop) fn toggle_win_folder_context_menu(&mut self, c: &mut Context<Self>) {
        if self.ephemeral {
            self.win_folder_menu_enabled = !self.win_folder_menu_enabled;
            c.notify();
            return;
        }
        let t = crate::i18n::t(self.prefs.language);
        let enable = !self.win_folder_menu_enabled;
        if !enable && markverse_win_jumplist::folder_context_menu_system_managed() {
            let _ = markverse_win_jumplist::unregister_folder_context_menu();
            self.win_folder_menu_enabled = markverse_win_jumplist::folder_context_menu_enabled();
            self.notice = Some(
                if matches!(
                    self.prefs.language,
                    crate::preferences::UiLanguage::ZhCn | crate::preferences::UiLanguage::ZhTw
                ) {
                    "该右键菜单由安装程序为所有用户注册，请重新运行安装程序或卸载以移除".into()
                } else {
                    "Registered system-wide by the installer; rerun the installer or uninstall to remove it".into()
                },
            );
            c.notify();
            return;
        }
        let result = if enable {
            markverse_win_jumplist::register_folder_context_menu(t.win_folder_menu_label())
        } else {
            markverse_win_jumplist::unregister_folder_context_menu()
        };
        match result {
            Ok(()) => {
                self.win_folder_menu_enabled = enable;
                self.notice = Some(
                    if enable {
                        t.win_folder_menu_enabled_notice()
                    } else {
                        t.win_folder_menu_disabled_notice()
                    }
                    .into(),
                );
            }
            Err(err) => {
                self.notice = Some(err);
            }
        }
        c.notify();
    }

    pub(in crate::desktop) fn set_external_change_policy(
        &mut self,
        policy: preferences::ExternalChangePolicy,
        c: &mut Context<Self>,
    ) {
        self.prefs.external_change_policy = policy;
        c.notify();
        self.persist_preferences(c);
    }

    pub(in crate::desktop) fn set_multi_tab(&mut self, on: bool, c: &mut Context<Self>) {
        self.prefs.multi_tab = on;
        if !on && self.tabs.len() > 1 {
            // Keep the active tab plus any unsaved dirty tabs so nothing is ever lost.
            let active_id = self.tabs.get(self.active).map(|t| t.id);
            let mut kept = Vec::with_capacity(self.tabs.len());
            let mut new_active = 0usize;
            for tab in self.tabs.drain(..) {
                let is_active = Some(tab.id) == active_id;
                if is_active || tab.dirty(c) {
                    if is_active {
                        new_active = kept.len();
                    }
                    kept.push(tab);
                }
            }
            self.tabs = kept;
            self.active = new_active.min(self.tabs.len().saturating_sub(1));
            self.session_changed();
        }
        c.notify();
        self.persist_preferences(c);
    }

    pub(in crate::desktop) fn set_update_auto_check(&mut self, on: bool, c: &mut Context<Self>) {
        self.prefs.update_auto_check = on;
        c.notify();
        self.persist_preferences(c);
    }

    pub(in crate::desktop) fn effective_shortcut(&self, id: &str) -> String {
        self.prefs
            .shortcuts
            .get(id)
            .cloned()
            .or_else(|| preferences::default_shortcut_binding(id).map(str::to_owned))
            .unwrap_or_default()
    }

    pub(in crate::desktop) fn shortcut_label(&self, id: &str) -> &'static str {
        let t = crate::i18n::t(self.prefs.language);
        match id {
            "new_doc" => t.sc_new_doc,
            "open_doc" => t.sc_open_doc,
            "save_doc" => t.sc_save_doc,
            "close_doc" => t.close_doc,
            "command_palette" => t.sc_command_palette,
            "folder_search" => t.sc_folder_search,
            "toggle_sidebar" => t.sc_toggle_sidebar,
            "ai_drawer" => t.sc_ai_drawer,
            "find_replace" => t.sc_find_replace,
            "settings" => t.sc_settings,
            "toggle_source" => t.sc_toggle_source,
            "export_html" => t.sc_export_html,
            "paragraph_focus" => t.sc_paragraph_focus,
            "typewriter" => t.sc_typewriter,
            "quit" => t.sc_quit_app,
            _ => "",
        }
    }

    pub(in crate::desktop) fn refresh_occupied_shortcuts(&mut self) {
        let is_mac = cfg!(target_os = "macos");
        let mut candidates: Vec<String> = preferences::CUSTOMIZABLE_SHORTCUTS
            .iter()
            .map(|spec| self.effective_shortcut(spec.id))
            .collect();
        let fixed: &[&str] = if is_mac {
            &[
                "cmd-alt-s",
                "cmd-shift-k",
                "alt-\\",
                "f11",
                "cmd-b",
                "cmd-i",
                "cmd-u",
                "cmd-shift-x",
                "cmd-shift-h",
                "cmd-e",
                "cmd-k",
                "cmd-enter",
                "cmd-shift-v",
                "cmd-shift-backspace",
                "alt-up",
                "alt-down",
                "shift-alt-up",
                "shift-alt-down",
            ]
        } else {
            &[
                "ctrl-alt-s",
                "ctrl-shift-k",
                "alt-\\",
                "f11",
                "ctrl-b",
                "ctrl-i",
                "ctrl-u",
                "ctrl-shift-x",
                "ctrl-shift-h",
                "ctrl-e",
                "ctrl-k",
                "ctrl-enter",
                "ctrl-shift-v",
                "ctrl-shift-backspace",
                "alt-up",
                "alt-down",
                "shift-alt-up",
                "shift-alt-down",
                "ctrl-shift-delete",
            ]
        };
        candidates.extend(fixed.iter().map(|s| (*s).to_owned()));
        let own = if self.prefs.global_hotkey_enabled {
            Some(self.prefs.global_hotkey.as_str())
        } else {
            None
        };
        self.occupied_shortcuts =
            markverse_win_jumplist::tray::probe_occupied_hotkeys(&candidates, own);
    }

    pub(in crate::desktop) fn is_shortcut_occupied(&self, binding: &str) -> bool {
        self.occupied_shortcuts
            .contains(&binding.trim().to_ascii_lowercase())
    }

    pub(in crate::desktop) fn start_recording_shortcut(
        &mut self,
        id: &'static str,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.recording_shortcut = Some(id);
        self.shortcut_conflict = None;
        w.focus(&self.panel_focus, c);
        c.notify();
    }

    pub(in crate::desktop) fn record_shortcut_keystroke(
        &mut self,
        ks: &gpui::Keystroke,
        c: &mut Context<Self>,
    ) {
        let Some(target_id) = self.recording_shortcut else {
            return;
        };
        if ks.key.eq_ignore_ascii_case("escape") {
            self.recording_shortcut = None;
            self.shortcut_conflict = None;
            c.notify();
            return;
        }
        let Some(binding) = crate::desktop::keystroke_to_binding(ks) else {
            return;
        };
        if target_id == GLOBAL_HOTKEY_RECORD_ID {
            if markverse_win_jumplist::tray::parse_global_hotkey(&binding).is_err() {
                let t = crate::i18n::t(self.prefs.language);
                self.global_hotkey_error = Some(t.set_global_hotkey_invalid.into());
                c.notify();
                return;
            }
            self.prefs.global_hotkey = binding;
            self.prefs.global_hotkey_enabled = true;
            self.recording_shortcut = None;
            self.shortcut_conflict = None;
            self.sync_tray_state();
            c.notify();
            self.persist_preferences(c);
            return;
        }
        // Check for conflicts against all other customizable shortcuts.
        for spec in preferences::CUSTOMIZABLE_SHORTCUTS {
            if spec.id == target_id {
                continue;
            }
            if self
                .effective_shortcut(spec.id)
                .eq_ignore_ascii_case(&binding)
            {
                let t = crate::i18n::t(self.prefs.language);
                self.shortcut_conflict = Some(format!(
                    "{} {}",
                    t.sc_conflict_prefix,
                    self.shortcut_label(spec.id)
                ));
                c.notify();
                return;
            }
        }
        if preferences::default_shortcut_binding(target_id)
            .is_some_and(|def| def.eq_ignore_ascii_case(&binding))
        {
            self.prefs.shortcuts.remove(target_id);
        } else {
            self.prefs.shortcuts.insert(target_id.to_owned(), binding);
        }
        self.recording_shortcut = None;
        self.shortcut_conflict = None;
        crate::desktop::apply_custom_shortcuts(&self.prefs.shortcuts, c);
        self.refresh_occupied_shortcuts();
        c.notify();
        self.persist_preferences(c);
    }

    pub(in crate::desktop) fn reset_shortcut(&mut self, id: &str, c: &mut Context<Self>) {
        self.prefs.shortcuts.remove(id);
        self.recording_shortcut = None;
        self.shortcut_conflict = None;
        crate::desktop::apply_custom_shortcuts(&self.prefs.shortcuts, c);
        self.refresh_occupied_shortcuts();
        c.notify();
        self.persist_preferences(c);
    }

    pub(in crate::desktop) fn reset_all_shortcuts(&mut self, c: &mut Context<Self>) {
        self.prefs.shortcuts.clear();
        self.recording_shortcut = None;
        self.shortcut_conflict = None;
        crate::desktop::apply_custom_shortcuts(&self.prefs.shortcuts, c);
        self.refresh_occupied_shortcuts();
        c.notify();
        self.persist_preferences(c);
    }

    pub(in crate::desktop) fn open_config_directory(&mut self, c: &mut Context<Self>) {
        if self.ephemeral {
            self.notice = Some(
                crate::i18n::t(self.prefs.language)
                    .notice_preview_no_themes_dir
                    .into(),
            );
            c.notify();
            return;
        }
        let Some(dir) = preferences::path().and_then(|p| p.parent().map(PathBuf::from)) else {
            self.notice = Some(
                crate::i18n::t(self.prefs.language)
                    .notice_no_config_dir
                    .into(),
            );
            c.notify();
            return;
        };
        let _ = std::fs::create_dir_all(&dir);
        self.reveal_in_file_manager(&dir);
    }
}
