use super::{assets::icon, theme::Palette};
use gpui_kit::{
    IntoElement,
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
    accent: bool,
    danger: bool,
    disabled: bool,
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
            accent: false,
            danger: false,
            disabled: false,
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

    pub fn accent(mut self, accent: bool) -> Self {
        self.accent = accent;
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn compact(mut self) -> Self {
        self.glyph_size = 15.5;
        self.button = self.button.size(px(28.)).rounded(px(7.));
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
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
        let mut btn = self
            .button
            .selected(self.active)
            .when(!self.disabled, |b| b.cursor_pointer());

        if self.active {
            btn = btn
                .bg(p.accent_soft(if p.dark { 0.24 } else { 0.13 }))
                .text_color(rgb(p.accent));
        } else if self.accent {
            btn = btn.text_color(rgb(p.accent));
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

/// Interactive Magic Wand icon with a damped hover flick and continuous
/// gentle wave while AI is actively casting/streaming (respects `reduce_motion`).
#[derive(IntoElement)]
pub(in crate::desktop) struct AnimatedWand {
    id: ElementId,
    size: Pixels,
    casting: bool,
    external_epoch: Option<u64>,
}

impl AnimatedWand {
    pub fn new(id: impl Into<ElementId>, size: Pixels) -> Self {
        Self {
            id: id.into(),
            size,
            casting: false,
            external_epoch: None,
        }
    }

    pub fn casting(mut self, casting: bool) -> Self {
        self.casting = casting;
        self
    }

    pub fn trigger_epoch(mut self, epoch: u64) -> Self {
        self.external_epoch = Some(epoch);
        self
    }
}

impl RenderOnce for AnimatedWand {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use std::{sync::Arc, time::Duration};
        if cx.reduce_motion() {
            return icon("wand")
                .with_size(self.size)
                .flex_shrink_0()
                .into_any_element();
        }
        let state = window.use_keyed_state(
            ElementId::NamedChild(Arc::new(self.id.clone()), "hover".into()),
            cx,
            |_, _| (false, 0u64),
        );
        let (_, local_epoch) = *state.read(cx);
        let epoch = self.external_epoch.unwrap_or(local_epoch);
        let size = self.size;
        let wand = if self.casting {
            icon("wand")
                .with_size(size)
                .flex_shrink_0()
                .with_animation(
                    ElementId::NamedChild(Arc::new(self.id.clone()), "cast".into()),
                    Animation::new(Duration::from_millis(950)).repeat(),
                    |el, delta| {
                        let angle = (delta * std::f32::consts::TAU).sin() * 0.22;
                        el.transform(Transformation::rotate(radians(angle)))
                    },
                )
                .into_any_element()
        } else if epoch > 0 {
            icon("wand")
                .with_size(size)
                .flex_shrink_0()
                .with_animation(
                    ElementId::NamedChild(
                        Arc::new(self.id.clone()),
                        format!("flick-{epoch}").into(),
                    ),
                    Animation::new(Duration::from_millis(520)),
                    |el, delta| {
                        let angle =
                            (delta * 3.0 * std::f32::consts::PI).sin() * (1.0 - delta) * -0.30;
                        el.transform(Transformation::rotate(radians(angle)))
                    },
                )
                .into_any_element()
        } else {
            icon("wand")
                .with_size(size)
                .flex_shrink_0()
                .into_any_element()
        };

        let mut wrap = div()
            .id(self.id)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(wand);
        if self.external_epoch.is_none() {
            let state_hover = state.clone();
            wrap = wrap.on_hover(move |&is_hovered, w, cx| {
                let mut changed = false;
                state_hover.update(cx, |st, _| {
                    if is_hovered && !st.0 {
                        st.0 = true;
                        st.1 = st.1.wrapping_add(1).max(1);
                        changed = true;
                    } else if !is_hovered && st.0 {
                        st.0 = false;
                    }
                });
                if changed {
                    w.refresh();
                }
            });
        }
        wrap.into_any_element()
    }
}
