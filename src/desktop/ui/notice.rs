//! Unified 3-tier Error & Feedback components (`UiInlineNotice` for L1 inline banners
//! backed by GPUI Kit's native [`Alert`], `UiToast` for L2 floating transient notifications)
//! adhering to MarkVerse's Error & Feedback Standard in `DESIGN.md`.

use crate::desktop::{assets::icon, theme::Palette};
use gpui_kit::{
    IntoElement,
    component::{
        ActiveTheme, Sizable,
        alert::Alert,
        button::{Button, ButtonVariants},
        spinner::Spinner,
    },
    prelude::*,
    *,
};
use std::rc::Rc;

type DismissCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Unified calm loading indicator (`Spinner` + label) so async operations
/// (long-image rendering, folder search, directory scan, remote image fetch)
/// give clear, consistent motion feedback instead of static placeholder text.
pub(crate) struct UiLoading;

impl UiLoading {
    /// Centered block loading indicator for modal previews and empty-list panels.
    pub fn centered(label: impl Into<SharedString>, p: Palette) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .child(
                Spinner::new()
                    .with_size(px(20.))
                    .color(rgb(p.accent).into()),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(rgb(p.muted))
                    .child(label.into()),
            )
            .into_any_element()
    }

    /// Compact inline horizontal loading indicator for sidebar rows and media cards.
    pub fn inline(label: impl Into<SharedString>, p: Palette) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(7.))
            .child(
                Spinner::new()
                    .with_size(px(13.))
                    .color(rgb(p.accent).into()),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(p.muted))
                    .child(label.into()),
            )
            .into_any_element()
    }
}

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

/// L1 Inline Notice backed by GPUI Kit's native [`Alert`] (`Role::Alert`, semantic tone,
/// theme-driven tint/border, and native close button).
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
        // Use `Alert::banner()` so the leading icon and optional close button
        // stay vertically centered with the 12px/17px notice copy instead of
        // inheriting `Alert`'s hardcoded non-banner `mt(5px)` icon offset, then
        // restore the theme radius via `Styled`.
        let mut alert = match self.tone {
            FeedbackTone::Info => Alert::info(self.id, self.message),
            FeedbackTone::Success => Alert::success(self.id, self.message),
            FeedbackTone::Warning => Alert::warning(self.id, self.message),
            FeedbackTone::Error => Alert::error(self.id, self.message),
        }
        .banner()
        .xsmall()
        .rounded(cx.theme().radius)
        .text_size(px(12.))
        .line_height(px(17.));

        if self.palette.dark {
            alert = alert.text_color(rgb(self.palette.ink));
        }

        if let Some(cb) = self.on_dismiss {
            alert = alert.on_close(move |ev, w, c| cb(ev, w, c));
        }
        alert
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
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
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
                        .ghost()
                        .cursor_pointer()
                        .size(px(22.))
                        .p(px(0.))
                        .rounded(px(6.))
                        .accessibility_label(crate::i18n::current().close_toast)
                        .text_color(rgb(p.muted))
                        .child(icon("close").with_size(px(11.5)))
                        .on_click(move |ev, w, c| cb(ev, w, c)),
                )
            })
    }
}

#[cfg(all(test, feature = "render-check"))]
mod tests {
    use super::*;
    use crate::desktop::{self, assets::Assets, theme::resolve_palette};
    use gpui_kit::{HeadlessAppContext, test::TestWindowExt};
    use std::{cell::RefCell, rc::Rc, sync::Arc};

    #[::core::prelude::v1::test]
    fn inline_notice_renders_compact_and_aligned_in_light_and_dark() {
        struct Gallery {
            palette: Palette,
            bounds: Rc<RefCell<Vec<Bounds<Pixels>>>>,
        }
        impl Render for Gallery {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let p = self.palette;
                let bounds = self.bounds.clone();
                div()
                    .size_full()
                    .p(px(20.))
                    .bg(rgb(p.paper))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .on_children_prepainted(move |children, _, _| {
                        *bounds.borrow_mut() = children;
                    })
                    .child(UiInlineNotice::new("n-err", FeedbackTone::Error, "HTTP 404", p))
                    .child(
                        UiInlineNotice::new(
                            "n-err-close",
                            FeedbackTone::Error,
                            "接口地址或模型不存在，请检查 Base URL 与模型名（HTTP 404）",
                            p,
                        )
                        .on_dismiss(|_, _, _| {}),
                    )
                    .child(UiInlineNotice::new(
                        "n-multi",
                        FeedbackTone::Error,
                        "第一行错误说明：远程服务器返回 HTTP 404，请确认路径配置正确后重试，第二行自动换行内容。",
                        p,
                    ))
            }
        }

        for dark in [false, true] {
            let platform = gpui_kit::platform::current_platform(!cfg!(target_os = "windows"));
            let mut cx =
                HeadlessAppContext::with_asset_source(platform.text_system(), Arc::new(Assets));
            cx.update(desktop::init);
            let palette = resolve_palette(0, dark);
            cx.update(|c| palette.apply(None, c));
            let bounds = Rc::new(RefCell::new(Vec::new()));
            let handle: AnyWindowHandle = cx
                .open_window(size(px(520.), px(340.)), {
                    let bounds = bounds.clone();
                    move |window, c| {
                        let view = c.new(|_| Gallery { palette, bounds });
                        c.new(|c| gpui_kit::base::Root::new(view, window, c))
                    }
                })
                .unwrap()
                .into();
            cx.update_window(handle, |_, w, c| {
                w.render_frame(c);
            })
            .unwrap();
            let rects = bounds.borrow();
            assert_eq!(rects.len(), 3);
            let single = rects[0];
            let closeable = rects[1];
            let multi = rects[2];
            // Single-line 17px line-height + 2*6px padding + 2*1px border = 31px.
            // Without `.banner()`, Alert's hardcoded `mt(5px)` shifts the icon
            // downward off-center against the 12px/17px notice copy.
            assert!(
                single.size.height >= px(30.) && single.size.height <= px(33.),
                "unexpected single-line notice height: {:?}",
                single.size.height
            );
            assert!(closeable.size.height >= single.size.height);
            assert!(multi.size.height > single.size.height);
        }
    }
}
