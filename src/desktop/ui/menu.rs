use super::{UiKbd, UiPopover};
use crate::desktop::{assets::icon, theme::Palette};
use gpui_kit::{
    IntoElement,
    component::{
        Disableable, Selectable, Sizable,
        button::{Button, ButtonVariants},
        separator::Separator,
    },
    prelude::*,
    *,
};
use std::rc::Rc;

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type HoverHandler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

/// MarkVerse floating menu surface (`UiMenu`), built directly on `UiPopover`
/// with menu-specific ergonomic builders for rows, separators, and labels.
#[derive(IntoElement)]
pub(crate) struct UiMenu {
    popover: UiPopover,
}

impl UiMenu {
    /// Standard width for right-click context menus that display trailing shortcuts.
    pub const WIDTH_WITH_SHORTCUTS: f32 = 228.0;
    /// Standard width for right-click context menus without shortcuts.
    pub const WIDTH_COMPACT: f32 = 188.0;

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        title: impl Into<SharedString>,
        palette: Palette,
        anchor: Point<Pixels>,
        width: f32,
        focus: FocusHandle,
        progress: f32,
        interactive: bool,
        on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            popover: UiPopover::new(
                title,
                palette,
                anchor,
                width,
                focus,
                progress,
                interactive,
                on_dismiss,
            ),
        }
    }

    pub fn headerless(mut self) -> Self {
        self.popover = self.popover.headerless();
        self
    }

    pub fn compact(mut self) -> Self {
        self.popover = self.popover.compact();
        self
    }

    pub fn above(mut self) -> Self {
        self.popover = self.popover.above();
        self
    }

    pub fn on_key_down(
        mut self,
        handler: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.popover = self.popover.on_key_down(handler);
        self
    }

    pub fn on_right_click_outside(
        mut self,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.popover = self.popover.on_right_click_outside(handler);
        self
    }

    pub fn child(mut self, el: impl IntoElement) -> Self {
        self.popover = self.popover.child(el);
        self
    }

    pub fn separator(mut self, palette: Palette) -> Self {
        self.popover = self.popover.child(UiMenuSeparator::new(palette));
        self
    }
}

impl RenderOnce for UiMenu {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        self.popover
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuRowDensity {
    /// Utility dropdown menus (36 DIP row height per DESIGN.md).
    Standard,
    /// Context / compact menus (30 DIP row height per DESIGN.md).
    Compact,
}

/// Hairline horizontal separator inside `UiMenu` backed by GPUI Kit's [`Separator`].
#[derive(IntoElement)]
pub(crate) struct UiMenuSeparator {
    palette: Palette,
}

impl UiMenuSeparator {
    pub fn new(palette: Palette) -> Self {
        Self { palette }
    }
}

impl RenderOnce for UiMenuSeparator {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        Separator::horizontal().my(px(3.)).mx(px(6.)).color(Hsla {
            a: 0.55,
            ..rgb(self.palette.edge).into()
        })
    }
}

/// Quiet non-interactive section or context heading inside `UiMenu`.
#[derive(IntoElement)]
pub(crate) struct UiMenuLabel {
    id: Option<ElementId>,
    text: SharedString,
    palette: Palette,
    first: bool,
}

impl UiMenuLabel {
    pub fn new(text: impl Into<SharedString>, palette: Palette) -> Self {
        Self {
            id: None,
            text: text.into(),
            palette,
            first: false,
        }
    }

    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn first(mut self) -> Self {
        self.first = true;
        self
    }
}

impl RenderOnce for UiMenuLabel {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let label = self.text;
        let base = div()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .px(px(8.))
            .pt(px(if self.first { 3. } else { 5. }))
            .pb(px(3.))
            .text_size(px(11.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(Hsla {
                a: 0.72,
                ..rgb(p.muted).into()
            })
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis();
        if let Some(id) = self.id {
            base.id(id)
                .aria_label(label.clone())
                .child(label)
                .into_any_element()
        } else {
            base.child(label).into_any_element()
        }
    }
}

/// MarkVerse unified menu row backed by GPUI Kit's native ghost [`Button`],
/// supporting leading icon, checked state, keyboard highlight, danger tone,
/// disabled state, and trailing `UiKbd` badge.
#[derive(IntoElement)]
pub(crate) struct UiMenuRow {
    id: ElementId,
    label: SharedString,
    leading_icon: Option<&'static str>,
    shortcut: Option<SharedString>,
    palette: Palette,
    density: MenuRowDensity,
    checked: bool,
    submenu: bool,
    highlighted: bool,
    danger: bool,
    disabled: bool,
    flex_fill: bool,
    tooltip: Option<SharedString>,
    on_click: Option<ClickHandler>,
    on_hover: Option<HoverHandler>,
}

impl UiMenuRow {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, palette: Palette) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            leading_icon: None,
            shortcut: None,
            palette,
            density: MenuRowDensity::Standard,
            checked: false,
            submenu: false,
            highlighted: false,
            danger: false,
            disabled: false,
            flex_fill: false,
            tooltip: None,
            on_click: None,
            on_hover: None,
        }
    }

    pub fn icon(mut self, name: &'static str) -> Self {
        self.leading_icon = Some(name);
        self
    }

    pub fn shortcut(mut self, shortcut: impl Into<SharedString>) -> Self {
        let s: SharedString = shortcut.into();
        if !s.is_empty() {
            self.shortcut = Some(s);
        }
        self
    }

    pub fn compact(mut self) -> Self {
        self.density = MenuRowDensity::Compact;
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn submenu(mut self, has_submenu: bool) -> Self {
        self.submenu = has_submenu;
        self
    }

    pub fn highlighted(mut self, highlighted: bool) -> Self {
        self.highlighted = highlighted;
        self
    }

    pub fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Allow the row to share horizontal space with a sibling action button.
    pub fn flex_fill(mut self) -> Self {
        self.flex_fill = true;
        self
    }

    pub fn tooltip(mut self, tip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tip.into());
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    pub fn on_hover(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_hover = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for UiMenuRow {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let (height, pad_x, gap, radius, font_sz, icon_sz) = match self.density {
            MenuRowDensity::Standard => (34.0_f32, 9.0_f32, 8.0_f32, 6.0_f32, 12.5_f32, 14.5_f32),
            MenuRowDensity::Compact => (28.0_f32, 8.0_f32, 8.0_f32, 5.5_f32, 12.0_f32, 13.5_f32),
        };

        let danger_hex = p.danger();
        let active_vis = !self.disabled && self.highlighted;
        let shown_icon = if self.checked {
            Some("check")
        } else {
            self.leading_icon
        };
        let icon_fg: Hsla = if self.danger {
            rgb(danger_hex).into()
        } else if self.checked || active_vis {
            rgb(p.accent).into()
        } else {
            rgb(p.muted).into()
        };
        let compact_kbd = matches!(self.density, MenuRowDensity::Compact);
        let hover = self.on_hover;
        let hover_id =
            ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "__row_hover".into());

        let mut btn = Button::new(self.id)
            .ghost()
            .h(px(height))
            .when(self.flex_fill, |b| b.flex_1().min_w_0())
            .when(!self.flex_fill, |b| b.w_full())
            .px(px(pad_x))
            .rounded(px(radius))
            .justify_start()
            .disabled(self.disabled)
            .selected(active_vis)
            .when(!self.disabled, |b| b.cursor_pointer())
            .accessibility_label(self.label.clone())
            .when_some(self.tooltip, |b, tip| b.tooltip(tip));

        if self.danger {
            btn = btn.text_color(rgb(danger_hex)).when(active_vis, |b| {
                b.bg(Hsla {
                    a: if p.dark { 0.20 } else { 0.10 },
                    ..rgb(danger_hex).into()
                })
            });
        } else if self.checked {
            btn = btn.bg(p.accent_soft(if active_vis {
                if p.dark { 0.24 } else { 0.14 }
            } else if p.dark {
                0.15
            } else {
                0.08
            }));
        } else if active_vis {
            btn = btn.bg(rgb(p.hover));
        }

        btn = btn.child(
            div()
                .id(hover_id)
                .group("ui-menu-row")
                .w_full()
                .h_full()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(gap))
                .text_size(px(font_sz))
                .font_weight(FontWeight::NORMAL)
                .when_some(shown_icon, |d, name| {
                    d.child(
                        div()
                            .size(px(icon_sz))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(icon_fg)
                            .when(!self.disabled && !self.danger, |i| {
                                i.group_hover("ui-menu-row", |s| s.text_color(rgb(p.accent)))
                            })
                            .child(icon(name).with_size(px(icon_sz))),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(self.label),
                )
                .when_some(self.shortcut, |d, key| {
                    let kbd = UiKbd::new(key, p).active(active_vis);
                    d.child(if compact_kbd { kbd.compact() } else { kbd })
                })
                .when(self.submenu, |d| {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(rgb(if active_vis { p.accent } else { p.muted }))
                            .child(icon("chevron-right").with_size(px(13.))),
                    )
                })
                .when_some(hover, |d, handler| {
                    d.on_hover(move |hovered, w, c| handler(hovered, w, c))
                }),
        );

        if let Some(handler) = self.on_click {
            btn = btn.on_click(move |ev, w, c| handler(ev, w, c));
        }
        btn
    }
}
