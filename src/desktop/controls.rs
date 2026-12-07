use super::{assets::icon, theme::Palette};
use gpui_kit::{
    component::{
        Disableable, Selectable, Sizable,
        button::{Button, ButtonVariants},
    },
    prelude::*,
    *,
};

/// Toolbar & chrome icon button backed by GPUI Kit's native ghost [`Button`]
/// (native hover/active/disabled states, focus ring, and managed tooltip).
#[derive(IntoElement)]
pub(super) struct IconButton {
    name: String,
    button: Button,
    palette: Palette,
    quiet: bool,
    active: bool,
    danger: bool,
    glyph_size: f32,
}

impl IconButton {
    pub fn new(
        id: impl Into<ElementId>,
        name: &str,
        label: impl AsRef<str>,
        palette: Palette,
    ) -> Self {
        let label = label.as_ref();
        Self {
            button: Button::new(id)
                .ghost()
                .accessibility_label(label.to_owned())
                .tooltip(label.to_owned())
                .size(px(32.))
                .p(px(0.))
                .rounded(px(7.))
                .flex_shrink_0(),
            name: name.into(),
            palette,
            quiet: false,
            active: false,
            danger: false,
            glyph_size: 16.,
        }
    }

    pub fn quiet(mut self) -> Self {
        self.quiet = true;
        self
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn compact(mut self) -> Self {
        self.glyph_size = 14.5;
        self.button = self.button.size(px(26.)).rounded(px(6.));
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.button = self.button.disabled(disabled);
        self
    }

    pub fn on_click(
        mut self,
        listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.button = self.button.on_click(listener);
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let mut btn = self.button.selected(self.active);

        if self.active {
            btn = btn
                .bg(p.accent_soft(if p.dark { 0.24 } else { 0.13 }))
                .text_color(rgb(p.accent));
        } else if self.quiet {
            btn = btn.text_color(rgb(p.muted));
        } else {
            btn = btn.text_color(rgb(p.ink));
        }

        if self.danger {
            btn = btn.text_color(rgb(p.danger()));
        }

        btn.child(icon(&self.name).with_size(px(self.glyph_size)))
    }
}
