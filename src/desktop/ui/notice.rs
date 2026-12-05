//! Unified 3-tier Error & Feedback components (`UiInlineNotice` for L1 inline banners,
//! `UiToast` for L2 floating transient notifications) adhering to MarkVerse's
//! Error & Feedback Standard in `DESIGN.md`.

use crate::desktop::{assets::icon, theme::Palette};
use gpui_kit::{
    component::{
        Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
    },
    prelude::*,
    *,
};
use std::rc::Rc;

type DismissCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Semantic tone for user-facing notices and toasts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FeedbackTone {
    Info,
    Success,
    Warning,
    Error,
}

impl FeedbackTone {
    fn color(self, p: Palette) -> u32 {
        match self {
            Self::Info => p.accent,
            Self::Success => 0x2F7D4A,
            Self::Warning => 0xB86E14,
            Self::Error => p.danger(),
        }
    }

    fn icon_name(self) -> &'static str {
        match self {
            Self::Info => "sparkles",
            Self::Success => "check",
            Self::Warning => "recovery",
            Self::Error => "close",
        }
    }
}

/// L1 Inline Notice: renders inside a dedicated tinted strip (never replacing muted
/// field helper copy) with semantic icon, restrained border, concise copy, and optional `×`.
#[derive(IntoElement)]
pub(crate) struct UiInlineNotice {
    id: ElementId,
    tone: FeedbackTone,
    message: SharedString,
    palette: Palette,
    on_dismiss: Option<DismissCallback>,
}

impl UiInlineNotice {
    pub fn new(
        id: impl Into<ElementId>,
        tone: FeedbackTone,
        message: impl Into<SharedString>,
        palette: Palette,
    ) -> Self {
        Self {
            id: id.into(),
            tone,
            message: message.into(),
            palette,
            on_dismiss: None,
        }
    }

    pub fn on_dismiss(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for UiInlineNotice {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let accent = self.tone.color(p);
        let bg = Hsla {
            a: if p.dark { 0.16 } else { 0.085 },
            ..rgb(accent).into()
        };
        let border = Hsla {
            a: if p.dark { 0.34 } else { 0.24 },
            ..rgb(accent).into()
        };
        let dismiss_id = ElementId::NamedChild(self.id.clone().into(), "dismiss".into());

        div()
            .id(self.id)
            .w_full()
            .px(px(10.))
            .py(px(7.))
            .rounded(px(8.))
            .bg(bg)
            .border_1()
            .border_color(border)
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .size(px(18.))
                    .rounded_full()
                    .flex_shrink_0()
                    .bg(Hsla {
                        a: if p.dark { 0.22 } else { 0.14 },
                        ..rgb(accent).into()
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(accent))
                    .child(icon(self.tone.icon_name()).with_size(px(11.))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .text_color(if p.dark { rgb(p.ink) } else { rgb(accent) })
                    .child(self.message),
            )
            .when_some(self.on_dismiss, |d, cb| {
                d.child(
                    Button::new(dismiss_id)
                        .size(px(20.))
                        .p(px(0.))
                        .rounded(px(5.))
                        .accessibility_label("关闭提示")
                        .custom(
                            ButtonCustomVariant::new(cx)
                                .color(transparent_black())
                                .foreground(rgb(accent).into())
                                .hover(Hsla {
                                    a: 0.14,
                                    ..rgb(accent).into()
                                })
                                .active(Hsla {
                                    a: 0.22,
                                    ..rgb(accent).into()
                                }),
                        )
                        .bg(transparent_black())
                        .child(icon("close").with_size(px(11.)))
                        .on_click(move |ev, w, c| cb(ev, w, c)),
                )
            })
    }
}

/// L2 Transient Toast: quiet floating notification anchored cleanly above the footer
/// without shifting editor layout.
#[derive(IntoElement)]
pub(crate) struct UiToast {
    id: ElementId,
    tone: FeedbackTone,
    message: SharedString,
    palette: Palette,
    on_dismiss: Option<DismissCallback>,
}

impl UiToast {
    pub fn new(
        id: impl Into<ElementId>,
        tone: FeedbackTone,
        message: impl Into<SharedString>,
        palette: Palette,
    ) -> Self {
        Self {
            id: id.into(),
            tone,
            message: message.into(),
            palette,
            on_dismiss: None,
        }
    }

    pub fn on_dismiss(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for UiToast {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let accent = match self.tone {
            FeedbackTone::Error | FeedbackTone::Warning => self.tone.color(p),
            FeedbackTone::Info | FeedbackTone::Success => p.accent,
        };
        let dismiss_id = ElementId::NamedChild(self.id.clone().into(), "dismiss".into());

        div()
            .id(self.id)
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
            .max_w(px(360.))
            .px(px(12.))
            .py(px(8.))
            .rounded(px(10.))
            .bg(rgb(p.paper))
            .border_1()
            .border_color(Hsla {
                a: if p.dark { 0.68 } else { 0.78 },
                ..rgb(p.edge).into()
            })
            .shadow_md()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .size(px(20.))
                    .rounded_full()
                    .flex_shrink_0()
                    .bg(Hsla {
                        a: if p.dark { 0.22 } else { 0.13 },
                        ..rgb(accent).into()
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(accent))
                    .child(icon(self.tone.icon_name()).with_size(px(11.5))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(12.5))
                    .line_height(px(17.5))
                    .text_color(rgb(p.ink))
                    .child(self.message),
            )
            .when_some(self.on_dismiss, |d, cb| {
                d.child(
                    Button::new(dismiss_id)
                        .size(px(22.))
                        .p(px(0.))
                        .rounded(px(6.))
                        .accessibility_label("关闭通知")
                        .custom(
                            ButtonCustomVariant::new(cx)
                                .color(transparent_black())
                                .foreground(rgb(p.muted).into())
                                .hover(rgb(p.hover).into())
                                .active(rgb(p.pressed).into()),
                        )
                        .bg(transparent_black())
                        .child(icon("close").with_size(px(11.5)))
                        .on_click(move |ev, w, c| cb(ev, w, c)),
                )
            })
    }
}
