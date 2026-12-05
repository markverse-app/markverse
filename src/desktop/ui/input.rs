use super::MOTION_FAST;
use crate::desktop::{
    assets::icon,
    theme::{Palette, mix_rgb},
};
use gpui_kit::{
    base::motion::{self, Transition},
    component::{
        Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        input::{Input, InputState, Textarea, TextareaState},
    },
    prelude::*,
    *,
};

/// MarkVerse native text / search field wrapping `gpui_kit::Input` with a refined
/// outer shell: optional leading icon, animated focus border + soft halo glow,
/// error styling, and a fade-in one-click clear button when non-empty.
#[derive(IntoElement)]
pub(crate) struct UiTextField {
    id: ElementId,
    state: Entity<InputState>,
    palette: Palette,
    leading_icon: Option<&'static str>,
    height: f32,
    clearable: bool,
    invalid: bool,
    recessed: bool,
    mask_toggle: bool,
    aria_label: Option<SharedString>,
}

impl UiTextField {
    pub fn new(id: impl Into<ElementId>, state: &Entity<InputState>, palette: Palette) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            palette,
            leading_icon: None,
            height: 30.,
            clearable: false,
            invalid: false,
            recessed: false,
            mask_toggle: false,
            aria_label: None,
        }
    }

    pub fn icon(mut self, name: &'static str) -> Self {
        self.leading_icon = Some(name);
        self
    }

    pub fn height(mut self, h: f32) -> Self {
        self.height = h;
        self
    }

    pub fn clearable(mut self) -> Self {
        self.clearable = true;
        self
    }

    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    /// Use a slightly tinted surface (ideal on pure `paper` backgrounds).
    pub fn recessed(mut self) -> Self {
        self.recessed = true;
        self
    }

    /// Show a password visibility toggle button (for masked secret inputs).
    pub fn mask_toggle(mut self) -> Self {
        self.mask_toggle = true;
        self
    }

    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }
}

impl RenderOnce for UiTextField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let ch = |name: &str| ElementId::NamedChild(self.id.clone().into(), name.to_owned().into());
        let hover_state = window.use_keyed_state(ch("hov"), cx, |_, _| false);
        let hovered = *hover_state.read(cx);
        let focused = self.state.focus_handle(cx).is_focused(window);
        let has_value = !self.state.read(cx).value().is_empty();

        let rest_bg = if self.recessed {
            rgb(mix_rgb(p.paper, p.rail, if p.dark { 0.55 } else { 0.50 }))
        } else {
            rgb(p.paper)
        };
        let bg_target: Hsla = if focused {
            rgb(p.paper).into()
        } else {
            rest_bg.into()
        };
        let border_target: Hsla = if self.invalid {
            rgb(p.danger()).into()
        } else if focused {
            rgb(p.accent).into()
        } else if hovered {
            rgb(mix_rgb(p.edge, p.muted, 0.28)).into()
        } else {
            rgb(p.edge).into()
        };
        let halo_target: Hsla = if self.invalid && focused {
            Hsla {
                a: 0.20,
                ..rgb(p.danger()).into()
            }
        } else if focused {
            p.accent_soft(if p.dark { 0.24 } else { 0.15 })
        } else {
            Hsla {
                a: 0.,
                ..rgb(p.accent).into()
            }
        };
        let icon_fg_target: Hsla = if focused {
            rgb(p.accent).into()
        } else {
            Hsla {
                a: 0.78,
                ..rgb(p.muted).into()
            }
        };

        let bg = motion::transition(
            ch("bg"),
            bg_target,
            Transition::new(MOTION_FAST),
            window,
            cx,
        );
        let border = motion::transition(
            ch("bd"),
            border_target,
            Transition::new(MOTION_FAST),
            window,
            cx,
        );
        let halo = motion::transition(
            ch("halo"),
            halo_target,
            Transition::new(MOTION_FAST),
            window,
            cx,
        );
        let icon_fg = motion::transition(
            ch("ic"),
            icon_fg_target,
            Transition::new(MOTION_FAST),
            window,
            cx,
        );

        let mut input = Input::new(&self.state)
            .appearance(false)
            .bordered(false)
            .focus_bordered(false)
            .h(px((self.height - 4.).max(20.)));
        if self.mask_toggle {
            input = input.mask_toggle();
        }
        if let Some(label) = self.aria_label {
            input = input.aria_label(label);
        }

        let clear_state = self.state.clone();
        let clear_btn = Button::new(ch("clear"))
            .size(px(20.))
            .p(px(0.))
            .rounded_full()
            .accessibility_label("清空输入")
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(transparent_black())
                    .foreground(rgb(p.muted).into())
                    .hover(rgb(p.hover).into())
                    .active(rgb(p.pressed).into()),
            )
            .child(icon("close").with_size(px(11.5)))
            .on_click(move |_, w, c| {
                clear_state.update(c, |st, c| {
                    st.set_value("", w, c);
                });
                w.focus(&clear_state.focus_handle(c), c);
            });

        // Outer halo ring (2px soft focus glow without layout shift)
        div()
            .id(ch("shell"))
            .w_full()
            .p(px(2.))
            .rounded(px(10.))
            .bg(halo)
            .on_hover(move |is_hovered, w, c| {
                hover_state.update(c, |s, _| *s = *is_hovered);
                w.refresh();
            })
            .child(
                div()
                    .w_full()
                    .h(px(self.height))
                    .pl(px(if self.leading_icon.is_some() { 9. } else { 10. }))
                    .pr(px(if self.clearable && has_value { 5. } else { 8. }))
                    .rounded(px(8.))
                    .bg(bg)
                    .border_1()
                    .border_color(border)
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .when_some(self.leading_icon, |d, name| {
                        d.child(
                            div()
                                .flex_shrink_0()
                                .text_color(icon_fg)
                                .child(icon(name).with_size(px(13.5))),
                        )
                    })
                    .child(div().flex_1().min_w_0().child(input))
                    .when(self.clearable && has_value, |d| {
                        d.child(div().flex_shrink_0().child(clear_btn))
                    }),
            )
    }
}

/// MarkVerse native multi-line textarea wrapping `gpui_kit::Textarea` inside the
/// same animated focus-halo & recessed surface language as [`UiTextField`].
#[derive(IntoElement)]
pub(crate) struct UiTextArea {
    id: ElementId,
    state: Entity<TextareaState>,
    palette: Palette,
    height: f32,
    recessed: bool,
    aria_label: Option<SharedString>,
}

impl UiTextArea {
    pub fn new(id: impl Into<ElementId>, state: &Entity<TextareaState>, palette: Palette) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            palette,
            height: 92.,
            recessed: false,
            aria_label: None,
        }
    }

    pub fn height(mut self, h: f32) -> Self {
        self.height = h;
        self
    }

    pub fn recessed(mut self) -> Self {
        self.recessed = true;
        self
    }

    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }
}

impl RenderOnce for UiTextArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let ch = |name: &str| ElementId::NamedChild(self.id.clone().into(), name.to_owned().into());
        let hover_state = window.use_keyed_state(ch("hov"), cx, |_, _| false);
        let hovered = *hover_state.read(cx);
        let focused = self.state.focus_handle(cx).is_focused(window);

        let rest_bg = if self.recessed {
            rgb(mix_rgb(p.paper, p.rail, if p.dark { 0.55 } else { 0.50 }))
        } else {
            rgb(p.paper)
        };
        let bg_target: Hsla = if focused {
            rgb(p.paper).into()
        } else {
            rest_bg.into()
        };
        let border_target: Hsla = if focused {
            rgb(p.accent).into()
        } else if hovered {
            rgb(mix_rgb(p.edge, p.muted, 0.28)).into()
        } else {
            rgb(p.edge).into()
        };
        let halo_target: Hsla = if focused {
            p.accent_soft(if p.dark { 0.24 } else { 0.15 })
        } else {
            Hsla {
                a: 0.,
                ..rgb(p.accent).into()
            }
        };

        let bg = motion::transition(
            ch("bg"),
            bg_target,
            Transition::new(MOTION_FAST),
            window,
            cx,
        );
        let border = motion::transition(
            ch("bd"),
            border_target,
            Transition::new(MOTION_FAST),
            window,
            cx,
        );
        let halo = motion::transition(
            ch("halo"),
            halo_target,
            Transition::new(MOTION_FAST),
            window,
            cx,
        );

        let mut textarea = Textarea::new(&self.state)
            .appearance(false)
            .bordered(false)
            .h(px((self.height - 12.).max(48.)));
        if let Some(label) = self.aria_label {
            textarea = textarea.aria_label(label);
        }

        div()
            .id(ch("shell"))
            .w_full()
            .p(px(2.))
            .rounded(px(10.))
            .bg(halo)
            .on_hover(move |is_hovered, w, c| {
                hover_state.update(c, |s, _| *s = *is_hovered);
                w.refresh();
            })
            .child(
                div()
                    .w_full()
                    .min_h(px(self.height))
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .bg(bg)
                    .border_1()
                    .border_color(border)
                    .child(textarea),
            )
    }
}
