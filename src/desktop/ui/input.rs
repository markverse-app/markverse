use crate::desktop::{
    assets::icon,
    theme::{Palette, mix_rgb},
};
use gpui_kit::{
    IntoElement,
    component::{
        Sizable,
        input::{Input, InputState, Textarea, TextareaState},
    },
    prelude::*,
    *,
};

/// MarkVerse text / search field backed by GPUI Kit's native [`Input`]
/// (native border, focus ring, `.prefix()` leading icon, `.cleanable()` clear button,
/// and `.mask_toggle()` password reveal).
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
        let focused = self.state.focus_handle(cx).is_focused(window);
        let icon_fg: Hsla = if focused {
            rgb(p.accent).into()
        } else {
            Hsla {
                a: 0.78,
                ..rgb(p.muted).into()
            }
        };

        let mut input = Input::new(&self.state)
            .cleanable(self.clearable)
            .when(self.height <= 28., |i| i.xsmall())
            .when(self.height > 28., |i| i.small())
            .when(self.mask_toggle, |i| i.mask_toggle())
            .when_some(self.aria_label, |i, label| i.aria_label(label))
            .when_some(self.leading_icon, |i, name| {
                i.prefix(
                    div()
                        .flex_shrink_0()
                        .text_color(icon_fg)
                        .child(icon(name).with_size(px(13.5))),
                )
            });

        // Apply custom height and semantic surface/error overrides via `Styled`.
        input = Styled::h(input, px(self.height)).w_full();
        if self.recessed && !focused {
            input = input.bg(rgb(mix_rgb(
                p.paper,
                p.rail,
                if p.dark { 0.55 } else { 0.50 },
            )));
        }
        if self.invalid {
            input = input.border_color(rgb(p.danger()));
        }

        div().id(self.id).w_full().child(input)
    }
}

/// MarkVerse multi-line textarea backed by GPUI Kit's native [`Textarea`].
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
        let focused = self.state.focus_handle(cx).is_focused(window);
        let mut textarea = Textarea::new(&self.state)
            .h(px(self.height))
            .w_full()
            .when_some(self.aria_label, |t, label| t.aria_label(label));
        if self.recessed && !focused {
            textarea = textarea.bg(rgb(mix_rgb(
                p.paper,
                p.rail,
                if p.dark { 0.55 } else { 0.50 },
            )));
        }

        div().id(self.id).w_full().child(textarea)
    }
}
