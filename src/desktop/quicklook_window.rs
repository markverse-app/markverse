//! Native floating Quick Look preview window for Windows Explorer Spacebar preview.
//!
//! Reuses MarkVerse's own read-only [`Writer`] rendering pipeline so previews
//! match the main editor 1:1 (16 Light/Dark palettes, LaTeX math, Merman + ELK
//! Mermaid diagrams, syntax-highlighted code blocks, and local images) with
//! zero WebView overhead.

use super::{
    assets::icon,
    theme::{Palette, family_index, resolve_palette},
    ui::{ButtonScale, ButtonTone, UiButton, UiLoading},
    writer::Writer,
};
use crate::{
    i18n,
    preferences::{AppearanceMode, Preferences},
};
use gpui_kit::{
    component::{Sizable, TitleBar},
    prelude::*,
    *,
};
use std::path::{Path, PathBuf};

/// Singleton handle to the currently open Quick Look preview window (if any).
pub(super) struct ActiveQuickLook {
    pub handle: AnyWindowHandle,
    pub view: Entity<QuickLookWindow>,
}

/// Global-ish GPUI state storing the single active Quick Look window handle.
#[derive(Default)]
pub(super) struct QuickLookGlobal {
    pub active: Option<ActiveQuickLook>,
}

impl Global for QuickLookGlobal {}

pub(super) struct QuickLookWindow {
    path: PathBuf,
    source_hwnd: isize,
    palette: Palette,
    prefs: Preferences,
    writer: Option<Entity<Writer>>,
    loading: bool,
    error: Option<String>,
    siblings: Vec<PathBuf>,
    sibling_index: Option<usize>,
    load_gen: u64,
    focus: FocusHandle,
}

impl QuickLookWindow {
    pub(super) fn new(
        path: PathBuf,
        source_hwnd: isize,
        prefs: Preferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let is_dark = match prefs.appearance {
            AppearanceMode::Dark => true,
            AppearanceMode::Light => false,
            AppearanceMode::System => matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        let palette = resolve_palette(family_index(&prefs.theme), is_dark);
        let focus = cx.focus_handle();
        let mut this = Self {
            path: path.clone(),
            source_hwnd,
            palette,
            prefs,
            writer: None,
            loading: true,
            error: None,
            siblings: Vec::new(),
            sibling_index: None,
            load_gen: 0,
            focus,
        };
        this.focus.focus(window, cx);
        this.load_file(path, source_hwnd, true, cx);
        this
    }

    pub(super) fn current_path(&self) -> &Path {
        &self.path
    }

    pub(super) fn load_file(
        &mut self,
        path: PathBuf,
        source_hwnd: isize,
        refresh_siblings: bool,
        cx: &mut Context<Self>,
    ) {
        self.load_gen = self.load_gen.wrapping_add(1);
        let load_id = self.load_gen;
        self.path = path.clone();
        if source_hwnd != 0 {
            self.source_hwnd = source_hwnd;
        }
        self.loading = true;
        self.error = None;
        if !refresh_siblings {
            self.sibling_index = self.siblings.iter().position(|p| p == &path);
        }
        cx.notify();

        let read_path = path.clone();
        let worker = cx.background_executor().spawn(async move {
            let text = crate::storage::open(&read_path).map(|d| d.source.to_string());
            let siblings = if refresh_siblings {
                Some(collect_sibling_markdown_files(&read_path))
            } else {
                None
            };
            (text, siblings)
        });

        cx.spawn(async move |this, cx| {
            let (text_res, siblings_opt) = worker.await;
            let _ = this.update(cx, |s, cx| {
                if s.load_gen != load_id {
                    return;
                }
                if let Some(sibs) = siblings_opt {
                    s.sibling_index = sibs.iter().position(|p| p == &s.path);
                    s.siblings = sibs;
                }
                s.loading = false;
                match text_res {
                    Ok(content) => {
                        let palette = s.palette;
                        let prefs = s.prefs.clone();
                        let file_path = s.path.clone();
                        let writer = cx.new(|cx| Writer::new(content, palette, cx));
                        writer.update(cx, |w, _| {
                            w.read_only = true;
                            w.prose_size = f32::from(prefs.prose);
                            w.line_height_ratio = f32::from(prefs.line_height_x100) / 100.;
                            w.code_size = f32::from(prefs.code_size);
                            // Use full-width layout inside the compact Quick Look popup so
                            // frame 1 and frame 2 have identical horizontal margins (zero shift
                            // when scroll bounds populate) and wide tables/diagrams have room.
                            w.column = super::writer::COLUMN_FULL_SENTINEL;
                            w.table_auto_width = prefs.table_auto_width;
                            w.serif = prefs.prose_font == crate::preferences::ProseFont::Serif;
                            w.prose_font = prefs.prose_font;
                            w.prose_font_family = prefs.prose_font_family.clone();
                            w.code_font_family = prefs.code_font_family.clone();
                            w.language = prefs.language;
                            w.base_dir = file_path.parent().map(Path::to_path_buf);
                        });
                        s.writer = Some(writer);
                        s.error = None;
                    }
                    Err(err) => {
                        s.writer = None;
                        s.error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn step_sibling(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.siblings.len() <= 1 {
            return;
        }
        let cur = self.sibling_index.unwrap_or(0) as isize;
        let len = self.siblings.len() as isize;
        let next = (cur + delta).rem_euclid(len) as usize;
        if let Some(next_path) = self.siblings.get(next).cloned() {
            let hwnd = self.source_hwnd;
            self.load_file(next_path, hwnd, false, cx);
        }
    }

    fn close_preview(&self, restore_explorer: bool, window: &mut Window, cx: &mut Context<Self>) {
        let hwnd = self.source_hwnd;
        if cx.has_global::<QuickLookGlobal>() {
            cx.global_mut::<QuickLookGlobal>().active = None;
        }
        window.remove_window();
        if restore_explorer {
            markverse_win_jumplist::quicklook::restore_foreground_window(hwnd);
        }
    }

    fn open_in_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.path.clone();
        self.close_preview(false, window, cx);
        super::open_path_from_quicklook(path, cx);
    }
}

fn collect_sibling_markdown_files(path: &Path) -> Vec<PathBuf> {
    let Some(dir) = path.parent() else {
        return vec![path.to_path_buf()];
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return vec![path.to_path_buf()];
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file() && markverse_win_jumplist::quicklook::is_markdown_path(p))
        .take(512)
        .collect();
    files.sort_by(|a, b| {
        let an = a
            .file_name()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let bn = b
            .file_name()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        an.cmp(&bn)
    });
    files
}

impl Focusable for QuickLookWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for QuickLookWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let t = i18n::t(self.prefs.language);
        let file_name = self
            .path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.to_string_lossy().into_owned());
        let parent_hint = self
            .path
            .parent()
            .and_then(|d| d.file_name())
            .map(|s| s.to_string_lossy().into_owned());
        let sibling_badge = self
            .sibling_index
            .filter(|_| self.siblings.len() > 1)
            .map(|idx| format!("{} / {}", idx + 1, self.siblings.len()));

        if !self.focus.is_focused(window) {
            self.focus.focus(window, cx);
        }

        div()
            .id("quicklook-window-root")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(p.paper))
            .text_color(rgb(p.ink))
            .on_key_down(cx.listener(|s, ev: &KeyDownEvent, w, c| {
                let key = ev.keystroke.key.as_str();
                if matches!(key, "space" | "escape") {
                    c.stop_propagation();
                    s.close_preview(true, w, c);
                } else if key == "enter" {
                    c.stop_propagation();
                    s.open_in_editor(w, c);
                } else if matches!(key, "up" | "left") {
                    c.stop_propagation();
                    s.step_sibling(-1, c);
                } else if matches!(key, "down" | "right") {
                    c.stop_propagation();
                    s.step_sibling(1, c);
                }
            }))
            // Compact draggable header
            .child(
                div()
                    .id("ql-header")
                    .window_control_area(WindowControlArea::Drag)
                    .h(px(44.))
                    .px(px(14.))
                    .flex_shrink_0()
                    .bg(rgb(p.rail))
                    .border_b_1()
                    .border_color(rgb(p.edge))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .min_w_0()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(rgb(p.accent))
                                    .child(icon("file").with_size(px(14.5))),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.ink))
                                    .child(file_name),
                            )
                            .when_some(parent_hint, |row, folder| {
                                row.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_xs()
                                        .text_color(rgb(p.muted))
                                        .child(format!("· {folder}")),
                                )
                            })
                            .when_some(sibling_badge, |row, badge| {
                                row.child(
                                    div()
                                        .flex_shrink_0()
                                        .px(px(6.))
                                        .py(px(1.5))
                                        .rounded(px(5.))
                                        .bg(rgb(p.hover))
                                        .text_size(px(11.))
                                        .text_color(rgb(p.muted))
                                        .child(badge),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .flex_shrink_0()
                            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                            .child(
                                UiButton::new("ql-open-editor", t.ql_open_in_editor, p)
                                    .tone(ButtonTone::Primary)
                                    .scale(ButtonScale::Sm)
                                    .on_click(cx.listener(|s, _, w, c| s.open_in_editor(w, c))),
                            )
                            .child(
                                div()
                                    .id("ql-close")
                                    .size(px(28.))
                                    .rounded(px(7.))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(rgb(p.muted))
                                    .hover(move |s| s.bg(rgb(p.hover)).text_color(rgb(p.ink)))
                                    .on_click(cx.listener(|s, _, w, c| {
                                        s.close_preview(true, w, c);
                                    }))
                                    .child(icon("close").with_size(px(14.))),
                            ),
                    ),
            )
            // Main read-only MarkVerse Writer surface
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .bg(rgb(p.paper))
                    .child(if self.loading {
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(UiLoading::centered("", p))
                            .into_any_element()
                    } else if let Some(err) = &self.error {
                        div()
                            .size_full()
                            .px(px(28.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_sm()
                            .text_color(rgb(p.muted))
                            .child(err.clone())
                            .into_any_element()
                    } else if let Some(writer) = &self.writer {
                        writer.clone().into_any_element()
                    } else {
                        div().into_any_element()
                    }),
            )
            // Compact footer hint bar
            .child(
                div()
                    .h(px(28.))
                    .px(px(14.))
                    .flex_shrink_0()
                    .bg(rgb(p.rail))
                    .border_t_1()
                    .border_color(rgb(p.edge))
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(11.))
                    .text_color(rgb(p.muted))
                    .child(t.ql_hint_keys)
                    .child(crate::storage::display_path(&self.path)),
            )
    }
}

/// Opens (or toggles/updates) the centered Windows Quick Look preview window.
pub(super) fn show_or_toggle(path: PathBuf, source_hwnd: isize, cx: &mut App) {
    // If an active Quick Look window is already open:
    // - Same file -> toggle closed and return focus to Explorer.
    // - Different file -> update in place and focus.
    let existing = cx
        .try_global::<QuickLookGlobal>()
        .and_then(|g| g.active.as_ref().map(|a| (a.handle, a.view.clone())));
    if let Some((handle, view)) = existing {
        let same_file = view.read(cx).current_path() == path.as_path();
        let updated = handle.update(cx, |_, window, cx| {
            if same_file {
                view.update(cx, |s, c| s.close_preview(true, window, c));
            } else {
                view.update(cx, |s, c| s.load_file(path.clone(), source_hwnd, true, c));
                window.activate_window();
            }
        });
        if updated.is_ok() {
            return;
        }
        if cx.has_global::<QuickLookGlobal>() {
            cx.global_mut::<QuickLookGlobal>().active = None;
        }
    }

    let prefs = super::active_workbench_window(cx)
        .map(|(_, v)| v.read(cx).prefs.clone())
        .unwrap_or_else(|| {
            crate::preferences::path()
                .and_then(|p| crate::preferences::Store::load(p).ok())
                .map(|(_, prefs)| prefs)
                .unwrap_or_default()
        });

    let display_bounds = cx
        .primary_display()
        .map(|d| d.bounds())
        .unwrap_or_else(|| Bounds::new(point(px(0.), px(0.)), size(px(1440.), px(900.))));
    let w = (f32::from(display_bounds.size.width) * 0.62).clamp(680.0, 940.0);
    let h = (f32::from(display_bounds.size.height) * 0.74).clamp(540.0, 780.0);
    let bounds = Bounds::centered(None, size(px(w), px(h)), cx);

    let title = path
        .file_name()
        .map(|s| format!("{} — MarkVerse Quick Look", s.to_string_lossy()))
        .unwrap_or_else(|| "MarkVerse Quick Look".into());

    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(560.), px(420.))),
        app_id: Some("dev.markverse.quicklook".into()),
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        ..TitleBar::window_options()
    };

    let open_task = gpui_kit::open_window(opts, cx, move |window, cx| {
        cx.new(|cx| QuickLookWindow::new(path, source_hwnd, prefs, window, cx))
    });

    cx.spawn(async move |cx| {
        if let Ok((handle, view)) = open_task.await {
            cx.update(|cx| {
                cx.set_global(QuickLookGlobal {
                    active: Some(ActiveQuickLook { handle, view }),
                });
                let _ = handle.update(cx, |_, w, _| w.activate_window());
                cx.activate(true);
            });
        }
    })
    .detach();
}
