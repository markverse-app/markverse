use crate::desktop::{assets::icon, theme::Palette};
use gpui_kit::{
    IntoElement,
    component::{
        Disableable, Selectable, Sizable,
        button::{Button, ButtonVariants},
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

/// MarkVerse unified action button backed by GPUI Kit's native [`Button`] variants
/// (`.primary()`, `.outline()`, `.ghost()`, `.danger()`), driven by `ThemeColor`.
#[derive(IntoElement)]
pub(crate) struct UiButton {
    id: ElementId,
    label: SharedString,
    leading_icon: Option<&'static str>,
    tone: ButtonTone,
    scale: ButtonScale,
    palette: Palette,
    disabled: bool,
    loading: bool,
    active: bool,
    accent: bool,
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
            loading: false,
            active: false,
            accent: false,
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

    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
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
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let (height, pad_x, radius, font_sz, icon_sz) = match self.scale {
            ButtonScale::Sm => (26., 9., 6.5, 12., 13.),
            ButtonScale::Md => (30., 12., 7.5, 12.5, 14.),
            ButtonScale::Lg => (34., 14., 8., 13., 15.),
        };

        let mut btn = Button::new(self.id)
            .h(px(height))
            .px(px(pad_x))
            .rounded(px(radius))
            .disabled(self.disabled)
            .loading(self.loading)
            .selected(self.active)
            .when(!self.disabled && !self.loading, |b| b.cursor_pointer())
            .accessibility_label(self.label.clone())
            .when(self.full_width, |b| b.w_full())
            .when_some(self.tooltip, |b, tip| b.tooltip(tip));

        btn = match self.tone {
            ButtonTone::Primary => btn.primary(),
            ButtonTone::Secondary => btn.outline().when(!self.disabled, |b| b.shadow_xs()),
            ButtonTone::Ghost => btn.ghost(),
            ButtonTone::Danger => btn.danger().outline(),
        };

        if self.active && matches!(self.tone, ButtonTone::Secondary | ButtonTone::Ghost) {
            btn = btn
                .bg(p.accent_soft(if p.dark { 0.20 } else { 0.12 }))
                .text_color(rgb(p.accent))
                .when(matches!(self.tone, ButtonTone::Secondary), |b| {
                    b.border_color(p.accent_soft(0.55))
                });
        } else if self.accent && matches!(self.tone, ButtonTone::Secondary | ButtonTone::Ghost) {
            btn = btn.text_color(rgb(p.accent));
        }

        btn = btn.child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(5.5))
                .text_size(px(font_sz))
                .font_weight(FontWeight::NORMAL)
                .when(!self.loading, |d| {
                    d.when_some(self.leading_icon, |d, name| {
                        d.child(icon(name).with_size(px(icon_sz)).flex_shrink_0())
                    })
                })
                .child(self.label),
        );

        if let Some(handler) = self.on_click {
            btn = btn.on_click(move |ev, w, c| handler(ev, w, c));
        }

        btn
    }
}
