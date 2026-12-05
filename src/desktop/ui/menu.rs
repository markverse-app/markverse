use super::{MOTION_FAST, UiKbd, UiPopover};
use crate::desktop::{assets::icon, theme::Palette};
use gpui_kit::{
    base::motion::{self, Transition},
    component::{
        Disableable, Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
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

/// Hairline horizontal separator inside `UiMenu`.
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
        div()
            .h(px(1.))
            .flex_shrink_0()
            .my(px(4.))
            .mx(px(8.))
            .bg(Hsla {
                a: 0.68,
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
            .px(px(9.))
            .pt(px(if self.first { 3. } else { 6. }))
            .pb(px(3.))
            .text_size(px(11.5))
            .font_weight(FontWeight::NORMAL)
            .text_color(Hsla {
                a: 0.76,
                ..rgb(p.muted).into()
            })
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

/// MarkVerse unified menu row supporting leading icon, checked state,
/// keyboard highlight, danger tone, disabled state, and trailing `UiKbd` badge.
#[derive(IntoElement)]
pub(crate) struct UiMenuRow {
    id: ElementId,
    label: SharedString,
    leading_icon: Option<&'static str>,
    shortcut: Option<SharedString>,
    palette: Palette,
    density: MenuRowDensity,
    checked: bool,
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
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let ch = |name: &str| ElementId::NamedChild(self.id.clone().into(), name.to_owned().into());
        let hover_state = window.use_keyed_state(ch("hov"), cx, |_, _| false);
        let hovered = *hover_state.read(cx);

        let (height, pad_x, gap, radius, font_sz, icon_sz) = match self.density {
            MenuRowDensity::Standard => (36.0_f32, 9.0_f32, 9.0_f32, 6.5_f32, 13.0_f32, 15.0_f32),
            MenuRowDensity::Compact => (30.0_f32, 8.0_f32, 8.0_f32, 6.0_f32, 12.5_f32, 14.0_f32),
        };

        let active_vis = !self.disabled && (self.highlighted || hovered);
        let clear = Hsla {
            a: 0.,
            ..Hsla::from(rgb(p.hover))
        };
        let danger_hex = p.danger();

        let (bg_target, fg_target, icon_target): (Hsla, Hsla, Hsla) = if self.danger {
            let bg = if active_vis {
                Hsla {
                    a: if p.dark { 0.20 } else { 0.10 },
                    ..rgb(danger_hex).into()
                }
            } else {
                clear
            };
            let fg: Hsla = rgb(danger_hex).into();
            (bg, fg, fg)
        } else {
            let bg = if active_vis {
                if self.checked {
                    p.accent_soft(if p.dark { 0.24 } else { 0.14 })
                } else {
                    rgb(p.hover).into()
                }
            } else if self.checked {
                p.accent_soft(if p.dark { 0.15 } else { 0.08 })
            } else {
                clear
            };
            let fg: Hsla = rgb(p.ink).into();
            let ic: Hsla = if self.checked || active_vis {
                rgb(if self.checked { p.accent } else { p.ink }).into()
            } else {
                rgb(p.muted).into()
            };
            (bg, fg, ic)
        };

        let bg = motion::transition(
            ch("bg"),
            bg_target,
            Transition::new(MOTION_FAST),
            window,
            cx,
        );
        let icon_fg = motion::transition(
            ch("ic"),
            icon_target,
            Transition::new(MOTION_FAST),
            window,
            cx,
        );

        let pressed_bg: Hsla = if self.danger {
            Hsla {
                a: if p.dark { 0.28 } else { 0.16 },
                ..rgb(danger_hex).into()
            }
        } else {
            rgb(p.pressed).into()
        };

        let shown_icon = if self.checked {
            Some("check")
        } else {
            self.leading_icon
        };
        let compact_kbd = matches!(self.density, MenuRowDensity::Compact);

        let mut btn = Button::new(self.id.clone())
            .h(px(height))
            .w_full()
            .px(px(pad_x))
            .rounded(px(radius))
            .justify_start()
            .disabled(self.disabled)
            .accessibility_label(self.label.clone())
            .when_some(self.tooltip, |b, tip| b.tooltip(tip))
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(bg)
                    .foreground(fg_target)
                    .hover(bg)
                    .active(pressed_bg),
            )
            .bg(bg)
            .child(
                div()
                    .w_full()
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
                                .child(icon(name).with_size(px(icon_sz))),
                        )
                    })
                    .child(div().flex_1().min_w_0().text_ellipsis().child(self.label))
                    .when_some(self.shortcut, |d, key| {
                        let kbd = UiKbd::new(key, p).active(active_vis);
                        d.child(if compact_kbd { kbd.compact() } else { kbd })
                    }),
            );

        if let Some(handler) = self.on_click {
            btn = btn.on_click(move |ev, w, c| handler(ev, w, c));
        }

        let external_hover = self.on_hover;
        div()
            .id(ch("wrap"))
            .when(self.flex_fill, |d| d.flex_1().min_w_0())
            .when(!self.flex_fill, |d| d.w_full())
            .when(self.disabled, |d| d.opacity(0.45))
            .on_hover(move |is_hovered, w, c| {
                hover_state.update(c, |s, _| *s = *is_hovered);
                if let Some(ref cb) = external_hover {
                    cb(is_hovered, w, c);
                }
                w.refresh();
            })
            .child(btn)
    }
}
