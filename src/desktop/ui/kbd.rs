use crate::desktop::theme::{Palette, mix_rgb};
use gpui_kit::{
    IntoElement,
    component::{ActiveTheme, kbd::Kbd},
    prelude::*,
    *,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KbdTone {
    /// Quiet recessed pill for floating menus, slash lists, and command palettes.
    Subtle,
    /// Tactile elevated keycap for cheatsheets and cards on tinted `rail` surfaces.
    Keycap,
}

/// MarkVerse keyboard shortcut badge backed by GPUI Kit's native [`Kbd`].
#[derive(IntoElement)]
pub(crate) struct UiKbd {
    label: SharedString,
    palette: Palette,
    tone: KbdTone,
    compact: bool,
    active: bool,
}

impl UiKbd {
    pub fn new(label: impl Into<SharedString>, palette: Palette) -> Self {
        Self {
            label: label.into(),
            palette,
            tone: KbdTone::Subtle,
            compact: false,
            active: false,
        }
    }

    pub fn keycap(mut self) -> Self {
        self.tone = KbdTone::Keycap;
        self
    }

    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }
}

impl RenderOnce for UiKbd {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let is_keycap = matches!(self.tone, KbdTone::Keycap);
        let (height, pad_x, font_sz, radius) = if self.compact {
            (18.0_f32, 4.5_f32, 10.0_f32, 4.0_f32)
        } else if is_keycap {
            (21.0_f32, 6.5_f32, 10.5_f32, 5.0_f32)
        } else {
            (19.0_f32, 5.5_f32, 10.5_f32, 4.5_f32)
        };

        let mut kbd = Kbd::label(self.label)
            .when(is_keycap, |k| k.outline().shadow_xs())
            .h(px(height))
            .min_w(px(height))
            .px(px(pad_x))
            .py(px(0.))
            .rounded(px(radius))
            .flex()
            .items_center()
            .justify_center()
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(px(font_sz))
            .whitespace_nowrap();

        if !is_keycap {
            let border = Hsla {
                a: if self.active {
                    if p.dark { 0.90 } else { 0.95 }
                } else if p.dark {
                    0.68
                } else {
                    0.82
                },
                ..rgb(p.edge).into()
            };
            kbd = kbd.border_1().border_color(border);
            if self.active {
                let surface = mix_rgb(p.paper, p.ink, if p.dark { 0.08 } else { 0.04 });
                kbd = kbd.bg(rgb(surface)).text_color(Hsla {
                    a: 0.92,
                    ..rgb(p.ink).into()
                });
            }
        }

        kbd
    }
}
