use super::ui::{
    ButtonScale, ButtonTone, DialogTone, UiButton, UiDialog, UiKbd, UiMenu, UiMenuLabel, UiMenuRow,
    UiTextField,
};
use super::views::button;
use super::workbench::Panel;
use super::*;
use assets::icon;
use gpui_kit::{
    component::{
        Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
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
            Panel::View => (0..13).collect(),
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
                    indices.push(0); // copy-path
                }
                indices.push(1); // save
                if tab.path.is_some() && !tab.saving {
                    indices.push(2); // reload
                }
                indices.push(3); // close
                indices
            }
            Panel::ContextMenu => {
                let readonly = self.active_writer().is_none_or(|w| w.read(cx).read_only);
                if readonly {
                    (7..11).collect()
                } else {
                    (0..11).collect()
                }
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
                    0 => self.set_mode(false, false, w, c),
                    1 => self.set_mode(true, false, w, c),
                    2 => self.set_mode(false, true, w, c),
                    3 => {
                        self.focus_mode = !self.focus_mode;
                        if self.focus_mode {
                            self.sidebar = false;
                        }
                        self.persist_preferences(c);
                        self.dismiss(w, c);
                    }
                    4 => {
                        self.toggle_paragraph_focus(c);
                        self.dismiss(w, c);
                    }
                    5 => {
                        self.toggle_typewriter(w, c);
                        self.dismiss(w, c);
                    }
                    6 => self.show_panel(Panel::Format, w, c),
                    7 => self.open_command_palette(w, c),
                    8 => self.export_html(w, c),
                    9 => {
                        self.panel = None;
                        self.save(false, None, w, c);
                    }
                    10 => self.prompt_open(false, w, c),
                    11 => self.save(true, None, w, c),
                    12 => self.show_panel(Panel::Recent, w, c),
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
                        if let Some(path) = self.tabs[tab_index].path.clone() {
                            c.write_to_clipboard(ClipboardItem::new_string(
                                path.to_string_lossy().into_owned(),
                            ));
                            self.dismiss(w, c);
                            self.notice = Some("已复制文件路径".into());
                        }
                    }
                    1 => {
                        self.activate(tab_index, w, c);
                        self.panel = None;
                        self.save(false, None, w, c);
                    }
                    2 => {
                        let tab = &self.tabs[tab_index];
                        if tab.path.is_some() && !tab.saving {
                            self.request_reload(id, w, c);
                        }
                    }
                    3 => self.request_close(tab_index, w, c),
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
                if readonly && idx < 7 {
                    return;
                }
                match idx {
                    0 => {
                        self.panel = None;
                        writer.update(c, |writer, c| writer.format("**", w, c));
                        c.notify();
                    }
                    1 => {
                        self.panel = None;
                        writer.update(c, |writer, c| writer.format("*", w, c));
                        c.notify();
                    }
                    2 => {
                        self.panel = None;
                        writer.update(c, |writer, c| writer.format("`", w, c));
                        c.notify();
                    }
                    3 => self.open_link(w, c),
                    4 => {
                        self.panel = None;
                        writer.update(c, |writer, c| writer.block(10, w, c));
                        c.notify();
                    }
                    5 => {
                        self.panel = None;
                        writer.update(c, |writer, c| writer.block(7, w, c));
                        c.notify();
                    }
                    6 => {
                        self.panel = None;
                        writer.update(c, |writer, c| writer.block(9, w, c));
                        c.notify();
                    }
                    7 => {
                        self.toggle_paragraph_focus(c);
                        self.dismiss(w, c);
                    }
                    8 => {
                        self.toggle_typewriter(w, c);
                        self.dismiss(w, c);
                    }
                    9 => self.copy_as_html(w, c),
                    10 => self.export_html(w, c),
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
                        button("previous-match", "previous", "上一个 (Shift+Enter)", p, cx)
                            .compact()
                            .quiet()
                            .disabled(self.matches.is_empty())
                            .on_click(cx.listener(|s, _, w, c| s.next_match(false, w, c))),
                    )
                    .child(
                        button("next-match", "next", "下一个 (Enter)", p, cx)
                            .compact()
                            .quiet()
                            .disabled(self.matches.is_empty())
                            .on_click(cx.listener(|s, _, w, c| s.next_match(true, w, c))),
                    )
                    .child(
                        UiButton::new("toggle-replace", "替换", p)
                            .tone(ButtonTone::Ghost)
                            .scale(ButtonScale::Sm)
                            .active(self.replace_open)
                            .on_click(cx.listener(|s, _, _, c| {
                                s.replace_open = !s.replace_open;
                                c.notify();
                            })),
                    )
                    .child(
                        button("close-search", "close", "关闭查找 (Esc)", p, cx)
                            .compact()
                            .quiet()
                            .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
                    ),
            )
            .child(
                div().flex().items_center().gap(px(4.)).children(
                    [
                        (0, "Aa", "区分大小写", self.search_options.case),
                        (1, "全词", "全词匹配", self.search_options.words),
                        (2, ".*", "正则表达式", self.search_options.regex),
                        (
                            3,
                            "选区内",
                            "仅在当前选区内查找",
                            self.search_options.scoped,
                        ),
                    ]
                    .into_iter()
                    .map(|(index, label, tip, active)| {
                        Button::new(("search-option", index))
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
                            UiButton::new("replace-one", "替换", p)
                                .tone(ButtonTone::Secondary)
                                .scale(ButtonScale::Md)
                                .disabled(self.matches.is_empty())
                                .on_click(cx.listener(|s, _, w, c| s.replace_match(false, w, c))),
                        )
                        .child(
                            UiButton::new("replace-all", "全部", p)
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
                if *hovered {
                    let _ = weak.update(c, |s, c| {
                        if s.panel_highlight != Some(idx) {
                            s.panel_highlight = Some(idx);
                            c.notify();
                        }
                    });
                }
            }
        };
        let highlighted = self.panel_highlight;

        match panel {
            Panel::Appearance => unreachable!("handled by settings_modal"),

            // ── Anchored floating menus (UiMenu + UiMenuRow + UiKbd) ─────────
            Panel::View => {
                let width = 304.0;
                let left_x = platform::titlebar_left_inset(
                    cfg!(target_os = "macos"),
                    window.is_fullscreen(),
                    self.sidebar,
                    false,
                );
                let anchor = point(px(left_x), px(44.));
                let (source, reading) = if let Some(writer) = self.active_writer() {
                    let w = writer.read(cx);
                    (w.editor.source_mode(), w.read_only)
                } else {
                    (false, false)
                };

                let mut menu = UiMenu::new(
                    "视图与文件",
                    p,
                    anchor,
                    width,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .on_key_down(make_menu_keys(true));

                for (index, label, ic, checked) in [
                    (0usize, "写作模式", "edit", !source && !reading),
                    (1, "Markdown 源码", "code", source),
                    (2, "预览模式", "read", reading),
                ] {
                    menu = menu.child(
                        UiMenuRow::new(("mode", index), label, p)
                            .icon(ic)
                            .shortcut(if index == 1 {
                                platform::shift_shortcut("M")
                            } else {
                                String::new()
                            })
                            .checked(checked)
                            .highlighted(highlighted == Some(index))
                            .on_hover(hover_sync(index))
                            .on_click(cx.listener(move |s, _, w, c| {
                                s.set_mode(index == 1, index == 2, w, c)
                            })),
                    );
                }

                menu = menu
                    .separator(p)
                    .child(
                        UiMenuRow::new("menu-focus-mode", "全屏沉浸模式", p)
                            .icon("focus")
                            .checked(self.focus_mode)
                            .highlighted(highlighted == Some(3))
                            .on_hover(hover_sync(3))
                            .on_click(cx.listener(|s, _, w, c| {
                                s.focus_mode = !s.focus_mode;
                                if s.focus_mode {
                                    s.sidebar = false;
                                }
                                s.persist_preferences(c);
                                s.dismiss(w, c);
                            })),
                    )
                    .child(
                        UiMenuRow::new("menu-paragraph-focus", "段落聚焦模式", p)
                            .icon("focus")
                            .shortcut("F8")
                            .checked(self.paragraph_focus)
                            .highlighted(highlighted == Some(4))
                            .on_hover(hover_sync(4))
                            .on_click(cx.listener(|s, _, w, c| {
                                s.toggle_paragraph_focus(c);
                                s.dismiss(w, c);
                            })),
                    )
                    .child(
                        UiMenuRow::new("menu-typewriter", "打字机居中模式", p)
                            .icon("edit")
                            .shortcut("F9")
                            .checked(self.typewriter)
                            .highlighted(highlighted == Some(5))
                            .on_hover(hover_sync(5))
                            .on_click(cx.listener(|s, _, w, c| {
                                s.toggle_typewriter(w, c);
                                s.dismiss(w, c);
                            })),
                    )
                    .child(
                        UiMenuRow::new("menu-insert-format", "插入块格式…", p)
                            .icon("plus")
                            .shortcut("/")
                            .highlighted(highlighted == Some(6))
                            .on_hover(hover_sync(6))
                            .on_click(cx.listener(|s, _, w, c| s.show_panel(Panel::Format, w, c))),
                    )
                    .child(
                        UiMenuRow::new("menu-command-palette", "全局命令面板…", p)
                            .icon("search")
                            .shortcut(platform::shortcut("P"))
                            .highlighted(highlighted == Some(7))
                            .on_hover(hover_sync(7))
                            .on_click(cx.listener(|s, _, w, c| s.open_command_palette(w, c))),
                    )
                    .separator(p)
                    .child(
                        UiMenuRow::new("menu-export-html", "导出主题化 HTML…", p)
                            .icon("read")
                            .shortcut(platform::shift_shortcut("E"))
                            .highlighted(highlighted == Some(8))
                            .on_hover(hover_sync(8))
                            .on_click(cx.listener(|s, _, w, c| s.export_html(w, c))),
                    )
                    .child(
                        UiMenuRow::new("menu-save", "保存文档", p)
                            .icon("save")
                            .shortcut(platform::shortcut("S"))
                            .highlighted(highlighted == Some(9))
                            .on_hover(hover_sync(9))
                            .on_click(cx.listener(|s, _, w, c| {
                                s.panel = None;
                                s.save(false, None, w, c);
                            })),
                    )
                    .child(
                        UiMenuRow::new("menu-open", "打开文档…", p)
                            .icon("folder")
                            .shortcut(platform::shortcut("O"))
                            .highlighted(highlighted == Some(10))
                            .on_hover(hover_sync(10))
                            .on_click(cx.listener(|s, _, w, c| s.prompt_open(false, w, c))),
                    )
                    .child(
                        UiMenuRow::new("menu-save-as", "另存为…", p)
                            .icon("save")
                            .shortcut(platform::shift_shortcut("S"))
                            .highlighted(highlighted == Some(11))
                            .on_hover(hover_sync(11))
                            .on_click(cx.listener(|s, _, w, c| s.save(true, None, w, c))),
                    )
                    .child(
                        UiMenuRow::new("menu-recent", "最近打开…", p)
                            .icon("recovery")
                            .highlighted(highlighted == Some(12))
                            .on_hover(hover_sync(12))
                            .on_click(cx.listener(|s, _, w, c| s.show_panel(Panel::Recent, w, c))),
                    );

                menu.into_any_element()
            }

            Panel::Format => {
                let width = 304.0;
                let anchor = point(
                    (viewport.width - px(width)) / 2.,
                    px(if self.show_toolbar { 88. } else { 48. }),
                );
                let mut menu = UiMenu::new(
                    "插入格式",
                    p,
                    anchor,
                    width,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .on_key_down(make_menu_keys(true));

                for (index, b) in writer::BLOCKS.iter().enumerate() {
                    menu = menu.child(
                        UiMenuRow::new(("format", index), b.title, p)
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
                            UiMenuRow::new(("format-table", op), b.1, p)
                                .icon(b.0)
                                .highlighted(highlighted == Some(full_idx))
                                .on_hover(hover_sync(full_idx))
                                .on_click(cx.listener(move |s, _, w, c| {
                                    s.panel = None;
                                    if let Some(writer) = s.active_writer() {
                                        writer.update(c, |writer, c| writer.block(full_idx, w, c));
                                    }
                                    c.notify();
                                })),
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
                let title = format!("已打开文档 · {}", self.tabs.len());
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
                                "未保存".into()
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
                            .child(footer_action("tabs-close-others", "关闭其他").on_click(
                                cx.listener(move |s, _, w, c| {
                                    s.close_other_tabs(active_idx, w, c);
                                }),
                            ))
                            .child(footer_action("tabs-close-right", "关闭右侧").on_click(
                                cx.listener(move |s, _, w, c| {
                                    s.close_tabs_right(active_idx, w, c);
                                }),
                            ))
                            .child(footer_action("tabs-close-clean", "关闭未修改").on_click(
                                cx.listener(|s, _, w, c| {
                                    s.close_clean_tabs(w, c);
                                }),
                            )),
                    )
                });
                menu.into_any_element()
            }

            Panel::Document(id) => {
                let width = 304.0;
                let mut menu = UiMenu::new(
                    "文档操作",
                    p,
                    self.panel_anchor,
                    width,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .on_key_down(make_menu_keys(true));

                if let Some(index) = self.tabs.iter().position(|t| t.id == id) {
                    let tab = &self.tabs[index];
                    menu = menu.child(
                        UiMenuLabel::new(tab.name.clone(), p)
                            .id("context-document-name")
                            .first(),
                    );
                    if let Some(path) = tab.path.clone() {
                        menu = menu.child(
                            UiMenuRow::new("copy-path", "复制完整路径", p)
                                .icon("copy")
                                .highlighted(highlighted == Some(0))
                                .on_hover(hover_sync(0))
                                .on_click(cx.listener(move |s, _, w, c| {
                                    c.write_to_clipboard(ClipboardItem::new_string(
                                        path.to_string_lossy().into_owned(),
                                    ));
                                    s.dismiss(w, c);
                                    s.notice = Some("已复制文件路径".into());
                                })),
                        );
                    }
                    menu = menu
                        .child(
                            UiMenuRow::new("context-save", "保存此文档", p)
                                .icon("save")
                                .shortcut(platform::shortcut("S"))
                                .highlighted(highlighted == Some(1))
                                .on_hover(hover_sync(1))
                                .on_click(cx.listener(move |s, _, w, c| {
                                    s.activate(index, w, c);
                                    s.panel = None;
                                    s.save(false, None, w, c);
                                })),
                        )
                        .child(
                            UiMenuRow::new("reload-file", "从磁盘重新载入…", p)
                                .icon("refresh")
                                .disabled(tab.path.is_none() || tab.saving)
                                .highlighted(highlighted == Some(2))
                                .on_hover(hover_sync(2))
                                .on_click(
                                    cx.listener(move |s, _, w, c| s.request_reload(id, w, c)),
                                ),
                        )
                        .separator(p)
                        .child(
                            UiMenuRow::new("context-close", "关闭此文档", p)
                                .icon("close")
                                .shortcut(platform::shortcut("W"))
                                .danger(true)
                                .highlighted(highlighted == Some(3))
                                .on_hover(hover_sync(3))
                                .on_click(
                                    cx.listener(move |s, _, w, c| s.request_close(index, w, c)),
                                ),
                        )
                        .when(self.tabs.len() > 1, |m| {
                            m.child(
                                UiMenuRow::new("context-close-others", "关闭其他标签", p)
                                    .icon("close")
                                    .on_click(cx.listener(move |s, _, w, c| {
                                        s.close_other_tabs(index, w, c);
                                    })),
                            )
                            .child(
                                UiMenuRow::new("context-close-right", "关闭右侧标签", p)
                                    .icon("close")
                                    .disabled(index + 1 >= self.tabs.len())
                                    .on_click(cx.listener(move |s, _, w, c| {
                                        s.close_tabs_right(index, w, c);
                                    })),
                            )
                            .child(
                                UiMenuRow::new("context-close-clean", "关闭所有未修改标签", p)
                                    .icon("close")
                                    .on_click(cx.listener(|s, _, w, c| {
                                        s.close_clean_tabs(w, c);
                                    })),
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
                                button(("forget-recent", index), "close", "移除这条记录", p, cx)
                                    .compact()
                                    .quiet()
                                    .on_click(cx.listener(move |s, _, _, c| {
                                        if index < s.recent.len() {
                                            s.recent.remove(index);
                                            s.session_changed();
                                            c.notify();
                                        }
                                    })),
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
                            .child("打开过的文档会出现在这里"),
                    );
                } else if count == 0 {
                    rows = rows.child(
                        div()
                            .py(px(24.))
                            .px(px(10.))
                            .text_size(px(12.5))
                            .text_color(rgb(p.muted))
                            .child("没有匹配的最近文档"),
                    );
                }

                UiMenu::new(
                    "最近打开",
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
                            .aria_label("搜索最近文档"),
                    ),
                )
                .child(rows)
                .separator(p)
                .child(
                    UiMenuRow::new("clear-recent", "清除记录", p)
                        .icon("recovery")
                        .danger(!self.recent.is_empty())
                        .disabled(self.recent.is_empty())
                        .on_click(cx.listener(|s, _, _, c| {
                            s.recent.clear();
                            s.session_changed();
                            if !s.ephemeral {
                                super::sync_os_jump_list(&[], c);
                            }
                            c.notify();
                        })),
                )
                .into_any_element()
            }

            Panel::ContextMenu => {
                let readonly = self.active_writer().is_none_or(|w| w.read(cx).read_only);
                UiMenu::new(
                    "编辑操作",
                    p,
                    self.panel_anchor,
                    224.0,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .headerless()
                .compact()
                .on_key_down(make_menu_keys(true))
                .on_right_click_outside(cx.listener(|s, ev: &MouseDownEvent, w, c| {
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
                }))
                .child(
                    UiMenuRow::new("ctx-bold", "加粗", p)
                        .compact()
                        .icon("bold")
                        .shortcut(platform::shortcut("B"))
                        .disabled(readonly)
                        .highlighted(highlighted == Some(0))
                        .on_hover(hover_sync(0))
                        .on_click(cx.listener(|s, _, w, c| {
                            s.panel = None;
                            if let Some(writer) = s.active_writer() {
                                writer.update(c, |writer, c| writer.format("**", w, c));
                            }
                            c.notify();
                        })),
                )
                .child(
                    UiMenuRow::new("ctx-italic", "斜体", p)
                        .compact()
                        .icon("italic")
                        .shortcut(platform::shortcut("I"))
                        .disabled(readonly)
                        .highlighted(highlighted == Some(1))
                        .on_hover(hover_sync(1))
                        .on_click(cx.listener(|s, _, w, c| {
                            s.panel = None;
                            if let Some(writer) = s.active_writer() {
                                writer.update(c, |writer, c| writer.format("*", w, c));
                            }
                            c.notify();
                        })),
                )
                .child(
                    UiMenuRow::new("ctx-code", "行内代码", p)
                        .compact()
                        .icon("code")
                        .shortcut(platform::shortcut("E"))
                        .disabled(readonly)
                        .highlighted(highlighted == Some(2))
                        .on_hover(hover_sync(2))
                        .on_click(cx.listener(|s, _, w, c| {
                            s.panel = None;
                            if let Some(writer) = s.active_writer() {
                                writer.update(c, |writer, c| writer.format("`", w, c));
                            }
                            c.notify();
                        })),
                )
                .child(
                    UiMenuRow::new("ctx-link", "编辑链接…", p)
                        .compact()
                        .icon("link")
                        .shortcut(platform::shortcut("K"))
                        .disabled(readonly)
                        .highlighted(highlighted == Some(3))
                        .on_hover(hover_sync(3))
                        .on_click(cx.listener(|s, _, w, c| s.open_link(w, c))),
                )
                .separator(p)
                .child(
                    UiMenuRow::new("ctx-table", "插入表格", p)
                        .compact()
                        .icon("table")
                        .disabled(readonly)
                        .highlighted(highlighted == Some(4))
                        .on_hover(hover_sync(4))
                        .on_click(cx.listener(|s, _, w, c| {
                            s.panel = None;
                            if let Some(writer) = s.active_writer() {
                                writer.update(c, |writer, c| writer.block(10, w, c));
                            }
                            c.notify();
                        })),
                )
                .child(
                    UiMenuRow::new("ctx-codeblock", "插入代码块", p)
                        .compact()
                        .icon("code")
                        .disabled(readonly)
                        .highlighted(highlighted == Some(5))
                        .on_hover(hover_sync(5))
                        .on_click(cx.listener(|s, _, w, c| {
                            s.panel = None;
                            if let Some(writer) = s.active_writer() {
                                writer.update(c, |writer, c| writer.block(7, w, c));
                            }
                            c.notify();
                        })),
                )
                .child(
                    UiMenuRow::new("ctx-divider", "插入分割线", p)
                        .compact()
                        .icon("divider")
                        .shortcut("---")
                        .disabled(readonly)
                        .highlighted(highlighted == Some(6))
                        .on_hover(hover_sync(6))
                        .on_click(cx.listener(|s, _, w, c| {
                            s.panel = None;
                            if let Some(writer) = s.active_writer() {
                                writer.update(c, |writer, c| writer.block(9, w, c));
                            }
                            c.notify();
                        })),
                )
                .separator(p)
                .child(
                    UiMenuRow::new("ctx-focus", "段落聚焦模式", p)
                        .compact()
                        .icon("focus")
                        .shortcut("F8")
                        .checked(self.paragraph_focus)
                        .highlighted(highlighted == Some(7))
                        .on_hover(hover_sync(7))
                        .on_click(cx.listener(|s, _, w, c| {
                            s.toggle_paragraph_focus(c);
                            s.dismiss(w, c);
                        })),
                )
                .child(
                    UiMenuRow::new("ctx-typewriter", "打字机模式", p)
                        .compact()
                        .icon("edit")
                        .shortcut("F9")
                        .checked(self.typewriter)
                        .highlighted(highlighted == Some(8))
                        .on_hover(hover_sync(8))
                        .on_click(cx.listener(|s, _, w, c| {
                            s.toggle_typewriter(w, c);
                            s.dismiss(w, c);
                        })),
                )
                .child(
                    UiMenuRow::new("ctx-copy-html", "复制为 HTML", p)
                        .compact()
                        .icon("copy")
                        .highlighted(highlighted == Some(9))
                        .on_hover(hover_sync(9))
                        .on_click(cx.listener(|s, _, w, c| s.copy_as_html(w, c))),
                )
                .child(
                    UiMenuRow::new("ctx-export", "导出主题化 HTML…", p)
                        .compact()
                        .icon("read")
                        .highlighted(highlighted == Some(10))
                        .on_hover(hover_sync(10))
                        .on_click(cx.listener(|s, _, w, c| s.export_html(w, c))),
                )
                .into_any_element()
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
                            .child("请先打开本地文件夹，再进行跨文件全局搜索"),
                    );
                } else if self.folder_search_loading {
                    list = list.child(
                        div()
                            .py(px(28.))
                            .text_center()
                            .text_size(px(13.))
                            .text_color(rgb(p.muted))
                            .child("正在搜索文件夹中的 Markdown 文档…"),
                    );
                } else if query_empty {
                    list = list.child(
                        div()
                            .py(px(28.))
                            .text_center()
                            .text_size(px(13.))
                            .text_color(rgb(p.muted))
                            .child("输入关键词，快速检索当前文件夹内所有笔记"),
                    );
                } else if hits.is_empty() {
                    list = list.child(
                        div()
                            .py(px(28.))
                            .text_center()
                            .text_size(px(13.))
                            .text_color(rgb(p.muted))
                            .child("未找到匹配的文本"),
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
                                        .h(px(48.))
                                        .w_full()
                                        .px(px(10.))
                                        .rounded(px(7.5))
                                        .justify_start()
                                        .custom(
                                            ButtonCustomVariant::new(cx)
                                                .color(row_bg)
                                                .foreground(rgb(p.ink).into())
                                                .hover(rgb(p.hover).into())
                                                .active(rgb(p.pressed).into()),
                                        )
                                        .bg(row_bg)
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
                    "文件夹全局搜索",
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
                        .aria_label("在当前文件夹的所有 Markdown 中搜索"),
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
                        .child("选择")
                        .child(UiKbd::new("↵", p).compact())
                        .child("打开"),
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
                            .child("没有匹配的命令、文档或大纲"),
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
                                    .h(px(38.))
                                    .w_full()
                                    .px(px(10.))
                                    .rounded(px(7.5))
                                    .justify_start()
                                    .custom(
                                        ButtonCustomVariant::new(cx)
                                            .color(cmd_bg)
                                            .foreground(rgb(p.ink).into())
                                            .hover(rgb(p.hover).into())
                                            .active(rgb(p.pressed).into()),
                                    )
                                    .bg(cmd_bg)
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
                                            .aria_label("搜索命令、文档、大纲或主题")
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
                                            .child("选择")
                                            .child(UiKbd::new("↵", p).compact())
                                            .child("执行"),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .child("> 命令")
                                            .child("# 大纲")
                                            .child("@ 文档"),
                                    ),
                            ),
                    )
                    .into_any_element()
            }

            Panel::Reload { tab, revision } => UiDialog::new(
                "重新载入文件",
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
                    .child("当前修改会替换为磁盘上的内容。重新载入后仍可撤销，恢复修改。"),
            )
            .footer_right(
                UiButton::new("cancel-reload", "继续编辑", p)
                    .tone(ButtonTone::Secondary)
                    .scale(ButtonScale::Lg)
                    .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
            )
            .footer_right(
                UiButton::new("confirm-reload", "重新载入", p)
                    .tone(ButtonTone::Primary)
                    .scale(ButtonScale::Lg)
                    .on_click(
                        cx.listener(move |s, _, w, c| s.reload_document(tab, revision, w, c)),
                    ),
            )
            .into_any_element(),

            Panel::Close { index, window: all } => UiDialog::new(
                "保留这次修改？",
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
                    .child(format!(
                        "“{}”有尚未保存的修改。关闭后，这些修改将丢失。",
                        self.tabs.get(index).map_or("文档", |t| t.name.as_str())
                    )),
            )
            .footer_left(
                UiButton::new("discard", "不保存", p)
                    .tone(ButtonTone::Danger)
                    .scale(ButtonScale::Lg)
                    .on_click(cx.listener(move |s, _, w, c| s.discard_close(index, all, w, c))),
            )
            .footer_right(
                UiButton::new("cancel-close", "继续编辑", p)
                    .tone(ButtonTone::Secondary)
                    .scale(ButtonScale::Lg)
                    .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
            )
            .footer_right(
                UiButton::new("save-close", "保存", p)
                    .tone(ButtonTone::Primary)
                    .scale(ButtonScale::Lg)
                    .on_click(
                        cx.listener(move |s, _, w, c| s.save(false, Some((index, all)), w, c)),
                    ),
            )
            .into_any_element(),

            Panel::Error(message) => {
                let can_retry = self.session_error.is_some() && self.journal.is_some();
                UiDialog::new(
                    "操作未完成",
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
                        UiButton::new("retry-backup", "重试草稿备份", p)
                            .tone(ButtonTone::Secondary)
                            .scale(ButtonScale::Lg)
                            .on_click(cx.listener(|s, _, w, c| s.retry_checkpoint(w, c))),
                    )
                })
                .footer_right(
                    UiButton::new("error-return", "返回编辑", p)
                        .tone(ButtonTone::Primary)
                        .scale(ButtonScale::Lg)
                        .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
                )
                .into_any_element()
            }

            Panel::Exit => UiDialog::new(
                "退出前，保留未完成的文字",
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
                        "预览中的示例仅保存在内存。关闭后将丢弃本次修改。"
                    } else {
                        "保留草稿会保存本次写作进度，下次打开时恢复；不会改动原始 Markdown 文件。"
                    }),
            )
            .footer_left(
                UiButton::new("discard-exit", "不保留", p)
                    .tone(ButtonTone::Danger)
                    .scale(ButtonScale::Lg)
                    .on_click(cx.listener(|s, _, w, c| s.discard_and_quit(w, c))),
            )
            .footer_right(
                UiButton::new("cancel-exit", "取消", p)
                    .tone(ButtonTone::Ghost)
                    .scale(ButtonScale::Lg)
                    .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
            )
            .footer_when(!self.ephemeral, |d| {
                d.footer_right(
                    UiButton::new("save-exit", "保存全部", p)
                        .tone(ButtonTone::Secondary)
                        .scale(ButtonScale::Lg)
                        .on_click(cx.listener(|s, _, w, c| s.save_next_and_quit(w, c))),
                )
                .footer_right(
                    UiButton::new("keep-exit", "保留草稿", p)
                        .tone(ButtonTone::Primary)
                        .scale(ButtonScale::Lg)
                        .on_click(cx.listener(|s, _, w, c| s.keep_and_quit(w, c))),
                )
            })
            .into_any_element(),

            Panel::Link { existing, .. } => UiDialog::new(
                "编辑链接",
                p,
                self.panel_focus.clone(),
                progress,
                interactive,
                make_dismiss(),
            )
            .width(440.0)
            .body_child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.muted))
                            .child("显示文字"),
                    )
                    .child(
                        UiTextField::new("link-label-field", &self.entry_label, p)
                            .height(34.)
                            .clearable()
                            .recessed()
                            .invalid(self.entry_error.is_some() && self.entry_label_invalid)
                            .aria_label("显示文字"),
                    ),
            )
            .body_child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.muted))
                            .child("链接地址"),
                    )
                    .child(
                        UiTextField::new("link-address-field", &self.entry_value, p)
                            .icon("link")
                            .height(34.)
                            .clearable()
                            .recessed()
                            .invalid(self.entry_error.is_some() && !self.entry_label_invalid)
                            .aria_label("链接地址"),
                    ),
            )
            .body_when_some(self.entry_error.clone(), |d, error| {
                d.body_child(
                    div()
                        .text_size(px(12.5))
                        .text_color(rgb(p.danger()))
                        .child(error),
                )
            })
            .footer_when(existing, |d| {
                d.footer_left(
                    UiButton::new("remove-link", "移除链接", p)
                        .tone(ButtonTone::Danger)
                        .scale(ButtonScale::Lg)
                        .on_click(cx.listener(|s, _, w, c| s.apply_entry(true, w, c))),
                )
            })
            .footer_right(
                UiButton::new("cancel-entry", "取消", p)
                    .tone(ButtonTone::Secondary)
                    .scale(ButtonScale::Lg)
                    .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
            )
            .footer_right(
                UiButton::new("apply-entry", "应用", p)
                    .tone(ButtonTone::Primary)
                    .scale(ButtonScale::Lg)
                    .on_click(cx.listener(|s, _, w, c| s.apply_entry(false, w, c))),
            )
            .into_any_element(),

            Panel::SidebarFile { path, directory } => {
                let p_rename = path.clone();
                let p_new_folder = if directory {
                    path.clone()
                } else {
                    path.parent()
                        .map(std::path::Path::to_path_buf)
                        .unwrap_or_else(|| path.clone())
                };
                let p_reveal = path.clone();
                let p_copy = path.clone();
                let p_delete = path.clone();
                UiMenu::new(
                    "文件操作",
                    p,
                    self.panel_anchor,
                    216.0,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .headerless()
                .compact()
                .child(
                    UiMenuRow::new("sb-new-folder", "新建文件夹…", p)
                        .compact()
                        .icon("folder")
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.open_new_folder(p_new_folder.clone(), w, c);
                        })),
                )
                .child(
                    UiMenuRow::new("sb-rename", "重命名…", p)
                        .compact()
                        .icon("edit")
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.open_rename_file(p_rename.clone(), w, c);
                        })),
                )
                .child(
                    UiMenuRow::new("sb-reveal", "在文件管理器中显示", p)
                        .compact()
                        .icon("folder")
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.reveal_in_file_manager(&p_reveal);
                            s.dismiss(w, c);
                        })),
                )
                .child(
                    UiMenuRow::new("sb-copy-path", "复制路径", p)
                        .compact()
                        .icon("copy")
                        .on_click(cx.listener(move |s, _, w, c| {
                            c.write_to_clipboard(ClipboardItem::new_string(
                                p_copy.to_string_lossy().into_owned(),
                            ));
                            s.notice = Some("已复制文件路径".into());
                            s.dismiss(w, c);
                        })),
                )
                .when(!directory, |m| {
                    m.separator(p).child(
                        UiMenuRow::new("sb-delete", "删除文件…", p)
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
                UiDialog::new(
                    "重命名",
                    p,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .subtitle("输入新的文件或文件夹名称（已打开的标签路径会自动同步更新）")
                .width(420.0)
                .body_child(
                    UiTextField::new("rename-file-input", &self.new_file_name, p)
                        .height(36.)
                        .aria_label("新名称"),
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
                    UiButton::new("rename-cancel", "取消", p)
                        .tone(ButtonTone::Secondary)
                        .scale(ButtonScale::Lg)
                        .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
                )
                .footer_right(
                    UiButton::new("rename-confirm", "确定重命名", p)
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
                    "新建文件夹",
                    p,
                    self.panel_focus.clone(),
                    progress,
                    interactive,
                    make_dismiss(),
                )
                .subtitle("在当前目录下创建新的子文件夹")
                .width(420.0)
                .body_child(
                    UiTextField::new("new-folder-input", &self.new_file_name, p)
                        .height(36.)
                        .aria_label("文件夹名称"),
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
                    UiButton::new("new-folder-cancel", "取消", p)
                        .tone(ButtonTone::Secondary)
                        .scale(ButtonScale::Lg)
                        .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
                )
                .footer_right(
                    UiButton::new("new-folder-confirm", "创建文件夹", p)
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
                let del_path = path.clone();
                UiDialog::new(
                    "确认删除文件",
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
                        .child(format!("确定要永久删除「{name}」吗？此操作无法撤销。")),
                )
                .footer_right(
                    UiButton::new("del-cancel", "取消", p)
                        .tone(ButtonTone::Secondary)
                        .scale(ButtonScale::Lg)
                        .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
                )
                .footer_right(
                    UiButton::new("del-confirm", "永久删除", p)
                        .tone(ButtonTone::Danger)
                        .scale(ButtonScale::Lg)
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.confirm_delete_file(del_path.clone(), w, c);
                        })),
                )
                .into_any_element()
            }

            Panel::NewFile => UiDialog::new(
                "新建 Markdown 笔记",
                p,
                self.panel_focus.clone(),
                progress,
                interactive,
                make_dismiss(),
            )
            .subtitle("将在当前打开的工作文件夹中创建新的 Markdown 文件（自动补全 .md 后缀）")
            .width(440.0)
            .body_child(
                UiTextField::new("new-file-field", &self.new_file_name, p)
                    .icon("file")
                    .height(34.)
                    .clearable()
                    .recessed()
                    .invalid(self.entry_error.is_some())
                    .aria_label("新笔记文件名"),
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
                UiButton::new("cancel-new-file", "取消", p)
                    .tone(ButtonTone::Secondary)
                    .scale(ButtonScale::Lg)
                    .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
            )
            .footer_right(
                UiButton::new("confirm-new-file", "创建", p)
                    .tone(ButtonTone::Primary)
                    .scale(ButtonScale::Lg)
                    .on_click(cx.listener(|s, _, w, c| s.create_folder_file(w, c))),
            )
            .into_any_element(),

            Panel::Code { .. } => UiDialog::new(
                "代码语言",
                p,
                self.panel_focus.clone(),
                progress,
                interactive,
                make_dismiss(),
            )
            .subtitle("例如 rust、python 或 javascript；留空表示纯文本")
            .width(440.0)
            .body_child(
                UiTextField::new("code-language-field", &self.entry_value, p)
                    .icon("code")
                    .height(34.)
                    .clearable()
                    .recessed()
                    .invalid(self.entry_error.is_some())
                    .aria_label("代码语言"),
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
                UiButton::new("cancel-entry", "取消", p)
                    .tone(ButtonTone::Secondary)
                    .scale(ButtonScale::Lg)
                    .on_click(cx.listener(|s, _, w, c| s.dismiss(w, c))),
            )
            .footer_right(
                UiButton::new("apply-entry", "应用", p)
                    .tone(ButtonTone::Primary)
                    .scale(ButtonScale::Lg)
                    .on_click(cx.listener(|s, _, w, c| s.apply_entry(false, w, c))),
            )
            .into_any_element(),

            Panel::ImageLightbox { path, caption, url } => {
                let viewport = window.viewport_size();
                let max_w = (viewport.width - px(96.)).max(px(320.));
                let max_h = (viewport.height - px(144.)).max(px(240.));
                let url_copy = url.clone();
                let title_text = if caption.trim().is_empty() {
                    url.clone()
                } else {
                    caption
                };
                div()
                    .id("lightbox-backdrop")
                    .occlude()
                    .track_focus(&self.panel_focus)
                    .key_context("MarkVerseModal")
                    .on_action(cx.listener(|s, _: &super::Dismiss, w, c| s.dismiss(w, c)))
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
                    .on_scroll(|_, _, c| c.stop_propagation())
                    .child(
                        div()
                            .id("lightbox-stage")
                            .opacity(progress)
                            .max_w(max_w)
                            .max_h(max_h)
                            .rounded(px(10.))
                            .overflow_hidden()
                            .shadow_lg()
                            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                            .child(
                                img(ImageSource::from(path))
                                    .max_w(max_w)
                                    .max_h(max_h)
                                    .rounded(px(10.))
                                    .object_fit(ObjectFit::Contain),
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
                            .gap(px(10.))
                            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                            .child(
                                div()
                                    .max_w(px(360.))
                                    .text_ellipsis()
                                    .text_size(px(12.5))
                                    .text_color(rgb(p.ink))
                                    .child(title_text),
                            )
                            .when(!url.is_empty(), |d| {
                                d.child(
                                    UiButton::new("lightbox-copy-url", "复制地址", p)
                                        .tone(ButtonTone::Ghost)
                                        .scale(ButtonScale::Sm)
                                        .icon("copy")
                                        .on_click(cx.listener(move |s, _, w, c| {
                                            c.write_to_clipboard(ClipboardItem::new_string(
                                                url_copy.clone(),
                                            ));
                                            s.dismiss(w, c);
                                            s.notice = Some("已复制图片地址".into());
                                            c.notify();
                                        })),
                                )
                            })
                            .child(
                                UiButton::new("lightbox-close", "关闭", p)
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
