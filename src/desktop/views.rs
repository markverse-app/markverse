use super::ui::{FeedbackTone, UiLoading, UiTextField, UiToast};
use super::workbench::{Panel, UpdateDownloadState};
use super::*;
use assets::icon;
use gpui_kit::base::Selectable;
use gpui_kit::base::motion::{self, Presence, Transition};
use gpui_kit::{
    IntoElement, TestSupportExt,
    component::{
        ActiveTheme, Sizable, TitleBar,
        button::{Button, ButtonVariants},
        collapsible::Collapsible,
        resize_handle,
        scroll::ScrollableElement,
        spinner::Spinner,
    },
    prelude::*,
};
use std::time::Duration;
use theme::Palette;

struct TreeDocument(std::path::PathBuf);

struct TreeDragPreview(String, Palette);

impl Render for TreeDragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.))
            .py(px(5.))
            .rounded(px(6.5))
            .bg(rgb(self.1.paper))
            .border_1()
            .border_color(rgb(self.1.accent))
            .text_color(rgb(self.1.accent))
            .text_size(px(13.))
            .child(self.0.clone())
    }
}

struct ResizeDragPlaceholder;

impl Render for ResizeDragPlaceholder {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// Clean floating Document Info card shown when hovering the footer word count.
struct DocInfoTooltip {
    stat_rows: Vec<(String, String)>,
    meta_rows: Vec<(String, String)>,
    palette: Palette,
}

impl Render for DocInfoTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let fp = self.palette;
        let render_row = |label: &str, value: &str| {
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(16.))
                .text_size(px(12.))
                .line_height(px(18.))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(rgb(fp.muted))
                        .child(label.to_owned()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(rgb(fp.ink))
                        .child(value.to_owned()),
                )
        };

        let mut card = div()
            .w(px(236.))
            .px(px(14.))
            .py(px(11.))
            .rounded(px(10.))
            .bg(rgb(fp.paper))
            .border_1()
            .border_color(rgb(fp.edge))
            .shadow_md()
            .flex()
            .flex_col()
            .gap(px(5.));

        for (label, value) in &self.stat_rows {
            card = card.child(render_row(label, value));
        }

        if !self.meta_rows.is_empty() {
            let mut meta_box = div()
                .mt(px(4.))
                .pt(px(8.))
                .border_t_1()
                .border_color(Hsla {
                    a: 0.55,
                    ..rgb(fp.edge).into()
                })
                .flex()
                .flex_col()
                .gap(px(5.));
            for (label, value) in &self.meta_rows {
                meta_box = meta_box.child(render_row(label, value));
            }
            card = card.child(meta_box);
        }

        // Lift the card cleanly above the bottom status bar so it never covers the trigger.
        div().pb(px(18.)).pr(px(4.)).child(card)
    }
}

/// Disclosure chevron rotated smoothly by GPUI Kit's spring physics (`spring_control`).
#[derive(IntoElement)]
pub(super) struct SpringChevron {
    id: ElementId,
    open: bool,
    size: Pixels,
}

impl SpringChevron {
    pub(super) fn new(id: impl Into<ElementId>, open: bool, size: Pixels) -> Self {
        Self {
            id: id.into(),
            open,
            size,
        }
    }
}

impl RenderOnce for SpringChevron {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = gpui_kit::base::spring(
            self.id,
            if self.open { 1.0_f32 } else { 0.0_f32 },
            cx.theme().motion_tokens().spring_control,
            window,
            cx,
        );
        icon("chevron-right")
            .with_size(self.size)
            .flex_shrink_0()
            .transform(Transformation::rotate(radians(
                t * std::f32::consts::FRAC_PI_2,
            )))
    }
}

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

        let t = crate::i18n::t(self.prefs.language);
        let mode_button: AnyElement = if is_preview {
            button("mode-toggle", "edit", t.switch_to_write_tooltip, p, cx)
                .compact()
                .quiet()
                .active(true)
                .on_click(cx.listener(|s, _, w, c| s.set_mode(false, false, w, c)))
                .into_any_element()
        } else {
            button("mode-toggle", "read", t.switch_to_preview_tooltip, p, cx)
                .compact()
                .quiet()
                .on_click(cx.listener(|s, _, w, c| s.set_mode(false, true, w, c)))
                .into_any_element()
        };

        let is_macos = cfg!(target_os = "macos");
        let is_fullscreen = window.is_fullscreen();
        let has_right_controls = platform::has_right_window_controls(window, cx);
        let brand_left_pad = platform::titlebar_left_inset(is_macos, is_fullscreen, true, false);
        let collapsed_left_pad =
            platform::titlebar_left_inset(is_macos, is_fullscreen, false, false);
        let focus_left_spacer = platform::titlebar_left_inset(is_macos, is_fullscreen, false, true);
        let actions_right_pad = platform::titlebar_right_padding(has_right_controls);

        let show_inline_tabs = has_tab && !self.focus_mode && self.prefs.multi_tab;
        let viewport_w = f32::from(window.viewport_size().width);
        let bar_w = if has_right_controls {
            (viewport_w - 102.0).max(320.0)
        } else {
            viewport_w.max(320.0)
        };

        let titlebar_opacity = if window.is_window_active() {
            chrome_opacity
        } else {
            chrome_opacity * 0.68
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
                    .opacity(titlebar_opacity)
                    .when(sidebar_w > 0.5, |d| {
                        d.child(
                            div()
                                .id("brand-strip")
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
                                            div()
                                                .occlude()
                                                .on_mouse_down(MouseButton::Left, |_, _, c| {
                                                    c.stop_propagation()
                                                })
                                                .child(
                                                    button(
                                                        "view-menu",
                                                        "menu",
                                                        crate::i18n::t(self.prefs.language)
                                                            .main_menu_tooltip(
                                                                &platform::shortcut("P"),
                                                            ),
                                                        p,
                                                        cx,
                                                    )
                                                    .compact()
                                                    .quiet()
                                                    .active(matches!(self.panel, Some(Panel::View)))
                                                    .on_click(cx.listener(|s, _, w, c| {
                                                        s.show_panel(Panel::View, w, c)
                                                    })),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .occlude()
                                                .on_mouse_down(MouseButton::Left, |_, _, c| {
                                                    c.stop_propagation()
                                                })
                                                .child(
                                                    button(
                                                        "sidebar",
                                                        "sidebar",
                                                        platform::labeled_shortcut(
                                                            crate::i18n::t(self.prefs.language)
                                                                .collapse_sidebar,
                                                            "\\",
                                                        ),
                                                        p,
                                                        cx,
                                                    )
                                                    .compact()
                                                    .quiet()
                                                    .on_click(cx.listener(|s, _, _, c| {
                                                        s.sidebar = false;
                                                        s.sidebar_resizing = false;
                                                        s.sidebar_resize_hover = false;
                                                        s.sidebar_resize_anchor = None;
                                                        c.notify();
                                                    })),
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
                                        platform::labeled_shortcut(
                                            crate::i18n::t(self.prefs.language).new_document,
                                            "N",
                                        ),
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
                                        crate::i18n::t(self.prefs.language)
                                            .main_menu_tooltip(&platform::shortcut("P")),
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
                                        platform::labeled_shortcut(
                                            crate::i18n::t(self.prefs.language).open_sidebar,
                                            "\\",
                                        ),
                                        p,
                                        cx,
                                    )
                                    .compact()
                                    .quiet()
                                    .active(self.sidebar)
                                    .on_click(cx.listener(
                                        |s, _, _, c| {
                                            s.sidebar = !s.sidebar;
                                            c.notify();
                                        },
                                    )),
                                )
                                .when(!has_tab, |d| {
                                    d.child(
                                        button(
                                            "new-tab",
                                            "plus",
                                            platform::labeled_shortcut(
                                                crate::i18n::t(self.prefs.language).new_document,
                                                "N",
                                            ),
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
                    .when(sidebar_w <= 0.5 && self.focus_mode, |d| {
                        let left_pad = collapsed_left_pad.max(focus_left_spacer);
                        d.child(
                            div()
                                .id("focus-mode-entry")
                                .occlude()
                                .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                                .pl(px(left_pad))
                                .pr(px(4.))
                                .flex()
                                .items_center()
                                .gap(px(2.))
                                .child(
                                    button(
                                        "view-menu",
                                        "menu",
                                        crate::i18n::t(self.prefs.language)
                                            .main_menu_tooltip(&platform::shortcut("P")),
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
                                        "exit-focus-mode",
                                        "exit-focus",
                                        format!(
                                            "{} (F11 / Esc)",
                                            crate::i18n::t(self.prefs.language)
                                                .fullscreen_immersive
                                        ),
                                        p,
                                        cx,
                                    )
                                    .compact()
                                    .quiet()
                                    .active(true)
                                    .on_click(cx.listener(|s, _, w, c| s.toggle_focus_mode(w, c))),
                                ),
                        )
                    })
                    .when(show_inline_tabs, |d| {
                        d.child(self.inline_tab_strip(chrome_opacity, window, cx))
                            .child(div().w(px(12.)).flex_shrink_0())
                    })
                    .when(!show_inline_tabs, |d| {
                        let doc_title = if has_tab && !self.focus_mode && !self.prefs.multi_tab {
                            self.active_tab().map(|tab| {
                                let name = if self.prefs.hide_md_ext {
                                    tab.name
                                        .strip_suffix(".md")
                                        .or_else(|| tab.name.strip_suffix(".markdown"))
                                        .unwrap_or(&tab.name)
                                        .to_owned()
                                } else {
                                    tab.name.clone()
                                };
                                (tab.id, name, tab.dirty(cx), tab.writer.read(cx).read_only)
                            })
                        } else {
                            None
                        };
                        d.child(
                            div()
                                .flex_1()
                                .min_w(px(12.))
                                .h_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .px(px(12.))
                                .when_some(doc_title, |c, (tab_id, title, dirty, read_only)| {
                                    c.child(
                                        div()
                                            .id("titlebar-doc-title")
                                            .occlude()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.))
                                            .max_w(px(360.))
                                            .overflow_hidden()
                                            .text_size(px(ui - 0.5))
                                            .text_color(rgb(p.muted))
                                            .on_mouse_down(
                                                MouseButton::Right,
                                                cx.listener(move |s, ev: &MouseDownEvent, w, c| {
                                                    c.stop_propagation();
                                                    s.open_document_menu(tab_id, ev.position, w, c);
                                                }),
                                            )
                                            .when(read_only, |d| {
                                                d.child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .text_color(rgb(p.muted))
                                                        .child(icon("lock").with_size(px(12.5))),
                                                )
                                            })
                                            .when(dirty, |d| {
                                                d.child(
                                                    div()
                                                        .size(px(6.))
                                                        .rounded_full()
                                                        .bg(rgb(p.accent))
                                                        .flex_shrink_0(),
                                                )
                                            })
                                            .child(title),
                                    )
                                }),
                        )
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
                            .when_some(
                                match &self.update.download {
                                    UpdateDownloadState::Ready { tag, .. } => Some((
                                        t.upd_restart_to_update.to_owned(),
                                        format!("{tag} — {}", t.upd_ready_to_restart_hint),
                                        false,
                                        true,
                                    )),
                                    UpdateDownloadState::Downloading {
                                        tag,
                                        downloaded,
                                        total,
                                    } => {
                                        let lbl = if let Some(pct) =
                                            downloaded.saturating_mul(100).checked_div(*total)
                                        {
                                            format!("{} {}%", t.upd_downloading_short, pct.min(100))
                                        } else {
                                            format!("{}…", t.upd_downloading_short)
                                        };
                                        Some((
                                            lbl,
                                            format!("{} {tag}", t.upd_downloading_short),
                                            true,
                                            false,
                                        ))
                                    }
                                    _ => self.available_update().map(|r| {
                                        (
                                            t.upd_titlebar_pill.to_owned(),
                                            format!("{} {}", t.upd_new_available, r.tag_name),
                                            false,
                                            false,
                                        )
                                    }),
                                },
                                |d, (label, tip, is_dl, is_ready)| {
                                    let on_accent = cx.theme().primary_foreground;
                                    let (bg_color, hover_bg, active_bg): (Hsla, Hsla, Hsla) =
                                        if is_ready {
                                            if p.dark {
                                                (
                                                    rgb(0x16a34a).into(),
                                                    rgb(0x22c55e).into(),
                                                    rgb(0x15803d).into(),
                                                )
                                            } else {
                                                (
                                                    rgb(0x15803d).into(),
                                                    rgb(0x166534).into(),
                                                    rgb(0x14532d).into(),
                                                )
                                            }
                                        } else {
                                            let base: Hsla = rgb(p.accent).into();
                                            (
                                                base,
                                                Hsla { a: 0.88, ..base },
                                                Hsla { a: 0.78, ..base },
                                            )
                                        };
                                    let fg_color: Hsla = if is_ready {
                                        rgb(0xffffff).into()
                                    } else {
                                        on_accent
                                    };
                                    d.child(
                                        div()
                                            .id("titlebar-update-pill")
                                            .cursor_pointer()
                                            .h(px(26.))
                                            .px(px(10.))
                                            .mr(px(4.))
                                            .rounded_full()
                                            .bg(bg_color)
                                            .hover(move |s| s.bg(hover_bg))
                                            .active(move |s| s.bg(active_bg))
                                            .text_color(fg_color)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .tooltip(move |w, c| {
                                                gpui_kit::component::tooltip::Tooltip::new(
                                                    tip.clone(),
                                                )
                                                .build(w, c)
                                            })
                                            .on_mouse_down(MouseButton::Left, |_, _, c| {
                                                c.stop_propagation()
                                            })
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(5.))
                                                    .text_size(px(ui - 1.2))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .when(is_dl, |c| {
                                                        c.child(
                                                            Spinner::new()
                                                                .with_size(px(12.))
                                                                .color(fg_color),
                                                        )
                                                    })
                                                    .when(!is_dl, |c| {
                                                        c.child(
                                                            icon(if is_ready {
                                                                "check"
                                                            } else {
                                                                "refresh"
                                                            })
                                                            .with_size(px(12.)),
                                                        )
                                                    })
                                                    .child(label),
                                            )
                                            .on_click(cx.listener(|s, _, w, c| {
                                                s.show_panel(Panel::UpdateCenter, w, c);
                                            })),
                                    )
                                },
                            )
                            .when(has_tab, |d| d.child(mode_button))
                            .when(self.prefs.experimental_graph_view, |d| {
                                d.child(
                                    button(
                                        "titlebar-graph-toggle",
                                        "graph",
                                        crate::i18n::t(self.prefs.language).graph_title,
                                        p,
                                        cx,
                                    )
                                    .compact()
                                    .quiet()
                                    .active(self.graph_open)
                                    .on_click(cx.listener(|s, _, w, c| s.toggle_graph_view(w, c))),
                                )
                            })
                            .when(self.prefs.ai.enabled, |d| {
                                d.child(
                                    button(
                                        "ai-drawer-toggle",
                                        "sparkles",
                                        platform::labeled_shortcut(
                                            crate::i18n::t(self.prefs.language).ai_companion_chat,
                                            "J",
                                        ),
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
                                        platform::labeled_shortcut(
                                            crate::i18n::t(self.prefs.language).find_and_replace,
                                            "F",
                                        ),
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
                                    AppearanceMode::Light => (
                                        "sun",
                                        crate::i18n::t(self.prefs.language)
                                            .appearance_light_click_dark,
                                        AppearanceMode::Dark,
                                    ),
                                    AppearanceMode::Dark => (
                                        "moon",
                                        crate::i18n::t(self.prefs.language)
                                            .appearance_dark_click_system,
                                        AppearanceMode::System,
                                    ),
                                    AppearanceMode::System => (
                                        "appearance",
                                        crate::i18n::t(self.prefs.language)
                                            .appearance_system_click_light,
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
                                    "github-repo",
                                    "github",
                                    crate::i18n::t(self.prefs.language).github_repo,
                                    p,
                                    cx,
                                )
                                .compact()
                                .quiet()
                                .on_click(cx.listener(
                                    |_, _, _, c| {
                                        c.open_url("https://github.com/markverse-app/markverse");
                                    },
                                )),
                            )
                            .child(
                                button(
                                    "appearance",
                                    "settings",
                                    platform::labeled_shortcut(
                                        crate::i18n::t(self.prefs.language).settings,
                                        ",",
                                    ),
                                    p,
                                    cx,
                                )
                                .compact()
                                .quiet()
                                .active(matches!(self.panel, Some(Panel::Appearance)))
                                .on_click(cx.listener(
                                    |s, _, w, c| {
                                        s.settings_tab = 0;
                                        s.show_panel(Panel::Appearance, w, c);
                                    },
                                )),
                            )
                            .when(has_right_controls, |d| {
                                d.child(div().w(px(1.)).h(px(14.)).ml(px(5.)).mr(px(2.)).bg(Hsla {
                                    a: 0.30 * chrome_opacity,
                                    ..rgb(p.muted).into()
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
                div()
                    .id(("tab", id))
                    .occlude()
                    .relative()
                    .h(px(36.))
                    .pb(px(4.))
                    .w(px(200.))
                    .flex_shrink(1.0)
                    .min_w(px(88.))
                    .max_w(px(200.))
                    .flex()
                    .items_center()
                    .rounded_tl(px(10.))
                    .rounded_tr(px(10.))
                    .rounded_bl(px(0.))
                    .rounded_br(px(0.))
                    .bg(bg)
                    .when(active, |d| {
                        // Silky Chrome/Edge-style inverted concave bottom fillets (8px,
                        // matching the 8px inter-tab gap so the fillet never bites into
                        // an adjacent hovered tab).
                        d.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left(px(-8.))
                                .size(px(8.))
                                .bg(rgb(p.paper))
                                .child(div().size_full().rounded_br(px(8.)).bg(rgb(p.rail))),
                        )
                        .child(
                            div()
                                .absolute()
                                .bottom_0()
                                .right(px(-8.))
                                .size(px(8.))
                                .bg(rgb(p.paper))
                                .child(div().size_full().rounded_bl(px(8.)).bg(rgb(p.rail))),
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
                        cx.listener(move |s, ev: &MouseDownEvent, w, c| {
                            c.stop_propagation();
                            s.open_document_menu(id, ev.position, w, c);
                        }),
                    )
                    .child(
                        Button::new(("activate", id))
                            .text()
                            .cursor_pointer()
                            .role(Role::Tab)
                            .selected(active)
                            .text_color(rgb(if active { p.ink } else { p.muted }))
                            .h(px(32.))
                            .flex_1()
                            .min_w_0()
                            .pl(px(12.))
                            .pr(px(4.))
                            .rounded(px(0.))
                            .justify_start()
                            .text_size(px(ui - 1.0))
                            .font_weight(FontWeight::NORMAL)
                            .tooltip(tooltip)
                            .child({
                                let read_only = tab.writer.read(cx).read_only;
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .when(read_only, |d| {
                                        d.child(
                                            div()
                                                .flex_shrink_0()
                                                .text_color(rgb(p.muted))
                                                .child(icon("lock").with_size(px(12.))),
                                        )
                                    })
                                    .child(div().flex_1().min_w_0().text_ellipsis().child(label))
                            })
                            .on_click(cx.listener(move |s, _, w, c| s.activate(index, w, c))),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .pr(px(5.))
                            .opacity(close_opacity)
                            .child(if dirty && !hovered {
                                div()
                                    .id(("close", id))
                                    .size(px(24.))
                                    .rounded(px(6.))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .tooltip({
                                        let tip =
                                            crate::i18n::t(self.prefs.language).close_unsaved_doc;
                                        move |w, c| {
                                            gpui_kit::component::tooltip::Tooltip::new(tip)
                                                .build(w, c)
                                        }
                                    })
                                    .on_click(
                                        cx.listener(move |s, _, w, c| s.request_close(index, w, c)),
                                    )
                                    .child(div().size(px(5.5)).rounded_full().bg(rgb(p.accent)))
                                    .into_any_element()
                            } else {
                                button(
                                    ("close", id),
                                    "close",
                                    if dirty {
                                        crate::i18n::t(self.prefs.language).close_unsaved_doc
                                    } else {
                                        crate::i18n::t(self.prefs.language).close_doc
                                    },
                                    p,
                                    cx,
                                )
                                .compact()
                                .quiet()
                                .on_click(
                                    cx.listener(move |s, _, w, c| s.request_close(index, w, c)),
                                )
                                .into_any_element()
                            }),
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
            .pl(px(6.))
            .flex()
            .items_center()
            .child(
                div()
                    .id("tabs")
                    .role(Role::TabList)
                    .flex_shrink(1.0)
                    .min_w_0()
                    .h_full()
                    .pt(px(4.))
                    .pl(px(8.))
                    .pr(px(8.))
                    .flex()
                    .items_end()
                    .gap(px(8.))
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
                    .id("tab-strip-new")
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                    .h_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .child(
                        button(
                            "new-tab",
                            "plus",
                            platform::labeled_shortcut(
                                crate::i18n::t(self.prefs.language).new_document,
                                "N",
                            ),
                            p,
                            cx,
                        )
                        .compact()
                        .quiet()
                        .on_click(cx.listener(|s, _, w, c| s.new_document(w, c))),
                    ),
            )
            .child(div().flex_1().min_w_0().h_full())
            .child(
                div()
                    .id("tab-strip-actions")
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                    .h_full()
                    .pl(px(4.))
                    .ml(px(2.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(1.))
                    .child(div().w(px(1.)).h(px(16.)).mr(px(4.)).bg(Hsla {
                        a: 0.30 * chrome_opacity,
                        ..rgb(p.muted).into()
                    }))
                    .child(
                        button(
                            "all-tabs",
                            "chevron",
                            crate::i18n::t(self.prefs.language).all_open_docs,
                            p,
                            cx,
                        )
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
        let headings = writer_ref.cached_headings();
        let head = if is_prose {
            writer_ref.active_prose_pos()
        } else {
            writer_ref.editor.document.selection().head
        };
        let active = headings.iter().rposition(|(pos, _, _)| *pos <= head);
        (headings, active)
    }

    /// Expand any collapsed ancestor headings in the left outline and scroll
    /// `self.toc_scroll` so the heading enclosing `pos` is visible and highlighted.
    pub(in crate::desktop) fn reveal_toc_heading(&mut self, pos: usize, cx: &mut Context<Self>) {
        let Some(writer) = self.active_writer() else {
            return;
        };
        let headings = writer.read(cx).cached_headings();
        let Some(target_idx) = headings.iter().rposition(|(p, _, _)| *p <= pos) else {
            return;
        };

        // Expand any collapsed ancestor heading that hides `target_idx`.
        let mut expanded = false;
        for idx in 0..target_idx {
            if !self.toc_collapsed.contains(&idx) {
                continue;
            }
            let level = headings[idx].1;
            let mut child_end = idx + 1;
            while child_end < headings.len() && headings[child_end].1 > level {
                child_end += 1;
            }
            if target_idx < child_end {
                self.toc_collapsed.remove(&idx);
                expanded = true;
            }
        }

        // Compute the visible row index of `target_idx` in the outline tree.
        let mut vis_row = 0usize;
        let mut idx = 0usize;
        let mut found_row = None;
        while idx < headings.len() {
            if idx == target_idx {
                found_row = Some(vis_row);
                break;
            }
            vis_row += 1;
            if self.toc_collapsed.contains(&idx) {
                let level = headings[idx].1;
                let mut child_end = idx + 1;
                while child_end < headings.len() && headings[child_end].1 > level {
                    child_end += 1;
                }
                idx = child_end;
            } else {
                idx += 1;
            }
        }

        let Some(row) = found_row else {
            return;
        };
        const ROW_H: f32 = 28.0;
        const ROW_GAP: f32 = 2.0;
        const TOP_PAD: f32 = 4.0;
        let row_top = TOP_PAD + (row as f32) * (ROW_H + ROW_GAP);
        let row_bottom = row_top + ROW_H;
        let viewport_h = f32::from(self.toc_scroll.bounds().size.height);
        if viewport_h > 0.0 {
            let cur_scroll = f32::from(-self.toc_scroll.offset().y);
            let margin = ROW_H;
            if row_top < cur_scroll + margin || row_bottom > cur_scroll + viewport_h - margin {
                let target_y = (row_top - (viewport_h - ROW_H) * 0.35).max(0.0);
                self.start_toc_smooth_scroll(target_y, !expanded, cx);
            }
        }
    }

    fn start_toc_smooth_scroll(&mut self, target_y: f32, clamp_now: bool, cx: &mut Context<Self>) {
        let max_y = f32::from(self.toc_scroll.max_offset().y).abs();
        let target_y = if clamp_now && max_y > 0.0 {
            target_y.clamp(0.0, max_y)
        } else {
            target_y.max(0.0)
        };
        let start_y = f32::from(-self.toc_scroll.offset().y).max(0.0);
        let dist = (target_y - start_y).abs();
        if cx.reduce_motion() || dist < 1.5 {
            self.toc_scroll_anim = None;
            self.toc_scroll.set_offset(point(px(0.), px(-target_y)));
            cx.notify();
            return;
        }
        let ms = (200.0 + (dist / 800.0).sqrt() * 160.0).clamp(200.0, 380.0);
        self.toc_scroll_anim = Some(crate::desktop::writer::ScrollAnim {
            start_y,
            target_y,
            started_at: cx.background_executor().now(),
            duration: std::time::Duration::from_secs_f32(ms / 1000.0),
        });
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    fn build_toc_nodes(
        &self,
        headings: &[(usize, u8, String)],
        range: std::ops::Range<usize>,
        min_level: u8,
        active_heading: Option<usize>,
        surface: Palette,
        close_overlay: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut nodes = Vec::new();
        let mut idx = range.start;
        while idx < range.end {
            let (pos, level, ref text) = headings[idx];
            let mut child_end = idx + 1;
            while child_end < range.end && headings[child_end].1 > level {
                child_end += 1;
            }
            let has_children = child_end > idx + 1;
            let is_open = !self.toc_collapsed.contains(&idx);
            let is_current = active_heading == Some(idx);
            let rel_depth = f32::from(level.saturating_sub(min_level));
            let indent = rel_depth * 14.;
            let title = text.clone();
            let row = div()
                .w_full()
                .h(px(28.))
                .pl(px(indent))
                .flex()
                .items_center()
                .gap(px(1.))
                .child(if has_children {
                    Button::new(("toc-fold", idx))
                        .ghost()
                        .cursor_pointer()
                        .size(px(22.))
                        .p(px(0.))
                        .rounded(px(4.))
                        .flex_shrink_0()
                        .accessibility_label(if !is_open {
                            crate::i18n::t(self.prefs.language).expand_subdir
                        } else {
                            crate::i18n::t(self.prefs.language).collapse_subdir
                        })
                        .text_color(rgb(surface.muted))
                        .child(SpringChevron::new(("toc-chev", idx), is_open, px(12.)))
                        .on_click(cx.listener(move |s, _, _, c| {
                            if !s.toc_collapsed.remove(&idx) {
                                s.toc_collapsed.insert(idx);
                            }
                            c.notify();
                        }))
                        .into_any_element()
                } else {
                    div().w(px(22.)).flex_shrink_0().into_any_element()
                })
                .child({
                    let toc_fg: Hsla = rgb(if is_current {
                        surface.accent
                    } else if level == min_level {
                        surface.ink
                    } else {
                        surface.muted
                    })
                    .into();
                    let font_px = if level == min_level {
                        f32::from(self.prefs.ui_scale) - 0.5
                    } else {
                        f32::from(self.prefs.ui_scale) - 1.0
                    };
                    let panel_w = if close_overlay {
                        248.0_f32
                    } else {
                        self.toc_width
                    };
                    let avail_text_w = (panel_w - 52.0 - indent).max(60.0);
                    let est_text_w: f32 = title
                        .chars()
                        .map(|ch| {
                            if ch.is_ascii() {
                                font_px * 0.56
                            } else {
                                font_px * 1.02
                            }
                        })
                        .sum();
                    let tip_title = (est_text_w > avail_text_w - 6.0).then(|| title.clone());
                    Button::new(("heading", pos))
                        .ghost()
                        .cursor_pointer()
                        .flex_1()
                        .min_w_0()
                        .h(px(27.))
                        .px(px(8.))
                        .rounded(px(6.))
                        .justify_start()
                        .text_color(toc_fg)
                        .when(is_current, |b| b.bg(rgb(surface.nav_selected_bg(false))))
                        .when_some(tip_title, |b, full| b.tooltip(full))
                        .accessibility_label(title.clone())
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_ellipsis()
                                .text_size(px(font_px))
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
                });

            if has_children {
                let sub = self.build_toc_nodes(
                    headings,
                    (idx + 1)..child_end,
                    min_level,
                    active_heading,
                    surface,
                    close_overlay,
                    cx,
                );
                nodes.push(
                    Collapsible::new()
                        .w_full()
                        .open(is_open)
                        .motion_id(("toc-reveal", idx))
                        .child(row)
                        .content(
                            div()
                                .w_full()
                                .pt(px(2.))
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .children(sub),
                        )
                        .into_any_element(),
                );
            } else {
                nodes.push(row.into_any_element());
            }
            idx = child_end;
        }
        nodes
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
        let nodes = self.build_toc_nodes(
            headings,
            0..headings.len(),
            min_level,
            active_heading,
            surface,
            close_overlay,
            cx,
        );
        let list = div()
            .id(if close_overlay {
                "toc-peek-list"
            } else {
                "toc-inline-list"
            })
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.toc_scroll)
            .on_scroll(cx.listener(|s, _, _, _| {
                s.toc_scroll_anim = None;
            }))
            .px(px(6.))
            .py(px(4.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .children(nodes);
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(list)
            .vertical_scrollbar(&self.toc_scroll)
    }

    fn folder_drop_target(
        row: Stateful<Div>,
        folder: std::path::PathBuf,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let hover = folder.clone();
        row.drag_over::<TreeDocument>(move |style, doc, _, _| {
            if doc.0.parent() == Some(hover.as_path()) {
                style
            } else {
                style.rounded(px(6.5)).bg(p.accent_soft(0.25))
            }
        })
        .on_drop::<TreeDocument>(cx.listener(move |s, doc: &TreeDocument, w, c| {
            s.move_tree_document(&doc.0, &folder, w, c);
        }))
    }

    #[allow(clippy::too_many_arguments)]
    fn render_folder_tree_row(
        &self,
        index: usize,
        cur_vis_pos: Option<usize>,
        has_subfolders: bool,
        show_guides: bool,
        base_pl: f32,
        depth_step: f32,
        active_path_key: Option<&str>,
        inactive_label_fg: u32,
        ui: f32,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let file = &self.files[index];
        let is_kbd_selected = cur_vis_pos.is_some() && self.file_tree_cursor == cur_vis_pos;
        let path = file.path.clone();
        let directory = file.directory;
        let is_open = directory && !self.collapsed.contains(&file.path);
        let file_key = (!directory).then(|| recent_path_key(&file.path.to_string_lossy()));
        let is_active_file = file_key
            .as_deref()
            .is_some_and(|fk| active_path_key.is_some_and(|ak| ak == fk));
        let is_dirty_file = file_key.as_deref().is_some_and(|fk| {
            self.tabs.iter().any(|t| {
                t.dirty(cx)
                    && t.path
                        .as_ref()
                        .is_some_and(|tp| recent_path_key(&tp.to_string_lossy()) == fk)
            })
        });
        let is_context_target = match &self.panel {
            Some(Panel::SidebarFile { path: target, .. })
            | Some(Panel::RenameFile(target))
            | Some(Panel::NewFolder(target))
            | Some(Panel::NewFile(target))
            | Some(Panel::DeleteFile(target)) => target == &file.path,
            _ => false,
        };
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
        } else if is_context_target || is_kbd_selected {
            rgb(p.hover).into()
        } else {
            transparent_black()
        };
        let fg_hex = if is_active_file || is_context_target || directory {
            p.ink
        } else {
            inactive_label_fg
        };

        let row_group: SharedString = format!("folder-row-{index}").into();
        let new_file_dir = path.clone();
        let new_note_tip = crate::i18n::t(self.prefs.language).new_note_here;
        let mut row_wrap = div()
            .id(("folder-tree-item", index))
            .group(row_group.clone())
            .when_else(
                directory,
                |row| Self::folder_drop_target(row, path.clone(), p, cx),
                |row| {
                    row.on_drag(TreeDocument(path.clone()), move |doc, _, _, c| {
                        c.new(|_| {
                            TreeDragPreview(
                                doc.0
                                    .file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned(),
                                p,
                            )
                        })
                    })
                },
            )
            .role(Role::TreeItem)
            .relative()
            .w_full()
            .when(is_context_target, |d| {
                d.rounded(px(6.5))
                    .border_1()
                    .border_color(p.accent_soft(if p.dark { 0.80 } else { 0.70 }))
            })
            .child(
                Button::new(("folder-file", index))
                    .ghost()
                    .cursor_pointer()
                    .h(px(28.))
                    .w_full()
                    .pl(px(base_pl + indent))
                    .pr(px(8.))
                    .rounded(px(6.5))
                    .justify_start()
                    .text_color(rgb(fg_hex))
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
                            .font_weight(if is_active_file {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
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
                                            .child(SpringChevron::new(
                                                ("folder-chev", index),
                                                is_open,
                                                px(12.),
                                            )),
                                    )
                                } else {
                                    // Align child file icons directly with their parent folder's
                                    // label start (`chevron 14 + gap 5 + folder 13.5 + gap 5 - step 16 - gap 5 = 16.5`).
                                    d.child(div().w(px(16.5)).flex_shrink_0())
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
                            .when(is_dirty_file, |d| {
                                d.child(
                                    div()
                                        .size(px(5.5))
                                        .rounded_full()
                                        .flex_shrink_0()
                                        .bg(rgb(p.accent)),
                                )
                            })
                            .when(directory && doc_count > 0, |d| {
                                d.child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(rgb(p.muted))
                                        .group_hover(row_group.clone(), |s| s.opacity(0.))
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
                        s.file_tree_cursor = cur_vis_pos;
                        w.focus(&s.file_tree_focus, c);
                        if directory {
                            if !s.collapsed.remove(&path) {
                                s.collapsed.insert(path.clone());
                            }
                            c.notify();
                        } else {
                            s.open_path_from_sidebar(path.clone(), w, c);
                        }
                    })),
            )
            .when(directory, |d| {
                d.child(
                    div()
                        .id(("folder-row-new-file", index))
                        .absolute()
                        .right(px(4.))
                        .top(px(4.))
                        .size(px(20.))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(rgb(p.muted))
                        .opacity(0.)
                        .group_hover(row_group.clone(), |s| s.opacity(1.))
                        .hover(move |s| s.bg(rgb(p.pressed)).text_color(rgb(p.ink)))
                        .tooltip(move |w, c| {
                            gpui_kit::component::tooltip::Tooltip::new(new_note_tip).build(w, c)
                        })
                        .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                        .on_click(cx.listener(move |s, _, w, c| {
                            c.stop_propagation();
                            s.open_new_file_in(new_file_dir.clone(), w, c);
                        }))
                        .child(icon("plus").with_size(px(12.))),
                )
            });
        // Continuous vertical tree guide rails for nested folders (omitted on flat
        // folders and flat search-filter lists so no orphan lines appear).
        if show_guides {
            const TREE_ROOT_GUIDE_X: f32 = 14.5;
            const TREE_CHEVRON_CENTER_OFFSET: f32 = 6.5;
            let guide_color = p.tree_guide();
            row_wrap = row_wrap.child(
                div()
                    .absolute()
                    .top(px(-1.))
                    .bottom(px(-1.))
                    .left(px(TREE_ROOT_GUIDE_X))
                    .w(px(1.))
                    .bg(guide_color),
            );
            for level in 0..depth {
                let guide_x = base_pl + (level as f32) * depth_step + TREE_CHEVRON_CENTER_OFFSET;
                row_wrap = row_wrap.child(
                    div()
                        .absolute()
                        .top(px(-1.))
                        .bottom(px(-1.))
                        .left(px(guide_x))
                        .w(px(1.))
                        .bg(guide_color),
                );
            }
        }
        row_wrap
    }

    #[allow(clippy::too_many_arguments)]
    fn build_folder_tree_nodes(
        &self,
        range: std::ops::Range<usize>,
        ancestor_collapsed: bool,
        visible_pos: &mut usize,
        has_subfolders: bool,
        base_pl: f32,
        depth_step: f32,
        active_path_key: Option<&str>,
        inactive_label_fg: u32,
        ui: f32,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut nodes = Vec::new();
        let mut idx = range.start;
        while idx < range.end {
            let cur_vis_pos = if !ancestor_collapsed {
                let v = *visible_pos;
                *visible_pos += 1;
                Some(v)
            } else {
                None
            };
            let row = self.render_folder_tree_row(
                idx,
                cur_vis_pos,
                has_subfolders,
                self.folder.is_some() && has_subfolders,
                base_pl,
                depth_step,
                active_path_key,
                inactive_label_fg,
                ui,
                p,
                cx,
            );
            let file = &self.files[idx];
            if file.directory {
                let dir_depth = file.depth;
                let mut child_end = idx + 1;
                while child_end < range.end && self.files[child_end].depth > dir_depth {
                    child_end += 1;
                }
                if child_end > idx + 1 {
                    let dir_open = !self.collapsed.contains(&file.path);
                    let children = self.build_folder_tree_nodes(
                        (idx + 1)..child_end,
                        ancestor_collapsed || !dir_open,
                        visible_pos,
                        has_subfolders,
                        base_pl,
                        depth_step,
                        active_path_key,
                        inactive_label_fg,
                        ui,
                        p,
                        cx,
                    );
                    nodes.push(
                        Collapsible::new()
                            .w_full()
                            .open(dir_open)
                            .motion_id(("folder-reveal", idx))
                            .child(row)
                            .content(
                                div()
                                    .w_full()
                                    .pt(px(2.))
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .children(children),
                            )
                            .into_any_element(),
                    );
                } else {
                    nodes.push(row.into_any_element());
                }
                idx = child_end;
            } else {
                nodes.push(row.into_any_element());
                idx += 1;
            }
        }
        nodes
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
        let show_folder_section = self.folder.is_some() || self.loading;
        let mut entries = div()
            .id("navigation-list")
            .w_full()
            .when(show_folder_section, |d| d.h_full())
            .overflow_y_scroll()
            .track_scroll(&self.sidebar_scroll)
            .px(px(8.))
            .py(px(6.))
            .flex()
            .flex_col()
            .gap(px(1.5));

        // ── Section 1: 已打开 (仅展示草稿 / 目录外外部文件，避免与下方目录树重复) ──
        let root_prefix = self.folder.as_ref().map(|root| {
            let mut key = recent_path_key(&root.to_string_lossy());
            if !key.ends_with(std::path::MAIN_SEPARATOR) {
                key.push(std::path::MAIN_SEPARATOR);
            }
            key
        });
        let standalone_open_tabs: Vec<usize> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| {
                let Some(ref root_key) = root_prefix else {
                    return true;
                };
                match tab.path.as_ref() {
                    None => true,
                    Some(path) => !recent_path_key(&path.to_string_lossy()).starts_with(root_key),
                }
            })
            .map(|(i, _)| i)
            .collect();
        let show_open_section = !standalone_open_tabs.is_empty();
        if show_open_section {
            let open_doc_tip =
                platform::labeled_shortcut(crate::i18n::t(self.prefs.language).open_doc, "O");
            entries = entries.child(
                div().h(px(26.)).px(px(4.)).flex().items_center().child(
                    div()
                        .id("sec-open-toggle")
                        .group("sec-open-hdr")
                        .relative()
                        .w_full()
                        .h(px(24.))
                        .px(px(4.))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .text_size(px(ui - 1.5))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(Hsla {
                            a: 0.76,
                            ..rgb(p.muted).into()
                        })
                        .hover(move |s| s.bg(rgb(p.hover)))
                        .on_click(cx.listener(|s, _, _, c| {
                            s.sec_open_collapsed = !s.sec_open_collapsed;
                            c.notify();
                        }))
                        .child(
                            div()
                                .size(px(14.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(SpringChevron::new(
                                    "sec-open-chev",
                                    !self.sec_open_collapsed,
                                    px(12.),
                                )),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .child(crate::i18n::t(self.prefs.language).sidebar_opened),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(ui - 2.5))
                                .text_color(rgb(p.muted))
                                .child(format!("{}", standalone_open_tabs.len())),
                        )
                        .child(
                            div()
                                .id("open-file")
                                .absolute()
                                .right(px(2.))
                                .size(px(20.))
                                .rounded(px(5.))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(p.muted))
                                .opacity(0.)
                                .group_hover("sec-open-hdr", |s| s.opacity(1.))
                                .hover(move |s| s.bg(rgb(p.pressed)).text_color(rgb(p.ink)))
                                .tooltip(move |w, c| {
                                    gpui_kit::component::tooltip::Tooltip::new(open_doc_tip.clone())
                                        .build(w, c)
                                })
                                .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                                .on_click(cx.listener(|s, _, w, c| {
                                    c.stop_propagation();
                                    s.prompt_open(false, w, c);
                                }))
                                .child(icon("file").with_size(px(12.))),
                        ),
                ),
            );
            let mut open_list = div().w_full().flex().flex_col().gap(px(2.));
            for index in standalone_open_tabs {
                let tab = &self.tabs[index];
                if !query.is_empty() && !tab.name.to_lowercase().contains(&query) {
                    continue;
                }
                let tab_id = tab.id;
                let active = index == self.active;
                let is_context_target = self.panel == Some(Panel::Document(tab_id));
                let dirty = tab.dirty(cx);
                let title = display_note_name(&tab.name, self.prefs.hide_md_ext);
                let fg_hex = if active || is_context_target {
                    p.ink
                } else {
                    inactive_label_fg
                };
                open_list = open_list.child(
                    div()
                        .w_full()
                        .when(is_context_target, |d| {
                            d.rounded(px(6.5))
                                .border_1()
                                .border_color(p.accent_soft(if p.dark { 0.80 } else { 0.70 }))
                        })
                        .child(
                            Button::new(("file", tab_id))
                                .ghost()
                                .cursor_pointer()
                                .h(px(28.))
                                .w_full()
                                .pl(px(27.))
                                .pr(px(8.))
                                .rounded(px(6.5))
                                .justify_start()
                                .text_color(rgb(fg_hex))
                                .when(active, |b| b.bg(rgb(p.nav_selected_bg(true))))
                                .when(!active && is_context_target, |b| b.bg(rgb(p.hover)))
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
                                        .font_weight(if active {
                                            FontWeight::MEDIUM
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(rgb(fg_hex))
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_color(rgb(if active {
                                                    p.accent
                                                } else {
                                                    p.muted
                                                }))
                                                .child(icon("file").with_size(px(13.5))),
                                        )
                                        .child(
                                            div().flex_1().min_w_0().text_ellipsis().child(title),
                                        )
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
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |s, ev: &MouseDownEvent, w, c| {
                                        c.stop_propagation();
                                        s.open_document_menu(tab_id, ev.position, w, c);
                                    }),
                                )
                                .on_click(cx.listener(move |s, _, w, c| {
                                    s.activate(index, w, c);
                                    s.file_tree_cursor = None;
                                    w.focus(&s.file_tree_focus, c);
                                })),
                        ),
                );
            }
            entries = entries.child(
                Collapsible::new()
                    .w_full()
                    .open(!self.sec_open_collapsed)
                    .motion_id("sec-open-reveal")
                    .content(open_list),
            );
        }

        // ── Section 2: 本地目录 (Workspace Folder Tree, hidden when no folder is open) ──
        if show_folder_section {
            let folder_label = self
                .folder
                .as_ref()
                .and_then(|f| f.file_name())
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| {
                    crate::i18n::t(self.prefs.language)
                        .sidebar_local_folder
                        .into()
                });
            if show_open_section {
                entries = entries.child(section_divider(p));
            }
            let hdr_t = crate::i18n::t(self.prefs.language);
            let has_folder = self.folder.is_some();
            let is_loading = self.loading;
            let new_note_tip = hdr_t.new_note_here;
            let graph_enabled = self.prefs.experimental_graph_view;
            let graph_tip = hdr_t.graph_title;
            let graph_open = self.graph_open;
            let refresh_tip = hdr_t.refresh_folder;
            let close_folder_tip = hdr_t.close_folder;
            entries = entries.child(
                div().h(px(26.)).px(px(4.)).flex().items_center().child(
                    div()
                        .id("sec-folder-toggle")
                        .when_some(self.folder.clone(), |row, root| {
                            Self::folder_drop_target(row, root, p, cx)
                        })
                        .test_support()
                        .group("sec-folder-hdr")
                        .relative()
                        .w_full()
                        .h(px(24.))
                        .px(px(4.))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .text_size(px(ui - 1.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(Hsla {
                            a: 0.84,
                            ..rgb(p.muted).into()
                        })
                        .hover(move |s| s.bg(rgb(p.hover)))
                        .on_click(cx.listener(|s, _, _, c| {
                            s.sec_folder_collapsed = !s.sec_folder_collapsed;
                            c.notify();
                        }))
                        .child(
                            div()
                                .size(px(14.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(SpringChevron::new(
                                    "sec-folder-chev",
                                    !self.sec_folder_collapsed,
                                    px(12.),
                                )),
                        )
                        .child(icon("folder").with_size(px(13.5)).flex_shrink_0())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(folder_label),
                        )
                        .when(has_folder, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .right(px(2.))
                                    .top(px(2.))
                                    .bottom(px(2.))
                                    .pl(px(6.))
                                    .rounded_r(px(5.))
                                    .bg(rgb(p.hover))
                                    .flex()
                                    .items_center()
                                    .gap(px(1.))
                                    .opacity(0.)
                                    .group_hover("sec-folder-hdr", |s| s.opacity(1.))
                                    .when(graph_enabled, |bar| {
                                        bar.child(
                                            div()
                                                .id("open-folder-graph")
                                                .size(px(20.))
                                                .rounded(px(5.))
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .text_color(if graph_open {
                                                    rgb(p.accent)
                                                } else {
                                                    rgb(p.muted)
                                                })
                                                .hover(move |s| {
                                                    s.bg(rgb(p.pressed)).text_color(rgb(p.ink))
                                                })
                                                .tooltip(move |w, c| {
                                                    gpui_kit::component::tooltip::Tooltip::new(
                                                        graph_tip,
                                                    )
                                                    .build(w, c)
                                                })
                                                .on_mouse_down(MouseButton::Left, |_, _, c| {
                                                    c.stop_propagation()
                                                })
                                                .on_click(cx.listener(|s, _, w, c| {
                                                    c.stop_propagation();
                                                    s.toggle_graph_view(w, c);
                                                }))
                                                .child(icon("graph").with_size(px(12.5))),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id("new-folder-file")
                                            .size(px(20.))
                                            .rounded(px(5.))
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_color(rgb(p.muted))
                                            .hover(move |s| {
                                                s.bg(rgb(p.pressed)).text_color(rgb(p.ink))
                                            })
                                            .tooltip(move |w, c| {
                                                gpui_kit::component::tooltip::Tooltip::new(
                                                    new_note_tip,
                                                )
                                                .build(w, c)
                                            })
                                            .on_mouse_down(MouseButton::Left, |_, _, c| {
                                                c.stop_propagation()
                                            })
                                            .on_click(cx.listener(|s, _, w, c| {
                                                c.stop_propagation();
                                                s.open_new_file(w, c);
                                            }))
                                            .child(icon("plus").with_size(px(12.))),
                                    )
                                    .child(
                                        div()
                                            .id("refresh-folder")
                                            .size(px(20.))
                                            .rounded(px(5.))
                                            .when(!is_loading, |d| d.cursor_pointer())
                                            .when(is_loading, |d| d.opacity(0.45))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_color(rgb(p.muted))
                                            .when(!is_loading, |d| {
                                                d.hover(move |s| {
                                                    s.bg(rgb(p.pressed)).text_color(rgb(p.ink))
                                                })
                                            })
                                            .tooltip(move |w, c| {
                                                gpui_kit::component::tooltip::Tooltip::new(
                                                    refresh_tip,
                                                )
                                                .build(w, c)
                                            })
                                            .on_mouse_down(MouseButton::Left, |_, _, c| {
                                                c.stop_propagation()
                                            })
                                            .on_click(cx.listener(|s, _, w, c| {
                                                c.stop_propagation();
                                                if !s.loading
                                                    && let Some(path) = s.folder.clone()
                                                {
                                                    s.load_folder(path, w, c);
                                                }
                                            }))
                                            .child(icon("refresh").with_size(px(12.))),
                                    )
                                    .child(
                                        div()
                                            .id("close-folder")
                                            .size(px(20.))
                                            .rounded(px(5.))
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_color(rgb(p.muted))
                                            .hover(move |s| {
                                                s.bg(rgb(p.pressed)).text_color(rgb(p.ink))
                                            })
                                            .tooltip(move |w, c| {
                                                gpui_kit::component::tooltip::Tooltip::new(
                                                    close_folder_tip,
                                                )
                                                .build(w, c)
                                            })
                                            .on_mouse_down(MouseButton::Left, |_, _, c| {
                                                c.stop_propagation()
                                            })
                                            .on_click(cx.listener(|s, _, _, c| {
                                                c.stop_propagation();
                                                s.close_folder(c);
                                            }))
                                            .child(icon("close").with_size(px(11.))),
                                    ),
                            )
                        }),
                ),
            );
            let mut folder_body = div().w_full().flex().flex_col();
            if self.loading {
                folder_body = folder_body.child(div().pl(px(20.)).pr(px(10.)).py(px(6.)).child(
                    UiLoading::inline(crate::i18n::t(self.prefs.language).loading_folder, p),
                ));
            } else if self.files.is_empty() {
                let t = crate::i18n::t(self.prefs.language);
                folder_body = folder_body.child(
                    div()
                        .w_full()
                        .pl(px(27.))
                        .pr(px(10.))
                        .py(px(6.))
                        .text_size(px(11.5))
                        .text_color(rgb(p.muted))
                        .child(t.folder_empty_md),
                );
            }
            const TREE_NESTED_BASE_PL: f32 = 22.0;
            const TREE_FLAT_BASE_PL: f32 = 27.0;
            const TREE_DEPTH_STEP: f32 = 16.0;
            let has_subfolders = self.files.iter().any(|f| f.directory);
            let base_pl = if has_subfolders {
                TREE_NESTED_BASE_PL
            } else {
                TREE_FLAT_BASE_PL
            };
            let depth_step = TREE_DEPTH_STEP;
            let mut visible_pos = 0usize;
            let tree_children = if query.is_empty() {
                self.build_folder_tree_nodes(
                    0..self.files.len(),
                    false,
                    &mut visible_pos,
                    has_subfolders,
                    base_pl,
                    depth_step,
                    active_path_key.as_deref(),
                    inactive_label_fg,
                    ui,
                    p,
                    cx,
                )
            } else {
                let mut filtered = Vec::new();
                for (index, file) in self.files.iter().enumerate() {
                    let rel = self
                        .folder
                        .as_ref()
                        .and_then(|root| file.path.strip_prefix(root).ok())
                        .unwrap_or(&file.path);
                    if !rel.to_string_lossy().to_lowercase().contains(&query) {
                        continue;
                    }
                    let cur_vis_pos = visible_pos;
                    visible_pos += 1;
                    filtered.push(
                        self.render_folder_tree_row(
                            index,
                            Some(cur_vis_pos),
                            has_subfolders,
                            false,
                            base_pl,
                            depth_step,
                            active_path_key.as_deref(),
                            inactive_label_fg,
                            ui,
                            p,
                            cx,
                        )
                        .into_any_element(),
                    );
                }
                filtered
            };
            let tree_list = div()
                .id("sidebar-folder-tree")
                .role(Role::Tree)
                .aria_label(crate::i18n::t(self.prefs.language).folder_tree_aria)
                .w_full()
                .flex()
                .flex_col()
                .gap(px(2.))
                .children(tree_children);
            folder_body = folder_body.child(tree_list);
            if self.files.len() >= 2000 {
                folder_body = folder_body.child(
                    div()
                        .px(px(14.))
                        .py(px(6.))
                        .text_size(px(11.))
                        .text_color(rgb(p.muted))
                        .child(crate::i18n::t(self.prefs.language).folder_truncated_hint),
                );
            }
            entries = entries.child(
                Collapsible::new()
                    .w_full()
                    .open(!self.sec_folder_collapsed)
                    .motion_id("sec-folder-reveal")
                    .content(folder_body),
            );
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
        let has_recent_section = !recent_unopened.is_empty();
        if has_recent_section {
            let clear_recent_tip = crate::i18n::t(self.prefs.language).clear_recent_history;
            if show_open_section || show_folder_section {
                entries = entries.child(section_divider(p));
            }
            entries = entries.child(
                div().h(px(26.)).px(px(4.)).flex().items_center().child(
                    div()
                        .id("sec-recent-toggle")
                        .group("sec-recent-hdr")
                        .relative()
                        .w_full()
                        .h(px(24.))
                        .px(px(4.))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .text_size(px(ui - 1.5))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(Hsla {
                            a: 0.76,
                            ..rgb(p.muted).into()
                        })
                        .hover(move |s| s.bg(rgb(p.hover)))
                        .on_click(cx.listener(|s, _, _, c| {
                            s.sec_recent_collapsed = !s.sec_recent_collapsed;
                            c.notify();
                        }))
                        .child(
                            div()
                                .size(px(14.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(SpringChevron::new(
                                    "sec-recent-chev",
                                    !self.sec_recent_collapsed,
                                    px(12.),
                                )),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .child(crate::i18n::t(self.prefs.language).sidebar_recent),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(ui - 2.5))
                                .text_color(rgb(p.muted))
                                .child(format!("{}", recent_unopened.len())),
                        )
                        .child(
                            div()
                                .id("clear-recent-history")
                                .absolute()
                                .right(px(2.))
                                .size(px(20.))
                                .rounded(px(5.))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(p.muted))
                                .opacity(0.)
                                .group_hover("sec-recent-hdr", |s| s.opacity(1.))
                                .hover(move |s| s.bg(rgb(p.pressed)).text_color(rgb(p.ink)))
                                .tooltip(move |w, c| {
                                    gpui_kit::component::tooltip::Tooltip::new(clear_recent_tip)
                                        .build(w, c)
                                })
                                .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                                .on_click(cx.listener(|s, _, _, c| {
                                    c.stop_propagation();
                                    s.clear_recent(c);
                                }))
                                .child(icon("trash").with_size(px(12.))),
                        ),
                ),
            );
            let mut recent_list = div().w_full().flex().flex_col().gap(px(2.));
            let t = crate::i18n::t(self.prefs.language);
            let rm_tip = t.remove_recent_item;
            let now_unix = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
                .and_then(|d| i64::try_from(d.as_secs()).ok())
                .unwrap_or(0);
            for (r_idx, raw_path) in recent_unopened.into_iter().enumerate() {
                let pb = std::path::PathBuf::from(&raw_path);
                let rm_pb = pb.clone();
                let raw_name = pb
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| raw_path.clone());
                let label = display_note_name(&raw_name, self.prefs.hide_md_ext);
                let viewed_at = self.recent_viewed_at(&raw_path);
                let rel_time = viewed_at
                    .filter(|_| now_unix > 0)
                    .map(|ts| t.recent_relative_time(ts, now_unix));
                let row_tip =
                    t.recent_viewed_tooltip(&crate::storage::display_path(&pb), viewed_at);
                let has_time = rel_time.is_some();
                let grp: SharedString = format!("sidebar-recent-grp-{r_idx}").into();
                let time_grp = grp.clone();
                recent_list = recent_list.child(
                    div()
                        .group(grp.clone())
                        .relative()
                        .w_full()
                        .flex()
                        .items_center()
                        .child(
                            Button::new(("sidebar-recent", r_idx))
                                .ghost()
                                .cursor_pointer()
                                .h(px(27.))
                                .w_full()
                                .pl(px(27.))
                                .pr(if has_time { px(8.) } else { px(26.) })
                                .rounded(px(6.5))
                                .justify_start()
                                .text_color(rgb(p.muted))
                                .accessibility_label(raw_name.clone())
                                .tooltip(row_tip)
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(7.))
                                        .text_size(px(ui - 0.5))
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(rgb(p.muted))
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_color(rgb(p.muted))
                                                .child(icon("file").with_size(px(13.5))),
                                        )
                                        .child(
                                            div().flex_1().min_w_0().text_ellipsis().child(label),
                                        )
                                        .when_some(rel_time, |d, rt| {
                                            d.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .min_w(px(20.))
                                                    .text_right()
                                                    .text_size(px(10.5))
                                                    .text_color(rgb(p.muted))
                                                    .group_hover(time_grp, |s| s.opacity(0.))
                                                    .child(rt),
                                            )
                                        }),
                                )
                                .on_click(cx.listener(move |s, _, w, c| {
                                    s.open_path(pb.clone(), w, c);
                                })),
                        )
                        .child(
                            div()
                                .id(("sidebar-recent-rm", r_idx))
                                .absolute()
                                .right(px(4.))
                                .size(px(20.))
                                .rounded(px(5.))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(p.muted))
                                .opacity(0.)
                                .group_hover(grp, |s| s.opacity(1.))
                                .hover(move |s| s.bg(rgb(p.pressed)).text_color(rgb(p.ink)))
                                .tooltip(move |w, c| {
                                    gpui_kit::component::tooltip::Tooltip::new(rm_tip).build(w, c)
                                })
                                .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                                .on_click(cx.listener(move |s, _, _, c| {
                                    c.stop_propagation();
                                    s.forget_recent(&rm_pb, c);
                                }))
                                .child(icon("close").with_size(px(11.))),
                        ),
                );
            }
            entries = entries.child(
                Collapsible::new()
                    .w_full()
                    .open(!self.sec_recent_collapsed)
                    .motion_id("sec-recent-reveal")
                    .content(recent_list),
            );
        }
        let has_non_folder_entries = show_open_section || has_recent_section;
        let merged_toc = self.prefs.toc_in_sidebar;
        let show_outline_tab = merged_toc && self.outline;
        let sb_t = crate::i18n::t(self.prefs.language);

        let sidebar_body: AnyElement = if show_outline_tab {
            let (headings, active_heading) = self.toc_headings(cx);
            if headings.is_empty() {
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px(px(16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(ui - 1.))
                    .text_color(rgb(p.muted))
                    .child(sb_t.status_toc_needs_heading)
                    .into_any_element()
            } else {
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px(px(2.))
                    .pt(px(2.))
                    .flex()
                    .flex_col()
                    .child(self.toc_tree_list(&headings, active_heading, p, false, cx))
                    .into_any_element()
            }
        } else if show_folder_section {
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .track_focus(&self.file_tree_focus)
                .on_key_down(cx.listener(Self::handle_file_tree_key))
                .child(entries)
                .vertical_scrollbar(&self.sidebar_scroll)
                .into_any_element()
        } else {
            let t = crate::i18n::t(self.prefs.language);
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .track_focus(&self.file_tree_focus)
                .on_key_down(cx.listener(Self::handle_file_tree_key))
                .when(has_non_folder_entries, |d| {
                    d.child(
                        div()
                            .relative()
                            .w_full()
                            .max_h(relative(0.65))
                            .min_h_0()
                            .child(entries)
                            .vertical_scrollbar(&self.sidebar_scroll),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_h(px(96.))
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            crate::desktop::ui::UiButton::new(
                                "sidebar-empty-open-folder",
                                t.prompt_open_folder,
                                p,
                            )
                            .tone(crate::desktop::ui::ButtonTone::Primary)
                            .on_click(cx.listener(|s, _, w, c| s.prompt_open(true, w, c))),
                        ),
                )
                .into_any_element()
        };

        div()
            .w(px((sidebar_inner_w - 1.).max(180.)))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(rgb(p.rail))
            .when(merged_toc, |d| {
                let files_active = !show_outline_tab;
                let outline_active = show_outline_tab;
                d.child(
                    div().px(px(6.)).pt(px(6.)).pb(px(2.)).child(
                        div()
                            .id("sidebar-tab-list")
                            .role(Role::TabList)
                            .w_full()
                            .h(px(30.))
                            .p(px(2.))
                            .rounded(px(8.))
                            .bg(Hsla {
                                a: if p.dark { 0.55 } else { 0.72 },
                                ..rgb(p.hover).into()
                            })
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .child(
                                div()
                                    .id("sidebar-tab-files")
                                    .role(Role::Tab)
                                    .aria_selected(files_active)
                                    .flex_1()
                                    .h_full()
                                    .rounded(px(6.))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(5.))
                                    .text_size(px(ui - 1.))
                                    .font_weight(if files_active {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(rgb(if files_active { p.ink } else { p.muted }))
                                    .when(files_active, |b| b.bg(rgb(p.paper)).shadow_xs())
                                    .when(!files_active, |b| {
                                        b.hover(move |s| s.text_color(rgb(p.ink)))
                                    })
                                    .on_click(cx.listener(|s, _, _, c| {
                                        if s.outline {
                                            s.outline = false;
                                            s.session_changed();
                                            c.notify();
                                        }
                                    }))
                                    .child(icon("folder").with_size(px(12.5)))
                                    .child(sb_t.sidebar_tab_files),
                            )
                            .child(
                                div()
                                    .id("sidebar-tab-outline")
                                    .role(Role::Tab)
                                    .aria_selected(outline_active)
                                    .flex_1()
                                    .h_full()
                                    .rounded(px(6.))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(5.))
                                    .text_size(px(ui - 1.))
                                    .font_weight(if outline_active {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(rgb(if outline_active { p.ink } else { p.muted }))
                                    .when(outline_active, |b| b.bg(rgb(p.paper)).shadow_xs())
                                    .when(!outline_active, |b| {
                                        b.hover(move |s| s.text_color(rgb(p.ink)))
                                    })
                                    .on_click(cx.listener(|s, _, _, c| {
                                        if !s.outline {
                                            s.outline = true;
                                            s.session_changed();
                                            c.notify();
                                        }
                                    }))
                                    .child(icon("outline").with_size(px(12.5)))
                                    .child(sb_t.status_toc),
                            ),
                    ),
                )
            })
            .when(self.folder.is_some() && !show_outline_tab, |d| {
                d.child(
                    div().px(px(6.)).pt(px(6.)).pb(px(2.)).child(
                        UiTextField::new("folder-filter-field", &self.folder_filter, p)
                            .icon("search")
                            .height(30.)
                            .clearable(),
                    ),
                )
            })
            .child(sidebar_body)
            .child({
                let t = crate::i18n::t(self.prefs.language);
                let history_open = matches!(self.panel, Some(Panel::RecentFolders));
                let history_tip = t.recent_folders_tooltip;
                div()
                    .h(px(32.))
                    .flex_shrink_0()
                    .px(px(6.))
                    .border_t_1()
                    .border_color(Hsla {
                        a: 0.45,
                        ..rgb(p.edge).into()
                    })
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        Button::new("open-folder")
                            .ghost()
                            .cursor_pointer()
                            .h(px(24.))
                            .flex_1()
                            .min_w_0()
                            .px(px(8.))
                            .rounded(px(5.))
                            .justify_start()
                            .text_size(px(12.))
                            .text_color(rgb(p.muted))
                            .row(
                                "folder",
                                if self.folder.is_some() {
                                    t.change_folder
                                } else {
                                    t.open_folder_ellipsis
                                },
                            )
                            .on_click(cx.listener(|s, _, w, c| s.prompt_open(true, w, c))),
                    )
                    .child(
                        Button::new("open-folder-history")
                            .ghost()
                            .size(px(24.))
                            .flex_shrink_0()
                            .rounded(px(5.))
                            .selected(history_open)
                            .text_color(rgb(if history_open { p.accent } else { p.muted }))
                            .when(history_open, |b| {
                                b.bg(p.accent_soft(if p.dark { 0.18 } else { 0.10 }))
                            })
                            .accessibility_label(history_tip)
                            .tooltip(history_tip)
                            .child(icon("history").with_size(px(14.)))
                            .on_click(cx.listener(|s, _, w, c| {
                                if matches!(s.panel, Some(Panel::RecentFolders)) {
                                    s.dismiss(w, c);
                                } else {
                                    s.show_panel(Panel::RecentFolders, w, c);
                                }
                            })),
                    )
            })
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
                    platform::labeled_shortcut(crate::i18n::t(self.prefs.language).fmt_bold, "B"),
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
                    platform::labeled_shortcut(crate::i18n::t(self.prefs.language).fmt_italic, "I"),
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
                    platform::labeled_shift_shortcut(
                        crate::i18n::t(self.prefs.language).fmt_strike,
                        "X",
                    ),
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
                    platform::labeled_shortcut(
                        crate::i18n::t(self.prefs.language).fmt_inline_code,
                        "E",
                    ),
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
                button(
                    "insert-format",
                    "plus",
                    crate::i18n::t(self.prefs.language).fmt_insert_block,
                    p,
                    cx,
                )
                .quiet()
                .disabled(readonly)
                .on_click(cx.listener(|s, _, w, c| s.show_panel(Panel::Format, w, c))),
            )
            .child(
                button(
                    "edit-link",
                    "link",
                    platform::labeled_shortcut(
                        crate::i18n::t(self.prefs.language).fmt_edit_link,
                        "K",
                    ),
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
                    platform::labeled_shortcut(
                        crate::i18n::t(self.prefs.language).fmt_save_doc,
                        "S",
                    ),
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
        _wide_canvas: bool,
        _has_headings: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.p();
        let ui = f32::from(self.prefs.ui_scale);
        let Some(tab) = self.active_tab() else {
            let Some(status) = self.session_error.clone().or(self.notice.clone()) else {
                return Empty.into_any_element();
            };
            return div()
                .id("footer")
                .h(px(32.))
                .w_full()
                .flex_shrink_0()
                .bg(rgb(p.paper))
                .border_t_1()
                .border_color(Hsla {
                    a: 0.45,
                    ..rgb(p.edge).into()
                })
                .px(px(14.))
                .flex()
                .items_center()
                .text_size(px(ui - 1.5))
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
        let (stats, has_crlf) = writer.document_stats_and_crlf();
        let t = crate::i18n::t(self.prefs.language);
        let words_label = t.words_count(stats.words, stats.cjk_chars == 0 && stats.latin_words > 0);

        // Structured 2-column stat rows (never wraps awkwardly or collides with divider).
        let is_zh = matches!(
            self.prefs.language,
            crate::preferences::UiLanguage::ZhCn | crate::preferences::UiLanguage::ZhTw
        );
        let mut stat_rows: Vec<(String, String)> = Vec::new();
        if stats.words == 0 {
            stat_rows.push((t.status_blank_doc.to_owned(), "0".to_owned()));
        } else {
            stat_rows.push((
                if is_zh { "字数" } else { "Words" }.to_owned(),
                words_label.clone(),
            ));
            if stats.cjk_chars > 0 && stats.latin_words > 0 {
                stat_rows.push((
                    if is_zh {
                        "中文 / 英文"
                    } else {
                        "CJK / Latin"
                    }
                    .to_owned(),
                    format!("{} / {}", stats.cjk_chars, stats.latin_words),
                ));
            }
            stat_rows.push((
                if is_zh {
                    "字符（非空）"
                } else {
                    "Characters"
                }
                .to_owned(),
                stats.chars_no_space.to_string(),
            ));
            stat_rows.push((
                if is_zh { "预计阅读" } else { "Reading" }.to_owned(),
                t.read_minutes_short(stats.read_minutes),
            ));
        }

        // Build structured document metadata rows for the hover card
        let mut meta_rows: Vec<(String, String)> = Vec::new();
        if let Some(ref file) = tab.file {
            if let Some(created) = file.created {
                meta_rows.push((
                    t.doc_info_created.to_owned(),
                    crate::storage::format_timestamp(created),
                ));
            }
            if let Some(modified) = file.modified {
                meta_rows.push((
                    t.doc_info_modified.to_owned(),
                    crate::storage::format_timestamp(modified),
                ));
            }
            let eol = if has_crlf { "CRLF" } else { "LF" };
            meta_rows.push((
                t.doc_info_size.to_owned(),
                format!(
                    "{} · {eol}",
                    crate::updater::format_bytes(source.len() as u64)
                ),
            ));
            meta_rows.push((
                if is_zh { "文件编码" } else { "Encoding" }.to_owned(),
                file.encoding.label().to_owned(),
            ));
        }

        // Only surface status text when noteworthy (unsaved / saving / conflict / error / ephemeral).
        let quiet_status: Option<String> = self
            .session_error
            .clone()
            .or(self.notice.clone())
            .or_else(|| {
                if tab.saving {
                    Some(t.status_saving.into())
                } else if tab.conflict {
                    Some(t.status_conflict_save_copy.into())
                } else if dirty {
                    Some(if tab.recovered {
                        t.status_recovered_draft.into()
                    } else if self.session_saved == self.session_generation && !self.ephemeral {
                        t.status_draft_backed_up.into()
                    } else {
                        t.status_unsaved.into()
                    })
                } else if self.ephemeral {
                    Some(t.status_sample_memory.into())
                } else {
                    None
                }
            });

        let mut safe_head = head.min(source.len());
        while safe_head > 0 && !source.is_char_boundary(safe_head) {
            safe_head -= 1;
        }
        let line = source[..safe_head].bytes().filter(|&b| b == b'\n').count() + 1;

        let mindmap_active = self.mindmap_open;
        let visual_active = !mindmap_active && !source_mode;
        let source_active = !mindmap_active && source_mode;
        let (visual_label, visual_tip, mm_label, mm_tip) = match self.prefs.language {
            crate::preferences::UiLanguage::ZhCn => (
                if read_only { "阅读" } else { "编辑" },
                if read_only {
                    "阅读视图"
                } else {
                    "可视化编辑视图"
                },
                "导图",
                "思维导图视图 (Markmap)",
            ),
            crate::preferences::UiLanguage::ZhTw => (
                if read_only { "閱讀" } else { "編輯" },
                if read_only {
                    "閱讀檢視"
                } else {
                    "視覺化編輯檢視"
                },
                "心智圖",
                "心智圖檢視 (Markmap)",
            ),
            crate::preferences::UiLanguage::Ja => (
                if read_only { "閲覧" } else { "編集" },
                if read_only {
                    "閲覧モード"
                } else {
                    "ビジュアル編集"
                },
                "マップ",
                "マインドマップ表示 (Markmap)",
            ),
            crate::preferences::UiLanguage::Ko => (
                if read_only { "읽기" } else { "편집" },
                if read_only {
                    "읽기 보기"
                } else {
                    "시각적 편집 보기"
                },
                "맵",
                "마인드맵 보기 (Markmap)",
            ),
            crate::preferences::UiLanguage::En => (
                if read_only { "Read" } else { "Editor" },
                if read_only {
                    "Reading View"
                } else {
                    "Visual Editor"
                },
                "Mindmap",
                "Mindmap View (Markmap)",
            ),
        };
        let sep = || {
            div()
                .text_color(Hsla {
                    a: 0.38,
                    ..rgb(p.muted).into()
                })
                .child("·")
        };

        let fp = p.floating();

        div()
            .h(px(32.))
            .flex_shrink_0()
            .px(px(12.))
            .flex()
            .items_center()
            .bg(rgb(p.paper))
            .border_t_1()
            .border_color(Hsla {
                a: 0.45 * chrome_opacity,
                ..rgb(p.edge).into()
            })
            .text_size(px(ui - 1.5))
            .text_color(rgb(p.muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .opacity(chrome_opacity)
                    // ── Left: closed-loop 3-state view switcher (Editor / Mindmap / Source) ──
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .child(
                                Button::new("footer-visual")
                                    .ghost()
                                    .cursor_pointer()
                                    .h(px(24.))
                                    .px(px(7.))
                                    .rounded(px(5.))
                                    .text_size(px(ui - 1.5))
                                    .text_color(rgb(if visual_active { p.accent } else { p.muted }))
                                    .when(visual_active, |b| {
                                        b.bg(p.accent_soft(if p.dark { 0.20 } else { 0.11 }))
                                    })
                                    .tooltip(visual_tip)
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.))
                                            .child(
                                                icon(if read_only { "read" } else { "edit" })
                                                    .with_size(px(12.5)),
                                            )
                                            .child(visual_label),
                                    )
                                    .on_click(cx.listener(move |s, _, w, c| {
                                        s.mindmap_open = false;
                                        s.set_mode(false, read_only, w, c);
                                    })),
                            )
                            .child(
                                Button::new("footer-markmap")
                                    .ghost()
                                    .cursor_pointer()
                                    .h(px(24.))
                                    .px(px(7.))
                                    .rounded(px(5.))
                                    .text_size(px(ui - 1.5))
                                    .text_color(rgb(if mindmap_active {
                                        p.accent
                                    } else {
                                        p.muted
                                    }))
                                    .when(mindmap_active, |b| {
                                        b.bg(p.accent_soft(if p.dark { 0.20 } else { 0.11 }))
                                    })
                                    .tooltip(mm_tip)
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.))
                                            .child(icon("diagram").with_size(px(12.5)))
                                            .child(mm_label),
                                    )
                                    .on_click(cx.listener(|s, _, w, c| {
                                        if !s.mindmap_open {
                                            s.toggle_mindmap_view(w, c);
                                        }
                                    })),
                            )
                            .when(!read_only, |d| {
                                d.child(
                                    Button::new("footer-source")
                                        .ghost()
                                        .cursor_pointer()
                                        .h(px(24.))
                                        .px(px(7.))
                                        .rounded(px(5.))
                                        .text_size(px(ui - 1.5))
                                        .text_color(rgb(if source_active {
                                            p.accent
                                        } else {
                                            p.muted
                                        }))
                                        .when(source_active, |b| {
                                            b.bg(p.accent_soft(if p.dark { 0.20 } else { 0.11 }))
                                        })
                                        .tooltip(platform::labeled_shift_shortcut(
                                            t.status_source_tooltip,
                                            "M",
                                        ))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(4.))
                                                .child(icon("code").with_size(px(12.5)))
                                                .child(t.status_source_short),
                                        )
                                        .on_click(cx.listener(|s, _, w, c| {
                                            s.mindmap_open = false;
                                            s.set_mode(true, false, w, c);
                                        })),
                                )
                            }),
                    )
                    .child(div().flex_1())
                    // ── Right: quiet status (only when noteworthy) · words (+ doc info hover) · line (source mode only) ──
                    .when_some(quiet_status, |d, msg| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .when(dirty || self.session_error.is_some() || tab.conflict, |d| {
                                    d.child(div().size(px(5.)).rounded_full().bg(rgb(p.accent)))
                                })
                                .child(msg),
                        )
                        .child(sep())
                    })
                    .child(
                        div()
                            .id("footer-word-stats")
                            .h(px(22.))
                            .px(px(7.))
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .hover(move |s| {
                                s.bg(Hsla {
                                    a: if p.dark { 0.10 } else { 0.05 },
                                    ..rgb(p.ink).into()
                                })
                            })
                            .tooltip(move |_, cx| {
                                let stat_rows = stat_rows.clone();
                                let meta_rows = meta_rows.clone();
                                cx.new(move |_| DocInfoTooltip {
                                    stat_rows,
                                    meta_rows,
                                    palette: fp,
                                })
                                .into()
                            })
                            .child(words_label),
                    )
                    .when(source_mode && !read_only, |d| {
                        d.child(sep()).child(
                            div()
                                .px(px(4.))
                                .text_color(rgb(p.muted))
                                .child(t.line_number(line)),
                        )
                    })
                    .child(sep())
                    .child({
                        let shortcuts_open = matches!(self.panel, Some(Panel::ShortcutsHelp));
                        let tip = format!("{} ({})", t.sc_sheet_title(), platform::shortcut("/"));
                        div()
                            .id("footer-shortcuts-btn")
                            .role(Role::Button)
                            .aria_label(t.sc_sheet_title())
                            .size(px(22.))
                            .rounded(px(5.))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(if shortcuts_open {
                                rgb(p.accent)
                            } else {
                                rgb(p.muted)
                            })
                            .when(shortcuts_open, |d| {
                                d.bg(p.accent_soft(if p.dark { 0.18 } else { 0.11 }))
                            })
                            .hover(move |s| {
                                s.bg(Hsla {
                                    a: if p.dark { 0.10 } else { 0.05 },
                                    ..rgb(p.ink).into()
                                })
                                .text_color(rgb(p.ink))
                            })
                            .tooltip(move |w, c| {
                                gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, c)
                            })
                            .child(icon("keyboard").with_size(px(14.)))
                            .on_click(cx.listener(|s, _, w, c| {
                                if matches!(s.panel, Some(Panel::ShortcutsHelp)) {
                                    s.dismiss(w, c);
                                } else {
                                    s.show_panel(Panel::ShortcutsHelp, w, c);
                                }
                            }))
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
                                    .child(crate::i18n::t(self.prefs.language).empty_tagline),
                            ),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(section_header(
                        crate::i18n::t(self.prefs.language).empty_start_writing,
                    ))
                    .child(
                        action_row(
                            "empty-new-doc",
                            "plus",
                            crate::i18n::t(self.prefs.language).new_document,
                            platform::shortcut("N"),
                        )
                        .on_click(cx.listener(|s, _, w, c| s.new_document(w, c))),
                    )
                    .child(
                        action_row(
                            "empty-open-doc",
                            "file",
                            crate::i18n::t(self.prefs.language).empty_open_file,
                            platform::shortcut("O"),
                        )
                        .on_click(cx.listener(|s, _, w, c| s.prompt_open(false, w, c))),
                    )
                    .child(
                        action_row(
                            "empty-open-folder",
                            "folder",
                            crate::i18n::t(self.prefs.language).open_folder_ellipsis,
                            String::new(),
                        )
                        .on_click(cx.listener(|s, _, w, c| s.prompt_open(true, w, c))),
                    )
                    .child(
                        action_row(
                            "empty-palette",
                            "menu",
                            crate::i18n::t(self.prefs.language).empty_open_command_palette,
                            platform::shortcut("P"),
                        )
                        .on_click(cx.listener(|s, _, w, c| s.open_command_palette(w, c))),
                    )
                    .child(
                        action_row(
                            "empty-search",
                            "search",
                            crate::i18n::t(self.prefs.language).empty_fulltext_search,
                            platform::shortcut("Shift+F"),
                        )
                        .on_click(cx.listener(|s, _, w, c| s.open_folder_search(w, c))),
                    ),
            );

        if self.prefs.show_recent_docs && !self.recent.is_empty() {
            let mut recent_list =
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(section_header(
                        crate::i18n::t(self.prefs.language).recent_opened,
                    ));
            let t = crate::i18n::t(self.prefs.language);
            let rm_tip = t.remove_recent_item;
            let now_unix = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
                .and_then(|d| i64::try_from(d.as_secs()).ok())
                .unwrap_or(0);
            let visible_recent: Vec<&String> = self.recent.iter().take(5).collect();
            let any_has_time = now_unix > 0
                && visible_recent
                    .iter()
                    .any(|raw| self.recent_viewed_at(raw).is_some());
            for (idx, raw) in visible_recent.into_iter().enumerate() {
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
                let viewed_at = self.recent_viewed_at(raw);
                let rel_time = viewed_at
                    .filter(|_| now_unix > 0)
                    .map(|ts| t.recent_relative_time(ts, now_unix));
                let row_tip =
                    t.recent_viewed_tooltip(&crate::storage::display_path(&path), viewed_at);
                let open_path = path.clone();
                let rm_path = path.clone();
                let grp: SharedString = format!("empty-recent-grp-{idx}").into();
                let meta_grp = grp.clone();
                let show_meta = !parent_hint.is_empty() || any_has_time;
                recent_list = recent_list.child(
                    div()
                        .id(("empty-recent", idx))
                        .group(grp.clone())
                        .relative()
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
                        .tooltip(move |w, c| {
                            gpui_kit::component::tooltip::Tooltip::new(row_tip.clone()).build(w, c)
                        })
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
                        .when(show_meta, |d| {
                            d.child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(12.))
                                    .group_hover(meta_grp, |s| s.opacity(0.))
                                    .when(!parent_hint.is_empty(), |row| {
                                        row.child(
                                            div()
                                                .text_size(px(12.))
                                                .text_color(rgb(p.muted))
                                                .child(parent_hint),
                                        )
                                    })
                                    .when(any_has_time, |row| {
                                        row.child(
                                            div()
                                                .w(px(50.))
                                                .text_right()
                                                .text_size(px(11.5))
                                                .text_color(rgb(p.muted))
                                                .opacity(0.75)
                                                .child(rel_time.unwrap_or_default()),
                                        )
                                    }),
                            )
                        })
                        .child(
                            div()
                                .id(("empty-recent-rm", idx))
                                .absolute()
                                .right(px(6.))
                                .size(px(22.))
                                .rounded(px(5.))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(p.muted))
                                .opacity(0.)
                                .group_hover(grp, |s| s.opacity(1.))
                                .hover(move |s| s.bg(rgb(p.pressed)).text_color(rgb(p.ink)))
                                .tooltip(move |w, c| {
                                    gpui_kit::component::tooltip::Tooltip::new(rm_tip).build(w, c)
                                })
                                .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                                .on_click(cx.listener(move |s, _, _, c| {
                                    c.stop_propagation();
                                    s.forget_recent(&rm_path, c);
                                }))
                                .child(icon("close").with_size(px(11.5))),
                        ),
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

    fn external_change_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        use super::ui::{ButtonScale, ButtonTone, UiButton};
        let tab = self.active_tab()?;
        if tab.file.is_none() || tab.external_disk_change.is_none() {
            return None;
        }
        let tab_id = tab.id;
        let name = display_note_name(&tab.name, self.prefs.hide_md_ext);
        let dirty = tab.dirty(cx);
        let p = self.p();
        let ui = f32::from(self.prefs.ui_scale);
        let t = crate::i18n::t(self.prefs.language);
        let msg = t.external_banner_message(&name, dirty);

        Some(
            div()
                .id("external-change-banner")
                .w_full()
                .flex_shrink_0()
                .px(px(16.))
                .py(px(7.))
                .bg(p.accent_soft(if p.dark { 0.14 } else { 0.08 }))
                .border_b_1()
                .border_color(p.accent_soft(if p.dark { 0.32 } else { 0.22 }))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(rgb(p.accent))
                                .child(icon("refresh").with_size(px(14.))),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(ui - 0.5))
                                .text_color(rgb(p.ink))
                                .text_ellipsis()
                                .child(msg),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            UiButton::new("ext-banner-reload", t.external_banner_reload(), p)
                                .tone(ButtonTone::Primary)
                                .scale(ButtonScale::Sm)
                                .on_click(cx.listener(move |s, _, w, c| {
                                    s.request_reload(tab_id, w, c);
                                })),
                        )
                        .when(dirty, |d| {
                            d.child(
                                UiButton::new(
                                    "ext-banner-save-copy",
                                    t.external_banner_save_copy(),
                                    p,
                                )
                                .tone(ButtonTone::Secondary)
                                .scale(ButtonScale::Sm)
                                .on_click(cx.listener(
                                    |s, _, w, c| {
                                        s.save(true, None, w, c);
                                    },
                                )),
                            )
                        })
                        .child(
                            UiButton::new("ext-banner-keep", t.external_banner_keep_current(), p)
                                .tone(ButtonTone::Ghost)
                                .scale(ButtonScale::Sm)
                                .on_click(cx.listener(move |s, _, _, c| {
                                    s.keep_current_over_external(tab_id, c);
                                })),
                        ),
                )
                .into_any_element(),
        )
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
        if let Some(anim) = self.toc_scroll_anim {
            let now = cx.background_executor().now();
            let elapsed = now.saturating_duration_since(anim.started_at);
            let raw_t = if cx.reduce_motion() || anim.duration.is_zero() {
                1.0
            } else {
                (elapsed.as_secs_f32() / anim.duration.as_secs_f32()).clamp(0.0, 1.0)
            };
            // Quartic ease-out matching Writer's smooth heading jump
            let ease = 1.0 - (1.0 - raw_t).powi(4);
            let max_y = f32::from(self.toc_scroll.max_offset().y).abs();
            let target = if max_y > 0.0 {
                anim.target_y.clamp(0.0, max_y)
            } else {
                anim.target_y.max(0.0)
            };
            let y = (anim.start_y + (target - anim.start_y) * ease).max(0.0);
            let y = if max_y > 0.0 { y.min(max_y) } else { y };
            self.toc_scroll.set_offset(point(px(0.), px(-y)));
            if raw_t < 1.0 {
                window.request_animation_frame();
            } else {
                self.toc_scroll_anim = None;
            }
        }
        self.sync_window_title(window, cx);
        self.reconcile_ai_active_document(cx);
        let vp_w = f32::from(window.viewport_size().width);
        if (vp_w - self.last_viewport_w).abs() > 1.0 {
            self.last_viewport_w = vp_w;
            if !self.tabs.is_empty() {
                self.tab_scroll.scroll_to_item(self.active);
            }
        }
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
        let viewport_w = f32::from(viewport.width);
        let sidebar_min_w = f32::from(crate::preferences::SIDEBAR_WIDTH_MIN);
        let sidebar_max_w = (viewport_w - 420.0)
            .min(f32::from(crate::preferences::SIDEBAR_WIDTH_MAX))
            .max(sidebar_min_w);
        let sidebar_inner_w = self.sidebar_width.clamp(sidebar_min_w, sidebar_max_w);

        // Estimate right-side docked drawer footprint first so we can decide whether
        // the left file sidebar should float as an overlay instead of crushing the prose.
        let right_drawer_est = if self.focus_mode {
            0.0_f32
        } else if self.ai_drawer_open && self.prefs.ai.enabled {
            let ai_w = self.ai_drawer_width.clamp(
                super::ai_drawer::AI_DRAWER_WIDTH_MIN,
                super::ai_drawer::AI_DRAWER_WIDTH_MAX,
            );
            let rev_w = if self.ai_review_pane.is_some() {
                super::ai_drawer::AI_REVIEW_WIDTH_DEFAULT
            } else {
                0.0
            };
            ai_w + rev_w
        } else if self.graph_open && !self.graph_expanded {
            self.graph_drawer_width
                .clamp(320.0, (viewport_w * 0.46).clamp(320.0, 820.0))
        } else {
            0.0
        };

        // Prose-first responsive rule: guarantee >= 600px for the document column.
        // Whenever docking the sidebar would squeeze the prose below 600px (or on narrow
        // windows < 860px), automatically float the sidebar as a clean overlay drawer.
        const MIN_PROSE_W: f32 = 600.0;
        let sidebar_floating = viewport_w < 860.0
            || (right_drawer_est > 0.5
                && (viewport_w - sidebar_inner_w - right_drawer_est) < MIN_PROSE_W);

        let sidebar_dock_target = if self.sidebar && !self.focus_mode && !sidebar_floating {
            sidebar_inner_w
        } else {
            0.0_f32
        };
        let sidebar_float_target = if self.sidebar && !self.focus_mode && sidebar_floating {
            sidebar_inner_w
        } else {
            0.0_f32
        };
        let sidebar_w = if cx.reduce_motion() || self.sidebar_resizing {
            sidebar_dock_target
        } else {
            gpui_kit::base::spring(
                ElementId::from("sidebar-slide-w"),
                sidebar_dock_target,
                cx.theme().motion_tokens().spring_move,
                window,
                cx,
            )
            .max(0.0)
        };
        let sidebar_float_w = if cx.reduce_motion() {
            sidebar_float_target
        } else {
            gpui_kit::base::spring(
                ElementId::from("sidebar-float-w"),
                sidebar_float_target,
                cx.theme().motion_tokens().spring_move,
                window,
                cx,
            )
            .max(0.0)
        };
        let is_preview = writer.as_ref().is_some_and(|w| w.read(cx).read_only);
        let (toc_headings, active_heading) = self.toc_headings(cx);
        let has_headings = !toc_headings.is_empty();
        let ai_drawer_max_w = (viewport_w - sidebar_w - 520.0).clamp(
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
        let ai_drawer_w = if cx.reduce_motion() || self.ai_drawer_resizing {
            ai_drawer_target
        } else {
            gpui_kit::base::spring(
                ElementId::from("ai-drawer-slide-w"),
                ai_drawer_target,
                cx.theme().motion_tokens().spring_move,
                window,
                cx,
            )
            .max(0.0)
        };
        let graph_min_w = 320.0_f32;
        let avail_main_w = (viewport_w - sidebar_w).max(graph_min_w);
        let graph_full_w = avail_main_w;
        // Protect prose width: docked graph drawer leaves at least 520px (and >= 54%)
        // for the editor on compact screens; below 700px total main width it expands cleanly.
        let graph_max_w = (avail_main_w - 520.0)
            .min(avail_main_w * 0.46)
            .min(820.0)
            .max(graph_min_w);
        let graph_dock_w = if avail_main_w < 700.0 {
            graph_full_w
        } else {
            self.graph_drawer_width.clamp(graph_min_w, graph_max_w)
        };
        let graph_drawer_target = if !self.graph_open || self.focus_mode {
            0.0_f32
        } else if self.graph_expanded {
            graph_full_w
        } else {
            graph_dock_w
        };
        let graph_drawer_w = if cx.reduce_motion() || self.graph_drawer_resizing {
            graph_drawer_target
        } else {
            gpui_kit::base::spring(
                ElementId::from("graph-drawer-slide-w"),
                graph_drawer_target,
                cx.theme().motion_tokens().spring_move,
                window,
                cx,
            )
            .clamp(0.0, graph_full_w)
            .round()
        };
        let ai_review_inner_w = (f32::from(viewport.width) - sidebar_w - ai_drawer_inner_w - 300.0)
            .clamp(320.0, super::ai_drawer::AI_REVIEW_WIDTH_DEFAULT);
        let ai_review_target = if self.ai_drawer_open
            && self.prefs.ai.enabled
            && !self.focus_mode
            && self.ai_review_pane.is_some()
        {
            ai_review_inner_w
        } else {
            0.0_f32
        };
        let ai_review_w = if cx.reduce_motion() {
            ai_review_target
        } else {
            gpui_kit::base::spring(
                ElementId::from("ai-review-slide-w"),
                ai_review_target,
                cx.theme().motion_tokens().spring_move,
                window,
                cx,
            )
            .max(0.0)
        };
        // Use target widths for TOC dock eligibility so TOC slides in lockstep on frame 0
        // with right-side drawers instead of causing a delayed mid-animation double bounce.
        let target_canvas_w = viewport_w
            - sidebar_dock_target
            - ai_drawer_target
            - ai_review_target
            - graph_drawer_target;
        let toc_min_w = f32::from(crate::preferences::TOC_WIDTH_MIN);
        let toc_max_w = f32::from(crate::preferences::TOC_WIDTH_MAX);
        let toc_inner_w = self.toc_width.clamp(toc_min_w, toc_max_w);
        let wide_canvas = target_canvas_w >= toc_inner_w + 620.0;
        let wide_toc_open = !self.prefs.toc_in_sidebar
            && !self.mindmap_open
            && has_headings
            && !self.focus_mode
            && wide_canvas
            && self.toc_pinned;
        let toc_dock_target = if wide_toc_open { toc_inner_w } else { 0.0_f32 };
        let toc_dock_w = if cx.reduce_motion() || self.toc_resizing {
            toc_dock_target
        } else {
            gpui_kit::base::spring(
                ElementId::from("toc-dock-w"),
                toc_dock_target,
                cx.theme().motion_tokens().spring_move,
                window,
                cx,
            )
            .max(0.0)
        };
        let peek_open = !self.prefs.toc_in_sidebar
            && !self.mindmap_open
            && has_headings
            && !self.focus_mode
            && !wide_toc_open
            && (self.toc_hover || self.toc_narrow_open);
        let motion_tok = cx.theme().motion_tokens().clone();
        let toc_peek = Presence::new("toc-peek", peek_open)
            .transition(
                Transition::new(if peek_open {
                    motion_tok.duration_normal
                } else {
                    motion_tok.duration_fast
                })
                .easing(if peek_open {
                    motion_tok.easing_enter
                } else {
                    motion_tok.easing_exit
                }),
            )
            .sample(window, cx);
        let quiet_active = self.prefs.auto_quiet_chrome
            && self.typing_quiet
            && !is_preview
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
            .when(
                self.sidebar_resizing
                    || self.ai_drawer_resizing
                    || self.graph_drawer_resizing
                    || self.toc_resizing,
                |d| d.cursor_col_resize(),
            )
            .on_mouse_move(cx.listener(|s, event: &MouseMoveEvent, w, c| {
                if s.toc_resizing {
                    if event.pressed_button != Some(MouseButton::Left) {
                        s.finish_toc_resize(c);
                        return;
                    }
                    if let Some((start_x, start_w)) = s.toc_resize_anchor {
                        let min_w = f32::from(crate::preferences::TOC_WIDTH_MIN);
                        let max_w = f32::from(crate::preferences::TOC_WIDTH_MAX);
                        let next = (start_w + (f32::from(event.position.x) - start_x))
                            .clamp(min_w, max_w)
                            .round();
                        if (next - s.toc_width).abs() >= 0.5 {
                            s.toc_width = next;
                            c.notify();
                        }
                    }
                    return;
                }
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
                if s.graph_drawer_resizing {
                    if event.pressed_button != Some(MouseButton::Left) {
                        s.graph_drawer_resizing = false;
                        s.graph_drawer_resize_anchor = None;
                        c.notify();
                        return;
                    }
                    if let Some((start_x, start_w)) = s.graph_drawer_resize_anchor {
                        let vw = f32::from(w.viewport_size().width);
                        let min_w = 320.0_f32;
                        let max_w = (vw - 520.0).min(vw * 0.46).min(820.0).max(min_w);
                        let next = (start_w - (f32::from(event.position.x) - start_x))
                            .clamp(min_w, max_w)
                            .round();
                        if (next - s.graph_drawer_width).abs() >= 0.5 {
                            s.graph_drawer_width = next;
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
                        let max_w = (f32::from(w.viewport_size().width) - 520.0)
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
                    // Clicking blank chrome outside the editor collapses any open raw block,
                    // dismisses active table focus, and cancels any active text/image selection.
                    if let Some(writer) = s.active_writer() {
                        writer.update(c, |writer, c| {
                            let mut changed = false;
                            if writer.selected_image.take().is_some() {
                                changed = true;
                            }
                            if writer.uses_prose_canvas() {
                                if !writer.prose.selection().empty() {
                                    let head = writer.prose.selection().head();
                                    writer.prose.set_text_selection(head, head);
                                    changed = true;
                                }
                                if writer.caret_placed
                                    && (writer.prose.in_raw_block() || writer.prose.in_table())
                                {
                                    writer.caret_placed = false;
                                    changed = true;
                                }
                            } else if !writer.editor.document.selection().range().is_empty() {
                                let head = writer.editor.document.selection().head;
                                let _ = writer
                                    .editor
                                    .select(crate::document::Selection { anchor: head, head });
                                changed = true;
                            }
                            if changed {
                                writer.dragging = false;
                                writer.drag_anchor = None;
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
                    s.finish_toc_resize(c);
                    s.finish_ai_drawer_resize(c);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|s, _, _, c| {
                    s.finish_sidebar_resize(c);
                    s.finish_toc_resize(c);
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
            .on_action(cx.listener(|s, _: &SaveAllDocuments, w, c| s.save_all(w, c)))
            .on_action(cx.listener(|s, _: &SaveAsDocument, w, c| s.save(true, None, w, c)))
            .on_action(cx.listener(|s, _: &CloseDocument, w, c| s.request_close(s.active, w, c)))
            .on_action(cx.listener(|s, _: &NextDocument, w, c| {
                if s.tabs.len() > 1 {
                    s.activate((s.active + 1) % s.tabs.len(), w, c);
                }
            }))
            .on_action(cx.listener(|s, _: &PreviousDocument, w, c| {
                if s.tabs.len() > 1 {
                    s.activate((s.active + s.tabs.len() - 1) % s.tabs.len(), w, c);
                }
            }))
            .on_action(cx.listener(|s, _: &Search, w, c| s.open_search(w, c)))
            .on_action(cx.listener(|s, _: &OpenReplace, w, c| s.open_replace(w, c)))
            .on_action(cx.listener(|s, _: &FolderSearch, w, c| s.open_folder_search(w, c)))
            .on_action(cx.listener(|s, _: &Appearance, w, c| {
                s.settings_tab = 0;
                s.show_panel(Panel::Appearance, w, c);
            }))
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
            .on_action(cx.listener(|s, _: &ExportPdf, w, c| {
                s.open_export_pdf(w, c);
            }))
            .on_action(cx.listener(|s, _: &ExportDocx, w, c| {
                s.export_docx(w, c);
            }))
            .on_action(cx.listener(|s, _: &ExportImage, w, c| {
                s.export_image(w, c);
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
            .on_action(cx.listener(|s, _: &UiScaleZoomReset, w, c| {
                s.reset_ui_scale(w, c);
            }))
            .on_action(cx.listener(|s, _: &ToggleShortcutsHelp, w, c| {
                if matches!(s.panel, Some(Panel::ShortcutsHelp)) {
                    s.dismiss(w, c);
                } else {
                    s.show_panel(Panel::ShortcutsHelp, w, c);
                }
            }))
            .on_action(cx.listener(|s, _: &ToggleSidebar, _, c| {
                s.sidebar = !s.sidebar;
                if s.sidebar && s.focus_mode {
                    s.focus_mode = false;
                    s.persist_preferences(c);
                }
                if !s.sidebar {
                    s.sidebar_resizing = false;
                    s.sidebar_resize_hover = false;
                    s.sidebar_resize_anchor = None;
                }
                c.notify();
            }))
            .on_action(cx.listener(|s, _: &ToggleFocusMode, w, c| s.toggle_focus_mode(w, c)))
            .on_action(cx.listener(|s, _: &ToggleAiDrawer, w, c| s.toggle_ai_drawer(w, c)))
            .on_action(cx.listener(|s, _: &Dismiss, w, c| s.dismiss(w, c)))
            .on_action(cx.listener(|s, _: &Quit, w, c| {
                s.request_app_quit(w, c);
            }))
            // Claim `Ctrl`+wheel (prose zoom) and `Ctrl+Alt`+wheel (interface scale)
            // in capture phase before any scroll container consumes the event.
            // Calls `entity.update(...)` directly so zoom works regardless of focus,
            // and accumulates `ScrollDelta::Pixels` (±40px/step) for trackpad support.
            .child({
                let weak = cx.entity().downgrade();
                let block_for_panel = has_panel;
                canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        if block_for_panel {
                            return;
                        }
                        let weak = weak.clone();
                        window.on_mouse_event(
                            move |ev: &ScrollEvent, phase, window, cx: &mut App| {
                                if phase != DispatchPhase::Capture || !ev.modifiers.secondary(cx) {
                                    return;
                                }
                                // Let the interactive Markmap canvas handle Ctrl/Cmd+Scroll zoom directly.
                                if weak.read_with(cx, |s, _| s.mindmap_open).unwrap_or(false) {
                                    return;
                                }
                                let is_ui_scale = ev.modifiers.alt;
                                let step: Option<f32> = match ev.delta {
                                    ScrollDelta::Lines(lines) => {
                                        if lines.y.is_finite() && lines.y != 0.0 {
                                            Some(if lines.y > 0.0 { 1.0 } else { -1.0 })
                                        } else {
                                            None
                                        }
                                    }
                                    ScrollDelta::Pixels(pixels) => {
                                        let dy = f32::from(pixels.y);
                                        if !dy.is_finite() || dy.abs() < 0.01 {
                                            None
                                        } else {
                                            const PIXEL_STEP_THRESHOLD: f32 = 40.0;
                                            let mut triggered = None;
                                            let _ = weak.update(cx, |s, _| {
                                                if s.wheel_zoom_accum != 0.0
                                                    && s.wheel_zoom_accum.signum() != dy.signum()
                                                {
                                                    s.wheel_zoom_accum = 0.0;
                                                }
                                                s.wheel_zoom_accum += dy;
                                                if s.wheel_zoom_accum.abs() >= PIXEL_STEP_THRESHOLD
                                                {
                                                    triggered = Some(if s.wheel_zoom_accum > 0.0 {
                                                        1.0
                                                    } else {
                                                        -1.0
                                                    });
                                                    s.wheel_zoom_accum = 0.0;
                                                }
                                            });
                                            triggered
                                        }
                                    }
                                };
                                cx.stop_propagation();
                                if let Some(delta) = step {
                                    let _ = weak.update(cx, |s, c| {
                                        if is_ui_scale {
                                            s.nudge_ui_scale(delta, window, c);
                                        } else {
                                            s.resize_prose(delta, c);
                                        }
                                    });
                                }
                            },
                        );
                    },
                )
            })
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
                    .when(graph_drawer_w < graph_full_w - 1.0, |d| {
                        // While the Graph drawer is expanding to fullscreen or docking back,
                        // keep the editor's inner layout width frozen inside an overflow-hidden
                        // clip so DirectWrite/CoreText never re-shapes the entire document into
                        // 1-char-wide lines at 60fps as the editor shrinks toward 0px.
                        let freeze_editor_for_expand =
                            self.graph_expanded || graph_drawer_w > graph_dock_w + 1.0;
                        let frozen_editor_w = (avail_main_w - graph_dock_w).max(520.0);
                        d.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .relative()
                                        .when(freeze_editor_for_expand, |d| {
                                            d.w(px(frozen_editor_w))
                                        })
                                        .when(!freeze_editor_for_expand, |d| d.w_full())
                                        .h_full()
                                        .flex()
                                        .flex_col()
                                        .bg(rgb(p.paper))
                            .when(self.show_toolbar && !self.focus_mode, |d| {
                                d.child(self.toolbar(cx))
                            })
                            .when_some(self.external_change_banner(cx), |d, banner| d.child(banner))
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
                                                .relative()
                                                .w(px(toc_dock_w))
                                                .h_full()
                                                .overflow_hidden()
                                                .flex_shrink_0()
                                                .bg(rgb(p.paper))
                                                .border_r_1()
                                                .border_color(if self.toc_resizing {
                                                    rgb(p.accent).into()
                                                } else if self.toc_resize_hover {
                                                    Hsla {
                                                        a: if p.dark { 0.45 } else { 0.42 },
                                                        ..rgb(p.muted).into()
                                                    }
                                                } else {
                                                    Hsla {
                                                        a: 0.0,
                                                        ..rgb(p.edge).into()
                                                    }
                                                })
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
                                                        .w(px(toc_inner_w))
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
                                                                        crate::i18n::t(
                                                                            self.prefs.language,
                                                                        )
                                                                        .collapse_toc,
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
                                                )
                                                .child(
                                                    div()
                                                        .id("toc-resize-handle")
                                                        .absolute()
                                                        .top_0()
                                                        .bottom_0()
                                                        .right_0()
                                                        .w(px(6.))
                                                        .cursor_col_resize()
                                                        .on_hover(cx.listener(
                                                            |s, hovered: &bool, _, c| {
                                                                if s.toc_resize_hover != *hovered {
                                                                    s.toc_resize_hover = *hovered;
                                                                    c.notify();
                                                                }
                                                            },
                                                        ))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(
                                                                |s, ev: &MouseDownEvent, _, c| {
                                                                    c.stop_propagation();
                                                                    if ev.click_count >= 2 {
                                                                        let def = crate::preferences::TOC_WIDTH_DEFAULT;
                                                                        s.toc_resizing = false;
                                                                        s.toc_resize_anchor = None;
                                                                        s.toc_width = f32::from(def);
                                                                        if s.prefs.toc_width != def {
                                                                            s.prefs.toc_width = def;
                                                                            s.persist_preferences(c);
                                                                        }
                                                                    } else {
                                                                        s.toc_resizing = true;
                                                                        s.toc_resize_anchor = Some((
                                                                            f32::from(ev.position.x),
                                                                            s.toc_width,
                                                                        ));
                                                                    }
                                                                    c.notify();
                                                                },
                                                            ),
                                                        ),
                                                ),
                                        )
                                    })
                                    .child(if self.mindmap_open
                                        && writer.is_some()
                                        && let Some(mv) = self.mindmap_view.clone()
                                    {
                                        self.sync_mindmap_view(cx);
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .h_full()
                                            .child(mv)
                                            .into_any_element()
                                    } else if let Some(writer) = writer {
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .h_full()
                                            .child(writer)
                                            .into_any_element()
                                    } else if self.session_loading {
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .h_full()
                                            .bg(rgb(p.paper))
                                            .into_any_element()
                                    } else {
                                        self.empty_workspace_view(p, cx)
                                    })
                                    .when(
                                        !self.prefs.toc_in_sidebar
                                            && !self.mindmap_open
                                            && has_headings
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
                                                                    crate::i18n::t(
                                                                        self.prefs.language,
                                                                    )
                                                                    .expand_toc,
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
                            .when(self.search_open, |d| d.child(self.search_view(cx)))
                            .when(!self.focus_mode, |d| {
                                d.child(self.footer(chrome_opacity, wide_canvas, has_headings, cx))
                            }),
                                ),
                        )
                    })
                    .when(graph_drawer_w > 0.5, |d| {
                        let use_full_inner = self.graph_open && graph_drawer_w >= graph_min_w;
                        d.when_some(self.graph_view.clone(), |d, gv| {
                            d.child(
                                div()
                                    .id("graph-drawer-pane")
                                    .relative()
                                    .w(px(graph_drawer_w))
                                    .h_full()
                                    .overflow_hidden()
                                    .flex_shrink_0()
                                    .bg(rgb(p.paper))
                                    .border_l_1()
                                    .border_color(if self.graph_drawer_resizing {
                                        rgb(p.accent).into()
                                    } else if self.graph_drawer_resize_hover {
                                        Hsla {
                                            a: 0.65,
                                            ..rgb(p.muted).into()
                                        }
                                    } else {
                                        rgb(p.edge).into()
                                    })
                                    .child(
                                        div()
                                            .when(use_full_inner, |d| d.w_full())
                                            .when(!use_full_inner, |d| {
                                                d.w(px((graph_dock_w - 1.0).max(0.0)))
                                            })
                                            .h_full()
                                            .child(gv),
                                    )
                                    .when(!self.graph_expanded, |pane| {
                                        pane.child(
                                            div()
                                                .absolute()
                                                .top_0()
                                                .bottom_0()
                                                .left_0()
                                                .w(px(6.))
                                                .cursor_col_resize()
                                                .child(
                                                    resize_handle::<(), ResizeDragPlaceholder>(
                                                        "graph-drawer-resize-handle",
                                                        Axis::Horizontal,
                                                    )
                                                    .on_hover(cx.listener(
                                                        |s, hovered: &bool, _, c| {
                                                            if s.graph_drawer_resize_hover
                                                                != *hovered
                                                            {
                                                                s.graph_drawer_resize_hover =
                                                                    *hovered;
                                                                c.notify();
                                                            }
                                                        },
                                                    ))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(
                                                            |s, ev: &MouseDownEvent, _, c| {
                                                                c.stop_propagation();
                                                                if ev.click_count >= 2 {
                                                                    s.graph_drawer_resizing = false;
                                                                    s.graph_drawer_resize_anchor =
                                                                        None;
                                                                    s.graph_drawer_width = 520.0;
                                                                } else {
                                                                    s.graph_drawer_resizing = true;
                                                                    s.graph_drawer_resize_anchor =
                                                                        Some((
                                                                            f32::from(
                                                                                ev.position.x,
                                                                            ),
                                                                            s.graph_drawer_width,
                                                                        ));
                                                                }
                                                                c.notify();
                                                            },
                                                        ),
                                                    ),
                                                ),
                                        )
                                    }),
                            )
                        })
                    })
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
                    })
                    .when(ai_review_w > 0.5, |d| {
                        d.child(
                            div()
                                .id("ai-review-pane")
                                .w(px(ai_review_w))
                                .h_full()
                                .overflow_hidden()
                                .flex_shrink_0()
                                .bg(rgb(p.paper))
                                .border_l_1()
                                .border_color(rgb(p.edge))
                                .child(self.ai_review_drawer_view(ai_review_inner_w, cx)),
                        )
                    })
                    .when(sidebar_float_w > 0.5, |d| {
                        let scrim_a = (sidebar_float_w / sidebar_inner_w.max(1.0)).clamp(0.0, 1.0)
                            * if p.dark { 0.28 } else { 0.12 };
                        d.child(
                            div()
                                .id("sidebar-float-scrim")
                                .absolute()
                                .inset_0()
                                .bg(Hsla {
                                    a: scrim_a,
                                    ..rgb(0x000000).into()
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|s, _, _, c| {
                                        s.sidebar = false;
                                        c.notify();
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .id("sidebar-float-pane")
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left_0()
                                .w(px(sidebar_float_w))
                                .overflow_hidden()
                                .bg(rgb(p.rail))
                                .border_r_1()
                                .border_color(rgb(p.edge))
                                .shadow_xl()
                                .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                                .child(self.sidebar_view(sidebar_inner_w, cx)),
                        )
                    }),
            )
            .when(
                self.sidebar && !self.focus_mode && !has_panel && sidebar_w > 0.5,
                |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(4.))
                            .bottom_0()
                            .left(px(sidebar_w))
                            .w(px(1.))
                            .child(
                                resize_handle::<(), ResizeDragPlaceholder>(
                                    "sidebar-resize-handle",
                                    Axis::Horizontal,
                                )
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
                                ),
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
                    d.child(
                        div()
                            .absolute()
                            .top(px(38.))
                            .bottom(px(32.))
                            .right(px(ai_drawer_w + ai_review_w))
                            .w(px(1.))
                            .child(
                                resize_handle::<(), ResizeDragPlaceholder>(
                                    "ai-drawer-resize-handle",
                                    Axis::Horizontal,
                                )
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
                                ),
                            ),
                    )
                },
            )
            .when_some(self.notice.clone().filter(|_| !has_panel), |d, msg| {
                let lower = msg.to_ascii_lowercase();
                let tone = if super::workbench::notice_looks_like_error(&msg) {
                    FeedbackTone::Error
                } else if msg.contains("回退")
                    || msg.contains("冲突")
                    || msg.contains("衝突")
                    || msg.contains("未保存")
                    || msg.contains("未儲存")
                    || msg.contains("미저장")
                    || lower.contains("unsaved")
                    || lower.contains("conflict")
                    || lower.contains("fallback")
                {
                    FeedbackTone::Warning
                } else if msg.contains("已")
                    || msg.contains("成功")
                    || msg.contains("恢复")
                    || msg.contains("復原")
                    || msg.contains("しました")
                    || msg.contains("완료")
                    || msg.contains("했습니다")
                    || lower.contains("copied")
                    || lower.contains("saved")
                    || lower.contains("exported")
                    || lower.contains("restored")
                    || lower.contains("created")
                    || lower.contains("renamed")
                    || lower.contains("deleted")
                    || lower.contains("uploaded")
                    || lower.contains("reloaded")
                {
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

#[cfg(all(test, feature = "render-check"))]
#[::core::prelude::v1::test]
fn tree_drag_moves_open_document_and_preserves_edits() {
    use gpui_kit::{AnyWindowHandle, HeadlessAppContext, test::TestWindowExt};
    use std::{fs, sync::Arc};
    let root = std::env::temp_dir().join(format!(
        "markverse-tree-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let dir = root.join("Archive");
    fs::create_dir_all(&dir).unwrap();
    let source = root.join("draft.md");
    let target = dir.join("draft.md");
    fs::write(&source, "").unwrap();
    let file = crate::storage::open(&source).unwrap();
    let platform = gpui_kit::platform::current_platform(!cfg!(target_os = "windows"));
    let mut cx =
        HeadlessAppContext::with_asset_source(platform.text_system(), Arc::new(assets::Assets));
    cx.update(super::init);
    cx.update(|c| c.set_reduce_motion(true));
    let mut view = None;
    let handle = cx
        .open_window(size(px(960.), px(640.)), |w, c| {
            let bench = c.new(|c| {
                let mut s = Workbench::empty_preview(w, c);
                // Only the temporary tree participates in I/O. No real startup or session workers.
                s.ephemeral = false;
                s.recent.clear();
                s.sidebar = true;
                s.outline = false;
                s.prefs.prune_empty_dirs = false;
                s.tabs[0].path = Some(file.path.clone());
                s.tabs[0].file = Some(file);
                s.tabs[0].writer.update(c, |wr, _| {
                    wr.editor.document.replace(0..0, "unsaved").unwrap();
                    wr.editor.reproject();
                    wr.replace_prose_from_source();
                });
                s
            });
            view = Some(bench.clone());
            c.new(|c| gpui_kit::base::Root::new(bench, w, c))
        })
        .unwrap();
    let view = view.unwrap();
    let handle: AnyWindowHandle = handle.into();
    cx.update_window(handle, |_, w, c| {
        view.update(c, |s, c| s.load_folder(root.clone(), w, c));
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, w, c| {
        w.render_frame(c);
        w.drag_to(("folder-file", 1usize), ("folder-file", 0usize), c);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!source.exists() && target.exists());
    cx.update_window(handle, |_, w, c| {
        let s = view.read(c);
        let tab = &s.tabs[0];
        assert_eq!(
            tab.file.as_ref().unwrap().path,
            fs::canonicalize(&target).unwrap()
        );
        assert!(tab.dirty(c));
        assert_eq!(s.inspection(c).2, "unsaved");
        assert_eq!(fs::read(&target).unwrap(), b"");
        crate::storage::save(tab.file.as_ref().unwrap(), s.inspection(c).2.into()).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"unsaved");
        assert!(!source.exists());
        w.render_frame(c);
        w.drag_to(("folder-file", 1usize), "sec-folder-toggle", c);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!target.exists());
    assert_eq!(fs::read(&source).unwrap(), b"unsaved");
    fs::remove_dir_all(root).unwrap();
}
