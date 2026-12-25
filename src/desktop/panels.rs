use super::ui::{
    ButtonScale, ButtonTone, DialogTone, FeedbackTone, UiButton, UiDialog, UiInlineNotice, UiKbd,
    UiLoading, UiMenu, UiMenuLabel, UiMenuRow, UiPopover, UiTextField,
};
use super::views::button;
use super::workbench::Panel;
use super::*;
use assets::icon;
use gpui_kit::{
    TestSupportExt,
    component::{
        Sizable,
        button::{Button, ButtonVariants},
        scroll::ScrollableElement,
    },
    prelude::*,
};

impl Workbench {
    fn panel_enabled_indices(&self, cx: &App) -> Vec<usize> {
        let Some(panel) = &self.panel else {
            return Vec::new();
        };
        match panel {
            Panel::View => (0..17).collect(),
            Panel::Format => {
                let extra = if self
                    .active_writer()
                    .is_some_and(|w| w.read(cx).table_context())
                {
                    writer::TABLE_OPS.len()
                } else {
                    0
                };
                (0..writer::BLOCKS.len() + extra).collect()
            }
            Panel::Tabs => (0..self.tabs.len()).collect(),
            Panel::Document(id) => {
                let Some(index) = self.tabs.iter().position(|t| t.id == *id) else {
                    return Vec::new();
                };
                let tab = &self.tabs[index];
                let mut indices = Vec::new();
                if tab.path.is_some() {
                    if !tab.saving {
                        indices.push(0); // rename
                    }
                    indices.push(1); // reveal in file manager
                    indices.push(7); // copy-file
                    indices.push(2); // copy-path
                }
                indices.push(3); // save
                if tab.path.is_some() && !tab.saving {
                    indices.push(4); // reload
                }
                indices.push(5); // close
                if tab.path.is_some() && !tab.saving {
                    indices.push(6); // delete file
                }
                indices
            }
            Panel::ContextMenu => {
                let (readonly, has_sel) = self
                    .active_writer()
                    .map(|w| {
                        let r = w.read(cx);
                        (r.read_only, r.has_selection())
                    })
                    .unwrap_or((true, false));
                let mut indices = Vec::new();
                if readonly {
                    if has_sel {
                        indices.extend([1, 8]);
                    }
                    indices.extend([4, 9, 11]);
                } else {
                    if has_sel {
                        indices.extend([0, 1, 8]);
                    }
                    indices.extend([2, 3, 4, 5, 6, 7, 12, 13, 9]);
                    if self.prefs.ai.enabled && has_sel {
                        indices.push(10);
                    }
                }
                indices
            }
            Panel::Recent => {
                let query = self.recent_filter.read(cx).value().to_lowercase();
                self.recent
                    .iter()
                    .enumerate()
                    .filter(|(_, path)| path.to_lowercase().contains(&query))
                    .map(|(idx, _)| idx)
                    .collect()
            }
            Panel::RecentFolders => (0..self.recent_folders.len()).collect(),
            Panel::CommandPalette => (0..self.command_items(cx).len().min(40)).collect(),
            Panel::FolderSearch => (0..self.folder_search_results.len().min(80)).collect(),
            _ => Vec::new(),
        }
    }

    pub(super) fn step_panel_menu(&mut self, delta: isize, cx: &mut Context<Self>) {
        let enabled = self.panel_enabled_indices(cx);
        if enabled.is_empty() {
            self.panel_highlight = None;
            return;
        }
        let next = match self
            .panel_highlight
            .and_then(|cur| enabled.iter().position(|&idx| idx == cur))
        {
            Some(pos) => {
                let len = enabled.len();
                let next_pos = if delta < 0 {
                    (pos + len - 1) % len
                } else {
                    (pos + 1) % len
                };
                enabled[next_pos]
            }
            None => {
                if delta < 0 {
                    *enabled.last().unwrap()
                } else {
                    enabled[0]
                }
            }
        };
        self.panel_highlight = Some(next);
        if matches!(
            self.panel,
            Some(Panel::CommandPalette | Panel::FolderSearch)
        ) {
            let est_y = (next as f32) * 40.0;
            let cur = f32::from(-self.command_scroll.offset().y).max(0.0);
            if est_y < cur {
                self.command_scroll.set_offset(point(px(0.), px(-est_y)));
            } else if est_y + 42.0 > cur + 320.0 {
                self.command_scroll
                    .set_offset(point(px(0.), px(-(est_y + 42.0 - 320.0))));
            }
        }
        cx.notify();
    }

    pub(super) fn activate_panel_menu(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(panel) = self.panel.clone() else {
            return;
        };
        match panel {
            Panel::CommandPalette => self.run_highlighted_command(w, c),
            Panel::FolderSearch => self.open_highlighted_folder_match(w, c),
            Panel::View => {
                let Some(idx) = self.panel_highlight else {
                    return;
                };
                match idx {
                    0 => {
                        self.panel = None;
                        self.new_document(w, c);
                    }
                    1 => {
                        self.panel = None;
                        w.dispatch_action(Box::new(NewWindow), c);
                    }
                    2 => self.prompt_open(false, w, c),
                    3 => self.prompt_open(true, w, c),
                    4 => {
                        self.view_recent_submenu = true;
                        self.view_export_submenu = false;
                        c.notify();
                    }
                    5 => {
                        self.panel = None;
                        self.save(false, None, w, c);
                    }
                    6 => self.save(true, None, w, c),
                    7 => {
                        self.panel = None;
                        self.save_all(w, c);
                    }
                    8 => {
                        self.view_export_submenu = true;
                        self.view_recent_submenu = false;
                        c.notify();
                    }
                    9 => self.set_mode(false, false, w, c),
                    10 => self.set_mode(true, false, w, c),
                    11 => self.set_mode(false, true, w, c),
                    12 => {
                        self.toggle_focus_mode(w, c);
                        self.dismiss(w, c);
                    }
                    13 => {
                        self.toggle_paragraph_focus(c);
                        self.dismiss(w, c);
                    }
                    14 => {
                        self.toggle_typewriter(w, c);
                        self.dismiss(w, c);
                    }
                    15 => self.show_panel(Panel::Format, w, c),
                    16 => self.open_command_palette(w, c),
                    _ => {}
                }
            }
            Panel::Format => {
                let Some(idx) = self.panel_highlight else {
                    return;
                };
                let max = writer::BLOCKS.len()
                    + if self
                        .active_writer()
                        .is_some_and(|w| w.read(c).table_context())
                    {
                        writer::TABLE_OPS.len()
                    } else {
                        0
                    };
                if idx < max {
                    self.panel = None;
                    if let Some(writer) = self.active_writer() {
                        writer.update(c, |writer, c| writer.block(idx, w, c));
                    }
                    c.notify();
                }
            }
            Panel::Tabs => {
                if let Some(idx) = self.panel_highlight.filter(|&i| i < self.tabs.len()) {
                    self.panel = None;
                    self.activate(idx, w, c);
                }
            }
            Panel::Document(id) => {
                let Some(idx) = self.panel_highlight else {
                    return;
                };
                let Some(tab_index) = self.tabs.iter().position(|t| t.id == id) else {
                    return;
                };
                match idx {
                    0 => {
                        let tab = &self.tabs[tab_index];
                        if !tab.saving
                            && let Some(path) = tab.path.clone()
                        {
                            self.open_rename_file(path, w, c);
                        }
                    }
                    1 => {
                        if let Some(path) = self.tabs[tab_index].path.clone() {
                            self.reveal_in_file_manager(&path);
                            self.dismiss(w, c);
                        }
                    }
                    2 => {
                        if let Some(path) = self.tabs[tab_index].path.clone() {
                            c.write_to_clipboard(ClipboardItem::new_string(
                                crate::storage::display_path(&path),
                            ));
                            self.dismiss(w, c);
                            self.notice = Some(
                                crate::i18n::t(self.prefs.language)
                                    .notice_copied_file_path
                                    .into(),
                            );
                        }
                    }
                    7 => {
                        if let Some(path) = self.tabs[tab_index].path.clone() {
                            self.copy_file_to_clipboard(path, c);
                            self.dismiss(w, c);
                        }
                    }
                    3 => {
                        self.activate(tab_index, w, c);
                        self.panel = None;
                        self.save(false, None, w, c);
                    }
                    4 => {
                        let tab = &self.tabs[tab_index];
                        if tab.path.is_some() && !tab.saving {
                            self.request_reload(id, w, c);
                        }
                    }
                    5 => self.request_close(tab_index, w, c),
                    6 => {
                        let tab = &self.tabs[tab_index];
                        if !tab.saving
                            && let Some(path) = tab.path.clone()
                        {
                            self.show_panel(Panel::DeleteFile(path), w, c);
                        }
                    }
                    _ => {}
                }
            }
            Panel::ContextMenu => {
                let Some(idx) = self.panel_highlight else {
                    return;
                };
                let Some(writer) = self.active_writer() else {
                    return;
                };
                let readonly = writer.read(c).read_only;
                if readonly && !matches!(idx, 1 | 8 | 4 | 9 | 11) {
                    return;
                }
                match idx {
                    0 => {
                        self.panel = None;
                        writer.update(c, |writer, c| writer.cut_current_selection(w, c));
                        self.focus_writer(w, c);
                        c.notify();
                    }
                    1 => {
                        self.panel = None;
                        writer.update(c, |writer, c| writer.copy_current_selection(w, c));
                        self.focus_writer(w, c);
                        c.notify();
                    }
                    8 => {
                        self.panel = None;
                        writer.update(c, |writer, c| writer.copy_plain_text(c));
                        self.focus_writer(w, c);
                        c.notify();
                    }
                    2 => {
                        self.panel = None;
                        writer.update(c, |writer, c| writer.paste_from_clipboard(false, w, c));
                        self.focus_writer(w, c);
                        c.notify();
                    }
                    3 => {
                        self.panel = None;
                        writer.update(c, |writer, c| writer.paste_from_clipboard(true, w, c));
                        self.focus_writer(w, c);
                        c.notify();
                    }
                    4 => {
                        self.panel = None;
                        writer.update(c, |writer, c| writer.select_all_content(w, c));
                        self.focus_writer(w, c);
                        c.notify();
                    }
                    5 => {
                        self.panel = None;
                        writer.update(c, |writer, c| writer.insert_paragraph_above(w, c));
                        self.focus_writer(w, c);
                        c.notify();
                    }
                    6 => {
                        self.panel = None;
                        writer.update(c, |writer, c| writer.insert_paragraph_below(w, c));
                        self.focus_writer(w, c);
                        c.notify();
                    }
                    7 => {
                        self.panel = None;
                        self.prompt_insert_image(w, c);
                    }
                    9 => self.copy_as_html(w, c),
                    10 => {
                        self.panel = None;
                        if !self.ai_drawer_open {
                            self.toggle_ai_drawer(w, c);
                        }
                        self.attach_active_selection_to_chat(c);
                        c.notify();
                    }
                    11 => {
                        self.panel = None;
                        self.set_mode(false, false, w, c);
                    }
                    12 => {
                        self.toggle_paragraph_focus(c);
                        self.dismiss(w, c);
                    }
                    13 => {
                        self.toggle_typewriter(w, c);
                        self.dismiss(w, c);
                    }
                    _ => {}
                }
            }
            Panel::Recent => {
                let enabled = self.panel_enabled_indices(c);
                let target = self
                    .panel_highlight
                    .filter(|idx| enabled.contains(idx))
                    .or_else(|| enabled.first().copied());
                if let Some(idx) = target.filter(|&i| i < self.recent.len()) {
                    let path = std::path::PathBuf::from(&self.recent[idx]);
                    self.panel = None;
                    self.open_path(path, w, c);
                }
            }
            Panel::RecentFolders => {
                let enabled = self.panel_enabled_indices(c);
                let target = self
                    .panel_highlight
                    .filter(|idx| enabled.contains(idx))
                    .or_else(|| enabled.first().copied());
                if let Some(idx) = target.filter(|&i| i < self.recent_folders.len()) {
                    let raw = self.recent_folders[idx].clone();
                    let is_current = self.folder.as_ref().is_some_and(|cur| {
                        super::recent_path_key(&cur.to_string_lossy())
                            == super::recent_path_key(&raw)
                    });
                    if is_current {
                        self.dismiss(w, c);
                    } else {
                        self.panel = None;
                        self.panel_highlight = None;
                        self.load_folder(std::path::PathBuf::from(raw), w, c);
                        self.focus_writer(w, c);
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn search_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p().floating();
        div()
            .id("floating-search")
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
            .on_scroll(|_, _, c| c.stop_propagation())
            .absolute()
            .top(px(10.))
            .right(px(20.))
            .w(px(376.))
            .p(px(8.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .bg(rgb(p.paper))
            .border_1()
            .border_color(rgb(p.edge))
            .rounded(px(10.))
            .shadow_lg()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        div().flex_1().min_w_0().child(
                            UiTextField::new("find-field", &self.search, p)
                                .icon("search")
                                .height(30.)
                                .clearable()
                                .recessed()
                                .invalid(self.search_error.is_some()),
                        ),
                    )
                    .child(
                        div()
                            .w(px(46.))
                            .text_center()
                            .text_size(px(11.5))
                            .text_color(rgb(p.muted))
                            .child(if self.matches.is_empty() {
                                "0 / 0".into()
                            } else {
                                format!("{}/{}", self.match_index + 1, self.matches.len())
                            }),
                    )
                    .child(
                        button(
                            "previous-match",
                            "previous",
                            crate::i18n::t(self.prefs.language).search_prev_tooltip,
                            p,
                            cx,
                        )
                        .compact()
                        .quiet()
                        .disabled(self.matches.is_empty())
                        .on_click(cx.listener(|s, _, w, c| s.next_match(false, w, c))),
                    )
                    .child(
                        button(
                            "next-match",
                            "next",
                            crate::i18n::t(self.prefs.language).search_next_tooltip,
                            p,
                            cx,
                        )
                        .compact()
                        .quiet()
                        .disabled(self.matches.is_empty())
                        .on_click(cx.listener(|s, _, w, c| s.next_match(true, w, c))),
                    )
                    .child(
                        UiButton::new(
                            "toggle-replace",
                            crate::i18n::t(self.prefs.language).search_replace_btn,
                            p,
                        )
                        .tone(ButtonTone::Ghost)
                        .scale(ButtonScale::Sm)
                        .active(self.replace_open)
                        .on_click(cx.listener(|s, _, _, c| {
                            s.replace_open = !s.replace_open;
                            c.notify();
                        })),
                    )
                    .child(
                        button(
                            "close-search",
                            "close",
                            crate::i18n::t(self.prefs.language).search_close_tooltip,
                            p,
                            cx,
                        )
                        .compact()
                        .quiet()
                        .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
                    ),
            )
            .child(
                div().flex().items_center().gap(px(4.)).children(
                    [
                        (
                            0,
                            "Aa",
                            crate::i18n::t(self.prefs.language).search_case_tooltip,
                            self.search_options.case,
                        ),
                        (
                            1,
                            crate::i18n::t(self.prefs.language).search_whole_word_label,
                            crate::i18n::t(self.prefs.language).search_whole_word_tooltip,
                            self.search_options.words,
                        ),
                        (
                            2,
                            ".*",
                            crate::i18n::t(self.prefs.language).search_regex_tooltip,
                            self.search_options.regex,
                        ),
                        (
                            3,
                            crate::i18n::t(self.prefs.language).search_in_selection_label,
                            crate::i18n::t(self.prefs.language).search_in_selection_tooltip,
                            self.search_options.scoped,
                        ),
                    ]
                    .into_iter()
                    .map(|(index, label, tip, active)| {
                        Button::new(("search-option", index))
                            .cursor_pointer()
                            .ghost()
                            .h(px(24.))
                            .px(px(8.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(rgb(if active { p.accent } else { p.edge }))
                            .text_size(px(11.5))
                            .text_color(rgb(if active { p.ink } else { p.muted }))
                            .tooltip(tip)
                            .label(label)
                            .when(active, |b| b.bg(rgb(p.hover)))
                            .on_click(
                                cx.listener(move |s, _, w, c| s.toggle_search_option(index, w, c)),
                            )
                    }),
                ),
            )
            .when_some(self.search_error.clone(), |d, error| {
                d.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(p.danger()))
                        .child(error),
                )
            })
            .when(self.replace_open, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div().flex_1().min_w_0().child(
                                UiTextField::new("replace-field", &self.replace, p)
                                    .height(30.)
                                    .clearable()
                                    .recessed(),
                            ),
                        )
                        .child(
                            UiButton::new(
                                "replace-one",
                                crate::i18n::t(self.prefs.language).search_replace_btn,
                                p,
                            )
                            .tone(ButtonTone::Secondary)
                            .scale(ButtonScale::Md)
                            .disabled(self.matches.is_empty())
                            .on_click(cx.listener(|s, _, w, c| s.replace_match(false, w, c))),
                        )
                        .child(
                            UiButton::new(
                                "replace-all",
                                crate::i18n::t(self.prefs.language).search_replace_all_btn,
                                p,
                            )
                            .tone(ButtonTone::Secondary)
                            .scale(ButtonScale::Md)
                            .disabled(self.matches.is_empty())
                            .on_click(cx.listener(|s, _, w, c| s.replace_match(true, w, c))),
                        ),
                )
            })
    }

    pub(super) fn panel_view(
        &self,
        panel: Panel,
        progress: f32,
        interactive: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if matches!(panel, Panel::Appearance) {
            return self.settings_modal(progress, interactive, window, cx);
        }
        if matches!(panel, Panel::UpdateCenter) {
            return self.update_center_modal(progress, interactive, window, cx);
        }
        if matches!(panel, Panel::ShortcutsHelp) {
            return self.shortcuts_help_modal(progress, interactive, window, cx);
        }

        let p = self.p().floating();
        let viewport = window.viewport_size();
        let weak = cx.entity().downgrade();
        let make_dismiss = || {
            let weak = weak.clone();
            move |w: &mut Window, c: &mut App| {
                let _ = weak.update(c, |s, c| s.dismiss(w, c));
            }
        };
        let make_menu_keys = |handle_enter: bool| {
            let weak = weak.clone();
            move |ev: &KeyDownEvent, w: &mut Window, c: &mut App| match ev.keystroke.key.as_str() {
                "down" => {
                    let _ = weak.update(c, |s, c| s.step_panel_menu(1, c));
                    c.stop_propagation();
                }
                "up" => {
                    let _ = weak.update(c, |s, c| s.step_panel_menu(-1, c));
                    c.stop_propagation();
                }
                "enter" if handle_enter => {
                    let _ = weak.update(c, |s, c| s.activate_panel_menu(w, c));
                    c.stop_propagation();
                }
                _ => {}
            }
        };
        let hover_sync = |idx: usize| {
            let weak = weak.clone();
            move |hovered: &bool, _w: &mut Window, c: &mut App| {
                let _ = weak.update(c, |s, c| {
                    let is_view = matches!(s.panel, Some(Panel::View));
                    if *hovered {
                        let want_recent = is_view && idx == 4;
                        let want_export = is_view && idx == 8;
                        if s.panel_highlight != Some(idx)
                            || (is_view
                                && (s.view_recent_submenu != want_recent
                                    || s.view_export_submenu != want_export))
                        {
                            s.panel_highlight = Some(idx);
                            if is_view {
                                s.view_recent_submenu = want_recent;
                                s.view_export_submenu = want_export;
                            }
                            c.notify();
                        }
                    } else if !(is_view && (idx == 4 || idx == 8)) && s.panel_highlight == Some(idx)
                    {
                        s.panel_highlight = None;
                        c.notify();
                    }
                });
            }
        };
        let highlighted = self.panel_highlight;

        match panel {
            Panel::Appearance | Panel::UpdateCenter | Panel::ShortcutsHelp => {
                unreachable!("handled by dedicated modal builders")
            }

            // ── Anchored floating menus (UiMenu + UiMenuRow + UiKbd) ─────────
            Panel::View => {
                let width = 240.0;
                let left_x = platform::titlebar_left_inset(
                    cfg!(target_os = "macos"),
                    window.is_fullscreen(),
                    self.sidebar,
                    false,
                );
                let anchor = point(px(left_x), px(42.));
                let (source, reading) = if let Some(writer) = self.active_writer() {
                    let w = writer.read(cx);
                    (w.editor.source_mode(), w.read_only)
                } else {
                    (false, false)
                };

                let mut menu = UiMenu::new(
                    crate::i18n::t(self.prefs.language).panel_view_and_file,
                    p,
                    anchor,
                    width,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .headerless()
                .compact()
                .on_key_down(make_menu_keys(true));

                let t = crate::i18n::t(self.prefs.language);
                menu = menu
                    // Group 1: 新建与打开
                    .child(
                        UiMenuRow::new("menu-new-doc", t.menu_new_doc, p)
                            .compact()
                            .icon("plus")
                            .shortcut(platform::shortcut("N"))
                            .highlighted(highlighted == Some(0))
                            .on_hover(hover_sync(0))
                            .on_click(cx.listener(|s, _, w, c| {
                                s.panel = None;
                                s.new_document(w, c);
                            })),
                    )
                    .child(
                        UiMenuRow::new("menu-new-window", t.menu_new_window, p)
                            .compact()
                            .icon("window-restore")
                            .shortcut(platform::shift_shortcut("N"))
                            .highlighted(highlighted == Some(1))
                            .on_hover(hover_sync(1))
                            .on_click(cx.listener(|s, _, w, c| {
                                s.panel = None;
                                w.dispatch_action(Box::new(NewWindow), c);
                            })),
                    )
                    .child(
                        UiMenuRow::new("menu-open", t.open_doc_ellipsis, p)
                            .compact()
                            .icon("file")
                            .shortcut(platform::shortcut("O"))
                            .highlighted(highlighted == Some(2))
                            .on_hover(hover_sync(2))
                            .on_click(cx.listener(|s, _, w, c| s.prompt_open(false, w, c))),
                    )
                    .child(
                        UiMenuRow::new("menu-open-folder", t.menu_open_folder, p)
                            .compact()
                            .icon("folder")
                            .shortcut(platform::shift_shortcut("O"))
                            .highlighted(highlighted == Some(3))
                            .on_hover(hover_sync(3))
                            .on_click(cx.listener(|s, _, w, c| s.prompt_open(true, w, c))),
                    )
                    .child(
                        UiMenuRow::new("menu-recent", t.recent_opened, p)
                            .compact()
                            .icon("recovery")
                            .submenu(true)
                            .highlighted(highlighted == Some(4) || self.view_recent_submenu)
                            .on_hover(hover_sync(4))
                            .on_click(cx.listener(|s, _, _, c| {
                                s.view_recent_submenu = true;
                                s.view_export_submenu = false;
                                c.notify();
                            })),
                    )
                    // Group 2: 保存与导出
                    .separator(p)
                    .child(
                        UiMenuRow::new("menu-save", t.fmt_save_doc, p)
                            .compact()
                            .icon("save")
                            .shortcut(platform::shortcut("S"))
                            .highlighted(highlighted == Some(5))
                            .on_hover(hover_sync(5))
                            .on_click(cx.listener(|s, _, w, c| {
                                s.panel = None;
                                s.save(false, None, w, c);
                            })),
                    )
                    .child(
                        UiMenuRow::new("menu-save-as", t.save_as_ellipsis, p)
                            .compact()
                            .icon("save")
                            .shortcut(platform::shift_shortcut("S"))
                            .highlighted(highlighted == Some(6))
                            .on_hover(hover_sync(6))
                            .on_click(cx.listener(|s, _, w, c| s.save(true, None, w, c))),
                    )
                    .child(
                        UiMenuRow::new("menu-save-all", t.menu_save_all, p)
                            .compact()
                            .icon("save")
                            .shortcut(platform::alt_shortcut("S"))
                            .highlighted(highlighted == Some(7))
                            .on_hover(hover_sync(7))
                            .on_click(cx.listener(|s, _, w, c| {
                                s.panel = None;
                                s.save_all(w, c);
                            })),
                    )
                    .child(
                        UiMenuRow::new("menu-export", t.menu_export, p)
                            .compact()
                            .icon("export")
                            .submenu(true)
                            .highlighted(highlighted == Some(8) || self.view_export_submenu)
                            .on_hover(hover_sync(8))
                            .on_click(cx.listener(|s, _, _, c| {
                                s.view_export_submenu = !s.view_export_submenu;
                                c.notify();
                            })),
                    )
                    // Group 3: 视图与模式
                    .separator(p);

                for (offset, label, ic, checked) in [
                    (0usize, t.mode_writing, "edit", !source && !reading),
                    (1, t.mode_markdown_source, "code", source),
                    (2, t.mode_preview, "read", reading),
                ] {
                    let row_idx = 9 + offset;
                    menu = menu.child(
                        UiMenuRow::new(("mode", offset), label, p)
                            .compact()
                            .icon(ic)
                            .shortcut(if offset == 1 {
                                platform::shift_shortcut("M")
                            } else {
                                String::new()
                            })
                            .checked(checked)
                            .highlighted(highlighted == Some(row_idx))
                            .on_hover(hover_sync(row_idx))
                            .on_click(cx.listener(move |s, _, w, c| {
                                s.set_mode(offset == 1, offset == 2, w, c)
                            })),
                    );
                }

                // Group 4: 专注模式与效率工具
                menu = menu
                    .separator(p)
                    .child(
                        UiMenuRow::new("menu-focus-mode", t.fullscreen_immersive, p)
                            .compact()
                            .icon("focus")
                            .shortcut("F11")
                            .checked(self.focus_mode)
                            .highlighted(highlighted == Some(12))
                            .on_hover(hover_sync(12))
                            .on_click(cx.listener(|s, _, w, c| {
                                s.toggle_focus_mode(w, c);
                                s.dismiss(w, c);
                            })),
                    )
                    .child(
                        UiMenuRow::new("menu-paragraph-focus", t.menu_paragraph_focus, p)
                            .compact()
                            .icon("eye")
                            .shortcut("F8")
                            .checked(self.paragraph_focus)
                            .highlighted(highlighted == Some(13))
                            .on_hover(hover_sync(13))
                            .on_click(cx.listener(|s, _, w, c| {
                                s.toggle_paragraph_focus(c);
                                s.dismiss(w, c);
                            })),
                    )
                    .child(
                        UiMenuRow::new("menu-typewriter", t.typewriter_center_mode, p)
                            .compact()
                            .icon("edit")
                            .shortcut("F9")
                            .checked(self.typewriter)
                            .highlighted(highlighted == Some(14))
                            .on_hover(hover_sync(14))
                            .on_click(cx.listener(|s, _, w, c| {
                                s.toggle_typewriter(w, c);
                                s.dismiss(w, c);
                            })),
                    )
                    .child(
                        UiMenuRow::new("menu-insert-format", t.insert_block_ellipsis, p)
                            .compact()
                            .icon("plus")
                            .shortcut("/")
                            .highlighted(highlighted == Some(15))
                            .on_hover(hover_sync(15))
                            .on_click(cx.listener(|s, _, w, c| s.show_panel(Panel::Format, w, c))),
                    )
                    .child(
                        UiMenuRow::new("menu-command-palette", t.menu_command_palette, p)
                            .compact()
                            .icon("search")
                            .shortcut(platform::shortcut("P"))
                            .highlighted(highlighted == Some(16))
                            .on_hover(hover_sync(16))
                            .on_click(cx.listener(|s, _, w, c| s.open_command_palette(w, c))),
                    );

                let submenu_el = if self.view_recent_submenu {
                    let sub_w = 264.0_f32;
                    let sub_left = (f32::from(anchor.x) + width - 2.0)
                        .min((f32::from(viewport.width) - sub_w - 8.0).max(8.0));
                    // 4 compact rows (28px) + 4 gaps (1px) = 116px.
                    let clamped_y = f32::from(anchor.y).max(48.0);
                    let sub_top =
                        (clamped_y + 116.0).min((f32::from(viewport.height) - 120.0).max(8.0));
                    let t = crate::i18n::t(self.prefs.language);
                    let mut card = div()
                        .w(px(sub_w))
                        .p(px(4.))
                        .rounded(px(9.))
                        .bg(rgb(p.paper))
                        .border_1()
                        .border_color(Hsla {
                            a: 0.85,
                            ..rgb(p.edge).into()
                        })
                        .shadow_lg()
                        .flex()
                        .flex_col()
                        .gap(px(1.));
                    if self.recent.is_empty() {
                        card = card.child(
                            div()
                                .px(px(10.))
                                .py(px(8.))
                                .text_size(px(12.))
                                .text_color(rgb(p.muted))
                                .child(t.recent_empty),
                        );
                    } else {
                        for (r_idx, raw_path) in self.recent.iter().take(10).enumerate() {
                            let pb = std::path::PathBuf::from(raw_path);
                            let raw_name = pb
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| raw_path.clone());
                            let label = if self.prefs.hide_md_ext {
                                raw_name
                                    .strip_suffix(".md")
                                    .or_else(|| raw_name.strip_suffix(".markdown"))
                                    .unwrap_or(&raw_name)
                                    .to_owned()
                            } else {
                                raw_name
                            };
                            card = card.child(
                                UiMenuRow::new(("submenu-recent-item", r_idx), label, p)
                                    .compact()
                                    .icon("file")
                                    .on_click(cx.listener(move |s, _, w, c| {
                                        s.panel = None;
                                        s.view_recent_submenu = false;
                                        s.open_path(pb.clone(), w, c);
                                    })),
                            );
                        }
                        card = card.child(div().h(px(1.)).mx(px(6.)).my(px(4.)).bg(rgb(p.edge)));
                        if self.recent.len() > 10 {
                            card = card.child(
                                UiMenuRow::new("submenu-recent-all", t.recent_ellipsis, p)
                                    .compact()
                                    .icon("search")
                                    .on_click(cx.listener(|s, _, w, c| {
                                        s.show_panel(Panel::Recent, w, c);
                                    })),
                            );
                        }
                        card = card.child(
                            UiMenuRow::new("submenu-recent-clear", t.clear_recent_history, p)
                                .compact()
                                .icon("trash")
                                .on_click(cx.listener(|s, _, _, c| {
                                    s.panel = None;
                                    s.view_recent_submenu = false;
                                    s.clear_recent(c);
                                })),
                        );
                    }
                    Some(
                        div()
                            .id("menu-recent-submenu-bridge")
                            .absolute()
                            .left(px(sub_left))
                            .top(px(sub_top))
                            .pl(px(5.))
                            .occlude()
                            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                            .child(card),
                    )
                } else if self.view_export_submenu {
                    let sub_w = 268.0_f32;
                    let sub_left = (f32::from(anchor.x) + width - 2.0)
                        .min((f32::from(viewport.width) - sub_w - 8.0).max(8.0));
                    // UiPopover clamps top to >= 48px; 8 compact rows (28px) + 1 separator (9px) + 9 gaps (1px) = 242px.
                    let clamped_y = f32::from(anchor.y).max(48.0);
                    let sub_top =
                        (clamped_y + 242.0).min((f32::from(viewport.height) - 76.0).max(8.0));
                    let t = crate::i18n::t(self.prefs.language);
                    Some(
                        div()
                            .id("menu-export-submenu-bridge")
                            .absolute()
                            .left(px(sub_left))
                            .top(px(sub_top))
                            .pl(px(5.))
                            .occlude()
                            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                            .child(
                                div()
                                    .w(px(sub_w))
                                    .p(px(4.))
                                    .rounded(px(9.))
                                    .bg(rgb(p.paper))
                                    .border_1()
                                    .border_color(Hsla {
                                        a: 0.85,
                                        ..rgb(p.edge).into()
                                    })
                                    .shadow_lg()
                                    .flex()
                                    .flex_col()
                                    .gap(px(1.))
                                    .child(
                                        UiMenuRow::new("submenu-export-pdf", t.menu_export_pdf, p)
                                            .compact()
                                            .icon("export-pdf")
                                            .on_click(
                                                cx.listener(|s, _, w, c| s.open_export_pdf(w, c)),
                                            ),
                                    )
                                    .child(
                                        UiMenuRow::new(
                                            "submenu-export-docx",
                                            t.menu_export_docx,
                                            p,
                                        )
                                        .compact()
                                        .icon("export-word")
                                        .on_click(cx.listener(|s, _, w, c| s.export_docx(w, c))),
                                    )
                                    .child(
                                        UiMenuRow::new(
                                            "submenu-export-image",
                                            t.menu_export_image,
                                            p,
                                        )
                                        .compact()
                                        .icon("image")
                                        .on_click(cx.listener(|s, _, w, c| s.export_image(w, c))),
                                    )
                                    .child(
                                        UiMenuRow::new(
                                            "submenu-export-html",
                                            t.export_themed_html,
                                            p,
                                        )
                                        .compact()
                                        .icon("export-html")
                                        .shortcut(platform::shift_shortcut("E"))
                                        .on_click(cx.listener(|s, _, w, c| s.export_html(w, c))),
                                    ),
                            ),
                    )
                } else {
                    None
                };

                div()
                    .absolute()
                    .inset_0()
                    .child(menu)
                    .when_some(submenu_el, |d, sub| d.child(sub))
                    .into_any_element()
            }

            Panel::Format => {
                let width = 304.0;
                let anchor = point(
                    (viewport.width - px(width)) / 2.,
                    px(if self.show_toolbar { 88. } else { 48. }),
                );
                let mut menu = UiMenu::new(
                    crate::i18n::t(self.prefs.language).panel_insert_format,
                    p,
                    anchor,
                    width,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .on_key_down(make_menu_keys(true));

                let lang = self.prefs.language;
                for (index, b) in writer::BLOCKS.iter().enumerate() {
                    menu = menu.child(
                        UiMenuRow::new(
                            ("format", index),
                            writer::localized_block_title(index, lang),
                            p,
                        )
                        .icon(b.icon)
                        .shortcut(b.hint)
                        .highlighted(highlighted == Some(index))
                        .on_hover(hover_sync(index))
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.panel = None;
                            if let Some(writer) = s.active_writer() {
                                writer.update(c, |writer, c| writer.block(index, w, c));
                            }
                            c.notify();
                        })),
                    );
                }
                if self
                    .active_writer()
                    .is_some_and(|w| w.read(cx).table_context())
                {
                    menu = menu.separator(p);
                    for (op, b) in writer::TABLE_OPS.iter().enumerate() {
                        let full_idx = writer::BLOCKS.len() + op;
                        menu = menu.child(
                            UiMenuRow::new(
                                ("format-table", op),
                                writer::localized_table_op(op, lang),
                                p,
                            )
                            .icon(b.0)
                            .highlighted(highlighted == Some(full_idx))
                            .on_hover(hover_sync(full_idx))
                            .on_click(cx.listener(
                                move |s, _, w, c| {
                                    s.panel = None;
                                    if let Some(writer) = s.active_writer() {
                                        writer.update(c, |writer, c| writer.block(full_idx, w, c));
                                    }
                                    c.notify();
                                },
                            )),
                        );
                    }
                }
                menu.into_any_element()
            }

            Panel::Tabs => {
                let width = 304.0;
                let anchor = point(
                    viewport.width
                        - px(if platform::has_right_window_controls(window, cx) {
                            117.
                        } else {
                            0.
                        })
                        - px(80. + width),
                    px(48.),
                );
                let title = crate::i18n::t(self.prefs.language).opened_docs_title(self.tabs.len());
                let mut menu = UiMenu::new(
                    title,
                    p,
                    anchor,
                    width,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .on_key_down(make_menu_keys(true));

                let mut tab_rows = div()
                    .id("tabs-popover-list")
                    .max_h(px(340.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(2.));

                for (index, tab) in self.tabs.iter().enumerate() {
                    let dirty = tab.dirty(cx);
                    let display_name =
                        super::views::display_note_name(&tab.name, self.prefs.hide_md_ext);
                    let parent_hint = tab
                        .path
                        .as_ref()
                        .and_then(|path| path.parent())
                        .and_then(|dir| dir.file_name())
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| {
                            if dirty {
                                crate::i18n::t(self.prefs.language).status_unsaved.into()
                            } else {
                                String::new()
                            }
                        });
                    let full_tooltip = tab
                        .path
                        .as_ref()
                        .map(|path| crate::storage::display_path(path))
                        .unwrap_or_else(|| tab.name.clone());
                    let active = index == self.active;
                    let is_hl = highlighted == Some(index);
                    let row_bg: Hsla = if active {
                        p.accent_soft(if p.dark { 0.14 } else { 0.08 })
                    } else if is_hl {
                        rgb(p.hover).into()
                    } else {
                        transparent_black()
                    };
                    let hover_bg: Hsla = if active {
                        p.accent_soft(if p.dark { 0.20 } else { 0.12 })
                    } else {
                        rgb(p.hover).into()
                    };
                    let hover_cb = hover_sync(index);
                    tab_rows = tab_rows.child(
                        div()
                            .id(("all-tab-wrap", tab.id))
                            .test_support()
                            .w_full()
                            .h(px(36.))
                            .px(px(8.))
                            .rounded(px(7.))
                            .bg(row_bg)
                            .hover(move |s| s.bg(hover_bg))
                            .active(move |s| s.bg(rgb(p.pressed)))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .on_hover(move |h, w, c| hover_cb(h, w, c))
                            .on_click(cx.listener(move |s, _, w, c| {
                                s.panel = None;
                                s.activate(index, w, c);
                            }))
                            .tooltip(move |w, c| {
                                gpui_kit::component::tooltip::Tooltip::new(full_tooltip.clone())
                                    .build(w, c)
                            })
                            .child(
                                div()
                                    .size(px(14.))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(rgb(if active { p.accent } else { p.muted }))
                                    .child(icon("file").with_size(px(14.))),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(12.5))
                                            .font_weight(if active {
                                                FontWeight::MEDIUM
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(rgb(p.ink))
                                            .child(display_name),
                                    )
                                    .when(dirty, |d| {
                                        d.child(
                                            div()
                                                .size(px(5.))
                                                .flex_shrink_0()
                                                .rounded_full()
                                                .bg(rgb(p.accent)),
                                        )
                                    }),
                            )
                            .when(!parent_hint.is_empty(), |d| {
                                d.child(
                                    div()
                                        .max_w(px(72.))
                                        .flex_shrink_0()
                                        .truncate()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.muted))
                                        .child(parent_hint),
                                )
                            })
                            .child(
                                div()
                                    .id(("all-tab-close", tab.id))
                                    .size(px(22.))
                                    .flex_shrink_0()
                                    .rounded(px(5.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(rgb(if is_hl { p.ink } else { p.muted }))
                                    .hover(move |s| s.bg(rgb(p.pressed)).text_color(rgb(p.ink)))
                                    .on_mouse_down(MouseButton::Left, |_, _, c| {
                                        c.stop_propagation()
                                    })
                                    .on_click(cx.listener(move |s, _, w, c| {
                                        c.stop_propagation();
                                        s.request_close(index, w, c);
                                        if s.tabs.is_empty() {
                                            s.panel = None;
                                        }
                                    }))
                                    .child(if active && !is_hl {
                                        icon("check")
                                            .with_size(px(13.))
                                            .text_color(rgb(p.accent))
                                            .into_any_element()
                                    } else {
                                        icon("close").with_size(px(12.)).into_any_element()
                                    }),
                            ),
                    );
                }
                let active_idx = self.active;
                let has_multi = self.tabs.len() > 1;
                let footer_action = |id: &'static str, label: &'static str| {
                    div()
                        .id(id)
                        .px(px(8.))
                        .py(px(4.))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .text_size(px(11.5))
                        .text_color(rgb(p.muted))
                        .hover(move |s| s.bg(rgb(p.hover)).text_color(rgb(p.ink)))
                        .active(move |s| s.bg(rgb(p.pressed)))
                        .child(label)
                };
                menu = menu.child(tab_rows).when(has_multi, |m| {
                    m.separator(p).child(
                        div()
                            .w_full()
                            .pt(px(2.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(2.))
                            .child(
                                footer_action(
                                    "tabs-close-others",
                                    crate::i18n::t(self.prefs.language).close_others,
                                )
                                .on_click(cx.listener(
                                    move |s, _, w, c| {
                                        s.close_other_tabs(active_idx, w, c);
                                    },
                                )),
                            )
                            .child(
                                footer_action(
                                    "tabs-close-right",
                                    crate::i18n::t(self.prefs.language).close_to_right,
                                )
                                .on_click(cx.listener(
                                    move |s, _, w, c| {
                                        s.close_tabs_right(active_idx, w, c);
                                    },
                                )),
                            )
                            .child(
                                footer_action(
                                    "tabs-close-clean",
                                    crate::i18n::t(self.prefs.language).close_unmodified,
                                )
                                .on_click(cx.listener(
                                    |s, _, w, c| {
                                        s.close_clean_tabs(w, c);
                                    },
                                )),
                            ),
                    )
                });
                menu.into_any_element()
            }

            Panel::Document(id) => {
                let mut menu = UiMenu::new(
                    crate::i18n::t(self.prefs.language).panel_doc_actions,
                    p,
                    self.panel_anchor,
                    UiMenu::WIDTH_WITH_SHORTCUTS,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .headerless()
                .compact()
                .on_key_down(make_menu_keys(true));

                if let Some(index) = self.tabs.iter().position(|t| t.id == id) {
                    let tab = &self.tabs[index];
                    let delete_path = tab.path.clone();
                    let tab_saving = tab.saving;
                    menu = menu
                        .child(
                            UiMenuLabel::new(tab.name.clone(), p)
                                .id("context-document-name")
                                .first(),
                        )
                        .separator(p);
                    if let Some(path) = tab.path.clone() {
                        let p_rename = path.clone();
                        let p_reveal = path.clone();
                        let p_copy_file = path.clone();
                        let p_copy = path;
                        let t = crate::i18n::t(self.prefs.language);
                        menu = menu
                            .child(
                                UiMenuRow::new("context-rename", t.dlg_rename_ellipsis, p)
                                    .compact()
                                    .icon("edit")
                                    .disabled(tab.saving)
                                    .highlighted(highlighted == Some(0))
                                    .on_hover(hover_sync(0))
                                    .on_click(cx.listener(move |s, _, w, c| {
                                        s.open_rename_file(p_rename.clone(), w, c);
                                    })),
                            )
                            .child(
                                UiMenuRow::new("context-reveal", t.dlg_reveal_in_explorer, p)
                                    .compact()
                                    .icon("folder")
                                    .highlighted(highlighted == Some(1))
                                    .on_hover(hover_sync(1))
                                    .on_click(cx.listener(move |s, _, w, c| {
                                        s.reveal_in_file_manager(&p_reveal);
                                        s.dismiss(w, c);
                                    })),
                            )
                            .child(
                                UiMenuRow::new("copy-file", t.dlg_copy_file, p)
                                    .compact()
                                    .icon("file")
                                    .highlighted(highlighted == Some(7))
                                    .on_hover(hover_sync(7))
                                    .on_click(cx.listener(move |s, _, w, c| {
                                        s.copy_file_to_clipboard(p_copy_file.clone(), c);
                                        s.dismiss(w, c);
                                    })),
                            )
                            .child(
                                UiMenuRow::new("copy-path", t.copy_full_path, p)
                                    .compact()
                                    .icon("copy")
                                    .highlighted(highlighted == Some(2))
                                    .on_hover(hover_sync(2))
                                    .on_click(cx.listener(move |s, _, w, c| {
                                        c.write_to_clipboard(ClipboardItem::new_string(
                                            crate::storage::display_path(&p_copy),
                                        ));
                                        s.dismiss(w, c);
                                        s.notice = Some(
                                            crate::i18n::t(s.prefs.language)
                                                .notice_copied_file_path
                                                .into(),
                                        );
                                    })),
                            )
                            .separator(p);
                    }
                    menu = menu
                        .child(
                            UiMenuRow::new(
                                "context-save",
                                crate::i18n::t(self.prefs.language).save_this_doc,
                                p,
                            )
                            .compact()
                            .icon("save")
                            .shortcut(platform::shortcut("S"))
                            .highlighted(highlighted == Some(3))
                            .on_hover(hover_sync(3))
                            .on_click(cx.listener(
                                move |s, _, w, c| {
                                    s.activate(index, w, c);
                                    s.panel = None;
                                    s.save(false, None, w, c);
                                },
                            )),
                        )
                        .child(
                            UiMenuRow::new(
                                "reload-file",
                                crate::i18n::t(self.prefs.language).reload_from_disk,
                                p,
                            )
                            .compact()
                            .icon("refresh")
                            .disabled(tab.path.is_none() || tab.saving)
                            .highlighted(highlighted == Some(4))
                            .on_hover(hover_sync(4))
                            .on_click(cx.listener(move |s, _, w, c| s.request_reload(id, w, c))),
                        )
                        .separator(p)
                        .child(
                            UiMenuRow::new(
                                "context-close",
                                crate::i18n::t(self.prefs.language).close_this_doc,
                                p,
                            )
                            .compact()
                            .icon("close")
                            .shortcut(platform::shortcut("W"))
                            .danger(true)
                            .highlighted(highlighted == Some(5))
                            .on_hover(hover_sync(5))
                            .on_click(cx.listener(move |s, _, w, c| s.request_close(index, w, c))),
                        )
                        .when(self.tabs.len() > 1, |m| {
                            m.child(
                                UiMenuRow::new(
                                    "context-close-others",
                                    crate::i18n::t(self.prefs.language).close_other_tabs,
                                    p,
                                )
                                .compact()
                                .icon("close")
                                .on_click(cx.listener(
                                    move |s, _, w, c| {
                                        s.close_other_tabs(index, w, c);
                                    },
                                )),
                            )
                            .child(
                                UiMenuRow::new(
                                    "context-close-right",
                                    crate::i18n::t(self.prefs.language).close_right_tabs,
                                    p,
                                )
                                .compact()
                                .icon("close")
                                .disabled(index + 1 >= self.tabs.len())
                                .on_click(cx.listener(
                                    move |s, _, w, c| {
                                        s.close_tabs_right(index, w, c);
                                    },
                                )),
                            )
                            .child(
                                UiMenuRow::new(
                                    "context-close-clean",
                                    crate::i18n::t(self.prefs.language).close_all_unmodified_tabs,
                                    p,
                                )
                                .compact()
                                .icon("close")
                                .on_click(cx.listener(
                                    |s, _, w, c| {
                                        s.close_clean_tabs(w, c);
                                    },
                                )),
                            )
                        })
                        .when_some(delete_path, |m, p_delete| {
                            m.separator(p).child(
                                UiMenuRow::new(
                                    "context-delete",
                                    crate::i18n::t(self.prefs.language).dlg_delete_file_ellipsis,
                                    p,
                                )
                                .compact()
                                .icon("trash")
                                .danger(true)
                                .disabled(tab_saving)
                                .highlighted(highlighted == Some(6))
                                .on_hover(hover_sync(6))
                                .on_click(cx.listener(
                                    move |s, _, w, c| {
                                        s.show_panel(Panel::DeleteFile(p_delete.clone()), w, c);
                                    },
                                )),
                            )
                        });
                }
                menu.into_any_element()
            }

            Panel::Recent => {
                let width = 400.0;
                let anchor = point(viewport.width - px(width + 16.), px(48.));
                let query = self.recent_filter.read(cx).value().to_lowercase();
                let mut count = 0;
                let mut rows = div()
                    .id("recent-list")
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(2.));
                for (index, path) in self.recent.iter().enumerate() {
                    if !path.to_lowercase().contains(&query) {
                        continue;
                    }
                    count += 1;
                    let path = std::path::PathBuf::from(path);
                    let open = path.clone();
                    rows = rows.child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(2.))
                            .child(
                                UiMenuRow::new(
                                    ("recent", index),
                                    path.file_name()
                                        .unwrap_or_default()
                                        .to_string_lossy()
                                        .into_owned(),
                                    p,
                                )
                                .icon("file")
                                .flex_fill()
                                .highlighted(highlighted == Some(index))
                                .tooltip(crate::storage::display_path(&path))
                                .on_hover(hover_sync(index))
                                .on_click(cx.listener(
                                    move |s, _, w, c| {
                                        s.panel = None;
                                        s.open_path(open.clone(), w, c);
                                    },
                                )),
                            )
                            .child(
                                button(
                                    ("forget-recent", index),
                                    "close",
                                    crate::i18n::t(self.prefs.language).remove_recent_item,
                                    p,
                                    cx,
                                )
                                .compact()
                                .quiet()
                                .on_click(cx.listener(
                                    move |s, _, _, c| {
                                        if let Some(raw) = s.recent.get(index).cloned() {
                                            s.forget_recent(std::path::Path::new(&raw), c);
                                        }
                                    },
                                )),
                            ),
                    );
                }
                if self.recent.is_empty() {
                    rows = rows.child(
                        div()
                            .py(px(24.))
                            .px(px(10.))
                            .text_size(px(12.5))
                            .text_color(rgb(p.muted))
                            .child(crate::i18n::t(self.prefs.language).recent_empty),
                    );
                } else if count == 0 {
                    rows = rows.child(
                        div()
                            .py(px(24.))
                            .px(px(10.))
                            .text_size(px(12.5))
                            .text_color(rgb(p.muted))
                            .child(crate::i18n::t(self.prefs.language).recent_no_match),
                    );
                }

                UiMenu::new(
                    crate::i18n::t(self.prefs.language).recent_opened,
                    p,
                    anchor,
                    width,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .on_key_down(make_menu_keys(false))
                .child(
                    div().px(px(2.)).pb(px(4.)).child(
                        UiTextField::new("recent-filter-field", &self.recent_filter, p)
                            .icon("search")
                            .height(32.)
                            .clearable()
                            .recessed()
                            .aria_label(crate::i18n::t(self.prefs.language).recent_search_aria),
                    ),
                )
                .child(rows)
                .separator(p)
                .child(
                    UiMenuRow::new(
                        "clear-recent",
                        crate::i18n::t(self.prefs.language).recent_clear,
                        p,
                    )
                    .icon("recovery")
                    .danger(!self.recent.is_empty())
                    .disabled(self.recent.is_empty())
                    .on_click(cx.listener(|s, _, _, c| {
                        s.recent.clear();
                        s.session_changed();
                        if !s.ephemeral {
                            super::sync_os_jump_list(&[], s.prefs.language, c);
                        }
                        c.notify();
                    })),
                )
                .into_any_element()
            }

            Panel::RecentFolders => {
                let t = crate::i18n::t(self.prefs.language);
                let width = self.sidebar_width.clamp(288.0, 380.0);
                let bottom_offset = if self.focus_mode { 50. } else { 74. };
                let anchor = point(px(8.), viewport.height - px(bottom_offset));
                let active_folder_key = self
                    .folder
                    .as_ref()
                    .map(|f| super::recent_path_key(&f.to_string_lossy()));
                let rm_tip = t.remove_recent_folder;
                let mut rows = div()
                    .id("recent-folders-list")
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(2.));

                for (index, raw_path) in self.recent_folders.iter().enumerate() {
                    let path = std::path::PathBuf::from(raw_path);
                    let open_path = path.clone();
                    let rm_path = path.clone();
                    let full_display = crate::storage::display_path(&path);
                    let folder_name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| full_display.clone());
                    let parent_hint = path
                        .parent()
                        .map(crate::storage::display_path)
                        .filter(|s| !s.is_empty());
                    let is_active = active_folder_key.as_deref()
                        == Some(super::recent_path_key(raw_path).as_str());
                    let is_hl = highlighted == Some(index);
                    let row_bg: Hsla = if is_active {
                        p.accent_soft(if p.dark { 0.14 } else { 0.08 })
                    } else if is_hl {
                        rgb(p.hover).into()
                    } else {
                        transparent_black()
                    };
                    let hover_bg: Hsla = if is_active {
                        p.accent_soft(if p.dark { 0.20 } else { 0.12 })
                    } else {
                        rgb(p.hover).into()
                    };
                    let hover_cb = hover_sync(index);
                    let tip_full = full_display.clone();
                    rows = rows.child(
                        div()
                            .id(("recent-folder-row", index))
                            .test_support()
                            .w_full()
                            .min_h(px(if parent_hint.is_some() { 42. } else { 34. }))
                            .px(px(8.))
                            .py(px(5.))
                            .rounded(px(7.))
                            .bg(row_bg)
                            .hover(move |s| s.bg(hover_bg))
                            .active(move |s| s.bg(rgb(p.pressed)))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .on_hover(move |h, w, c| hover_cb(h, w, c))
                            .on_click(cx.listener(move |s, _, w, c| {
                                if is_active {
                                    s.dismiss(w, c);
                                } else {
                                    s.panel = None;
                                    s.panel_highlight = None;
                                    s.load_folder(open_path.clone(), w, c);
                                    s.focus_writer(w, c);
                                }
                            }))
                            .tooltip(move |w, c| {
                                gpui_kit::component::tooltip::Tooltip::new(tip_full.clone())
                                    .build(w, c)
                            })
                            .child(
                                div()
                                    .size(px(15.))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(rgb(if is_active || is_hl {
                                        p.accent
                                    } else {
                                        p.muted
                                    }))
                                    .child(
                                        icon(if is_active { "check" } else { "folder" })
                                            .with_size(px(14.5)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(1.))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(12.5))
                                            .font_weight(if is_active {
                                                FontWeight::MEDIUM
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(rgb(p.ink))
                                            .child(folder_name),
                                    )
                                    .when_some(parent_hint, |d, parent| {
                                        d.child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(px(11.))
                                                .text_color(rgb(p.muted))
                                                .child(parent),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .id(("forget-recent-folder", index))
                                    .size(px(22.))
                                    .flex_shrink_0()
                                    .rounded(px(5.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(rgb(if is_hl { p.ink } else { p.muted }))
                                    .hover(move |s| s.bg(rgb(p.pressed)).text_color(rgb(p.ink)))
                                    .tooltip(move |w, c| {
                                        gpui_kit::component::tooltip::Tooltip::new(rm_tip)
                                            .build(w, c)
                                    })
                                    .on_mouse_down(MouseButton::Left, |_, _, c| {
                                        c.stop_propagation()
                                    })
                                    .on_click(cx.listener(move |s, _, _, c| {
                                        c.stop_propagation();
                                        s.forget_recent_folder(&rm_path, c);
                                    }))
                                    .child(icon("close").with_size(px(11.5))),
                            ),
                    );
                }

                if self.recent_folders.is_empty() {
                    rows = rows.child(
                        div()
                            .py(px(18.))
                            .px(px(10.))
                            .text_size(px(12.5))
                            .text_color(rgb(p.muted))
                            .child(t.recent_folders_empty),
                    );
                }

                UiMenu::new(
                    t.recent_folders,
                    p,
                    anchor,
                    width,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .above()
                .on_key_down(make_menu_keys(true))
                .child(rows)
                .separator(p)
                .child(
                    UiMenuRow::new("browse-other-folder", t.browse_other_folder, p)
                        .compact()
                        .icon("folder")
                        .on_click(cx.listener(|s, _, w, c| {
                            s.panel = None;
                            s.prompt_open(true, w, c);
                        })),
                )
                .child(
                    UiMenuRow::new("clear-recent-folders", t.clear_recent_folders, p)
                        .compact()
                        .icon("recovery")
                        .danger(!self.recent_folders.is_empty())
                        .disabled(self.recent_folders.is_empty())
                        .on_click(cx.listener(|s, _, _, c| {
                            s.clear_recent_folders(c);
                        })),
                )
                .into_any_element()
            }

            Panel::ContextMenu => {
                let t = crate::i18n::t(self.prefs.language);
                let (readonly, has_sel) = self
                    .active_writer()
                    .map(|w| {
                        let r = w.read(cx);
                        (r.read_only, r.has_selection())
                    })
                    .unwrap_or((true, false));

                let mut menu = UiMenu::new(
                    t.panel_edit_actions,
                    p,
                    self.panel_anchor,
                    UiMenu::WIDTH_WITH_SHORTCUTS,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .headerless()
                .compact()
                .on_key_down(make_menu_keys(true))
                .on_right_click_outside(cx.listener(
                    |s, ev: &MouseDownEvent, w, c| {
                        let Some(writer) = s.active_writer() else {
                            return;
                        };
                        let editor_bounds = writer.read(c).scroll.bounds();
                        if editor_bounds.contains(&ev.position) {
                            s.panel_anchor = ev.position;
                            s.panel_epoch = s.panel_epoch.wrapping_add(1);
                            s.panel_highlight = None;
                            s.panel = Some(Panel::ContextMenu);
                            w.focus(&s.panel_focus, c);
                            c.notify();
                        } else {
                            s.dismiss(w, c);
                        }
                    },
                ));

                if readonly {
                    menu = menu
                        .child(
                            UiMenuRow::new("ctx-copy", t.ctx_copy, p)
                                .compact()
                                .icon("copy")
                                .shortcut(platform::shortcut("C"))
                                .disabled(!has_sel)
                                .highlighted(highlighted == Some(1))
                                .on_hover(hover_sync(1))
                                .on_click(cx.listener(|s, _, w, c| {
                                    s.panel = None;
                                    if let Some(writer) = s.active_writer() {
                                        writer.update(c, |writer, c| {
                                            writer.copy_current_selection(w, c)
                                        });
                                    }
                                    s.focus_writer(w, c);
                                    c.notify();
                                })),
                        )
                        .child(
                            UiMenuRow::new("ctx-copy-plain", t.ctx_copy_plain, p)
                                .compact()
                                .icon("paragraph")
                                .shortcut(platform::shift_shortcut("C"))
                                .disabled(!has_sel)
                                .highlighted(highlighted == Some(8))
                                .on_hover(hover_sync(8))
                                .on_click(cx.listener(|s, _, w, c| {
                                    s.panel = None;
                                    if let Some(writer) = s.active_writer() {
                                        writer.update(c, |writer, c| writer.copy_plain_text(c));
                                    }
                                    s.focus_writer(w, c);
                                    c.notify();
                                })),
                        )
                        .child(
                            UiMenuRow::new("ctx-select-all", t.ctx_select_all, p)
                                .compact()
                                .icon("outline")
                                .shortcut(platform::shortcut("A"))
                                .highlighted(highlighted == Some(4))
                                .on_hover(hover_sync(4))
                                .on_click(cx.listener(|s, _, w, c| {
                                    s.panel = None;
                                    if let Some(writer) = s.active_writer() {
                                        writer
                                            .update(c, |writer, c| writer.select_all_content(w, c));
                                    }
                                    s.focus_writer(w, c);
                                    c.notify();
                                })),
                        )
                        .separator(p)
                        .child(
                            UiMenuRow::new("ctx-copy-html", t.copy_as_html, p)
                                .compact()
                                .icon("code")
                                .highlighted(highlighted == Some(9))
                                .on_hover(hover_sync(9))
                                .on_click(cx.listener(|s, _, w, c| s.copy_as_html(w, c))),
                        )
                        .child(
                            UiMenuRow::new("ctx-enter-write", t.switch_to_write_mode, p)
                                .compact()
                                .icon("edit")
                                .highlighted(highlighted == Some(11))
                                .on_hover(hover_sync(11))
                                .on_click(cx.listener(|s, _, w, c| {
                                    s.panel = None;
                                    s.set_mode(false, false, w, c);
                                })),
                        );
                } else {
                    // Group 1: Clipboard (core muscle memory)
                    menu = menu
                        .child(
                            UiMenuRow::new("ctx-cut", t.ctx_cut, p)
                                .compact()
                                .icon("close")
                                .shortcut(platform::shortcut("X"))
                                .disabled(!has_sel)
                                .highlighted(highlighted == Some(0))
                                .on_hover(hover_sync(0))
                                .on_click(cx.listener(|s, _, w, c| {
                                    s.panel = None;
                                    if let Some(writer) = s.active_writer() {
                                        writer.update(c, |writer, c| {
                                            writer.cut_current_selection(w, c)
                                        });
                                    }
                                    s.focus_writer(w, c);
                                    c.notify();
                                })),
                        )
                        .child(
                            UiMenuRow::new("ctx-copy", t.ctx_copy, p)
                                .compact()
                                .icon("copy")
                                .shortcut(platform::shortcut("C"))
                                .disabled(!has_sel)
                                .highlighted(highlighted == Some(1))
                                .on_hover(hover_sync(1))
                                .on_click(cx.listener(|s, _, w, c| {
                                    s.panel = None;
                                    if let Some(writer) = s.active_writer() {
                                        writer.update(c, |writer, c| {
                                            writer.copy_current_selection(w, c)
                                        });
                                    }
                                    s.focus_writer(w, c);
                                    c.notify();
                                })),
                        )
                        .child(
                            UiMenuRow::new("ctx-copy-plain", t.ctx_copy_plain, p)
                                .compact()
                                .icon("paragraph")
                                .shortcut(platform::shift_shortcut("C"))
                                .disabled(!has_sel)
                                .highlighted(highlighted == Some(8))
                                .on_hover(hover_sync(8))
                                .on_click(cx.listener(|s, _, w, c| {
                                    s.panel = None;
                                    if let Some(writer) = s.active_writer() {
                                        writer.update(c, |writer, c| writer.copy_plain_text(c));
                                    }
                                    s.focus_writer(w, c);
                                    c.notify();
                                })),
                        )
                        .child(
                            UiMenuRow::new("ctx-paste", t.ctx_paste, p)
                                .compact()
                                .icon("file")
                                .shortcut(platform::shortcut("V"))
                                .highlighted(highlighted == Some(2))
                                .on_hover(hover_sync(2))
                                .on_click(cx.listener(|s, _, w, c| {
                                    s.panel = None;
                                    if let Some(writer) = s.active_writer() {
                                        writer.update(c, |writer, c| {
                                            writer.paste_from_clipboard(false, w, c)
                                        });
                                    }
                                    s.focus_writer(w, c);
                                    c.notify();
                                })),
                        )
                        .child(
                            UiMenuRow::new("ctx-paste-plain", t.ctx_paste_plain, p)
                                .compact()
                                .icon("paragraph")
                                .shortcut(platform::shift_shortcut("V"))
                                .highlighted(highlighted == Some(3))
                                .on_hover(hover_sync(3))
                                .on_click(cx.listener(|s, _, w, c| {
                                    s.panel = None;
                                    if let Some(writer) = s.active_writer() {
                                        writer.update(c, |writer, c| {
                                            writer.paste_from_clipboard(true, w, c)
                                        });
                                    }
                                    s.focus_writer(w, c);
                                    c.notify();
                                })),
                        )
                        .child(
                            UiMenuRow::new("ctx-select-all", t.ctx_select_all, p)
                                .compact()
                                .icon("outline")
                                .shortcut(platform::shortcut("A"))
                                .highlighted(highlighted == Some(4))
                                .on_hover(hover_sync(4))
                                .on_click(cx.listener(|s, _, w, c| {
                                    s.panel = None;
                                    if let Some(writer) = s.active_writer() {
                                        writer
                                            .update(c, |writer, c| writer.select_all_content(w, c));
                                    }
                                    s.focus_writer(w, c);
                                    c.notify();
                                })),
                        )
                        // Group 2: Paragraph & Block structure
                        .separator(p)
                        .child(
                            UiMenuRow::new("ctx-para-above", t.ctx_insert_para_above, p)
                                .compact()
                                .icon("row-above")
                                .highlighted(highlighted == Some(5))
                                .on_hover(hover_sync(5))
                                .on_click(cx.listener(|s, _, w, c| {
                                    s.panel = None;
                                    if let Some(writer) = s.active_writer() {
                                        writer.update(c, |writer, c| {
                                            writer.insert_paragraph_above(w, c)
                                        });
                                    }
                                    s.focus_writer(w, c);
                                    c.notify();
                                })),
                        )
                        .child(
                            UiMenuRow::new("ctx-para-below", t.ctx_insert_para_below, p)
                                .compact()
                                .icon("row-below")
                                .highlighted(highlighted == Some(6))
                                .on_hover(hover_sync(6))
                                .on_click(cx.listener(|s, _, w, c| {
                                    s.panel = None;
                                    if let Some(writer) = s.active_writer() {
                                        writer.update(c, |writer, c| {
                                            writer.insert_paragraph_below(w, c)
                                        });
                                    }
                                    s.focus_writer(w, c);
                                    c.notify();
                                })),
                        )
                        .child(
                            UiMenuRow::new("ctx-insert-image", t.ctx_insert_image, p)
                                .compact()
                                .icon("image")
                                .highlighted(highlighted == Some(7))
                                .on_hover(hover_sync(7))
                                .on_click(cx.listener(|s, _, w, c| {
                                    s.panel = None;
                                    s.prompt_insert_image(w, c);
                                })),
                        )
                        // Group 3: Writing focus & export
                        .separator(p)
                        .child(
                            UiMenuRow::new("ctx-focus", t.menu_paragraph_focus, p)
                                .compact()
                                .icon("eye")
                                .shortcut("F8")
                                .checked(self.paragraph_focus)
                                .highlighted(highlighted == Some(12))
                                .on_hover(hover_sync(12))
                                .on_click(cx.listener(|s, _, w, c| {
                                    s.toggle_paragraph_focus(c);
                                    s.dismiss(w, c);
                                })),
                        )
                        .child(
                            UiMenuRow::new("ctx-typewriter", t.menu_typewriter, p)
                                .compact()
                                .icon("edit")
                                .shortcut("F9")
                                .checked(self.typewriter)
                                .highlighted(highlighted == Some(13))
                                .on_hover(hover_sync(13))
                                .on_click(cx.listener(|s, _, w, c| {
                                    s.toggle_typewriter(w, c);
                                    s.dismiss(w, c);
                                })),
                        )
                        .separator(p)
                        .child(
                            UiMenuRow::new("ctx-copy-html", t.copy_as_html, p)
                                .compact()
                                .icon("code")
                                .highlighted(highlighted == Some(9))
                                .on_hover(hover_sync(9))
                                .on_click(cx.listener(|s, _, w, c| s.copy_as_html(w, c))),
                        );

                    if self.prefs.ai.enabled && has_sel {
                        menu = menu.child(
                            UiMenuRow::new("ctx-ai-assist", t.ctx_ai_assist, p)
                                .compact()
                                .icon("sparkles")
                                .shortcut(platform::shift_shortcut("K"))
                                .highlighted(highlighted == Some(10))
                                .on_hover(hover_sync(10))
                                .on_click(cx.listener(|s, _, w, c| {
                                    s.panel = None;
                                    if !s.ai_drawer_open {
                                        s.toggle_ai_drawer(w, c);
                                    }
                                    s.attach_active_selection_to_chat(c);
                                    c.notify();
                                })),
                        );
                    }
                }

                menu.into_any_element()
            }

            Panel::FolderSearch => {
                let hits = self.folder_search_results.clone();
                let active_idx = highlighted.unwrap_or(0).min(hits.len().saturating_sub(1));
                let has_folder = self.folder.is_some();
                let query_empty = self.folder_search_query.read(cx).value().trim().is_empty();
                let mut list = div()
                    .id("folder-search-list")
                    .max_h(px(360.))
                    .overflow_y_scroll()
                    .track_scroll(&self.command_scroll)
                    .pr(px(4.))
                    .flex()
                    .flex_col()
                    .gap(px(2.));
                if !has_folder {
                    list = list.child(
                        div()
                            .py(px(28.))
                            .text_center()
                            .text_size(px(13.))
                            .text_color(rgb(p.muted))
                            .child(crate::i18n::t(self.prefs.language).folder_search_need_folder),
                    );
                } else if self.folder_search_loading {
                    list = list.child(
                        div()
                            .w_full()
                            .py(px(28.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(UiLoading::centered(
                                crate::i18n::t(self.prefs.language).folder_search_loading,
                                p,
                            )),
                    );
                } else if query_empty {
                    list = list.child(
                        div()
                            .py(px(28.))
                            .text_center()
                            .text_size(px(13.))
                            .text_color(rgb(p.muted))
                            .child(crate::i18n::t(self.prefs.language).folder_search_empty_query),
                    );
                } else if hits.is_empty() {
                    list = list.child(
                        div()
                            .py(px(28.))
                            .text_center()
                            .text_size(px(13.))
                            .text_color(rgb(p.muted))
                            .child(crate::i18n::t(self.prefs.language).folder_search_no_results),
                    );
                } else {
                    for (idx, hit) in hits.into_iter().take(80).enumerate() {
                        let is_hl = idx == active_idx;
                        let hover_cb = hover_sync(idx);
                        let row_bg: Hsla = if is_hl {
                            rgb(p.hover).into()
                        } else {
                            transparent_black()
                        };
                        let rel = self
                            .folder
                            .as_ref()
                            .and_then(|root| hit.path.strip_prefix(root).ok())
                            .unwrap_or(&hit.path)
                            .to_string_lossy()
                            .into_owned();
                        let line_label = format!(":{}", hit.line);
                        let snippet = hit.snippet.clone();
                        let hit_click = hit.clone();
                        list = list.child(
                            div()
                                .id(("fsearch-wrap", idx))
                                .w_full()
                                .on_hover(move |h, w, c| hover_cb(h, w, c))
                                .child(
                                    Button::new(("fsearch-item", idx))
                                        .cursor_pointer()
                                        .ghost()
                                        .h(px(48.))
                                        .w_full()
                                        .px(px(10.))
                                        .rounded(px(7.5))
                                        .justify_start()
                                        .bg(row_bg)
                                        .text_color(rgb(p.ink))
                                        .accessibility_label(format!("{rel}{line_label}"))
                                        .child(
                                            div()
                                                .w_full()
                                                .min_w_0()
                                                .flex()
                                                .flex_col()
                                                .gap(px(2.))
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .min_w_0()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(6.))
                                                        .child(
                                                            div()
                                                                .text_size(px(12.5))
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(rgb(if is_hl {
                                                                    p.accent
                                                                } else {
                                                                    p.ink
                                                                }))
                                                                .truncate()
                                                                .child(rel),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(11.))
                                                                .text_color(rgb(p.muted))
                                                                .flex_shrink_0()
                                                                .child(line_label),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .min_w_0()
                                                        .text_size(px(11.5))
                                                        .text_color(rgb(p.muted))
                                                        .truncate()
                                                        .child(snippet),
                                                ),
                                        )
                                        .on_click(cx.listener(move |s, _, w, c| {
                                            s.open_folder_match(hit_click.clone(), w, c)
                                        })),
                                ),
                        );
                    }
                }
                let list_wrap = div()
                    .relative()
                    .w_full()
                    .child(list)
                    .vertical_scrollbar(&self.command_scroll);

                UiDialog::new(
                    crate::i18n::t(self.prefs.language).folder_search_title,
                    p,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .width(580.0)
                .dismiss_on_backdrop(true)
                .compact_body()
                .on_key_down(make_menu_keys(false))
                .body_child(
                    UiTextField::new("folder-search-field", &self.folder_search_query, p)
                        .icon("search")
                        .height(34.)
                        .clearable()
                        .recessed()
                        .aria_label(crate::i18n::t(self.prefs.language).folder_search_aria),
                )
                .body_child(list_wrap)
                .footer_left(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(11.5))
                        .text_color(rgb(p.muted))
                        .child(UiKbd::new("↑↓", p).compact())
                        .child(crate::i18n::t(self.prefs.language).kbd_select)
                        .child(UiKbd::new("↵", p).compact())
                        .child(crate::i18n::t(self.prefs.language).kbd_open),
                )
                .into_any_element()
            }

            // ── Modal dialogs (UiDialog + UiButton + UiTextField + UiKbd) ────
            Panel::CommandPalette => {
                let items = self.command_items(cx);
                let active_idx = highlighted.unwrap_or(0).min(items.len().saturating_sub(1));
                let mut list = div()
                    .id("command-list")
                    .max_h(px(340.))
                    .overflow_y_scroll()
                    .track_scroll(&self.command_scroll)
                    .pr(px(4.))
                    .flex()
                    .flex_col()
                    .gap(px(2.));
                if items.is_empty() {
                    list = list.child(
                        div()
                            .py(px(28.))
                            .text_center()
                            .text_size(px(13.))
                            .text_color(rgb(p.muted))
                            .child(crate::i18n::t(self.prefs.language).palette_no_match),
                    );
                }
                for (idx, item) in items.into_iter().take(40).enumerate() {
                    let action = item.action.clone();
                    let is_hl = idx == active_idx;
                    let hover_cb = hover_sync(idx);
                    let cmd_bg: Hsla = if is_hl {
                        rgb(p.hover).into()
                    } else {
                        transparent_black()
                    };
                    list = list.child(
                        div()
                            .id(("cmd-wrap", idx))
                            .w_full()
                            .on_hover(move |h, w, c| hover_cb(h, w, c))
                            .child(
                                Button::new(("cmd-item", idx))
                                    .cursor_pointer()
                                    .ghost()
                                    .h(px(38.))
                                    .w_full()
                                    .px(px(10.))
                                    .rounded(px(7.5))
                                    .justify_start()
                                    .bg(cmd_bg)
                                    .text_color(rgb(p.ink))
                                    .accessibility_label(item.title.clone())
                                    .child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap(px(10.))
                                            .child(
                                                div()
                                                    .size(px(16.))
                                                    .flex_shrink_0()
                                                    .text_color(rgb(if is_hl {
                                                        p.accent
                                                    } else {
                                                        p.muted
                                                    }))
                                                    .child(icon(item.icon).with_size(px(15.5))),
                                            )
                                            .child(
                                                div()
                                                    .px(px(6.))
                                                    .py(px(1.5))
                                                    .rounded(px(4.5))
                                                    .bg(rgb(p.rail))
                                                    .text_size(px(10.5))
                                                    .text_color(rgb(p.muted))
                                                    .flex_shrink_0()
                                                    .child(item.category),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_ellipsis()
                                                    .text_size(px(13.))
                                                    .font_weight(FontWeight::NORMAL)
                                                    .child(item.title),
                                            )
                                            .when(!item.hint.is_empty(), |d| {
                                                if item.is_shortcut {
                                                    d.child(UiKbd::new(item.hint, p).active(is_hl))
                                                } else {
                                                    d.child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .text_size(px(11.))
                                                            .text_color(rgb(p.muted))
                                                            .child(item.hint),
                                                    )
                                                }
                                            }),
                                    )
                                    .on_click(cx.listener(move |s, _, w, c| {
                                        s.run_command(action.clone(), w, c)
                                    })),
                            ),
                    );
                }

                let list_wrap = div()
                    .relative()
                    .w_full()
                    .px(px(6.))
                    .py(px(6.))
                    .child(list)
                    .vertical_scrollbar(&self.command_scroll);

                // Spotlight-style headerless Command Palette: top input IS the header.
                let backdrop_alpha = (if p.dark { 0.42 } else { 0.16 }) * progress;
                let dismiss_bg = make_dismiss();
                div()
                    .id("command-palette-backdrop")
                    .occlude()
                    .absolute()
                    .inset_0()
                    .bg(Hsla {
                        a: backdrop_alpha,
                        ..rgb(0x000000).into()
                    })
                    .flex()
                    .justify_center()
                    .items_start()
                    .pt(px(84.))
                    .on_mouse_down(MouseButton::Left, move |_, w, c| dismiss_bg(w, c))
                    .child(
                        div()
                            .id("command-palette-card")
                            .track_focus(&self.panel_focus)
                            .key_context("Dialog")
                            .on_key_down(make_menu_keys(false))
                            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                            .w(px(556.))
                            .max_w(px(556.))
                            .rounded(px(14.))
                            .bg(rgb(p.paper))
                            .border_1()
                            .border_color(rgb(p.edge))
                            .shadow_xl()
                            .opacity(progress)
                            .mt(px((1.0 - progress) * -8.0))
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .w_full()
                                    .h(px(46.))
                                    .px(px(14.))
                                    .border_b_1()
                                    .border_color(rgb(p.edge))
                                    .flex()
                                    .items_center()
                                    .gap(px(9.))
                                    .child(
                                        div()
                                            .text_color(rgb(p.muted))
                                            .child(icon("search").with_size(px(15.))),
                                    )
                                    .child(
                                        div()
                                            .id("command-query-wrap")
                                            .flex_1()
                                            .min_w_0()
                                            .aria_label(
                                                crate::i18n::t(self.prefs.language).palette_aria,
                                            )
                                            .child(
                                                gpui_kit::component::input::Input::new(
                                                    &self.command_query,
                                                )
                                                .appearance(false)
                                                .bordered(false)
                                                .focus_bordered(false)
                                                .h(px(30.))
                                                .text_size(px(14.)),
                                            ),
                                    )
                                    .child(UiKbd::new("Esc", p).compact()),
                            )
                            .child(list_wrap)
                            .child(
                                div()
                                    .w_full()
                                    .h(px(30.))
                                    .px(px(12.))
                                    .bg(rgb(p.rail))
                                    .rounded_bl(px(13.))
                                    .rounded_br(px(13.))
                                    .border_t_1()
                                    .border_color(Hsla {
                                        a: 0.72,
                                        ..rgb(p.edge).into()
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.muted))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.))
                                            .child(UiKbd::new("↑↓", p).compact())
                                            .child(crate::i18n::t(self.prefs.language).kbd_select)
                                            .child(UiKbd::new("↵", p).compact())
                                            .child(crate::i18n::t(self.prefs.language).kbd_run),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .child(
                                                crate::i18n::t(self.prefs.language)
                                                    .palette_hint_cmd,
                                            )
                                            .child(
                                                crate::i18n::t(self.prefs.language)
                                                    .palette_hint_outline,
                                            )
                                            .child(
                                                crate::i18n::t(self.prefs.language)
                                                    .palette_hint_doc,
                                            ),
                                    ),
                            ),
                    )
                    .into_any_element()
            }

            Panel::Reload { tab, revision } => UiDialog::new(
                crate::i18n::t(self.prefs.language).dlg_reload_title,
                p,
                self.panel_focus.clone(),
                progress,
                interactive,
                make_dismiss(),
            )
            .tone(DialogTone::Warning)
            .width(440.0)
            .body_child(
                div()
                    .text_size(px(13.5))
                    .line_height(px(21.))
                    .text_color(rgb(p.ink))
                    .child(crate::i18n::t(self.prefs.language).dlg_reload_body),
            )
            .footer_right(
                UiButton::new(
                    "cancel-reload",
                    crate::i18n::t(self.prefs.language).dlg_continue_editing,
                    p,
                )
                .tone(ButtonTone::Secondary)
                .scale(ButtonScale::Lg)
                .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
            )
            .footer_right(
                UiButton::new(
                    "confirm-reload",
                    crate::i18n::t(self.prefs.language).dlg_reload_confirm,
                    p,
                )
                .tone(ButtonTone::Primary)
                .scale(ButtonScale::Lg)
                .on_click(cx.listener(move |s, _, w, c| s.reload_document(tab, revision, w, c))),
            )
            .into_any_element(),

            Panel::Close { index, window: all } => UiDialog::new(
                crate::i18n::t(self.prefs.language).dlg_close_title,
                p,
                self.panel_focus.clone(),
                progress,
                interactive,
                make_dismiss(),
            )
            .tone(DialogTone::Warning)
            .width(452.0)
            .body_child(
                div()
                    .text_size(px(13.5))
                    .line_height(px(21.))
                    .text_color(rgb(p.ink))
                    .child(
                        crate::i18n::t(self.prefs.language).close_unsaved_body(
                            self.tabs
                                .get(index)
                                .map_or(crate::i18n::t(self.prefs.language).cat_doc, |t| {
                                    t.name.as_str()
                                }),
                        ),
                    ),
            )
            .footer_left(
                UiButton::new(
                    "discard",
                    crate::i18n::t(self.prefs.language).dlg_dont_save,
                    p,
                )
                .tone(ButtonTone::Danger)
                .scale(ButtonScale::Lg)
                .on_click(cx.listener(move |s, _, w, c| s.discard_close(index, all, w, c))),
            )
            .footer_right(
                UiButton::new(
                    "cancel-close",
                    crate::i18n::t(self.prefs.language).dlg_continue_editing,
                    p,
                )
                .tone(ButtonTone::Secondary)
                .scale(ButtonScale::Lg)
                .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
            )
            .footer_right(
                UiButton::new("save-close", crate::i18n::t(self.prefs.language).save, p)
                    .tone(ButtonTone::Primary)
                    .scale(ButtonScale::Lg)
                    .on_click(
                        cx.listener(move |s, _, w, c| s.save(false, Some((index, all)), w, c)),
                    ),
            )
            .into_any_element(),

            Panel::ExportPdf => {
                use crate::export::{PdfColorMode, PdfMargin, PdfPageSize};
                let t = crate::i18n::t(self.prefs.language);
                let cfg = self.pdf_export_config;

                let pill_btn = |id: &'static str, label: &'static str, active: bool| {
                    div()
                        .id(id)
                        .h(px(28.))
                        .px(px(12.))
                        .rounded(px(6.5))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.5))
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .bg(if active { rgb(p.paper) } else { rgb(p.rail) })
                        .text_color(rgb(if active { p.ink } else { p.muted }))
                        .border_1()
                        .border_color(if active { rgb(p.edge) } else { rgb(p.rail) })
                        .hover(move |s| {
                            if active {
                                s
                            } else {
                                s.text_color(rgb(p.ink)).bg(rgb(p.hover))
                            }
                        })
                        .child(label)
                };

                let setting_row = |label: &'static str, control: AnyElement| {
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.ink))
                                .child(label),
                        )
                        .child(control)
                };

                let page_size_ctrl = div()
                    .p(px(2.))
                    .rounded(px(8.))
                    .bg(rgb(p.rail))
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(
                        pill_btn("pdf-size-a4", "A4", cfg.page_size == PdfPageSize::A4).on_click(
                            cx.listener(|s, _, _, c| {
                                s.pdf_export_config.page_size = PdfPageSize::A4;
                                c.notify();
                            }),
                        ),
                    )
                    .child(
                        pill_btn(
                            "pdf-size-letter",
                            "Letter",
                            cfg.page_size == PdfPageSize::Letter,
                        )
                        .on_click(cx.listener(|s, _, _, c| {
                            s.pdf_export_config.page_size = PdfPageSize::Letter;
                            c.notify();
                        })),
                    )
                    .into_any_element();

                let color_ctrl = div()
                    .p(px(2.))
                    .rounded(px(8.))
                    .bg(rgb(p.rail))
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(
                        pill_btn(
                            "pdf-color-light",
                            t.pdf_color_light,
                            cfg.color_mode == PdfColorMode::LightPrint,
                        )
                        .on_click(cx.listener(|s, _, _, c| {
                            s.pdf_export_config.color_mode = PdfColorMode::LightPrint;
                            c.notify();
                        })),
                    )
                    .child(
                        pill_btn(
                            "pdf-color-theme",
                            t.pdf_color_theme,
                            cfg.color_mode == PdfColorMode::MatchTheme,
                        )
                        .on_click(cx.listener(|s, _, _, c| {
                            s.pdf_export_config.color_mode = PdfColorMode::MatchTheme;
                            c.notify();
                        })),
                    )
                    .into_any_element();

                let margin_ctrl = div()
                    .p(px(2.))
                    .rounded(px(8.))
                    .bg(rgb(p.rail))
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(
                        pill_btn(
                            "pdf-margin-compact",
                            t.pdf_margin_compact,
                            cfg.margin == PdfMargin::Compact,
                        )
                        .on_click(cx.listener(|s, _, _, c| {
                            s.pdf_export_config.margin = PdfMargin::Compact;
                            c.notify();
                        })),
                    )
                    .child(
                        pill_btn(
                            "pdf-margin-normal",
                            t.pdf_margin_normal,
                            cfg.margin == PdfMargin::Normal,
                        )
                        .on_click(cx.listener(|s, _, _, c| {
                            s.pdf_export_config.margin = PdfMargin::Normal;
                            c.notify();
                        })),
                    )
                    .child(
                        pill_btn(
                            "pdf-margin-wide",
                            t.pdf_margin_wide,
                            cfg.margin == PdfMargin::Wide,
                        )
                        .on_click(cx.listener(|s, _, _, c| {
                            s.pdf_export_config.margin = PdfMargin::Wide;
                            c.notify();
                        })),
                    )
                    .into_any_element();

                UiDialog::new(
                    t.pdf_export_title,
                    p,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .width(440.0)
                .body_child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(14.))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(rgb(p.muted))
                                .child(t.pdf_export_subtitle),
                        )
                        .child(setting_row(t.pdf_page_size, page_size_ctrl))
                        .child(setting_row(t.pdf_color_mode, color_ctrl))
                        .child(setting_row(t.pdf_margin, margin_ctrl)),
                )
                .footer_right(
                    UiButton::new("pdf-cancel", t.cancel, p)
                        .tone(ButtonTone::Secondary)
                        .scale(ButtonScale::Lg)
                        .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
                )
                .footer_right(
                    UiButton::new("pdf-confirm", t.pdf_export_confirm, p)
                        .tone(ButtonTone::Primary)
                        .scale(ButtonScale::Lg)
                        .on_click(cx.listener(|s, _, w, c| s.run_export_pdf(w, c))),
                )
                .into_any_element()
            }

            Panel::ExportImage => {
                let t = crate::i18n::t(self.prefs.language);
                let light_card = self.export_image_light_card;
                let preview_w: f32 = 540.0;
                let (ready, dims_label, preview_body) = match self.export_image_state.as_ref() {
                    Some(super::workbench::ExportImageState::Ready {
                        image,
                        width,
                        height,
                        ..
                    }) => {
                        let aspect = (*height as f32) / (*width as f32).max(1.0);
                        let disp_h = (preview_w * aspect).max(160.0);
                        let body = div()
                            .id("export-image-preview-scroll")
                            .w_full()
                            .h(px(430.))
                            .rounded(px(10.))
                            .border_1()
                            .border_color(rgb(p.edge))
                            .bg(rgb(p.rail))
                            .overflow_y_scroll()
                            .p(px(10.))
                            .child(
                                gpui_kit::img(image.clone())
                                    .w(px(preview_w))
                                    .h(px(disp_h))
                                    .rounded(px(8.)),
                            )
                            .into_any_element();
                        (true, Some(format!("{width} × {height} px")), body)
                    }
                    Some(super::workbench::ExportImageState::Error(err)) => {
                        let body = div()
                            .w_full()
                            .h(px(220.))
                            .rounded(px(10.))
                            .border_1()
                            .border_color(rgb(p.edge))
                            .bg(rgb(p.rail))
                            .px(px(20.))
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(10.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(rgb(p.danger()))
                                    .child(t.export_image_failed(err)),
                            )
                            .child(
                                UiButton::new("export-img-retry", t.retry, p)
                                    .tone(ButtonTone::Secondary)
                                    .scale(ButtonScale::Sm)
                                    .on_click(cx.listener(|s, _, w, c| {
                                        s.render_export_image_preview(w, c);
                                    })),
                            )
                            .into_any_element();
                        (false, None, body)
                    }
                    _ => {
                        let body = div()
                            .w_full()
                            .h(px(300.))
                            .rounded(px(10.))
                            .border_1()
                            .border_color(rgb(p.edge))
                            .bg(rgb(p.rail))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(UiLoading::centered(t.notice_exporting_image, p))
                            .into_any_element();
                        (false, None, body)
                    }
                };

                let pill_btn = |id: &'static str, label: &'static str, active: bool| {
                    div()
                        .id(id)
                        .h(px(28.))
                        .px(px(12.))
                        .rounded(px(6.5))
                        .border_1()
                        .border_color(if active { rgb(p.accent) } else { rgb(p.edge) })
                        .bg(if active {
                            p.accent_soft(if p.dark { 0.22 } else { 0.12 })
                        } else {
                            rgb(p.paper).into()
                        })
                        .text_size(px(12.5))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active { rgb(p.accent) } else { rgb(p.ink) })
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .child(label)
                };

                let header_bar = div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                pill_btn("img-theme-follow", t.pdf_color_theme, !light_card)
                                    .on_click(cx.listener(|s, _, w, c| {
                                        if s.export_image_light_card {
                                            s.export_image_light_card = false;
                                            s.render_export_image_preview(w, c);
                                        }
                                    })),
                            )
                            .child(
                                pill_btn("img-theme-light", t.pdf_color_light, light_card)
                                    .on_click(cx.listener(|s, _, w, c| {
                                        if !s.export_image_light_card {
                                            s.export_image_light_card = true;
                                            s.render_export_image_preview(w, c);
                                        }
                                    })),
                            ),
                    )
                    .when_some(dims_label, |d, label| {
                        d.child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(p.muted))
                                .child(label),
                        )
                    });

                UiDialog::new(
                    t.menu_export_image.trim_end_matches("..."),
                    p,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .width(612.0)
                .body_child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(header_bar)
                        .child(preview_body),
                )
                .footer_left(
                    UiButton::new("export-img-save", t.menu_save_as, p)
                        .tone(ButtonTone::Secondary)
                        .scale(ButtonScale::Lg)
                        .disabled(!ready || self.ephemeral)
                        .on_click(cx.listener(|s, _, w, c| s.save_export_image_to_disk(w, c))),
                )
                .footer_right(
                    UiButton::new("export-img-cancel", t.cancel, p)
                        .tone(ButtonTone::Secondary)
                        .scale(ButtonScale::Lg)
                        .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
                )
                .footer_right(
                    UiButton::new("export-img-copy", t.copy_as_image, p)
                        .tone(ButtonTone::Primary)
                        .scale(ButtonScale::Lg)
                        .disabled(!ready)
                        .on_click(cx.listener(|s, _, w, c| s.copy_export_image_to_clipboard(w, c))),
                )
                .into_any_element()
            }

            Panel::ImageUploadFailed { error, tab_id } => {
                let t = crate::i18n::t(self.prefs.language);
                UiDialog::new(
                    t.img_upload_failed_title,
                    p,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .tone(DialogTone::Danger)
                .width(464.0)
                .body_child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_size(px(13.))
                                .line_height(px(20.))
                                .text_color(rgb(p.ink))
                                .child(error),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .text_color(rgb(p.muted))
                                .child(t.img_upload_failed_hint),
                        ),
                )
                .footer_left(
                    UiButton::new("img-fail-settings", t.img_upload_open_settings, p)
                        .tone(ButtonTone::Secondary)
                        .scale(ButtonScale::Lg)
                        .on_click(cx.listener(|s, _, w, c| s.open_media_settings(w, c))),
                )
                .footer_right(
                    UiButton::new("img-fail-cancel", t.cancel, p)
                        .tone(ButtonTone::Secondary)
                        .scale(ButtonScale::Lg)
                        .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
                )
                .footer_right(
                    UiButton::new("img-fail-local", t.img_upload_save_local, p)
                        .tone(ButtonTone::Primary)
                        .scale(ButtonScale::Lg)
                        .on_click(
                            cx.listener(move |s, _, w, c| {
                                s.save_failed_image_locally(tab_id, w, c)
                            }),
                        ),
                )
                .into_any_element()
            }

            Panel::SpeechSetup {
                title,
                body,
                settings_url,
                action_label,
            } => {
                let t = crate::i18n::t(self.prefs.language);
                let mut dialog = UiDialog::new(
                    title,
                    p,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .width(448.0)
                .body_child(
                    div()
                        .text_size(px(13.5))
                        .line_height(px(21.))
                        .text_color(rgb(p.ink))
                        .child(body),
                )
                .footer_right(
                    UiButton::new("speech-setup-cancel", t.cancel, p)
                        .tone(ButtonTone::Secondary)
                        .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
                );
                if let Some(url) = settings_url {
                    dialog = dialog.footer_right(
                        UiButton::new("speech-setup-open", action_label, p)
                            .tone(ButtonTone::Primary)
                            .on_click(cx.listener(move |s, _, w, c| {
                                c.open_url(&url);
                                s.dismiss(w, c);
                            })),
                    );
                }
                dialog.into_any_element()
            }
            Panel::Error(message) => {
                let can_retry = self.session_error.is_some() && self.journal.is_some();
                UiDialog::new(
                    crate::i18n::t(self.prefs.language).dlg_error_title,
                    p,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .tone(DialogTone::Danger)
                .width(452.0)
                .body_child(
                    div()
                        .text_size(px(13.5))
                        .line_height(px(21.))
                        .text_color(rgb(p.ink))
                        .child(message),
                )
                .footer_when(can_retry, |d| {
                    d.footer_left(
                        UiButton::new(
                            "retry-backup",
                            crate::i18n::t(self.prefs.language).dlg_retry_backup,
                            p,
                        )
                        .tone(ButtonTone::Secondary)
                        .scale(ButtonScale::Lg)
                        .on_click(cx.listener(|s, _, w, c| s.retry_checkpoint(w, c))),
                    )
                })
                .footer_right(
                    UiButton::new(
                        "error-return",
                        crate::i18n::t(self.prefs.language).dlg_back_to_edit,
                        p,
                    )
                    .tone(ButtonTone::Primary)
                    .scale(ButtonScale::Lg)
                    .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
                )
                .into_any_element()
            }

            Panel::Exit => UiDialog::new(
                crate::i18n::t(self.prefs.language).dlg_exit_title,
                p,
                self.panel_focus.clone(),
                progress,
                interactive,
                make_dismiss(),
            )
            .tone(DialogTone::Warning)
            .width(488.0)
            .body_child(
                div()
                    .text_size(px(13.5))
                    .line_height(px(21.))
                    .text_color(rgb(p.ink))
                    .child(if self.ephemeral {
                        crate::i18n::t(self.prefs.language).dlg_exit_preview_body
                    } else {
                        crate::i18n::t(self.prefs.language).dlg_exit_draft_body
                    }),
            )
            .footer_left(
                UiButton::new(
                    "discard-exit",
                    crate::i18n::t(self.prefs.language).dlg_exit_discard,
                    p,
                )
                .tone(ButtonTone::Danger)
                .scale(ButtonScale::Lg)
                .on_click(cx.listener(|s, _, w, c| s.discard_and_quit(w, c))),
            )
            .footer_right(
                UiButton::new("cancel-exit", crate::i18n::t(self.prefs.language).cancel, p)
                    .tone(ButtonTone::Ghost)
                    .scale(ButtonScale::Lg)
                    .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
            )
            .footer_when(!self.ephemeral, |d| {
                d.footer_right(
                    UiButton::new(
                        "save-exit",
                        crate::i18n::t(self.prefs.language).dlg_exit_save_all,
                        p,
                    )
                    .tone(ButtonTone::Secondary)
                    .scale(ButtonScale::Lg)
                    .on_click(cx.listener(|s, _, w, c| s.save_next_and_quit(w, c))),
                )
                .footer_right(
                    UiButton::new(
                        "keep-exit",
                        crate::i18n::t(self.prefs.language).dlg_exit_keep_draft,
                        p,
                    )
                    .tone(ButtonTone::Primary)
                    .scale(ButtonScale::Lg)
                    .on_click(cx.listener(|s, _, w, c| s.keep_and_quit(w, c))),
                )
            })
            .into_any_element(),

            Panel::Link { existing, .. } => {
                let t = crate::i18n::t(self.prefs.language);
                let weak_enter = weak.clone();
                UiPopover::new(
                    t.dlg_link_title,
                    p,
                    self.panel_anchor,
                    344.0,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .headerless()
                .on_key_down(move |ev: &KeyDownEvent, w, c| {
                    if ev.keystroke.key == "enter"
                        && !ev.keystroke.modifiers.shift
                        && !ev.keystroke.modifiers.control
                        && !ev.keystroke.modifiers.platform
                    {
                        let _ = weak_enter.update(c, |s, c| s.apply_entry(false, w, c));
                    }
                })
                .child(
                    div()
                        .p(px(12.))
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(rgb(p.muted))
                                        .child(t.dlg_link_text),
                                )
                                .child(
                                    UiTextField::new("link-label-field", &self.entry_label, p)
                                        .height(32.)
                                        .clearable()
                                        .recessed()
                                        .invalid(
                                            self.entry_error.is_some() && self.entry_label_invalid,
                                        )
                                        .aria_label(t.dlg_link_text),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(rgb(p.muted))
                                        .child(t.dlg_link_url),
                                )
                                .child(
                                    UiTextField::new("link-address-field", &self.entry_value, p)
                                        .icon("link")
                                        .height(32.)
                                        .clearable()
                                        .recessed()
                                        .invalid(
                                            self.entry_error.is_some() && !self.entry_label_invalid,
                                        )
                                        .aria_label(t.dlg_link_url),
                                ),
                        )
                        .when_some(self.entry_error.clone(), |d, error| {
                            d.child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.danger()))
                                    .child(error),
                            )
                        })
                        .child(
                            div()
                                .pt(px(2.))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.))
                                .child(if existing {
                                    UiButton::new("remove-link", t.dlg_link_remove, p)
                                        .tone(ButtonTone::Danger)
                                        .scale(ButtonScale::Sm)
                                        .on_click(
                                            cx.listener(|s, _, w, c| s.apply_entry(true, w, c)),
                                        )
                                        .into_any_element()
                                } else {
                                    div().into_any_element()
                                })
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .child(
                                            UiButton::new("cancel-entry", t.cancel, p)
                                                .tone(ButtonTone::Secondary)
                                                .scale(ButtonScale::Sm)
                                                .on_click(
                                                    cx.listener(|s, _, w, c| s.dismiss(w, c)),
                                                ),
                                        )
                                        .child(
                                            UiButton::new("apply-entry", t.apply, p)
                                                .tone(ButtonTone::Primary)
                                                .scale(ButtonScale::Sm)
                                                .on_click(cx.listener(|s, _, w, c| {
                                                    s.apply_entry(false, w, c)
                                                })),
                                        ),
                                ),
                        ),
                )
                .into_any_element()
            }

            Panel::SidebarFile { path, directory } => {
                let p_rename = path.clone();
                let p_new_folder = if directory {
                    path.clone()
                } else {
                    path.parent()
                        .map(std::path::Path::to_path_buf)
                        .unwrap_or_else(|| path.clone())
                };
                let p_new_file = p_new_folder.clone();
                let p_reveal = path.clone();
                let p_copy = path.clone();
                let p_delete = path.clone();
                UiMenu::new(
                    crate::i18n::t(self.prefs.language).dlg_sidebar_file_title,
                    p,
                    self.panel_anchor,
                    UiMenu::WIDTH_COMPACT,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .headerless()
                .compact()
                .child(
                    UiMenuRow::new(
                        "sb-new-file",
                        crate::i18n::t(self.prefs.language).new_note_here,
                        p,
                    )
                    .compact()
                    .icon("plus")
                    .on_click(cx.listener(move |s, _, w, c| {
                        s.open_new_file_in(p_new_file.clone(), w, c);
                    })),
                )
                .child(
                    UiMenuRow::new(
                        "sb-new-folder",
                        crate::i18n::t(self.prefs.language).dlg_new_folder_ellipsis,
                        p,
                    )
                    .compact()
                    .icon("folder")
                    .on_click(cx.listener(move |s, _, w, c| {
                        s.open_new_folder(p_new_folder.clone(), w, c);
                    })),
                )
                .child(
                    UiMenuRow::new(
                        "sb-rename",
                        crate::i18n::t(self.prefs.language).dlg_rename_ellipsis,
                        p,
                    )
                    .compact()
                    .icon("edit")
                    .on_click(cx.listener(move |s, _, w, c| {
                        s.open_rename_file(p_rename.clone(), w, c);
                    })),
                )
                .child(
                    UiMenuRow::new(
                        "sb-reveal",
                        crate::i18n::t(self.prefs.language).dlg_reveal_in_explorer,
                        p,
                    )
                    .compact()
                    .icon("folder")
                    .on_click(cx.listener(move |s, _, w, c| {
                        s.reveal_in_file_manager(&p_reveal);
                        s.dismiss(w, c);
                    })),
                )
                .when(!directory, |m| {
                    let p_copy_file = p_copy.clone();
                    m.child(
                        UiMenuRow::new(
                            "sb-copy-file",
                            crate::i18n::t(self.prefs.language).dlg_copy_file,
                            p,
                        )
                        .compact()
                        .icon("file")
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.copy_file_to_clipboard(p_copy_file.clone(), c);
                            s.dismiss(w, c);
                        })),
                    )
                })
                .child(
                    UiMenuRow::new(
                        "sb-copy-path",
                        crate::i18n::t(self.prefs.language).dlg_copy_path,
                        p,
                    )
                    .compact()
                    .icon("copy")
                    .on_click(cx.listener(move |s, _, w, c| {
                        c.write_to_clipboard(ClipboardItem::new_string(
                            crate::storage::display_path(&p_copy),
                        ));
                        s.notice = Some(
                            crate::i18n::t(s.prefs.language)
                                .notice_copied_file_path
                                .into(),
                        );
                        s.dismiss(w, c);
                    })),
                )
                .when(!directory, |m| {
                    m.separator(p).child(
                        UiMenuRow::new(
                            "sb-delete",
                            crate::i18n::t(self.prefs.language).dlg_delete_file_ellipsis,
                            p,
                        )
                        .compact()
                        .icon("trash")
                        .danger(true)
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.show_panel(Panel::DeleteFile(p_delete.clone()), w, c);
                        })),
                    )
                })
                .into_any_element()
            }

            Panel::RenameFile(old_path) => {
                let old_submit = old_path.clone();
                let locked_ext = (!old_path.is_dir())
                    .then(|| {
                        old_path
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(|ext| format!(".{ext}"))
                    })
                    .flatten();
                UiDialog::new(
                    crate::i18n::t(self.prefs.language).dlg_rename_title,
                    p,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .subtitle(crate::i18n::t(self.prefs.language).dlg_rename_body)
                .width(420.0)
                .body_child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div().flex_1().min_w_0().child(
                                UiTextField::new("rename-file-input", &self.new_file_name, p)
                                    .height(36.)
                                    .aria_label(
                                        crate::i18n::t(self.prefs.language).dlg_rename_label,
                                    ),
                            ),
                        )
                        .when_some(locked_ext, |d, ext| {
                            d.child(
                                div()
                                    .h(px(36.))
                                    .px(px(10.))
                                    .rounded(px(8.))
                                    .bg(rgb(p.rail))
                                    .border_1()
                                    .border_color(rgb(p.edge))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .text_size(px(12.5))
                                    .text_color(rgb(p.muted))
                                    .child(ext),
                            )
                        }),
                )
                .body_when_some(self.entry_error.clone(), |d, err| {
                    d.body_child(
                        div()
                            .text_size(px(12.5))
                            .text_color(rgb(p.danger()))
                            .child(err),
                    )
                })
                .footer_right(
                    UiButton::new(
                        "rename-cancel",
                        crate::i18n::t(self.prefs.language).cancel,
                        p,
                    )
                    .tone(ButtonTone::Secondary)
                    .scale(ButtonScale::Lg)
                    .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
                )
                .footer_right(
                    UiButton::new(
                        "rename-confirm",
                        crate::i18n::t(self.prefs.language).dlg_rename_confirm,
                        p,
                    )
                    .tone(ButtonTone::Primary)
                    .scale(ButtonScale::Lg)
                    .on_click(cx.listener(move |s, _, w, c| {
                        s.confirm_rename_file(old_submit.clone(), w, c);
                    })),
                )
                .into_any_element()
            }

            Panel::NewFolder(parent_dir) => {
                let parent_submit = parent_dir.clone();
                UiDialog::new(
                    crate::i18n::t(self.prefs.language).dlg_new_folder_title,
                    p,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .subtitle(crate::i18n::t(self.prefs.language).dlg_new_folder_body)
                .width(420.0)
                .body_child(
                    UiTextField::new("new-folder-input", &self.new_file_name, p)
                        .height(36.)
                        .aria_label(crate::i18n::t(self.prefs.language).dlg_new_folder_label),
                )
                .body_when_some(self.entry_error.clone(), |d, err| {
                    d.body_child(
                        div()
                            .text_size(px(12.5))
                            .text_color(rgb(p.danger()))
                            .child(err),
                    )
                })
                .footer_right(
                    UiButton::new(
                        "new-folder-cancel",
                        crate::i18n::t(self.prefs.language).cancel,
                        p,
                    )
                    .tone(ButtonTone::Secondary)
                    .scale(ButtonScale::Lg)
                    .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
                )
                .footer_right(
                    UiButton::new(
                        "new-folder-confirm",
                        crate::i18n::t(self.prefs.language).dlg_new_folder_confirm,
                        p,
                    )
                    .tone(ButtonTone::Primary)
                    .scale(ButtonScale::Lg)
                    .on_click(cx.listener(move |s, _, w, c| {
                        s.confirm_new_folder(parent_submit.clone(), w, c);
                    })),
                )
                .into_any_element()
            }

            Panel::DeleteFile(path) => {
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let del_key = recent_path_key(&path.to_string_lossy());
                let sep = std::path::MAIN_SEPARATOR;
                let del_prefix = format!("{}{sep}", del_key.trim_end_matches(sep));
                let has_unsaved_tab = self.tabs.iter().any(|t| {
                    t.dirty(cx)
                        && t.path.as_ref().is_some_and(|p| {
                            let k = recent_path_key(&p.to_string_lossy());
                            k == del_key || k.starts_with(&del_prefix)
                        })
                });
                let del_path = path.clone();
                let t = crate::i18n::t(self.prefs.language);
                UiDialog::new(
                    t.dlg_delete_title,
                    p,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .tone(DialogTone::Danger)
                .width(420.0)
                .body_child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .line_height(px(21.))
                                .text_color(rgb(p.ink))
                                .child(t.delete_confirm_body(&name)),
                        )
                        .when(has_unsaved_tab, |d| {
                            d.child(UiInlineNotice::new(
                                "del-unsaved-notice",
                                FeedbackTone::Warning,
                                t.dlg_delete_unsaved_hint,
                                p,
                            ))
                        }),
                )
                .footer_right(
                    UiButton::new("del-cancel", crate::i18n::t(self.prefs.language).cancel, p)
                        .tone(ButtonTone::Secondary)
                        .scale(ButtonScale::Lg)
                        .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
                )
                .footer_right(
                    UiButton::new(
                        "del-confirm",
                        crate::i18n::t(self.prefs.language).dlg_delete_confirm,
                        p,
                    )
                    .tone(ButtonTone::Danger)
                    .scale(ButtonScale::Lg)
                    .on_click(cx.listener(move |s, _, w, c| {
                        s.confirm_delete_file(del_path.clone(), w, c);
                    })),
                )
                .into_any_element()
            }

            Panel::RenameAiSession(session_id) => {
                let submit_id = session_id.clone();
                let t = crate::i18n::t(self.prefs.language);
                UiDialog::new(
                    t.ai_history_rename_title,
                    p,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .width(420.0)
                .body_child(
                    UiTextField::new("rename-ai-session-input", &self.new_file_name, p)
                        .height(36.)
                        .aria_label(t.ai_history_rename_title),
                )
                .body_when_some(self.entry_error.clone(), |d, err| {
                    d.body_child(
                        div()
                            .text_size(px(12.5))
                            .text_color(rgb(p.danger()))
                            .child(err),
                    )
                })
                .footer_right(
                    UiButton::new("ren-ai-cancel", t.cancel, p)
                        .tone(ButtonTone::Secondary)
                        .scale(ButtonScale::Lg)
                        .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
                )
                .footer_right(
                    UiButton::new("ren-ai-confirm", t.save, p)
                        .tone(ButtonTone::Primary)
                        .scale(ButtonScale::Lg)
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.confirm_rename_ai_session(submit_id.clone(), w, c);
                        })),
                )
                .into_any_element()
            }

            Panel::DeleteAiSession { id, title } => {
                let del_id = id.clone();
                let t = crate::i18n::t(self.prefs.language);
                UiDialog::new(
                    t.ai_history_delete,
                    p,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .tone(DialogTone::Danger)
                .width(420.0)
                .body_child(
                    div()
                        .text_size(px(13.5))
                        .line_height(px(21.))
                        .text_color(rgb(p.ink))
                        .child(t.ai_history_delete_confirm_body(&title)),
                )
                .footer_right(
                    UiButton::new("del-ai-cancel", t.cancel, p)
                        .tone(ButtonTone::Secondary)
                        .scale(ButtonScale::Lg)
                        .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
                )
                .footer_right(
                    UiButton::new("del-ai-confirm", t.delete, p)
                        .tone(ButtonTone::Danger)
                        .scale(ButtonScale::Lg)
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.confirm_delete_ai_session(del_id.clone(), w, c);
                        })),
                )
                .into_any_element()
            }

            Panel::ClearAiHistory => {
                let t = crate::i18n::t(self.prefs.language);
                UiDialog::new(
                    t.ai_history_clear_confirm_title,
                    p,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .tone(DialogTone::Danger)
                .width(420.0)
                .body_child(
                    div()
                        .text_size(px(13.5))
                        .line_height(px(21.))
                        .text_color(rgb(p.ink))
                        .child(t.ai_history_clear_confirm_body),
                )
                .footer_right(
                    UiButton::new("clr-ai-cancel", t.cancel, p)
                        .tone(ButtonTone::Secondary)
                        .scale(ButtonScale::Lg)
                        .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
                )
                .footer_right(
                    UiButton::new("clr-ai-confirm", t.ai_history_clear_all, p)
                        .tone(ButtonTone::Danger)
                        .scale(ButtonScale::Lg)
                        .on_click(cx.listener(|s, _, w, c| {
                            s.confirm_clear_ai_history(w, c);
                        })),
                )
                .into_any_element()
            }

            Panel::NewFile(parent_dir) => {
                let parent_submit = parent_dir.clone();
                let rel_hint = self
                    .folder
                    .as_ref()
                    .and_then(|root| parent_dir.strip_prefix(root).ok())
                    .map(|r| r.to_string_lossy().replace('\\', "/"))
                    .filter(|s| !s.is_empty());
                let subtitle = match rel_hint {
                    Some(rel) => format!(
                        "{} ({rel}/)",
                        crate::i18n::t(self.prefs.language).dlg_new_file_body
                    ),
                    None => crate::i18n::t(self.prefs.language)
                        .dlg_new_file_body
                        .to_owned(),
                };
                UiDialog::new(
                    crate::i18n::t(self.prefs.language).dlg_new_file_title,
                    p,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .subtitle(subtitle)
                .width(440.0)
                .body_child(
                    UiTextField::new("new-file-field", &self.new_file_name, p)
                        .icon("file")
                        .height(34.)
                        .clearable()
                        .recessed()
                        .invalid(self.entry_error.is_some())
                        .aria_label(crate::i18n::t(self.prefs.language).dlg_new_file_label),
                )
                .body_when_some(self.entry_error.clone(), |d, error| {
                    d.body_child(
                        div()
                            .text_size(px(12.5))
                            .text_color(rgb(p.danger()))
                            .child(error),
                    )
                })
                .footer_right(
                    UiButton::new(
                        "cancel-new-file",
                        crate::i18n::t(self.prefs.language).cancel,
                        p,
                    )
                    .tone(ButtonTone::Secondary)
                    .scale(ButtonScale::Lg)
                    .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
                )
                .footer_right(
                    UiButton::new(
                        "confirm-new-file",
                        crate::i18n::t(self.prefs.language).create,
                        p,
                    )
                    .tone(ButtonTone::Primary)
                    .scale(ButtonScale::Lg)
                    .on_click(cx.listener(move |s, _, w, c| {
                        s.create_folder_file(parent_submit.clone(), w, c)
                    })),
                )
                .into_any_element()
            }

            Panel::Code { .. } => UiDialog::new(
                crate::i18n::t(self.prefs.language).dlg_code_lang_title,
                p,
                self.panel_focus.clone(),
                progress,
                interactive,
                make_dismiss(),
            )
            .subtitle(crate::i18n::t(self.prefs.language).dlg_code_lang_body)
            .width(440.0)
            .body_child(
                UiTextField::new("code-language-field", &self.entry_value, p)
                    .icon("code")
                    .height(34.)
                    .clearable()
                    .recessed()
                    .invalid(self.entry_error.is_some())
                    .aria_label(crate::i18n::t(self.prefs.language).dlg_code_lang_title),
            )
            .body_when_some(self.entry_error.clone(), |d, error| {
                d.body_child(
                    div()
                        .text_size(px(12.5))
                        .text_color(rgb(p.danger()))
                        .child(error),
                )
            })
            .footer_right(
                UiButton::new(
                    "cancel-entry",
                    crate::i18n::t(self.prefs.language).cancel,
                    p,
                )
                .tone(ButtonTone::Secondary)
                .scale(ButtonScale::Lg)
                .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
            )
            .footer_right(
                UiButton::new("apply-entry", crate::i18n::t(self.prefs.language).apply, p)
                    .tone(ButtonTone::Primary)
                    .scale(ButtonScale::Lg)
                    .on_click(cx.listener(|s, _, w, c| s.apply_entry(false, w, c))),
            )
            .into_any_element(),

            Panel::Lightbox(content) => {
                let t = crate::i18n::t(self.prefs.language);
                let viewport = window.viewport_size();
                let max_w = (viewport.width - px(96.)).max(px(320.));
                let max_h = (viewport.height - px(144.)).max(px(240.));
                let max_w_f = f32::from(max_w);
                let max_h_f = f32::from(max_h);
                const LIGHTBOX_MIN_ZOOM: f32 = 0.25;
                const LIGHTBOX_MAX_ZOOM: f32 = 5.0;
                let zoom = self
                    .lightbox_zoom
                    .clamp(LIGHTBOX_MIN_ZOOM, LIGHTBOX_MAX_ZOOM);
                let (pan_x, pan_y) = self.lightbox_pan;
                let is_dragging = self.lightbox_drag.is_some();
                let zoom_pct = format!("{}%", (zoom * 100.0).round() as u32);
                let is_read_only = self.active_writer().is_none_or(|w| w.read(cx).read_only);

                #[derive(Clone)]
                enum LightboxImageCopy {
                    File(std::path::PathBuf),
                    Mermaid(String, super::theme::Palette),
                    Math(String, super::theme::Palette),
                }
                let (
                    title_text,
                    copy_payload,
                    copy_label,
                    copy_img_src,
                    edit_node_pos,
                    stage_inner,
                ): (
                    String,
                    String,
                    &'static str,
                    Option<LightboxImageCopy>,
                    Option<usize>,
                    AnyElement,
                ) = match content {
                    super::writer::LightboxContent::Image { path, caption, url } => {
                        let title = if caption.trim().is_empty() {
                            url.clone()
                        } else {
                            caption
                        };
                        let img_copy_path = path.clone();
                        let stage = div()
                            .p(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                img(ImageSource::from(path))
                                    .max_w(px(max_w_f * zoom))
                                    .max_h(px(max_h_f * zoom))
                                    .rounded(px(10.))
                                    .object_fit(ObjectFit::Contain),
                            )
                            .into_any_element();
                        (
                            title,
                            url,
                            t.dlg_copy_image_url,
                            Some(LightboxImageCopy::File(img_copy_path)),
                            None,
                            stage,
                        )
                    }
                    super::writer::LightboxContent::Mermaid { source, node_pos } => {
                        let rendered =
                            super::mermaid_preview::cached_render_mermaid(&source, p, false);
                        let stage = if let Some(r) = rendered {
                            // Fit comfortably at 100% zoom, then scale crisply up to 300%.
                            let fit_w = (max_w_f - 56.0).max(240.0);
                            let fit_h = (max_h_f - 56.0).max(200.0);
                            let base_scale =
                                (fit_w / r.width).min(fit_h / r.height).clamp(0.35, 1.15);
                            let disp_w = (r.width * base_scale * zoom).max(120.0);
                            let disp_h = (r.height * base_scale * zoom).max(80.0);
                            div()
                                .p(px(24.))
                                .rounded(px(12.))
                                .bg(rgb(p.paper))
                                .border_1()
                                .border_color(rgb(p.edge))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    img(ImageSource::Image(r.image))
                                        .w(px(disp_w))
                                        .h(px(disp_h))
                                        .object_fit(ObjectFit::Contain),
                                )
                                .into_any_element()
                        } else {
                            div()
                                .p(px(24.))
                                .rounded(px(12.))
                                .bg(rgb(p.paper))
                                .text_color(rgb(p.muted))
                                .child(source.clone())
                                .into_any_element()
                        };
                        let mermaid_copy = source.clone();
                        (
                            "Mermaid".to_owned(),
                            source,
                            t.copy,
                            Some(LightboxImageCopy::Mermaid(mermaid_copy, p)),
                            (!is_read_only).then_some(node_pos),
                            stage,
                        )
                    }
                    super::writer::LightboxContent::Math { source, node_pos } => {
                        let stage = div()
                            .px(px(40.))
                            .py(px(32.))
                            .rounded(px(12.))
                            .bg(rgb(p.paper))
                            .border_1()
                            .border_color(rgb(p.edge))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(super::math_preview::render_math_lightbox_body(
                                &source,
                                p,
                                24.0 * zoom,
                                cx,
                            ))
                            .into_any_element();
                        let math_copy = source.clone();
                        (
                            "LaTeX".to_owned(),
                            source,
                            t.copy,
                            Some(LightboxImageCopy::Math(math_copy, p)),
                            (!is_read_only).then_some(node_pos),
                            stage,
                        )
                    }
                };

                div()
                    .id("lightbox-backdrop")
                    .occlude()
                    .track_focus(&self.panel_focus)
                    .key_context("MarkVerseModal")
                    .on_action(cx.listener(|s, _: &super::Dismiss, w, c| s.dismiss(w, c)))
                    .on_key_down(cx.listener(|s, ev: &KeyDownEvent, _, c| {
                        let key = ev.keystroke.key.as_str();
                        let ch = ev.keystroke.key_char.as_deref();
                        if key == "+" || key == "=" || ch == Some("+") || ch == Some("=") {
                            c.stop_propagation();
                            let prev = s
                                .lightbox_zoom
                                .clamp(LIGHTBOX_MIN_ZOOM, LIGHTBOX_MAX_ZOOM);
                            let next = (prev * 1.2).clamp(LIGHTBOX_MIN_ZOOM, LIGHTBOX_MAX_ZOOM);
                            let ratio = next / prev;
                            s.lightbox_zoom = next;
                            s.lightbox_pan = (s.lightbox_pan.0 * ratio, s.lightbox_pan.1 * ratio);
                            c.notify();
                        } else if key == "-" || key == "_" || ch == Some("-") {
                            c.stop_propagation();
                            let prev = s
                                .lightbox_zoom
                                .clamp(LIGHTBOX_MIN_ZOOM, LIGHTBOX_MAX_ZOOM);
                            let next = (prev / 1.2).clamp(LIGHTBOX_MIN_ZOOM, LIGHTBOX_MAX_ZOOM);
                            let ratio = next / prev;
                            s.lightbox_zoom = next;
                            s.lightbox_pan = (s.lightbox_pan.0 * ratio, s.lightbox_pan.1 * ratio);
                            c.notify();
                        } else if key == "0" || ch == Some("0") {
                            c.stop_propagation();
                            s.lightbox_zoom = 1.0;
                            s.lightbox_pan = (0.0, 0.0);
                            s.lightbox_drag = None;
                            c.notify();
                        }
                    }))
                    .absolute()
                    .inset_0()
                    .bg(Hsla {
                        a: progress * 0.80,
                        ..rgb(0x0B0C0E).into()
                    })
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(14.))
                    .p(px(28.))
                    .on_mouse_down(MouseButton::Left, cx.listener(|s, _, w, c| s.dismiss(w, c)))
                    .on_mouse_move(cx.listener(|s, ev: &MouseMoveEvent, _, c| {
                        if let Some((origin, start_pan)) = s.lightbox_drag {
                            let dx = f32::from(ev.position.x - origin.x);
                            let dy = f32::from(ev.position.y - origin.y);
                            s.lightbox_pan = (start_pan.0 + dx, start_pan.1 + dy);
                            c.notify();
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|s, _, _, c| {
                            if s.lightbox_drag.take().is_some() {
                                c.notify();
                            }
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|s, _, _, c| {
                            if s.lightbox_drag.take().is_some() {
                                c.notify();
                            }
                        }),
                    )
                    .on_scroll(cx.listener(|s, ev: &ScrollEvent, _, c| {
                        c.stop_propagation();
                        let dy = f32::from(ev.delta.pixel_delta(px(24.)).y);
                        if dy.abs() > 0.5 {
                            let prev = s
                                .lightbox_zoom
                                .clamp(LIGHTBOX_MIN_ZOOM, LIGHTBOX_MAX_ZOOM);
                            let factor = if dy > 0.0 { 1.12 } else { 1.0 / 1.12 };
                            let next = (prev * factor).clamp(LIGHTBOX_MIN_ZOOM, LIGHTBOX_MAX_ZOOM);
                            let ratio = next / prev;
                            s.lightbox_zoom = next;
                            s.lightbox_pan = (s.lightbox_pan.0 * ratio, s.lightbox_pan.1 * ratio);
                            c.notify();
                        }
                    }))
                    .child(
                        div()
                            .id("lightbox-stage")
                            .opacity(progress)
                            .flex_1()
                            .w_full()
                            .min_h_0()
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .id("lightbox-canvas")
                                    .relative()
                                    .left(px(pan_x))
                                    .top(px(pan_y))
                                    .flex_shrink_0()
                                    .rounded(px(12.))
                                    .shadow_lg()
                                    .when(is_dragging, |d| d.cursor_grabbing())
                                    .when(!is_dragging, |d| d.cursor_grab())
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|s, ev: &MouseDownEvent, _, c| {
                                            c.stop_propagation();
                                            if ev.click_count >= 2 {
                                                s.lightbox_drag = None;
                                                if (s.lightbox_zoom - 1.0).abs() < 0.05
                                                    && s.lightbox_pan.0.abs() < 4.0
                                                    && s.lightbox_pan.1.abs() < 4.0
                                                {
                                                    s.lightbox_zoom = 2.0;
                                                } else {
                                                    s.lightbox_zoom = 1.0;
                                                    s.lightbox_pan = (0.0, 0.0);
                                                }
                                            } else {
                                                s.lightbox_drag =
                                                    Some((ev.position, s.lightbox_pan));
                                            }
                                            c.notify();
                                        }),
                                    )
                                    .child(stage_inner),
                            ),
                    )
                    .child(
                        div()
                            .id("lightbox-bar")
                            .opacity(progress)
                            .max_w(max_w)
                            .px(px(12.))
                            .py(px(6.))
                            .rounded(px(10.))
                            .bg(rgb(p.paper))
                            .border_1()
                            .border_color(rgb(p.edge))
                            .shadow_md()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                            .child(
                                div()
                                    .max_w(px(260.))
                                    .text_ellipsis()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.ink))
                                    .child(title_text),
                            )
                            .child(div().w(px(1.)).h(px(16.)).bg(rgb(p.edge)))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(2.))
                                    .child(
                                        UiButton::new("lightbox-zoom-out", "−", p)
                                            .tone(ButtonTone::Ghost)
                                            .scale(ButtonScale::Sm)
                                            .on_click(cx.listener(|s, _, _, c| {
                                                let prev = s
                                                    .lightbox_zoom
                                                    .clamp(LIGHTBOX_MIN_ZOOM, LIGHTBOX_MAX_ZOOM);
                                                let next = (prev / 1.25)
                                                    .clamp(LIGHTBOX_MIN_ZOOM, LIGHTBOX_MAX_ZOOM);
                                                let ratio = next / prev;
                                                s.lightbox_zoom = next;
                                                s.lightbox_pan = (
                                                    s.lightbox_pan.0 * ratio,
                                                    s.lightbox_pan.1 * ratio,
                                                );
                                                c.notify();
                                            })),
                                    )
                                    .child(
                                        UiButton::new("lightbox-zoom-reset", zoom_pct, p)
                                            .tone(ButtonTone::Ghost)
                                            .scale(ButtonScale::Sm)
                                            .on_click(cx.listener(|s, _, _, c| {
                                                s.lightbox_zoom = 1.0;
                                                s.lightbox_pan = (0.0, 0.0);
                                                s.lightbox_drag = None;
                                                c.notify();
                                            })),
                                    )
                                    .child(
                                        UiButton::new("lightbox-zoom-in", "+", p)
                                            .tone(ButtonTone::Ghost)
                                            .scale(ButtonScale::Sm)
                                            .on_click(cx.listener(|s, _, _, c| {
                                                let prev = s
                                                    .lightbox_zoom
                                                    .clamp(LIGHTBOX_MIN_ZOOM, LIGHTBOX_MAX_ZOOM);
                                                let next = (prev * 1.25)
                                                    .clamp(LIGHTBOX_MIN_ZOOM, LIGHTBOX_MAX_ZOOM);
                                                let ratio = next / prev;
                                                s.lightbox_zoom = next;
                                                s.lightbox_pan = (
                                                    s.lightbox_pan.0 * ratio,
                                                    s.lightbox_pan.1 * ratio,
                                                );
                                                c.notify();
                                            })),
                                    ),
                            )
                            .child(div().w(px(1.)).h(px(16.)).bg(rgb(p.edge)))
                            .when(!copy_payload.is_empty(), |d| {
                                let copied = self.is_copied("lightbox-copy");
                                d.child(
                                    UiButton::new(
                                        "lightbox-copy",
                                        if copied { t.copied } else { copy_label },
                                        p,
                                    )
                                    .tone(ButtonTone::Ghost)
                                    .scale(ButtonScale::Sm)
                                    .icon(if copied { "check" } else { "copy" })
                                    .accent(copied)
                                    .on_click(cx.listener(move |s, _, _, c| {
                                        c.write_to_clipboard(ClipboardItem::new_string(
                                            copy_payload.clone(),
                                        ));
                                        s.mark_copied("lightbox-copy", c);
                                    })),
                                )
                            })
                            .when_some(copy_img_src, |d, img_src| {
                                d.child(
                                    UiButton::new("lightbox-copy-image", t.copy_as_image, p)
                                        .tone(ButtonTone::Ghost)
                                        .scale(ButtonScale::Sm)
                                        .icon("image")
                                        .on_click(cx.listener(move |s, _, w, c| {
                                            s.dismiss(w, c);
                                            let img_src = img_src.clone();
                                            let worker = c.background_executor().spawn(async move {
                                                match img_src {
                                                    LightboxImageCopy::Mermaid(src, pal) => {
                                                        super::mermaid_preview::rasterize_mermaid_png(
                                                            &src, pal,
                                                        )
                                                    }
                                                    LightboxImageCopy::Math(src, pal) => {
                                                        super::math_preview::rasterize_math_png(
                                                            &src, pal,
                                                        )
                                                    }
                                                    LightboxImageCopy::File(path) => {
                                                        let raw = std::fs::read(&path).ok()?;
                                                        if raw.starts_with(b"\x89PNG\r\n\x1a\n") {
                                                            Some(raw)
                                                        } else {
                                                            let decoded =
                                                                image::load_from_memory(&raw)
                                                                    .ok()?;
                                                            let mut out =
                                                                std::io::Cursor::new(Vec::new());
                                                            decoded
                                                                .write_to(
                                                                    &mut out,
                                                                    image::ImageFormat::Png,
                                                                )
                                                                .ok()?;
                                                            Some(out.into_inner())
                                                        }
                                                    }
                                                }
                                            });
                                            c.spawn(async move |this, cx| {
                                                let png_opt = worker.await;
                                                let _ = this.update(cx, |s, c| {
                                                    if let Some(png_bytes) = png_opt {
                                                        let img = Image::from_bytes(
                                                            ImageFormat::Png,
                                                            png_bytes,
                                                        );
                                                        c.write_to_clipboard(
                                                            ClipboardItem::new_image(&img),
                                                        );
                                                        s.notice = Some(
                                                            crate::i18n::t(s.prefs.language)
                                                                .notice_copied_image
                                                                .into(),
                                                        );
                                                        c.notify();
                                                    }
                                                });
                                            })
                                            .detach();
                                        })),
                                )
                            })
                            .when_some(edit_node_pos, |d, pos| {
                                d.child(
                                    UiButton::new("lightbox-edit", t.edit_source, p)
                                        .tone(ButtonTone::Primary)
                                        .scale(ButtonScale::Sm)
                                        .icon("edit")
                                        .on_click(cx.listener(move |s, _, w, c| {
                                            s.dismiss(w, c);
                                            if let Some(writer) = s.active_writer() {
                                                writer.update(c, |wr, c| {
                                                    if !wr.read_only && wr.prose.focus_block(pos) {
                                                        wr.caret_placed = true;
                                                        wr.changed(w, c);
                                                        wr.focus(w, c);
                                                    }
                                                });
                                            }
                                        })),
                                )
                            })
                            .child(
                                UiButton::new("lightbox-close", t.close, p)
                                    .tone(ButtonTone::Secondary)
                                    .scale(ButtonScale::Sm)
                                    .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
                            ),
                    )
                    .into_any_element()
            }
        }
    }
}
