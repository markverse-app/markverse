use super::ui::{FeedbackTone, UiTextField, UiToast};
use super::workbench::Panel;
use super::*;
use assets::icon;
use gpui_kit::base::Selectable;
use gpui_kit::base::motion::{self, Presence, Transition};
use gpui_kit::{
    component::{
        ActiveTheme, Sizable, TitleBar,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        scroll::ScrollableElement,
    },
    prelude::*,
};
use std::time::Duration;
use theme::Palette;

pub(super) trait RowLabel {
    fn row(self, name: &str, label: impl Into<SharedString>) -> Self;
}
impl RowLabel for Button {
    fn row(self, name: &str, label: impl Into<SharedString>) -> Self {
        let label = label.into();
        self.accessibility_label(label.clone())
            .font_weight(FontWeight::NORMAL)
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .when(!name.is_empty(), |d| {
                        d.child(icon(name).with_size(px(15.)).flex_shrink_0())
                    })
                    .child(div().flex_1().min_w_0().text_ellipsis().child(label)),
            )
    }
}

pub(super) fn button(
    id: impl Into<ElementId>,
    name: &str,
    label: impl AsRef<str>,
    p: Palette,
    _: &App,
) -> super::controls::IconButton {
    super::controls::IconButton::new(id, name, label, p)
}

pub(super) fn display_note_name(name: &str, hide_ext: bool) -> String {
    if !hide_ext {
        return name.to_owned();
    }
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".markdown") && name.len() > 9 {
        name[..name.len() - 9].to_owned()
    } else if lower.ends_with(".md") && name.len() > 3 {
        name[..name.len() - 3].to_owned()
    } else {
        name.to_owned()
    }
}

impl Workbench {
    fn titlebar(
        &self,
        sidebar_w: f32,
        sidebar_inner_w: f32,
        chrome_opacity: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.p();
        let ui = f32::from(self.prefs.ui_scale);
        let has_tab = !self.tabs.is_empty();
        let is_preview = self.active_writer().is_some_and(|w| w.read(cx).read_only);

        // Single sleek contextual mode toggle: soft accent pill ("写作") in Preview,
        // whisper-quiet ghost ("预览") while writing — zero heavy gray box clutter.
        let mode_bg_target = if is_preview {
            p.accent_soft(if p.dark { 0.18 } else { 0.11 })
        } else {
            transparent_black()
        };
        let mode_bg = motion::transition(
            ElementId::from("mode-toggle-bg"),
            mode_bg_target,
            Transition::new(Duration::from_millis(120)),
            window,
            cx,
        );
        let mode_fg = motion::transition(
            ElementId::from("mode-toggle-fg"),
            Hsla::from(rgb(if is_preview { p.accent } else { p.muted })),
            Transition::new(Duration::from_millis(120)),
            window,
            cx,
        );
        let mode_hover: Hsla = if is_preview {
            p.accent_soft(if p.dark { 0.26 } else { 0.17 })
        } else {
            rgb(p.hover).into()
        };
        let mode_active: Hsla = if is_preview {
            p.accent_soft(if p.dark { 0.34 } else { 0.23 })
        } else {
            rgb(p.pressed).into()
        };
        let mode_button = Button::new("mode-toggle")
            .h(px(26.))
            .px(px(if is_preview { 10. } else { 9. }))
            .mr(px(4.))
            .rounded(px(6.5))
            .accessibility_label(if is_preview {
                "切换到写作模式"
            } else {
                "切换到预览模式"
            })
            .tooltip(if is_preview {
                "切换到沉浸式写作模式"
            } else {
                "切换到纯净只读预览模式"
            })
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(mode_bg)
                    .foreground(mode_fg)
                    .hover(mode_hover)
                    .active(mode_active),
            )
            .bg(mode_bg)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.5))
                    .text_size(px(ui - 1.0))
                    .font_weight(FontWeight::NORMAL)
                    .child(icon(if is_preview { "edit" } else { "read" }).with_size(px(13.)))
                    .child(if is_preview { "写作" } else { "预览" }),
            )
            .on_click(cx.listener(move |s, _, w, c| s.set_mode(false, !is_preview, w, c)));

        let is_macos = cfg!(target_os = "macos");
        let is_fullscreen = window.is_fullscreen();
        let has_right_controls = platform::has_right_window_controls(window, cx);
        let brand_left_pad = platform::titlebar_left_inset(is_macos, is_fullscreen, true, false);
        let collapsed_left_pad =
            platform::titlebar_left_inset(is_macos, is_fullscreen, false, false);
        let focus_left_spacer = platform::titlebar_left_inset(is_macos, is_fullscreen, false, true);
        let actions_right_pad = platform::titlebar_right_padding(has_right_controls);

        let show_inline_tabs = has_tab && !self.focus_mode;
        let viewport_w = f32::from(window.viewport_size().width);
        let bar_w = if has_right_controls {
            (viewport_w - 102.0).max(320.0)
        } else {
            viewport_w.max(320.0)
        };

        TitleBar::new()
            .h(px(platform::TITLEBAR_HEIGHT))
            .pl_0()
            .border_b_0()
            .bg(rgb(if show_inline_tabs { p.rail } else { p.paper }))
            .on_close_window(cx.listener(|s, _, w, c| {
                if s.request_window_close(w, c) {
                    w.remove_window();
                }
            }))
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .w(px(bar_w))
                    .max_w(px(bar_w))
                    .flex_shrink_0()
                    .h_full()
                    .overflow_hidden()
                    .opacity(chrome_opacity)
                    .when(sidebar_w > 0.5, |d| {
                        d.child(
                            div()
                                .id("brand-strip")
                                .occlude()
                                .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                                .w(px(sidebar_w))
                                .h_full()
                                .overflow_hidden()
                                .flex_shrink_0()
                                .bg(rgb(p.rail))
                                .border_r_1()
                                .border_color(if self.sidebar_resizing {
                                    rgb(p.accent).into()
                                } else if self.sidebar_resize_hover {
                                    Hsla {
                                        a: if p.dark { 0.55 } else { 0.52 },
                                        ..rgb(p.muted).into()
                                    }
                                } else {
                                    rgb(p.edge).into()
                                })
                                .child(
                                    div()
                                        .w(px((sidebar_inner_w - 1.).max(180.)))
                                        .h_full()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .pl(px(brand_left_pad))
                                        .pr(px(8.))
                                        .child(
                                            button(
                                                "view-menu",
                                                "menu",
                                                format!(
                                                    "主菜单与视图 ({} 命令面板)",
                                                    platform::shortcut("P")
                                                ),
                                                p,
                                                cx,
                                            )
                                            .compact()
                                            .quiet()
                                            .active(matches!(self.panel, Some(Panel::View)))
                                            .on_click(
                                                cx.listener(|s, _, w, c| {
                                                    s.show_panel(Panel::View, w, c)
                                                }),
                                            ),
                                        )
                                        .child(
                                            button(
                                                "sidebar",
                                                "sidebar",
                                                platform::labeled_shortcut("收起文件栏", "\\"),
                                                p,
                                                cx,
                                            )
                                            .compact()
                                            .quiet()
                                            .on_click(
                                                cx.listener(|s, _, _, c| {
                                                    s.sidebar = false;
                                                    s.sidebar_resizing = false;
                                                    s.sidebar_resize_hover = false;
                                                    s.sidebar_resize_anchor = None;
                                                    c.notify();
                                                }),
                                            ),
                                        ),
                                ),
                        )
                    })
                    .when(sidebar_w > 0.5 && !has_tab && !self.focus_mode, |d| {
                        d.child(
                            div()
                                .id("titlebar-new-tab")
                                .occlude()
                                .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                                .pl(px(8.))
                                .pr(px(4.))
                                .flex()
                                .items_center()
                                .child(
                                    button(
                                        "new-tab-open-sidebar",
                                        "plus",
                                        platform::labeled_shortcut("新建文档", "N"),
                                        p,
                                        cx,
                                    )
                                    .compact()
                                    .quiet()
                                    .on_click(cx.listener(|s, _, w, c| s.new_document(w, c))),
                                ),
                        )
                    })
                    .when(sidebar_w <= 0.5 && !self.focus_mode, |d| {
                        d.child(
                            div()
                                .id("sidebar-entry")
                                .occlude()
                                .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                                .pl(px(collapsed_left_pad))
                                .pr(px(4.))
                                .flex()
                                .items_center()
                                .gap(px(2.))
                                .child(
                                    button(
                                        "view-menu",
                                        "menu",
                                        format!(
                                            "主菜单与视图 ({} 命令面板)",
                                            platform::shortcut("P")
                                        ),
                                        p,
                                        cx,
                                    )
                                    .compact()
                                    .quiet()
                                    .active(matches!(self.panel, Some(Panel::View)))
                                    .on_click(
                                        cx.listener(|s, _, w, c| s.show_panel(Panel::View, w, c)),
                                    ),
                                )
                                .child(
                                    button(
                                        "sidebar",
                                        "sidebar",
                                        platform::labeled_shortcut("打开文件栏", "\\"),
                                        p,
                                        cx,
                                    )
                                    .compact()
                                    .quiet()
                                    .on_click(cx.listener(
                                        |s, _, _, c| {
                                            s.sidebar = true;
                                            c.notify();
                                        },
                                    )),
                                )
                                .when(!has_tab, |d| {
                                    d.child(
                                        button(
                                            "new-tab",
                                            "plus",
                                            platform::labeled_shortcut("新建文档", "N"),
                                            p,
                                            cx,
                                        )
                                        .compact()
                                        .quiet()
                                        .on_click(cx.listener(|s, _, w, c| s.new_document(w, c))),
                                    )
                                }),
                        )
                    })
                    .when(
                        focus_left_spacer > 0.5 && sidebar_w <= 0.5 && self.focus_mode,
                        |d| d.child(div().w(px(focus_left_spacer)).flex_shrink_0()),
                    )
                    .when(show_inline_tabs, |d| {
                        d.child(self.inline_tab_strip(chrome_opacity, window, cx))
                            .child(div().w(px(12.)).flex_shrink_0())
                    })
                    .when(!show_inline_tabs, |d| {
                        d.child(div().flex_1().min_w(px(12.)))
                    })
                    .child(
                        div()
                            .id("titlebar-actions")
                            .occlude()
                            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .pr(px(actions_right_pad))
                            .flex_shrink_0()
                            .when(has_tab, |d| d.child(mode_button))
                            .when(self.prefs.ai.enabled, |d| {
                                d.child(
                                    button(
                                        "ai-drawer-toggle",
                                        "sparkles",
                                        platform::labeled_shortcut("AI 伴写对话", "J"),
                                        p,
                                        cx,
                                    )
                                    .compact()
                                    .quiet()
                                    .active(self.ai_drawer_open)
                                    .on_click(cx.listener(|s, _, w, c| s.toggle_ai_drawer(w, c))),
                                )
                            })
                            .when(has_tab, |d| {
                                d.child(
                                    button(
                                        "search",
                                        "search",
                                        platform::labeled_shortcut("查找与替换", "F"),
                                        p,
                                        cx,
                                    )
                                    .compact()
                                    .quiet()
                                    .active(self.search_open)
                                    .on_click(cx.listener(|s, _, w, c| s.open_search(w, c))),
                                )
                            })
                            .child({
                                use crate::preferences::AppearanceMode;
                                let (mode_icon, mode_tip, next_mode) = match self.prefs.appearance {
                                    AppearanceMode::Light => {
                                        ("sun", "浅色模式（点击切换深色）", AppearanceMode::Dark)
                                    }
                                    AppearanceMode::Dark => (
                                        "moon",
                                        "深色模式（点击切换跟随系统）",
                                        AppearanceMode::System,
                                    ),
                                    AppearanceMode::System => (
                                        "appearance",
                                        "跟随系统（点击切换浅色）",
                                        AppearanceMode::Light,
                                    ),
                                };
                                button("appearance-cycle", mode_icon, mode_tip, p, cx)
                                    .compact()
                                    .quiet()
                                    .on_click(cx.listener(move |s, _, w, c| {
                                        s.set_appearance(next_mode, w, c);
                                    }))
                            })
                            .child(
                                button(
                                    "appearance",
                                    "settings",
                                    if self.prefs.language == crate::preferences::UiLanguage::En {
                                        platform::labeled_shortcut("Settings", ",")
                                    } else {
                                        platform::labeled_shortcut("设置", ",")
                                    },
                                    p,
                                    cx,
                                )
                                .compact()
                                .quiet()
                                .active(matches!(self.panel, Some(Panel::Appearance)))
                                .on_click(
                                    cx.listener(|s, _, w, c| s.show_panel(Panel::Appearance, w, c)),
                                ),
                            )
                            .child(
                                button("github-repo", "github", "GitHub 开源仓库", p, cx)
                                    .compact()
                                    .quiet()
                                    .on_click(cx.listener(|_, _, _, c| {
                                        c.open_url("https://github.com/markverse-app/markverse");
                                    })),
                            )
                            .when(has_right_controls, |d| {
                                d.child(div().w(px(1.)).h(px(14.)).ml(px(5.)).mr(px(2.)).bg(Hsla {
                                    a: 0.55,
                                    ..rgb(p.edge).into()
                                }))
                            }),
                    ),
            )
    }

    /// Inline tab strip embedded directly inside the unified TitleBar whenever
    /// 1+ documents are open (Obsidian / Chrome folder-tab silhouette).
    fn inline_tab_strip(
        &self,
        chrome_opacity: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.p();
        let ui = f32::from(self.prefs.ui_scale);
        let tabs = self
            .tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                let active = index == self.active;
                let dirty = tab.dirty(cx);
                let hovered = self.hovered_tab == Some(tab.id);
                let id = tab.id;
                let label = display_note_name(&tab.name, self.prefs.hide_md_ext);
                let tooltip = tab.path.as_ref().map_or_else(
                    || tab.name.clone(),
                    |path| crate::storage::display_path(path),
                );
                let bg = motion::transition(
                    ElementId::from(("tab-color", id)),
                    if active {
                        rgb(p.paper).into()
                    } else if hovered {
                        Hsla {
                            a: 0.65,
                            ..rgb(p.hover).into()
                        }
                    } else {
                        Hsla {
                            a: 0.0,
                            ..rgb(p.hover).into()
                        }
                    },
                    Transition::new(Duration::from_millis(90)),
                    window,
                    cx,
                );
                let show_close = active || hovered;
                let close_opacity = motion::transition(
                    ElementId::from(("tab-close-op", id)),
                    if show_close || dirty {
                        1.0_f32
                    } else {
                        0.0_f32
                    },
                    Transition::new(Duration::from_millis(100)),
                    window,
                    cx,
                );
                let close_icon = if dirty && !hovered { "dirty" } else { "close" };
                div()
                    .id(("tab", id))
                    .occlude()
                    .relative()
                    .h(px(33.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .rounded_tl(px(10.))
                    .rounded_tr(px(10.))
                    .rounded_bl(px(0.))
                    .rounded_br(px(0.))
                    .bg(bg)
                    .when(active, |d| {
                        // Silky Chrome/Edge-style inverted concave bottom fillets (11px) on
                        // both sides of the active tab so it flares seamlessly into the page.
                        d.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left(px(-11.))
                                .size(px(11.))
                                .bg(rgb(p.paper))
                                .child(div().size_full().rounded_br(px(11.)).bg(rgb(p.rail))),
                        )
                        .child(
                            div()
                                .absolute()
                                .bottom_0()
                                .right(px(-11.))
                                .size(px(11.))
                                .bg(rgb(p.paper))
                                .child(div().size_full().rounded_bl(px(11.)).bg(rgb(p.rail))),
                        )
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                    .on_hover(cx.listener(move |s, is_hovered: &bool, _, c| {
                        let next = if *is_hovered {
                            Some(id)
                        } else if s.hovered_tab == Some(id) {
                            None
                        } else {
                            s.hovered_tab
                        };
                        if next != s.hovered_tab {
                            s.hovered_tab = next;
                            c.notify();
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |s, _, w, c| {
                            c.stop_propagation();
                            s.request_close(index, w, c);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |s, _, w, c| s.show_panel(Panel::Document(id), w, c)),
                    )
                    .child(
                        Button::new(("activate", id))
                            .role(Role::Tab)
                            .selected(active)
                            .custom(
                                ButtonCustomVariant::new(cx)
                                    .color(transparent_black())
                                    .foreground(rgb(if active { p.ink } else { p.muted }).into())
                                    .hover(transparent_black())
                                    .active(transparent_black()),
                            )
                            .h(px(32.))
                            .min_w(px(88.))
                            .max_w(px(184.))
                            .pl(px(12.))
                            .pr(px(4.))
                            .rounded(px(0.))
                            .justify_start()
                            .text_size(px(ui - 1.0))
                            .font_weight(FontWeight::NORMAL)
                            .tooltip(tooltip)
                            .child(div().w_full().min_w_0().text_ellipsis().child(label))
                            .on_click(cx.listener(move |s, _, w, c| s.activate(index, w, c))),
                    )
                    .child(
                        div().pr(px(5.)).opacity(close_opacity).child(
                            button(
                                ("close", id),
                                close_icon,
                                if dirty {
                                    "关闭未保存文档"
                                } else {
                                    "关闭文档"
                                },
                                p,
                                cx,
                            )
                            .compact()
                            .quiet()
                            .on_click(cx.listener(move |s, _, w, c| s.request_close(index, w, c))),
                        ),
                    )
            })
            .collect::<Vec<_>>();

        div()
            .id("tab-strip")
            .w_0()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .h_full()
            .pt(px(7.))
            .pl(px(6.))
            .flex()
            .items_end()
            .child(
                div()
                    .id("tabs")
                    .role(Role::TabList)
                    .w_0()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .px(px(11.))
                    .flex()
                    .items_end()
                    .gap(px(6.))
                    .overflow_x_scroll()
                    .track_scroll(&self.tab_scroll)
                    .on_scroll(cx.listener(|s, ev: &ScrollEvent, _w, c| {
                        let delta = ev.delta.pixel_delta(px(28.));
                        let dx = if f32::from(delta.x).abs() > 0.1 {
                            delta.x
                        } else {
                            delta.y
                        };
                        if f32::from(dx).abs() > 0.1 {
                            let cur = s.tab_scroll.offset();
                            let max_x = f32::from(s.tab_scroll.max_offset().x).max(0.0);
                            let next_x = (f32::from(cur.x) + f32::from(dx)).clamp(-max_x, 0.0);
                            s.tab_scroll.set_offset(point(px(next_x), cur.y));
                            c.notify();
                        }
                    }))
                    .children(tabs),
            )
            .child(
                div()
                    .id("tab-strip-actions")
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                    .h(px(33.))
                    .pl(px(6.))
                    .ml(px(2.))
                    .border_l_1()
                    .border_color(Hsla {
                        a: 0.42 * chrome_opacity,
                        ..rgb(p.edge).into()
                    })
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(1.))
                    .child(
                        button(
                            "new-tab",
                            "plus",
                            platform::labeled_shortcut("新建文档", "N"),
                            p,
                            cx,
                        )
                        .compact()
                        .quiet()
                        .on_click(cx.listener(|s, _, w, c| s.new_document(w, c))),
                    )
                    .child(
                        button("all-tabs", "chevron", "所有打开的文档", p, cx)
                            .compact()
                            .quiet()
                            .on_click(cx.listener(|s, _, w, c| s.show_panel(Panel::Tabs, w, c))),
                    ),
            )
    }

    fn toc_headings(&self, cx: &App) -> (Vec<(usize, u8, String)>, Option<usize>) {
        let Some(writer) = self.active_writer() else {
            return (Vec::new(), None);
        };
        let writer_ref = writer.read(cx);
        let is_prose = writer_ref.uses_prose_canvas();
        let headings: Vec<(usize, u8, String)> = if is_prose {
            writer_ref.prose.headings()
        } else {
            let source = writer_ref.editor.document.source();
            writer_ref
                .editor
                .projection()
                .lines()
                .iter()
                .filter(|l| l.heading > 0)
                .filter_map(|l| {
                    source
                        .get(l.content.clone())
                        .map(|text| (l.content.start, l.heading, text.to_owned()))
                })
                .collect()
        };
        let head = if is_prose {
            writer_ref.active_prose_pos()
        } else {
            writer_ref.editor.document.selection().head
        };
        let active = headings.iter().rposition(|(pos, _, _)| *pos <= head);
        (headings, active)
    }

    fn toc_tree_list(
        &self,
        headings: &[(usize, u8, String)],
        active_heading: Option<usize>,
        surface: Palette,
        close_overlay: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let min_level = headings.iter().map(|h| h.1).min().unwrap_or(1);
        let mut list = div()
            .id(if close_overlay {
                "toc-peek-list"
            } else {
                "toc-inline-list"
            })
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.toc_scroll)
            .px(px(6.))
            .py(px(4.))
            .flex()
            .flex_col()
            .gap(px(1.));

        let mut hidden_below: Option<u8> = None;
        for (idx, (pos, level, text)) in headings.iter().enumerate() {
            let pos = *pos;
            let level = *level;
            if hidden_below.is_some_and(|parent_lvl| level > parent_lvl) {
                continue;
            }
            hidden_below = None;
            let has_children = headings.get(idx + 1).is_some_and(|next| next.1 > level);
            let is_collapsed = has_children && self.toc_collapsed.contains(&idx);
            if is_collapsed {
                hidden_below = Some(level);
            }
            let is_current = active_heading == Some(idx);
            let rel_depth = f32::from(level.saturating_sub(min_level));
            let indent = rel_depth * 14.;
            let title = text.clone();
            list = list.child(
                div()
                    .w_full()
                    .h(px(28.))
                    .pl(px(indent))
                    .flex()
                    .items_center()
                    .gap(px(1.))
                    .child(if has_children {
                        Button::new(("toc-fold", idx))
                            .ghost()
                            .size(px(18.))
                            .p(px(0.))
                            .rounded(px(4.))
                            .flex_shrink_0()
                            .accessibility_label(if is_collapsed {
                                "展开子目录"
                            } else {
                                "折叠子目录"
                            })
                            .custom(
                                ButtonCustomVariant::new(cx)
                                    .color(transparent_black())
                                    .foreground(rgb(surface.muted).into())
                                    .hover(rgb(surface.hover).into())
                                    .active(rgb(surface.pressed).into()),
                            )
                            .child(
                                icon(if is_collapsed {
                                    "chevron-right"
                                } else {
                                    "chevron"
                                })
                                .with_size(px(12.)),
                            )
                            .on_click(cx.listener(move |s, _, _, c| {
                                if !s.toc_collapsed.remove(&idx) {
                                    s.toc_collapsed.insert(idx);
                                }
                                c.notify();
                            }))
                            .into_any_element()
                    } else {
                        div().w(px(18.)).flex_shrink_0().into_any_element()
                    })
                    .child({
                        let toc_bg: Hsla = if is_current {
                            rgb(surface.nav_selected_bg(false)).into()
                        } else {
                            transparent_black()
                        };
                        let toc_hover: Hsla = if is_current {
                            rgb(surface.nav_selected_hover_bg(false)).into()
                        } else {
                            rgb(surface.hover).into()
                        };
                        let toc_fg: Hsla = rgb(if is_current {
                            surface.accent
                        } else if level == min_level {
                            surface.ink
                        } else {
                            surface.muted
                        })
                        .into();
                        Button::new(("heading", pos))
                            .ghost()
                            .flex_1()
                            .min_w_0()
                            .h(px(27.))
                            .px(px(8.))
                            .rounded(px(6.))
                            .justify_start()
                            .custom(
                                ButtonCustomVariant::new(cx)
                                    .color(toc_bg)
                                    .foreground(toc_fg)
                                    .hover(toc_hover)
                                    .active(rgb(surface.pressed).into()),
                            )
                            .bg(toc_bg)
                            .accessibility_label(title.clone())
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .text_ellipsis()
                                    .text_size(px(if level == min_level {
                                        f32::from(self.prefs.ui_scale) - 0.5
                                    } else {
                                        f32::from(self.prefs.ui_scale) - 1.0
                                    }))
                                    .font_weight(FontWeight::NORMAL)
                                    .child(title),
                            )
                            .on_click(cx.listener(move |s, _, w, c| {
                                if let Some(writer) = s.active_writer() {
                                    writer.update(c, |writer, c| writer.jump_to_heading(pos, w, c));
                                }
                                if close_overlay {
                                    s.toc_narrow_open = false;
                                    s.toc_hover = false;
                                }
                                s.focus_writer(w, c);
                                c.notify();
                            }))
                    }),
            );
        }
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(list)
            .vertical_scrollbar(&self.toc_scroll)
    }

    fn sidebar_view(&self, sidebar_inner_w: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p();
        let ui = f32::from(self.prefs.ui_scale);
        let active_path_key = self
            .active_tab()
            .and_then(|t| t.path.as_ref())
            .map(|ap| recent_path_key(&ap.to_string_lossy()));
        let query = self.folder_filter.read(cx).value().to_lowercase();
        let inactive_label_fg = theme::mix_rgb(p.ink, p.muted, 0.24);
        let section_divider = |p: Palette| {
            div()
                .h(px(1.))
                .flex_shrink_0()
                .mx(px(8.))
                .mt(px(7.))
                .mb(px(4.))
                .bg(Hsla {
                    a: 0.42,
                    ..rgb(p.edge).into()
                })
        };
        let mut entries = div()
            .id("navigation-list")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.sidebar_scroll)
            .px(px(8.))
            .py(px(6.))
            .flex()
            .flex_col()
            .gap(px(1.5));

        // ── Section 1: 已打开 (Open Documents) ──────────────────────────────
        entries = entries.child(
            div()
                .h(px(26.))
                .px(px(4.))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    Button::new("sec-open-toggle")
                        .ghost()
                        .flex_1()
                        .min_w_0()
                        .h(px(24.))
                        .px(px(4.))
                        .rounded(px(5.))
                        .justify_start()
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .text_size(px(ui - 1.5))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(Hsla {
                                    a: 0.76,
                                    ..rgb(p.muted).into()
                                })
                                .child(
                                    icon(if self.sec_open_collapsed {
                                        "chevron-right"
                                    } else {
                                        "chevron"
                                    })
                                    .with_size(px(12.))
                                    .flex_shrink_0(),
                                )
                                .child(div().flex_shrink_0().child("已打开"))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(ui - 2.5))
                                        .text_color(Hsla {
                                            a: 0.58,
                                            ..rgb(p.muted).into()
                                        })
                                        .child(format!("{}", self.tabs.len())),
                                ),
                        )
                        .on_click(cx.listener(|s, _, _, c| {
                            s.sec_open_collapsed = !s.sec_open_collapsed;
                            c.notify();
                        })),
                )
                .child(
                    button(
                        "open-file",
                        "file",
                        platform::labeled_shortcut("打开文档", "O"),
                        p,
                        cx,
                    )
                    .compact()
                    .quiet()
                    .on_click(cx.listener(|s, _, w, c| s.prompt_open(false, w, c))),
                ),
        );
        if !self.sec_open_collapsed {
            for (index, tab) in self.tabs.iter().enumerate() {
                if !query.is_empty() && !tab.name.to_lowercase().contains(&query) {
                    continue;
                }
                let active = index == self.active;
                let dirty = tab.dirty(cx);
                let title = display_note_name(&tab.name, self.prefs.hide_md_ext);
                let row_bg: Hsla = if active {
                    rgb(p.nav_selected_bg(true)).into()
                } else {
                    transparent_black()
                };
                let hover_bg: Hsla = if active {
                    rgb(p.nav_selected_hover_bg(true)).into()
                } else {
                    rgb(p.hover).into()
                };
                let fg_hex = if active { p.ink } else { inactive_label_fg };
                entries = entries.child(
                    Button::new(("file", tab.id))
                        .ghost()
                        .h(px(28.))
                        .w_full()
                        .pl(px(20.))
                        .pr(px(8.))
                        .rounded(px(6.5))
                        .justify_start()
                        .custom(
                            ButtonCustomVariant::new(cx)
                                .color(row_bg)
                                .foreground(rgb(fg_hex).into())
                                .hover(hover_bg)
                                .active(rgb(p.pressed).into()),
                        )
                        .bg(row_bg)
                        .accessibility_label(tab.name.clone())
                        .tooltip(tab.file.as_ref().map_or_else(
                            || tab.name.clone(),
                            |file| crate::storage::display_path(&file.path),
                        ))
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(7.))
                                .text_size(px(ui - 0.5))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(rgb(fg_hex))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_color(rgb(if active { p.accent } else { p.muted }))
                                        .child(icon("file").with_size(px(13.5))),
                                )
                                .child(div().flex_1().min_w_0().text_ellipsis().child(title))
                                .when(dirty, |d| {
                                    d.child(
                                        div()
                                            .size(px(5.))
                                            .rounded_full()
                                            .flex_shrink_0()
                                            .bg(rgb(p.accent)),
                                    )
                                }),
                        )
                        .on_click(cx.listener(move |s, _, w, c| s.activate(index, w, c))),
                );
            }
        }

        // ── Section 2: 本地目录 (Workspace Folder Tree) ─────────────────────
        let folder_label = self
            .folder
            .as_ref()
            .and_then(|f| f.file_name())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "本地目录".into());
        entries = entries.child(section_divider(p)).child(
            div()
                .h(px(26.))
                .px(px(4.))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    Button::new("sec-folder-toggle")
                        .ghost()
                        .flex_1()
                        .min_w_0()
                        .h(px(24.))
                        .px(px(4.))
                        .rounded(px(5.))
                        .justify_start()
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .text_size(px(ui - 1.5))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(Hsla {
                                    a: 0.76,
                                    ..rgb(p.muted).into()
                                })
                                .child(
                                    icon(if self.sec_folder_collapsed {
                                        "chevron-right"
                                    } else {
                                        "chevron"
                                    })
                                    .with_size(px(12.))
                                    .flex_shrink_0(),
                                )
                                .child(
                                    div().flex_1().min_w_0().text_ellipsis().child(folder_label),
                                ),
                        )
                        .on_click(cx.listener(|s, _, _, c| {
                            s.sec_folder_collapsed = !s.sec_folder_collapsed;
                            c.notify();
                        })),
                )
                .when(self.folder.is_some(), |d| {
                    d.child(
                        button("new-folder-file", "plus", "在此目录新建笔记", p, cx)
                            .compact()
                            .quiet()
                            .on_click(cx.listener(|s, _, w, c| s.open_new_file(w, c))),
                    )
                    .child(
                        button("refresh-folder", "refresh", "刷新目录", p, cx)
                            .compact()
                            .quiet()
                            .disabled(self.loading)
                            .on_click(cx.listener(|s, _, w, c| {
                                if let Some(path) = s.folder.clone() {
                                    s.load_folder(path, w, c);
                                }
                            })),
                    )
                }),
        );
        if !self.sec_folder_collapsed {
            if self.loading {
                entries = entries.child(
                    div()
                        .pl(px(20.))
                        .pr(px(10.))
                        .py(px(6.))
                        .text_size(px(12.))
                        .text_color(rgb(p.muted))
                        .child("正在读取目录…"),
                );
            } else if self.files.is_empty() {
                entries = entries.child(
                    div()
                        .pl(px(20.))
                        .pr(px(10.))
                        .py(px(8.))
                        .text_size(px(12.))
                        .text_color(Hsla {
                            a: 0.74,
                            ..rgb(p.muted).into()
                        })
                        .child(if self.folder.is_some() {
                            "此目录下暂无 Markdown 文档"
                        } else {
                            "打开本地文件夹，整理全部笔记"
                        }),
                );
            }
            let has_subfolders = self.files.iter().any(|f| f.directory);
            let base_pl = if has_subfolders { 14.0_f32 } else { 20.0_f32 };
            let depth_step = 16.0_f32;
            let mut tree_list = div()
                .id("sidebar-folder-tree")
                .role(Role::Tree)
                .aria_label("文件夹目录树")
                .track_focus(&self.file_tree_focus)
                .on_key_down(cx.listener(Self::handle_file_tree_key))
                .w_full()
                .flex()
                .flex_col();
            let mut visible_pos = 0usize;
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
                let cur_vis_pos = visible_pos;
                visible_pos += 1;
                let is_kbd_selected = self.file_tree_cursor == Some(cur_vis_pos);
                let path = file.path.clone();
                let directory = file.directory;
                let is_collapsed = directory && self.collapsed.contains(&file.path);
                let is_active_file = !directory
                    && active_path_key
                        .as_deref()
                        .is_some_and(|ak| ak == recent_path_key(&file.path.to_string_lossy()));
                let label = if directory {
                    file.name.clone()
                } else {
                    display_note_name(&file.name, self.prefs.hide_md_ext)
                };
                let doc_count = file.doc_count;
                let depth = file.depth;
                let indent = depth as f32 * depth_step;
                let row_bg: Hsla = if is_active_file {
                    rgb(p.nav_selected_bg(true)).into()
                } else {
                    transparent_black()
                };
                let hover_bg: Hsla = if is_active_file {
                    rgb(p.nav_selected_hover_bg(true)).into()
                } else {
                    rgb(p.hover).into()
                };
                let fg_hex = if is_active_file || directory {
                    p.ink
                } else {
                    inactive_label_fg
                };

                let mut row_wrap = div()
                    .id(("folder-tree-item", index))
                    .role(Role::TreeItem)
                    .relative()
                    .w_full()
                    .when(is_kbd_selected, |d| {
                        d.rounded(px(6.5))
                            .border_1()
                            .border_color(p.accent_soft(if p.dark { 0.65 } else { 0.50 }))
                    })
                    .child(
                        Button::new(("folder-file", index))
                            .ghost()
                            .h(px(28.))
                            .w_full()
                            .pl(px(base_pl + indent))
                            .pr(px(8.))
                            .rounded(px(6.5))
                            .justify_start()
                            .custom(
                                ButtonCustomVariant::new(cx)
                                    .color(row_bg)
                                    .foreground(rgb(fg_hex).into())
                                    .hover(hover_bg)
                                    .active(rgb(p.pressed).into()),
                            )
                            .bg(row_bg)
                            .accessibility_label(file.name.clone())
                            .tooltip(crate::storage::display_path(&file.path))
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(if has_subfolders { 5. } else { 7. }))
                                    .text_size(px(ui - 0.5))
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(rgb(fg_hex))
                                    .when(has_subfolders, |d| {
                                        if directory {
                                            d.child(
                                                div()
                                                    .size(px(14.))
                                                    .flex_shrink_0()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_color(rgb(p.muted))
                                                    .child(
                                                        icon(if is_collapsed {
                                                            "chevron-right"
                                                        } else {
                                                            "chevron"
                                                        })
                                                        .with_size(px(12.)),
                                                    ),
                                            )
                                        } else {
                                            d.child(div().w(px(14.)).flex_shrink_0())
                                        }
                                    })
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_color(rgb(if is_active_file {
                                                p.accent
                                            } else {
                                                p.muted
                                            }))
                                            .child(
                                                icon(if directory { "folder" } else { "file" })
                                                    .with_size(px(13.5)),
                                            ),
                                    )
                                    .child(div().flex_1().min_w_0().text_ellipsis().child(label))
                                    .when(directory && doc_count > 0, |d| {
                                        d.child(
                                            div()
                                                .text_size(px(10.5))
                                                .text_color(Hsla {
                                                    a: 0.56,
                                                    ..rgb(p.muted).into()
                                                })
                                                .child(format!("{doc_count}")),
                                        )
                                    }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener({
                                    let right_path = path.clone();
                                    move |s, ev: &MouseDownEvent, w, c| {
                                        c.stop_propagation();
                                        s.open_sidebar_menu(
                                            right_path.clone(),
                                            directory,
                                            ev.position,
                                            w,
                                            c,
                                        );
                                    }
                                }),
                            )
                            .on_click(cx.listener(move |s, _, w, c| {
                                s.file_tree_cursor = Some(cur_vis_pos);
                                w.focus(&s.file_tree_focus, c);
                                if directory {
                                    if !s.collapsed.remove(&path) {
                                        s.collapsed.insert(path.clone());
                                    }
                                    c.notify();
                                } else {
                                    let keep_write =
                                        s.active_writer().is_some_and(|w| !w.read(c).read_only);
                                    s.open_path_with_mode(path.clone(), !keep_write, w, c);
                                }
                            })),
                    );
                // Continuous vertical tree guide rails for nested depth levels
                for level in 0..depth {
                    let guide_x = base_pl + (level as f32) * depth_step + 6.5;
                    row_wrap = row_wrap.child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px(guide_x))
                            .w(px(1.))
                            .bg(Hsla {
                                a: 0.42,
                                ..rgb(p.edge).into()
                            }),
                    );
                }
                tree_list = tree_list.child(row_wrap);
            }
            entries = entries.child(tree_list);
            if self.files.len() >= 2000 {
                entries = entries.child(
                    div()
                        .px(px(14.))
                        .py(px(6.))
                        .text_size(px(11.))
                        .text_color(rgb(p.muted))
                        .child("目录文件过多，已仅显示前 2000 项（可用筛选或 Ctrl+P 定位）"),
                );
            }
        }

        // ── Section 3: 最近浏览 (Recent Documents, collapsed by default) ─────
        let recent_unopened: Vec<String> = self
            .recent
            .iter()
            .filter(|rp| {
                let rk = recent_path_key(rp);
                !self.tabs.iter().any(|t| {
                    t.path
                        .as_ref()
                        .is_some_and(|tp| recent_path_key(&tp.to_string_lossy()) == rk)
                })
            })
            .take(8)
            .cloned()
            .collect();
        if !recent_unopened.is_empty() {
            entries = entries.child(section_divider(p)).child(
                div().h(px(26.)).px(px(4.)).flex().items_center().child(
                    Button::new("sec-recent-toggle")
                        .ghost()
                        .flex_1()
                        .min_w_0()
                        .h(px(24.))
                        .px(px(4.))
                        .rounded(px(5.))
                        .justify_start()
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .text_size(px(ui - 1.5))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(Hsla {
                                    a: 0.76,
                                    ..rgb(p.muted).into()
                                })
                                .child(
                                    icon(if self.sec_recent_collapsed {
                                        "chevron-right"
                                    } else {
                                        "chevron"
                                    })
                                    .with_size(px(12.))
                                    .flex_shrink_0(),
                                )
                                .child(div().flex_shrink_0().child("最近浏览"))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(ui - 2.5))
                                        .text_color(Hsla {
                                            a: 0.58,
                                            ..rgb(p.muted).into()
                                        })
                                        .child(format!("{}", recent_unopened.len())),
                                ),
                        )
                        .on_click(cx.listener(|s, _, _, c| {
                            s.sec_recent_collapsed = !s.sec_recent_collapsed;
                            c.notify();
                        })),
                ),
            );
            if !self.sec_recent_collapsed {
                for (r_idx, raw_path) in recent_unopened.into_iter().enumerate() {
                    let pb = std::path::PathBuf::from(&raw_path);
                    let raw_name = pb
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| raw_path.clone());
                    let label = display_note_name(&raw_name, self.prefs.hide_md_ext);
                    entries = entries.child(
                        Button::new(("sidebar-recent", r_idx))
                            .ghost()
                            .h(px(27.))
                            .w_full()
                            .pl(px(20.))
                            .pr(px(8.))
                            .rounded(px(6.5))
                            .justify_start()
                            .text_size(px(ui - 0.5))
                            .text_color(rgb(p.muted))
                            .row("file", label)
                            .tooltip(crate::storage::display_path(&pb))
                            .on_click(cx.listener(move |s, _, w, c| {
                                s.open_path(pb.clone(), w, c);
                            })),
                    );
                }
            }
        }

        div()
            .w(px((sidebar_inner_w - 1.).max(180.)))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(rgb(p.rail))
            .when(self.folder.is_some(), |d| {
                d.child(
                    div().px(px(6.)).pt(px(6.)).pb(px(2.)).child(
                        UiTextField::new("folder-filter-field", &self.folder_filter, p)
                            .icon("search")
                            .height(28.)
                            .clearable(),
                    ),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(entries)
                    .vertical_scrollbar(&self.sidebar_scroll),
            )
            .child(
                div()
                    .px(px(8.))
                    .py(px(6.))
                    .border_t_1()
                    .border_color(Hsla {
                        a: 0.72,
                        ..rgb(p.edge).into()
                    })
                    .child(
                        Button::new("open-folder")
                            .ghost()
                            .h(px(30.))
                            .w_full()
                            .px(px(8.))
                            .rounded(px(6.))
                            .justify_start()
                            .text_size(px(12.))
                            .text_color(rgb(p.muted))
                            .row(
                                "folder",
                                if self.folder.is_some() {
                                    "更换文件夹…"
                                } else {
                                    "打开文件夹…"
                                },
                            )
                            .on_click(cx.listener(|s, _, w, c| s.prompt_open(true, w, c))),
                    ),
            )
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p();
        let readonly = self.active_writer().is_none_or(|w| w.read(cx).read_only);
        div()
            .h(px(40.))
            .flex_shrink_0()
            .px(px(16.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(2.))
            .border_b_1()
            .border_color(rgb(p.edge))
            .child(
                button(
                    "bold",
                    "bold",
                    platform::labeled_shortcut("加粗", "B"),
                    p,
                    cx,
                )
                .quiet()
                .disabled(readonly)
                .on_click(cx.listener(|s, _, w, c| {
                    if let Some(writer) = s.active_writer() {
                        writer.update(c, |writer, c| writer.format("**", w, c));
                    }
                })),
            )
            .child(
                button(
                    "italic",
                    "italic",
                    platform::labeled_shortcut("斜体", "I"),
                    p,
                    cx,
                )
                .quiet()
                .disabled(readonly)
                .on_click(cx.listener(|s, _, w, c| {
                    if let Some(writer) = s.active_writer() {
                        writer.update(c, |writer, c| writer.format("*", w, c));
                    }
                })),
            )
            .child(
                button(
                    "strike",
                    "strikethrough",
                    platform::labeled_shift_shortcut("删除线", "X"),
                    p,
                    cx,
                )
                .quiet()
                .disabled(readonly)
                .on_click(cx.listener(|s, _, w, c| {
                    if let Some(writer) = s.active_writer() {
                        writer.update(c, |writer, c| writer.format("~~", w, c));
                    }
                })),
            )
            .child(
                button(
                    "inline-code",
                    "code",
                    platform::labeled_shortcut("行内代码", "E"),
                    p,
                    cx,
                )
                .quiet()
                .disabled(readonly)
                .on_click(cx.listener(|s, _, w, c| {
                    if let Some(writer) = s.active_writer() {
                        writer.update(c, |writer, c| writer.format("`", w, c));
                    }
                })),
            )
            .child(div().w(px(1.)).h(px(16.)).mx(px(6.)).bg(rgb(p.edge)))
            .child(
                button("insert-format", "plus", "插入块格式", p, cx)
                    .quiet()
                    .disabled(readonly)
                    .on_click(cx.listener(|s, _, w, c| s.show_panel(Panel::Format, w, c))),
            )
            .child(
                button(
                    "edit-link",
                    "link",
                    platform::labeled_shortcut("编辑链接", "K"),
                    p,
                    cx,
                )
                .quiet()
                .disabled(readonly)
                .on_click(cx.listener(|s, _, w, c| s.open_link(w, c))),
            )
            .child(div().w(px(1.)).h(px(16.)).mx(px(6.)).bg(rgb(p.edge)))
            .child(
                button(
                    "save",
                    "save",
                    platform::labeled_shortcut("保存文档", "S"),
                    p,
                    cx,
                )
                .quiet()
                .on_click(cx.listener(|s, _, w, c| s.save(false, None, w, c))),
            )
    }

    fn footer(
        &self,
        chrome_opacity: f32,
        wide_canvas: bool,
        has_headings: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.p();
        let Some(tab) = self.active_tab() else {
            let status = self
                .session_error
                .clone()
                .or(self.notice.clone())
                .unwrap_or_else(|| "MarkVerse · 暂无打开的文档".into());
            return div()
                .id("footer")
                .h(px(26.))
                .w_full()
                .flex_shrink_0()
                .bg(rgb(p.paper))
                .border_t_1()
                .border_color(rgb(p.edge))
                .px(px(14.))
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(11.5))
                .text_color(rgb(p.muted))
                .child(status)
                .into_any_element();
        };
        let writer = tab.writer.read(cx);
        let source = writer.editor.document.source();
        let head = writer.editor.document.selection().head;
        let dirty = tab.dirty(cx);
        let source_mode = writer.editor.source_mode();
        let read_only = writer.read_only;
        let stats = crate::document::count_document_stats(source);
        let words_label = if stats.cjk_chars == 0 && stats.latin_words > 0 {
            format!("{} 词", stats.words)
        } else {
            format!("{} 字", stats.words)
        };
        let stats_tooltip = if stats.words == 0 {
            "空白文档".to_owned()
        } else {
            format!(
                "字数：{}（中文 {} · 英文词 {}）· 非空字符 {} · 预计阅读 {} 分钟",
                stats.words,
                stats.cjk_chars,
                stats.latin_words,
                stats.chars_no_space,
                stats.read_minutes
            )
        };
        let status = self
            .session_error
            .clone()
            .or(self.notice.clone())
            .unwrap_or_else(|| {
                if tab.saving {
                    "正在保存…".into()
                } else if tab.conflict {
                    "原文件已变更 · 请另存副本".into()
                } else if dirty {
                    if tab.recovered {
                        "恢复的草稿 · 请检查后保存".into()
                    } else if self.session_saved == self.session_generation && !self.ephemeral {
                        "草稿已备份 · 尚未保存".into()
                    } else {
                        "未保存".into()
                    }
                } else if self.ephemeral {
                    "示例文档 · 仅在内存中".into()
                } else if tab.file.is_some() {
                    "已保存".into()
                } else {
                    "新文档".into()
                }
            });
        let mut safe_head = head.min(source.len());
        while safe_head > 0 && !source.is_char_boundary(safe_head) {
            safe_head -= 1;
        }
        let line = source[..safe_head].bytes().filter(|&b| b == b'\n').count() + 1;
        div()
            .h(px(26.))
            .flex_shrink_0()
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(8.))
            .bg(rgb(p.paper))
            .border_t_1()
            .border_color(Hsla {
                a: 0.55 * chrome_opacity,
                ..rgb(p.edge).into()
            })
            .text_size(px(f32::from(self.prefs.ui_scale) - 1.5))
            .text_color(rgb(p.muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .opacity(chrome_opacity)
                    .child(
                        Button::new("footer-outline")
                            .ghost()
                            .h(px(20.))
                            .px(px(6.))
                            .rounded(px(4.))
                            .text_size(px(f32::from(self.prefs.ui_scale) - 1.5))
                            .text_color(rgb(
                                if has_headings
                                    && !self.focus_mode
                                    && ((wide_canvas && self.toc_pinned)
                                        || (!wide_canvas && self.toc_narrow_open))
                                {
                                    p.ink
                                } else {
                                    p.muted
                                },
                            ))
                            .tooltip(if has_headings {
                                "显示或收起文档目录"
                            } else {
                                "添加标题后显示目录"
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(icon("outline").with_size(px(12.5)))
                                    .child("目录"),
                            )
                            .on_click(cx.listener(move |s, _, _, c| {
                                s.focus_mode = false;
                                if wide_canvas {
                                    s.toc_pinned = !s.toc_pinned;
                                    s.toc_hover = false;
                                } else {
                                    s.toc_narrow_open = !s.toc_narrow_open;
                                }
                                c.notify();
                            })),
                    )
                    .when(read_only, |d| {
                        d.child(
                            Button::new("footer-enter-write")
                                .ghost()
                                .h(px(20.))
                                .px(px(6.))
                                .rounded(px(4.))
                                .text_size(px(11.5))
                                .text_color(Hsla {
                                    a: 0.80,
                                    ..rgb(p.muted).into()
                                })
                                .tooltip("点击切换到写作模式")
                                .label("预览中 · 轻触开始写作")
                                .on_click(cx.listener(|s, _, w, c| s.set_mode(false, false, w, c))),
                        )
                    })
                    .when(!read_only, |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .when(dirty || self.session_error.is_some(), |d| {
                                    d.child(div().size(px(5.)).rounded_full().bg(rgb(p.accent)))
                                })
                                .child(status),
                        )
                    })
                    .child(div().flex_1())
                    .when(!read_only, |d| {
                        d.child(
                            Button::new("footer-focus")
                                .ghost()
                                .h(px(20.))
                                .px(px(6.))
                                .rounded(px(4.))
                                .text_size(px(f32::from(self.prefs.ui_scale) - 1.5))
                                .text_color(rgb(if self.paragraph_focus {
                                    p.accent
                                } else {
                                    p.muted
                                }))
                                .when(self.paragraph_focus, |b| b.bg(rgb(p.hover)))
                                .tooltip("段落聚焦模式 (F8)：当前段落清晰，上下文柔和淡化")
                                .label("聚焦")
                                .on_click(cx.listener(|s, _, _, c| s.toggle_paragraph_focus(c))),
                        )
                        .child(
                            Button::new("footer-typewriter")
                                .ghost()
                                .h(px(20.))
                                .px(px(6.))
                                .rounded(px(4.))
                                .text_size(px(f32::from(self.prefs.ui_scale) - 1.5))
                                .text_color(rgb(if self.typewriter { p.accent } else { p.muted }))
                                .when(self.typewriter, |b| b.bg(rgb(p.hover)))
                                .tooltip("打字机模式 (F9)：光标始终保持在屏幕中线")
                                .label("打字机")
                                .on_click(cx.listener(|s, _, w, c| s.toggle_typewriter(w, c))),
                        )
                        .child(
                            Button::new("footer-source")
                                .ghost()
                                .h(px(20.))
                                .px(px(6.))
                                .rounded(px(4.))
                                .text_size(px(f32::from(self.prefs.ui_scale) - 1.5))
                                .text_color(rgb(if source_mode { p.accent } else { p.muted }))
                                .when(source_mode, |b| b.bg(rgb(p.hover)))
                                .tooltip(platform::labeled_shift_shortcut(
                                    "切换 Markdown 源码视图",
                                    "M",
                                ))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .child(icon("code").with_size(px(12.5)))
                                        .child("源码"),
                                )
                                .on_click(cx.listener(|s, _, w, c| {
                                    if let Some(writer) = s.active_writer() {
                                        let next = !writer.read(c).editor.source_mode();
                                        s.set_mode(next, false, w, c);
                                    }
                                })),
                        )
                    })
                    .when(read_only && stats.read_minutes > 0, |d| {
                        d.child(div().child(format!("约 {} 分钟", stats.read_minutes)))
                    })
                    .child(
                        div()
                            .id("footer-word-stats")
                            .min_w(px(64.))
                            .text_right()
                            .tooltip(move |w, c| {
                                gpui_kit::component::tooltip::Tooltip::new(stats_tooltip.clone())
                                    .build(w, c)
                            })
                            .child(words_label),
                    )
                    .when(!read_only, |d| {
                        d.child(div().w(px(58.)).text_right().child(format!("第 {line} 行")))
                    }),
            )
            .into_any_element()
    }

    /// Quiet, Zed-inspired Blank Page rendered in the main canvas when all tabs are closed.
    fn empty_workspace_view(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let section_header = |title: &'static str| {
            div()
                .w_full()
                .px(px(8.))
                .pb(px(6.))
                .flex()
                .items_center()
                .gap(px(12.))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.muted))
                        .child(title),
                )
                .child(div().flex_1().h(px(1.)).bg(Hsla {
                    a: 0.72,
                    ..rgb(p.edge).into()
                }))
        };

        let action_row =
            |id: &'static str, icon_name: &'static str, label: &'static str, shortcut: String| {
                div()
                    .id(id)
                    .w_full()
                    .h(px(34.))
                    .px(px(8.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .hover(move |s| s.bg(rgb(p.hover)))
                    .active(move |s| s.bg(rgb(p.pressed)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .min_w_0()
                            .text_size(px(13.5))
                            .text_color(rgb(p.ink))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(rgb(p.muted))
                                    .child(icon(icon_name).with_size(px(15.))),
                            )
                            .child(div().truncate().child(label)),
                    )
                    .when(!shortcut.is_empty(), |d| {
                        d.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(12.))
                                .text_color(rgb(p.muted))
                                .child(shortcut),
                        )
                    })
            };

        let mut col = div()
            .w_full()
            .max_w(px(460.))
            .px(px(24.))
            .pb(px(36.))
            .flex()
            .flex_col()
            .gap(px(28.))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(14.))
                    .child(
                        div().flex_shrink_0().child(
                            gpui_kit::img(if p.dark {
                                "markverse/brand-icon-light.png"
                            } else {
                                "markverse/brand-icon.png"
                            })
                            .size(px(44.)),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(19.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.ink))
                                    .child("MarkVerse"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .italic()
                                    .text_color(rgb(p.muted))
                                    .child("落笔如诗，存稿如初"),
                            ),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(section_header("开始写作"))
                    .child(
                        action_row("empty-new-doc", "plus", "新建文档", platform::shortcut("N"))
                            .on_click(cx.listener(|s, _, w, c| s.new_document(w, c))),
                    )
                    .child(
                        action_row(
                            "empty-open-doc",
                            "file",
                            "打开文件…",
                            platform::shortcut("O"),
                        )
                        .on_click(cx.listener(|s, _, w, c| s.prompt_open(false, w, c))),
                    )
                    .child(
                        action_row("empty-open-folder", "folder", "打开文件夹…", String::new())
                            .on_click(cx.listener(|s, _, w, c| s.prompt_open(true, w, c))),
                    )
                    .child(
                        action_row(
                            "empty-palette",
                            "menu",
                            "打开命令面板",
                            platform::shortcut("P"),
                        )
                        .on_click(cx.listener(|s, _, w, c| s.open_command_palette(w, c))),
                    )
                    .child(
                        action_row(
                            "empty-search",
                            "search",
                            "全文搜索",
                            platform::shortcut("Shift+F"),
                        )
                        .on_click(cx.listener(|s, _, w, c| s.open_folder_search(w, c))),
                    ),
            );

        if !self.recent.is_empty() {
            let mut recent_list = div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(section_header("最近打开"));
            for (idx, raw) in self.recent.iter().take(5).enumerate() {
                let path = std::path::PathBuf::from(raw);
                let name = path
                    .file_name()
                    .map(|n| display_note_name(&n.to_string_lossy(), self.prefs.hide_md_ext))
                    .unwrap_or_else(|| raw.clone());
                let parent_hint = path
                    .parent()
                    .and_then(|d| d.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let open_path = path.clone();
                recent_list = recent_list.child(
                    div()
                        .id(("empty-recent", idx))
                        .w_full()
                        .h(px(34.))
                        .px(px(8.))
                        .rounded(px(7.))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .hover(move |s| s.bg(rgb(p.hover)))
                        .active(move |s| s.bg(rgb(p.pressed)))
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.open_path(open_path.clone(), w, c);
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .min_w_0()
                                .text_size(px(13.5))
                                .text_color(rgb(p.ink))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_color(rgb(p.muted))
                                        .child(icon("file").with_size(px(15.))),
                                )
                                .child(div().truncate().child(name)),
                        )
                        .when(!parent_hint.is_empty(), |d| {
                            d.child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.muted))
                                    .child(parent_hint),
                            )
                        }),
                );
            }
            col = col.child(recent_list);
        }

        div()
            .id("empty-workspace-page")
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(rgb(p.paper))
            .flex()
            .items_center()
            .justify_center()
            .child(col)
            .into_any_element()
    }

    fn sync_window_title(&mut self, window: &mut Window, cx: &App) {
        let Some(tab) = self.active_tab() else {
            let title = "MarkVerse".to_owned();
            if self.last_window_title != title {
                self.last_window_title = title.clone();
                window.set_window_title(&title);
            }
            if self.last_window_edited != Some(false) {
                self.last_window_edited = Some(false);
                window.set_window_edited(false);
            }
            if self.last_document_path.as_ref() != Some(&None) {
                self.last_document_path = Some(None);
                window.set_document_path(None);
            }
            return;
        };
        let dirty = tab.dirty(cx);
        let name = display_note_name(&tab.name, self.prefs.hide_md_ext);
        let doc_path = tab.path.clone();
        let title = if dirty {
            format!("• {name} — MarkVerse")
        } else {
            format!("{name} — MarkVerse")
        };
        if self.last_window_title != title {
            self.last_window_title = title.clone();
            window.set_window_title(&title);
        }
        if self.last_window_edited != Some(dirty) {
            self.last_window_edited = Some(dirty);
            window.set_window_edited(dirty);
        }
        if self.last_document_path.as_ref() != Some(&doc_path) {
            self.last_document_path = Some(doc_path.clone());
            window.set_document_path(doc_path.as_deref());
        }
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_window_title(window, cx);
        if std::mem::take(&mut self.panel_focus_pending) && self.panel.is_some() {
            window.focus(&self.panel_focus, cx);
        }
        let p = self.p();
        let writer = self.active_writer();
        let has_panel = self.panel.is_some();
        if has_panel {
            self.presented_panel = self.panel.clone();
        }
        let presence = Presence::new(
            SharedString::from(format!("workbench-panel-{}", self.panel_epoch)),
            has_panel,
        )
        .transition(Transition::new(Duration::from_millis(if has_panel {
            130
        } else {
            90
        })))
        .sample(window, cx);
        // Build the overlay before assembling the workbench. Passing the large
        // root div through when_some while building a dialog multiplies debug
        // stack frames on Windows.
        let panel = if presence.should_render() {
            self.presented_panel
                .clone()
                .map(|p| self.panel_view(p, presence.progress, has_panel, window, cx))
        } else {
            self.presented_panel = None;
            None
        };
        let viewport = window.viewport_size();
        let sidebar_min_w = f32::from(crate::preferences::SIDEBAR_WIDTH_MIN);
        let sidebar_max_w = (f32::from(viewport.width) - 420.0)
            .min(f32::from(crate::preferences::SIDEBAR_WIDTH_MAX))
            .max(sidebar_min_w);
        let sidebar_inner_w = self.sidebar_width.clamp(sidebar_min_w, sidebar_max_w);
        let sidebar_target = if self.sidebar && !self.focus_mode {
            sidebar_inner_w
        } else {
            0.0_f32
        };
        let sidebar_w = if cx.reduce_motion() {
            sidebar_target
        } else {
            motion::transition(
                ElementId::from("sidebar-slide-w"),
                sidebar_target,
                Transition::new(if self.sidebar_resizing {
                    Duration::ZERO
                } else {
                    Duration::from_millis(180)
                }),
                window,
                cx,
            )
        };
        let is_preview = writer.as_ref().is_some_and(|w| w.read(cx).read_only);
        let (toc_headings, active_heading) = self.toc_headings(cx);
        let has_headings = !toc_headings.is_empty();
        let ai_drawer_max_w = (f32::from(viewport.width) - sidebar_w - 420.0).clamp(
            super::ai_drawer::AI_DRAWER_WIDTH_MIN,
            super::ai_drawer::AI_DRAWER_WIDTH_MAX,
        );
        let ai_drawer_inner_w = self
            .ai_drawer_width
            .clamp(super::ai_drawer::AI_DRAWER_WIDTH_MIN, ai_drawer_max_w);
        let ai_drawer_target = if self.ai_drawer_open && self.prefs.ai.enabled && !self.focus_mode {
            ai_drawer_inner_w
        } else {
            0.0_f32
        };
        let ai_drawer_w = if cx.reduce_motion() {
            ai_drawer_target
        } else {
            motion::transition(
                ElementId::from("ai-drawer-slide-w"),
                ai_drawer_target,
                Transition::new(if self.ai_drawer_resizing {
                    Duration::ZERO
                } else {
                    Duration::from_millis(180)
                }),
                window,
                cx,
            )
        };
        let canvas_w = f32::from(viewport.width) - sidebar_w - ai_drawer_w;
        let wide_canvas = canvas_w >= 1120.0;
        let wide_toc_open = has_headings && !self.focus_mode && wide_canvas && self.toc_pinned;
        let toc_dock_target = if wide_toc_open { 216.0_f32 } else { 0.0_f32 };
        let toc_dock_w = if cx.reduce_motion() {
            toc_dock_target
        } else {
            motion::transition(
                ElementId::from("toc-dock-w"),
                toc_dock_target,
                Transition::new(Duration::from_millis(180)),
                window,
                cx,
            )
        };
        let peek_open = has_headings
            && !self.focus_mode
            && !wide_toc_open
            && (self.toc_hover || self.toc_narrow_open);
        let toc_peek = Presence::new("toc-peek", peek_open)
            .transition(Transition::new(Duration::from_millis(if peek_open {
                140
            } else {
                100
            })))
            .sample(window, cx);
        let quiet_active = self.prefs.auto_quiet_chrome
            && self.typing_quiet
            && !is_preview
            && !self.sidebar
            && !self.focus_mode
            && !has_panel
            && !self.search_open
            && !self.toc_hover
            && !self.toc_narrow_open
            && !cx.reduce_motion();
        let chrome_target = if quiet_active { 0.22_f32 } else { 1.0_f32 };
        let chrome_opacity = if cx.reduce_motion() {
            1.0_f32
        } else {
            motion::transition(
                ElementId::from("chrome-quiet-op"),
                chrome_target,
                Transition::new(Duration::from_millis(if quiet_active { 520 } else { 180 })),
                window,
                cx,
            )
        };
        div()
            .id("markverse")
            .key_context(if has_panel {
                "MarkVerseModal"
            } else {
                "MarkVerse"
            })
            .track_focus(&self.root_focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(p.paper))
            .text_color(rgb(p.ink))
            .text_size(px(f32::from(self.prefs.ui_scale)))
            .font_family(cx.theme().font_family.clone())
            .when(self.sidebar_resizing || self.ai_drawer_resizing, |d| {
                d.cursor_col_resize()
            })
            .on_mouse_move(cx.listener(|s, event: &MouseMoveEvent, w, c| {
                if s.sidebar_resizing {
                    if event.pressed_button != Some(MouseButton::Left) {
                        s.finish_sidebar_resize(c);
                        return;
                    }
                    if let Some((start_x, start_w)) = s.sidebar_resize_anchor {
                        let min_w = f32::from(crate::preferences::SIDEBAR_WIDTH_MIN);
                        let max_w = (f32::from(w.viewport_size().width) - 420.0)
                            .min(f32::from(crate::preferences::SIDEBAR_WIDTH_MAX))
                            .max(min_w);
                        let next = (start_w + (f32::from(event.position.x) - start_x))
                            .clamp(min_w, max_w)
                            .round();
                        if (next - s.sidebar_width).abs() >= 0.5 {
                            s.sidebar_width = next;
                            c.notify();
                        }
                    }
                    return;
                }
                if s.ai_drawer_resizing {
                    if event.pressed_button != Some(MouseButton::Left) {
                        s.finish_ai_drawer_resize(c);
                        return;
                    }
                    if let Some((start_x, start_w)) = s.ai_drawer_resize_anchor {
                        let min_w = super::ai_drawer::AI_DRAWER_WIDTH_MIN;
                        let max_w = (f32::from(w.viewport_size().width) - 420.0)
                            .min(super::ai_drawer::AI_DRAWER_WIDTH_MAX)
                            .max(min_w);
                        // Dragging left widens the right-side drawer.
                        let next = (start_w - (f32::from(event.position.x) - start_x))
                            .clamp(min_w, max_w)
                            .round();
                        if (next - s.ai_drawer_width).abs() >= 0.5 {
                            s.ai_drawer_width = next;
                            c.notify();
                        }
                    }
                    return;
                }
                let pos = event.position;
                if s.typing_quiet {
                    let in_chrome = pos.y <= px(52.) || pos.y >= w.viewport_size().height - px(40.);
                    let moved = s.last_mouse.is_none_or(|prev| {
                        let dx = f32::from(pos.x - prev.x);
                        let dy = f32::from(pos.y - prev.y);
                        dx * dx + dy * dy >= 36.
                    });
                    if in_chrome || moved {
                        s.typing_quiet = false;
                        s.last_mouse = Some(pos);
                        c.notify();
                    }
                } else {
                    s.last_mouse = Some(pos);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, w, c| {
                    // Clicking blank chrome outside the editor collapses any open raw HTML/YAML/Math block.
                    if let Some(writer) = s.active_writer() {
                        writer.update(c, |writer, c| {
                            if writer.caret_placed && writer.prose.in_raw_block() {
                                writer.caret_placed = false;
                                writer.prose_overlay_dirty = true;
                                writer.changed(w, c);
                            }
                        });
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, _, _, c| {
                    s.finish_sidebar_resize(c);
                    s.finish_ai_drawer_resize(c);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|s, _, _, c| {
                    s.finish_sidebar_resize(c);
                    s.finish_ai_drawer_resize(c);
                }),
            )
            .on_drop::<ExternalPaths>(cx.listener(|s, paths: &ExternalPaths, w, c| {
                s.open_external(paths.paths().to_vec(), w, c)
            }))
            .on_action(cx.listener(|s, _: &NewDocument, w, c| s.new_document(w, c)))
            .on_action(cx.listener(|s, _: &OpenDocument, w, c| s.prompt_open(false, w, c)))
            .on_action(cx.listener(|s, _: &OpenFolder, w, c| s.prompt_open(true, w, c)))
            .on_action(cx.listener(|s, _: &SaveDocument, w, c| s.save(false, None, w, c)))
            .on_action(cx.listener(|s, _: &SaveAsDocument, w, c| s.save(true, None, w, c)))
            .on_action(cx.listener(|s, _: &CloseDocument, w, c| s.request_close(s.active, w, c)))
            .on_action(cx.listener(|s, _: &NextDocument, w, c| {
                s.activate((s.active + 1) % s.tabs.len(), w, c)
            }))
            .on_action(cx.listener(|s, _: &PreviousDocument, w, c| {
                s.activate((s.active + s.tabs.len() - 1) % s.tabs.len(), w, c)
            }))
            .on_action(cx.listener(|s, _: &Search, w, c| s.open_search(w, c)))
            .on_action(cx.listener(|s, _: &OpenReplace, w, c| s.open_replace(w, c)))
            .on_action(cx.listener(|s, _: &FolderSearch, w, c| s.open_folder_search(w, c)))
            .on_action(cx.listener(|s, _: &Appearance, w, c| s.show_panel(Panel::Appearance, w, c)))
            .on_action(cx.listener(|s, _: &EditLink, w, c| s.open_link(w, c)))
            .on_action(cx.listener(|s, _: &ToggleSource, w, c| {
                if let Some(writer) = s.active_writer() {
                    let source = !writer.read(c).editor.source_mode();
                    s.set_mode(source, false, w, c);
                }
            }))
            .on_action(cx.listener(|s, _: &ToggleToolbar, _, c| {
                s.show_toolbar = !s.show_toolbar;
                c.notify();
            }))
            .on_action(cx.listener(|s, _: &CommandPalette, w, c| {
                s.open_command_palette(w, c);
            }))
            .on_action(cx.listener(|s, _: &ToggleParagraphFocus, _, c| {
                s.toggle_paragraph_focus(c);
            }))
            .on_action(cx.listener(|s, _: &ToggleTypewriter, w, c| {
                s.toggle_typewriter(w, c);
            }))
            .on_action(cx.listener(|s, _: &ExportHtml, w, c| {
                s.export_html(w, c);
            }))
            .on_action(cx.listener(|s, _: &ZoomIn, _, c| {
                s.resize_prose(1.0, c);
            }))
            .on_action(cx.listener(|s, _: &ZoomOut, _, c| {
                s.resize_prose(-1.0, c);
            }))
            .on_action(cx.listener(|s, _: &ZoomReset, _, c| {
                s.reset_prose_size(c);
            }))
            .on_action(cx.listener(|s, _: &ToggleSidebar, _, c| {
                s.sidebar = !s.sidebar;
                if !s.sidebar {
                    s.sidebar_resizing = false;
                    s.sidebar_resize_hover = false;
                    s.sidebar_resize_anchor = None;
                }
                c.notify();
            }))
            .on_action(cx.listener(|s, _: &ToggleAiDrawer, w, c| s.toggle_ai_drawer(w, c)))
            .on_action(cx.listener(|s, _: &Dismiss, w, c| s.dismiss(w, c)))
            .on_action(cx.listener(|s, _: &Quit, w, c| {
                if s.request_window_close(w, c) {
                    w.remove_window();
                }
            }))
            .child(self.titlebar(sidebar_w, sidebar_inner_w, chrome_opacity, window, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .when(sidebar_w > 0.5, |d| {
                        d.child(
                            div()
                                .id("sidebar-pane")
                                .w(px(sidebar_w))
                                .h_full()
                                .overflow_hidden()
                                .flex_shrink_0()
                                .bg(rgb(p.rail))
                                .border_r_1()
                                .border_color(rgb(p.edge))
                                .child(self.sidebar_view(sidebar_inner_w, cx)),
                        )
                    })
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .bg(rgb(p.paper))
                            .when(self.show_toolbar && !self.focus_mode, |d| {
                                d.child(self.toolbar(cx))
                            })
                            .child(
                                div()
                                    .relative()
                                    .flex_1()
                                    .min_h_0()
                                    .flex()
                                    .when(has_headings && toc_dock_w > 0.5, |d| {
                                        d.child(
                                            div()
                                                .id("toc-inline")
                                                .w(px(toc_dock_w))
                                                .h_full()
                                                .overflow_hidden()
                                                .flex_shrink_0()
                                                .bg(rgb(p.paper))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|s, _, _, c| {
                                                        if let Some(writer) = s.active_writer() {
                                                            writer.update(c, |w, c| {
                                                                if w.selected_image.take().is_some()
                                                                {
                                                                    c.notify();
                                                                }
                                                            });
                                                        }
                                                    }),
                                                )
                                                .child(
                                                    div()
                                                        .w(px(216.))
                                                        .h_full()
                                                        .flex()
                                                        .flex_col()
                                                        .opacity(chrome_opacity)
                                                        .child(
                                                            div()
                                                                .pt(px(14.))
                                                                .pb(px(4.))
                                                                .pl(px(10.))
                                                                .pr(px(8.))
                                                                .flex()
                                                                .items_center()
                                                                .child(
                                                                    button(
                                                                        "toc-collapse",
                                                                        "chevrons-left",
                                                                        "收起目录",
                                                                        p,
                                                                        cx,
                                                                    )
                                                                    .compact()
                                                                    .quiet()
                                                                    .on_click(cx.listener(
                                                                        |s, _, _, c| {
                                                                            s.toc_pinned = false;
                                                                            s.toc_hover = false;
                                                                            c.notify();
                                                                        },
                                                                    )),
                                                                ),
                                                        )
                                                        .child(self.toc_tree_list(
                                                            &toc_headings,
                                                            active_heading,
                                                            p,
                                                            false,
                                                            cx,
                                                        )),
                                                ),
                                        )
                                    })
                                    .child(if let Some(writer) = writer {
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .h_full()
                                            .child(writer)
                                            .into_any_element()
                                    } else {
                                        self.empty_workspace_view(p, cx)
                                    })
                                    .when(
                                        has_headings
                                            && !self.focus_mode
                                            && !wide_toc_open
                                            && toc_dock_w <= 1.0,
                                        |d| {
                                            let fp = p.floating();
                                            let peek_shift = if cx.reduce_motion() {
                                                0.
                                            } else {
                                                (1. - toc_peek.progress) * -3.
                                            };
                                            d.child(
                                                div()
                                                    .id("toc-float-zone")
                                                    .absolute()
                                                    .top(px(12.))
                                                    .left(px(14.))
                                                    .flex()
                                                    .flex_col()
                                                    .items_start()
                                                    .on_hover(cx.listener(
                                                        |s, hovered: &bool, _, c| {
                                                            if s.toc_hover != *hovered {
                                                                s.toc_hover = *hovered;
                                                                c.notify();
                                                            }
                                                        },
                                                    ))
                                                    .child(
                                                        div()
                                                            .occlude()
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                |_, _, c| c.stop_propagation(),
                                                            )
                                                            .opacity(if peek_open {
                                                                1.0
                                                            } else {
                                                                chrome_opacity
                                                            })
                                                            .child(
                                                                button(
                                                                    "toc-trigger",
                                                                    "outline",
                                                                    "展开目录",
                                                                    p,
                                                                    cx,
                                                                )
                                                                .quiet()
                                                                .active(self.toc_narrow_open)
                                                                .on_click(cx.listener(
                                                                    move |s, _, _, c| {
                                                                        if wide_canvas {
                                                                            s.toc_pinned = true;
                                                                            s.toc_hover = false;
                                                                        } else {
                                                                            s.toc_narrow_open =
                                                                                !s.toc_narrow_open;
                                                                        }
                                                                        c.notify();
                                                                    },
                                                                )),
                                                            ),
                                                    )
                                                    .when(toc_peek.should_render(), |d| {
                                                        d.child(
                                                            div()
                                                                .pt(px(6.))
                                                                .relative()
                                                                .top(px(peek_shift))
                                                                .opacity(toc_peek.progress)
                                                                .child(
                                                                    div()
                                                                        .id("toc-peek-card")
                                                                        .occlude()
                                                                        .on_mouse_down(
                                                                            MouseButton::Left,
                                                                            |_, _, c| {
                                                                                c.stop_propagation()
                                                                            },
                                                                        )
                                                                        .on_scroll(|_, _, c| {
                                                                            c.stop_propagation()
                                                                        })
                                                                        .w(px(244.))
                                                                        .max_h(
                                                                            (viewport.height
                                                                                - px(128.))
                                                                            .max(px(200.)),
                                                                        )
                                                                        .py(px(6.))
                                                                        .flex()
                                                                        .flex_col()
                                                                        .bg(rgb(fp.paper))
                                                                        .border_1()
                                                                        .border_color(rgb(fp.edge))
                                                                        .rounded(px(12.))
                                                                        .shadow_md()
                                                                        .child(self.toc_tree_list(
                                                                            &toc_headings,
                                                                            active_heading,
                                                                            fp,
                                                                            true,
                                                                            cx,
                                                                        )),
                                                                ),
                                                        )
                                                    }),
                                            )
                                        },
                                    ),
                            )
                            .when(self.search_open, |d| d.child(self.search_view(cx))),
                    )
                    .when(ai_drawer_w > 0.5, |d| {
                        d.child(
                            div()
                                .id("ai-drawer-pane")
                                .w(px(ai_drawer_w))
                                .h_full()
                                .overflow_hidden()
                                .flex_shrink_0()
                                .bg(rgb(p.rail))
                                .border_l_1()
                                .border_color(rgb(p.edge))
                                .child(self.ai_drawer_view(ai_drawer_inner_w, cx)),
                        )
                    }),
            )
            .when(!self.focus_mode, |d| {
                d.child(self.footer(chrome_opacity, wide_canvas, has_headings, cx))
            })
            .when(
                self.sidebar && !self.focus_mode && !has_panel && sidebar_w > 0.5,
                |d| {
                    let divider_active = self.sidebar_resizing || self.sidebar_resize_hover;
                    let divider_color: Hsla = if self.sidebar_resizing {
                        rgb(p.accent).into()
                    } else if self.sidebar_resize_hover {
                        Hsla {
                            a: if p.dark { 0.58 } else { 0.52 },
                            ..rgb(p.muted).into()
                        }
                    } else {
                        transparent_black()
                    };
                    d.child(
                        div()
                            .id("sidebar-resize-handle")
                            .absolute()
                            .top(px(4.))
                            .bottom(px(26.))
                            .left(px(sidebar_w - 4.0))
                            .w(px(7.))
                            .cursor_col_resize()
                            .flex()
                            .justify_center()
                            .on_hover(cx.listener(|s, hovered: &bool, _, c| {
                                if s.sidebar_resize_hover != *hovered {
                                    s.sidebar_resize_hover = *hovered;
                                    c.notify();
                                }
                            }))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|s, ev: &MouseDownEvent, _, c| {
                                    c.stop_propagation();
                                    if ev.click_count >= 2 {
                                        let def = crate::preferences::SIDEBAR_WIDTH_DEFAULT;
                                        s.sidebar_resizing = false;
                                        s.sidebar_resize_anchor = None;
                                        s.sidebar_width = f32::from(def);
                                        if s.prefs.sidebar_width != def {
                                            s.prefs.sidebar_width = def;
                                            s.persist_preferences(c);
                                        }
                                    } else {
                                        s.sidebar_resizing = true;
                                        s.sidebar_resize_anchor =
                                            Some((f32::from(ev.position.x), s.sidebar_width));
                                    }
                                    c.notify();
                                }),
                            )
                            .child(
                                div()
                                    .w(px(if divider_active { 2. } else { 0. }))
                                    .h_full()
                                    .bg(divider_color),
                            ),
                    )
                },
            )
            .when(
                self.ai_drawer_open
                    && self.prefs.ai.enabled
                    && !self.focus_mode
                    && !has_panel
                    && ai_drawer_w > 0.5,
                |d| {
                    let divider_active = self.ai_drawer_resizing || self.ai_drawer_resize_hover;
                    let divider_color: Hsla = if self.ai_drawer_resizing {
                        rgb(p.accent).into()
                    } else if self.ai_drawer_resize_hover {
                        Hsla {
                            a: if p.dark { 0.58 } else { 0.52 },
                            ..rgb(p.muted).into()
                        }
                    } else {
                        transparent_black()
                    };
                    d.child(
                        div()
                            .id("ai-drawer-resize-handle")
                            .absolute()
                            .top(px(38.))
                            .bottom(px(26.))
                            .right(px(ai_drawer_w - 3.5))
                            .w(px(7.))
                            .cursor_col_resize()
                            .flex()
                            .justify_center()
                            .on_hover(cx.listener(|s, hovered: &bool, _, c| {
                                if s.ai_drawer_resize_hover != *hovered {
                                    s.ai_drawer_resize_hover = *hovered;
                                    c.notify();
                                }
                            }))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|s, ev: &MouseDownEvent, _, c| {
                                    c.stop_propagation();
                                    if ev.click_count >= 2 {
                                        s.ai_drawer_resizing = false;
                                        s.ai_drawer_resize_anchor = None;
                                        s.ai_drawer_width =
                                            super::ai_drawer::AI_DRAWER_WIDTH_DEFAULT;
                                    } else {
                                        s.ai_drawer_resizing = true;
                                        s.ai_drawer_resize_anchor =
                                            Some((f32::from(ev.position.x), s.ai_drawer_width));
                                    }
                                    c.notify();
                                }),
                            )
                            .child(
                                div()
                                    .w(px(if divider_active { 2. } else { 0. }))
                                    .h_full()
                                    .bg(divider_color),
                            ),
                    )
                },
            )
            .when_some(self.notice.clone().filter(|_| !has_panel), |d, msg| {
                let tone = if msg.contains("失败")
                    || msg.contains("无法")
                    || msg.contains("错误")
                    || msg.contains("无效")
                    || msg.contains("异常")
                {
                    FeedbackTone::Error
                } else if msg.contains("回退") || msg.contains("冲突") || msg.contains("未保存")
                {
                    FeedbackTone::Warning
                } else if msg.contains("已") || msg.contains("成功") || msg.contains("恢复") {
                    FeedbackTone::Success
                } else {
                    FeedbackTone::Info
                };
                d.child(
                    div()
                        .absolute()
                        .right(px(16.))
                        .bottom(px(if self.focus_mode { 16. } else { 36. }))
                        .child(UiToast::new("workbench-toast", tone, msg, p).on_dismiss(
                            cx.listener(|s, _, _, c| {
                                s.notice = None;
                                c.notify();
                            }),
                        )),
                )
            })
            .children(panel)
    }
}
