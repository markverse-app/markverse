use crate::desktop::theme::{Palette, mix_rgb};
use gpui_kit::{component::ActiveTheme, prelude::*, *};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KbdTone {
    /// Quiet recessed pill for floating menus, slash lists, and command palettes.
    Subtle,
    /// Tactile elevated keycap for cheatsheets and cards on tinted `rail` surfaces.
    Keycap,
}

/// MarkVerse keyboard shortcut badge (`UiKbd`).
///
/// Renders platform-native shortcuts (`⌘S`, `⇧⌘M`, `Ctrl+Shift+M`, `F8`, `Esc`)
/// with crisp tabular alignment, hairline borders, and 16-palette contrast harmony.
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
        let (height, pad_x, font_sz, radius) = if self.compact {
            (18.0_f32, 4.5_f32, 10.0_f32, 4.0_f32)
        } else {
            match self.tone {
                KbdTone::Subtle => (19.0_f32, 5.5_f32, 10.5_f32, 4.5_f32),
                KbdTone::Keycap => (21.0_f32, 6.5_f32, 10.5_f32, 5.0_f32),
            }
        };

        let (bg, border, fg): (Hsla, Hsla, Hsla) = match self.tone {
            KbdTone::Subtle => {
                let surface = if self.active {
                    mix_rgb(p.paper, p.ink, if p.dark { 0.08 } else { 0.04 })
                } else {
                    mix_rgb(p.paper, p.rail, if p.dark { 0.65 } else { 0.72 })
                };
                let bg: Hsla = rgb(surface).into();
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
                let fg = if self.active {
                    Hsla {
                        a: 0.92,
                        ..rgb(p.ink).into()
                    }
                } else {
                    Hsla {
                        a: 0.84,
                        ..rgb(p.muted).into()
                    }
                };
                (bg, border, fg)
            }
            KbdTone::Keycap => {
                let bg: Hsla = rgb(p.paper).into();
                let border: Hsla = rgb(p.edge).into();
                let fg: Hsla = rgb(p.muted).into();
                (bg, border, fg)
            }
        };

        let is_keycap = matches!(self.tone, KbdTone::Keycap);
        div()
            .flex_shrink_0()
            .h(px(height))
            .min_w(px(height))
            .px(px(pad_x))
            .rounded(px(radius))
            .bg(bg)
            .border_1()
            .border_color(border)
            .when(is_keycap, |d| d.shadow_xs())
            .flex()
            .items_center()
            .justify_center()
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(px(font_sz))
            .font_weight(FontWeight::NORMAL)
            .text_color(fg)
            .whitespace_nowrap()
            .child(self.label)
    }
}
