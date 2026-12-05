use super::MOTION_FAST;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ButtonTone {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ButtonScale {
    Sm,
    Md,
    Lg,
}

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// MarkVerse unified action button with animated hover/press color transitions,
/// subtle tactile press feedback, and full 12-theme contrast harmony.
#[derive(IntoElement)]
pub(crate) struct UiButton {
    id: ElementId,
    label: SharedString,
    leading_icon: Option<&'static str>,
    tone: ButtonTone,
    scale: ButtonScale,
    palette: Palette,
    disabled: bool,
    active: bool,
    full_width: bool,
    tooltip: Option<SharedString>,
    on_click: Option<ClickHandler>,
}

impl UiButton {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, palette: Palette) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            leading_icon: None,
            tone: ButtonTone::Secondary,
            scale: ButtonScale::Md,
            palette,
            disabled: false,
            active: false,
            full_width: false,
            tooltip: None,
            on_click: None,
        }
    }

    pub fn tone(mut self, tone: ButtonTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn scale(mut self, scale: ButtonScale) -> Self {
        self.scale = scale;
        self
    }

    pub fn icon(mut self, name: &'static str) -> Self {
        self.leading_icon = Some(name);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn full_width(mut self) -> Self {
        self.full_width = true;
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
}

impl RenderOnce for UiButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let ch = |name: &str| ElementId::NamedChild(self.id.clone().into(), name.to_owned().into());
        let pointer = window.use_keyed_state(ch("ptr"), cx, |_, _| (false, false));
        let (hovered, pressed) = *pointer.read(cx);

        let (height, pad_x, radius, font_sz, icon_sz) = match self.scale {
            ButtonScale::Sm => (26., 9., 6.5, 12., 13.),
            ButtonScale::Md => (30., 12., 7.5, 12.5, 14.),
            ButtonScale::Lg => (34., 14., 8., 13., 15.),
        };

        let danger_hex = p.danger();
        let clear = Hsla {
            a: 0.,
            ..Hsla::from(rgb(p.hover))
        };

        let (bg_target, fg_target, border_target): (Hsla, Hsla, Hsla) = match self.tone {
            ButtonTone::Primary => {
                let bg: Hsla = if pressed && !self.disabled {
                    rgb(p.accent_pressed()).into()
                } else if hovered && !self.disabled {
                    rgb(p.accent_hover()).into()
                } else {
                    rgb(p.accent).into()
                };
                let fg: Hsla = rgb(p.on_accent()).into();
                (bg, fg, bg)
            }
            ButtonTone::Secondary => {
                let bg: Hsla = if pressed && !self.disabled {
                    rgb(p.pressed).into()
                } else if self.active {
                    p.accent_soft(if p.dark { 0.20 } else { 0.12 })
                } else if hovered && !self.disabled {
                    rgb(p.hover).into()
                } else {
                    rgb(p.paper).into()
                };
                let fg: Hsla = if self.active {
                    rgb(p.accent).into()
                } else {
                    rgb(p.ink).into()
                };
                let bd: Hsla = if self.active {
                    p.accent_soft(0.55)
                } else {
                    rgb(p.edge).into()
                };
                (bg, fg, bd)
            }
            ButtonTone::Ghost => {
                let bg: Hsla = if pressed && !self.disabled {
                    rgb(p.pressed).into()
                } else if self.active {
                    p.accent_soft(if p.dark { 0.22 } else { 0.12 })
                } else if hovered && !self.disabled {
                    rgb(p.hover).into()
                } else {
                    clear
                };
                let fg: Hsla = if self.active {
                    rgb(p.accent).into()
                } else if hovered || pressed {
                    rgb(p.ink).into()
                } else {
                    rgb(p.muted).into()
                };
                (bg, fg, clear)
            }
            ButtonTone::Danger => {
                let bg: Hsla = if pressed && !self.disabled {
                    Hsla {
                        a: if p.dark { 0.30 } else { 0.20 },
                        ..rgb(danger_hex).into()
                    }
                } else if hovered && !self.disabled {
                    Hsla {
                        a: if p.dark { 0.22 } else { 0.12 },
                        ..rgb(danger_hex).into()
                    }
                } else {
                    clear
                };
                let fg: Hsla = rgb(danger_hex).into();
                let bd: Hsla = if hovered || pressed {
                    Hsla {
                        a: 0.45,
                        ..rgb(danger_hex).into()
                    }
                } else {
                    clear
                };
                (bg, fg, bd)
            }
        };

        let bg = motion::transition(
            ch("bg"),
            bg_target,
            Transition::new(MOTION_FAST),
            window,
            cx,
        );
        let fg = motion::transition(
            ch("fg"),
            fg_target,
            Transition::new(MOTION_FAST),
            window,
            cx,
        );
        let bd = motion::transition(
            ch("bd"),
            border_target,
            Transition::new(MOTION_FAST),
            window,
            cx,
        );

        let mut btn = Button::new(self.id.clone())
            .h(px(height))
            .px(px(pad_x))
            .rounded(px(radius))
            .disabled(self.disabled)
            .accessibility_label(self.label.clone())
            .when(self.full_width, |b| b.w_full())
            .when_some(self.tooltip, |b, tip| b.tooltip(tip))
            .when(
                matches!(self.tone, ButtonTone::Secondary | ButtonTone::Primary) && !self.disabled,
                |b| b.border_1().border_color(bd),
            )
            .when(
                matches!(self.tone, ButtonTone::Secondary) && !self.disabled,
                |b| b.shadow_xs(),
            )
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(bg)
                    .foreground(fg)
                    .hover(bg)
                    .active(bg),
            )
            .bg(bg)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(5.5))
                    .text_size(px(font_sz))
                    .font_weight(FontWeight::NORMAL)
                    .when_some(self.leading_icon, |d, name| {
                        d.child(icon(name).with_size(px(icon_sz)).flex_shrink_0())
                    })
                    .child(self.label),
            );

        if let Some(handler) = self.on_click {
            btn = btn.on_click(move |ev, w, c| handler(ev, w, c));
        }

        div()
            .id(ch("wrap"))
            .when(self.full_width, |d| d.w_full())
            .when(self.disabled, |d| d.opacity(0.45))
            .on_hover({
                let pointer = pointer.clone();
                move |is_hovered, w, c| {
                    pointer.update(c, |s, _| {
                        s.0 = *is_hovered;
                        if !is_hovered {
                            s.1 = false;
                        }
                    });
                    w.refresh();
                }
            })
            .on_mouse_down(MouseButton::Left, {
                let pointer = pointer.clone();
                move |_, w, c| {
                    pointer.update(c, |s, _| s.1 = true);
                    w.refresh();
                }
            })
            .on_mouse_up(MouseButton::Left, {
                let pointer = pointer.clone();
                move |_, w, c| {
                    pointer.update(c, |s, _| s.1 = false);
                    w.refresh();
                }
            })
            .on_mouse_up_out(MouseButton::Left, move |_, w, c| {
                pointer.update(c, |s, _| s.1 = false);
                w.refresh();
            })
            .child(btn)
    }
}
