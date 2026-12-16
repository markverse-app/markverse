use super::UiKbd;
use crate::desktop::{
    assets::icon,
    controls::IconButton,
    theme::{Palette, mix_rgb},
};
use gpui_kit::{IntoElement, base::FocusTrapElement, component::Sizable, prelude::*, *};
use std::rc::Rc;

type Callback = Rc<dyn Fn(&mut Window, &mut App)>;
type KeyHandler = Rc<dyn Fn(&KeyDownEvent, &mut Window, &mut App)>;
type MouseHandler = Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;

/// Clamps an anchored popover origin inside the window bounds with safe margins.
pub(crate) fn clamp_popover_origin(
    anchor: Point<Pixels>,
    width: f32,
    min_bottom_margin: f32,
    viewport: Size<Pixels>,
) -> Point<Pixels> {
    let max_x = (f32::from(viewport.width) - width - 8.0).max(8.0);
    let max_y = (f32::from(viewport.height) - min_bottom_margin).max(48.0);
    point(
        px(f32::from(anchor.x).clamp(8.0, max_x)),
        px(f32::from(anchor.y).clamp(48.0, max_y)),
    )
}

/// Computes `(left, bottom_inset, max_height)` for a popover anchored above `anchor.y`.
pub(crate) fn clamp_popover_above(
    anchor: Point<Pixels>,
    width: f32,
    viewport: Size<Pixels>,
) -> (Pixels, Pixels, Pixels) {
    let vw = f32::from(viewport.width);
    let vh = f32::from(viewport.height);
    let max_x = (vw - width - 8.0).max(8.0);
    let left = f32::from(anchor.x).clamp(8.0, max_x);
    let min_bottom_y = (48.0 + 80.0_f32).min(vh);
    let max_bottom_y = (vh - 12.0).max(min_bottom_y);
    let bottom_y = f32::from(anchor.y).clamp(min_bottom_y, max_bottom_y);
    let bottom_inset = (vh - bottom_y).max(12.0);
    let max_height = (bottom_y - 48.0).max(80.0);
    (px(left), px(bottom_inset), px(max_height))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DialogTone {
    Neutral,
    Warning,
    Danger,
}

/// MarkVerse unified modal dialog frame (`UiDialog`).
///
/// Enforces consistent backdrop scrim, hairline floating elevation, structured
/// header / scrollable body / separated footer rhythm, focus trapping, and
/// `Esc` / close affordances across all 16 theme palettes.
#[derive(IntoElement)]
pub(crate) struct UiDialog {
    title: SharedString,
    subtitle: Option<SharedString>,
    tone: DialogTone,
    palette: Palette,
    width: f32,
    progress: f32,
    interactive: bool,
    dismiss_on_backdrop: bool,
    show_esc_hint: bool,
    compact_body: bool,
    focus: FocusHandle,
    on_dismiss: Callback,
    on_key_down: Option<KeyHandler>,
    body: Vec<AnyElement>,
    footer_left: Vec<AnyElement>,
    footer_right: Vec<AnyElement>,
}

impl UiDialog {
    pub fn new(
        title: impl Into<SharedString>,
        palette: Palette,
        focus: FocusHandle,
        progress: f32,
        interactive: bool,
        on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            title: title.into(),
            subtitle: None,
            tone: DialogTone::Neutral,
            palette,
            width: 440.0,
            progress,
            interactive,
            dismiss_on_backdrop: false,
            show_esc_hint: true,
            compact_body: false,
            focus,
            on_dismiss: Rc::new(on_dismiss),
            on_key_down: None,
            body: Vec::new(),
            footer_left: Vec::new(),
            footer_right: Vec::new(),
        }
    }

    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn tone(mut self, tone: DialogTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    pub fn dismiss_on_backdrop(mut self, dismiss: bool) -> Self {
        self.dismiss_on_backdrop = dismiss;
        self
    }

    pub fn compact_body(mut self) -> Self {
        self.compact_body = true;
        self
    }

    pub fn on_key_down(
        mut self,
        handler: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_key_down = Some(Rc::new(handler));
        self
    }

    pub fn body_child(mut self, el: impl IntoElement) -> Self {
        self.body.push(el.into_any_element());
        self
    }

    pub fn body_when_some<T>(self, opt: Option<T>, f: impl FnOnce(Self, T) -> Self) -> Self {
        if let Some(v) = opt { f(self, v) } else { self }
    }

    pub fn footer_left(mut self, el: impl IntoElement) -> Self {
        self.footer_left.push(el.into_any_element());
        self
    }

    pub fn footer_right(mut self, el: impl IntoElement) -> Self {
        self.footer_right.push(el.into_any_element());
        self
    }

    pub fn footer_when(self, cond: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if cond { f(self) } else { self }
    }
}

impl RenderOnce for UiDialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let viewport = window.viewport_size();
        let card_w = self
            .width
            .min((f32::from(viewport.width) - 48.0).max(300.0));
        let max_h = (viewport.height - px(64.)).max(px(220.));
        let shift = if cx.reduce_motion() {
            0.0_f32
        } else {
            (1.0 - self.progress) * if self.interactive { -4.0 } else { -2.0 }
        };

        let tone_badge = match self.tone {
            DialogTone::Neutral => None,
            DialogTone::Warning => Some(("recovery", p.warning())),
            DialogTone::Danger => Some(("close", p.danger())),
        };

        let close_cb = self.on_dismiss.clone();
        let header = div()
            .flex_shrink_0()
            .px(px(20.))
            .pt(px(16.))
            .pb(px(12.))
            .border_b_1()
            .border_color(Hsla {
                a: 0.48,
                ..rgb(p.edge).into()
            })
            .flex()
            .items_start()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .when_some(tone_badge, |d, (ic, hex)| {
                        d.child(
                            div()
                                .size(px(26.))
                                .flex_shrink_0()
                                .rounded(px(7.))
                                .bg(Hsla {
                                    a: if p.dark { 0.18 } else { 0.10 },
                                    ..rgb(hex).into()
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(hex))
                                .child(icon(ic).with_size(px(14.))),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(14.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.ink))
                                    .text_ellipsis()
                                    .child(self.title.clone()),
                            )
                            .when_some(self.subtitle, |d, sub| {
                                d.child(
                                    div().text_size(px(12.)).text_color(rgb(p.muted)).child(sub),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .mt(px(-2.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .when(self.show_esc_hint, |d| {
                        d.child(UiKbd::new("Esc", p).compact())
                    })
                    .child(
                        IconButton::new(
                            "close-panel",
                            "close",
                            crate::i18n::current().close_esc,
                            p,
                        )
                        .compact()
                        .quiet()
                        .on_click(move |_, w, c| close_cb(w, c)),
                    ),
            );

        let body_pad_x = if self.compact_body { 14.0 } else { 20.0 };
        let body_pad_y = if self.compact_body { 12.0 } else { 16.0 };
        let body = div()
            .id("dialog-scroll-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(body_pad_x))
            .py(px(body_pad_y))
            .flex()
            .flex_col()
            .gap(px(if self.compact_body { 8. } else { 12. }))
            .children(self.body);

        let has_footer = !self.footer_left.is_empty() || !self.footer_right.is_empty();
        let footer_bg = mix_rgb(p.paper, p.rail, if p.dark { 0.36 } else { 0.42 });
        let footer = has_footer.then(|| {
            div()
                .flex_shrink_0()
                .px(px(20.))
                .py(px(13.))
                .bg(rgb(footer_bg))
                .rounded_bl(px(13.))
                .rounded_br(px(13.))
                .border_t_1()
                .border_color(Hsla {
                    a: 0.48,
                    ..rgb(p.edge).into()
                })
                .flex()
                .items_center()
                .gap(px(8.))
                .children(self.footer_left)
                .child(div().flex_1())
                .children(self.footer_right)
        });

        let card = div()
            .id("panel-body")
            .w(px(card_w))
            .max_h(max_h)
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(rgb(p.paper))
            .border_1()
            .border_color(rgb(p.edge))
            .rounded(px(14.))
            .shadow_lg()
            .opacity(self.progress)
            .relative()
            .top(px(shift))
            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, c| c.stop_propagation())
            .on_scroll(|_, _, c| c.stop_propagation())
            .child(header)
            .child(body)
            .children(footer)
            .when(!self.interactive, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation()),
                )
            });

        let dismiss_backdrop = self.dismiss_on_backdrop;
        let backdrop_cb = self.on_dismiss.clone();
        let key_cb = self.on_key_down;
        let overlay = div()
            .id("modal")
            .role(Role::Dialog)
            .aria_label(self.title)
            .track_focus(&self.focus)
            .when(self.interactive, |d| {
                d.occlude().on_scroll(|_, _, c| c.stop_propagation())
            })
            .when_some(key_cb, |d, handler| {
                d.on_key_down(move |ev, w, c| handler(ev, w, c))
            })
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(Hsla {
                a: self.progress * if p.dark { 0.48 } else { 0.18 },
                ..black()
            })
            .when(self.interactive, |d| {
                let backdrop_right = backdrop_cb.clone();
                d.on_mouse_down(MouseButton::Left, move |_, w, c| {
                    c.stop_propagation();
                    if dismiss_backdrop {
                        backdrop_cb(w, c);
                    }
                })
                .on_mouse_down(MouseButton::Right, move |_, w, c| {
                    c.stop_propagation();
                    if dismiss_backdrop {
                        backdrop_right(w, c);
                    }
                })
            })
            .child(card);

        if self.interactive {
            overlay
                .focus_trap("workbench-dialog", &self.focus)
                .into_any_element()
        } else {
            overlay.into_any_element()
        }
    }
}

/// MarkVerse anchored floating popover / menu overlay (`UiPopover`).
///
/// Renders an elevated floating card clamped cleanly to viewport bounds with
/// consistent hairline borders, subdued shadow, optional quiet header, click-outside
/// dismissal, scroll isolation, and keyboard event routing.
#[derive(IntoElement)]
pub(crate) struct UiPopover {
    title: SharedString,
    show_header: bool,
    palette: Palette,
    anchor: Point<Pixels>,
    anchor_above: bool,
    width: f32,
    min_bottom_margin: f32,
    compact: bool,
    progress: f32,
    interactive: bool,
    focus: FocusHandle,
    on_dismiss: Callback,
    on_key_down: Option<KeyHandler>,
    on_right_click_outside: Option<MouseHandler>,
    children: Vec<AnyElement>,
}

impl UiPopover {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        title: impl Into<SharedString>,
        palette: Palette,
        anchor: Point<Pixels>,
        width: f32,
        focus: FocusHandle,
        progress: f32,
        interactive: bool,
        on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            title: title.into(),
            show_header: true,
            palette,
            anchor,
            anchor_above: false,
            width,
            min_bottom_margin: 248.0,
            compact: false,
            progress,
            interactive,
            focus,
            on_dismiss: Rc::new(on_dismiss),
            on_key_down: None,
            on_right_click_outside: None,
            children: Vec::new(),
        }
    }

    pub fn headerless(mut self) -> Self {
        self.show_header = false;
        self
    }

    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    /// Anchor the popover's bottom edge at `anchor.y` so it opens upward cleanly.
    pub fn above(mut self) -> Self {
        self.anchor_above = true;
        self
    }

    pub fn on_key_down(
        mut self,
        handler: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_key_down = Some(Rc::new(handler));
        self
    }

    pub fn on_right_click_outside(
        mut self,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_right_click_outside = Some(Rc::new(handler));
        self
    }

    pub fn child(mut self, el: impl IntoElement) -> Self {
        self.children.push(el.into_any_element());
        self
    }
}

impl RenderOnce for UiPopover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let viewport = window.viewport_size();
        let (left, top_or_bottom, max_height, shift) = if self.anchor_above {
            let (left, bottom_inset, max_height) =
                clamp_popover_above(self.anchor, self.width, viewport);
            let shift = if cx.reduce_motion() {
                0.0_f32
            } else {
                (1.0 - self.progress) * if self.interactive { 4.0 } else { 2.0 }
            };
            (left, bottom_inset, max_height, shift)
        } else {
            let clamped =
                clamp_popover_origin(self.anchor, self.width, self.min_bottom_margin, viewport);
            let max_height = (viewport.height - clamped.y - px(32.)).max(px(160.));
            let shift = if cx.reduce_motion() {
                0.0_f32
            } else {
                (1.0 - self.progress) * if self.interactive { -4.0 } else { -2.0 }
            };
            (clamped.x, clamped.y, max_height, shift)
        };

        let close_cb = self.on_dismiss.clone();
        let header = self.show_header.then(|| {
            div()
                .h(px(28.))
                .flex_shrink_0()
                .pl(px(9.))
                .pr(px(2.))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(p.muted))
                        .font_weight(FontWeight::NORMAL)
                        .child(self.title.clone()),
                )
                .child(
                    IconButton::new("close-panel", "close", crate::i18n::current().close_esc, p)
                        .compact()
                        .quiet()
                        .on_click(move |_, w, c| close_cb(w, c)),
                )
        });

        let card = div()
            .id("panel-body")
            .test_support()
            .absolute()
            .left(left)
            .when(self.anchor_above, |d| d.bottom(top_or_bottom - px(shift)))
            .when(!self.anchor_above, |d| d.top(top_or_bottom + px(shift)))
            .w(px(self.width))
            .max_h(max_height)
            .overflow_y_scroll()
            .p(px(if self.compact { 4. } else { 6. }))
            .flex()
            .flex_col()
            .gap(px(if self.compact { 1. } else { 2. }))
            .bg(rgb(p.paper))
            .border_1()
            .border_color(Hsla {
                a: if self.compact { 0.85 } else { 1.0 },
                ..rgb(p.edge).into()
            })
            .rounded(px(if self.compact { 9. } else { 10. }))
            .shadow_lg()
            .opacity(self.progress)
            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, c| c.stop_propagation())
            .on_scroll(|_, _, c| c.stop_propagation())
            .children(header)
            .children(self.children)
            .when(!self.interactive, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation()),
                )
            });

        let dismiss_cb = self.on_dismiss.clone();
        let dismiss_right = self.on_dismiss.clone();
        let right_click_outside = self.on_right_click_outside.clone();
        let key_cb = self.on_key_down;
        let overlay = div()
            .id("modal")
            .role(Role::Menu)
            .aria_label(self.title)
            .track_focus(&self.focus)
            .when(self.interactive, |d| {
                d.occlude().on_scroll(|_, _, c| c.stop_propagation())
            })
            .when_some(key_cb, |d, handler| {
                d.on_key_down(move |ev, w, c| handler(ev, w, c))
            })
            .absolute()
            .inset_0()
            .when(self.interactive, |d| {
                d.on_mouse_down(MouseButton::Left, move |_, w, c| {
                    c.stop_propagation();
                    dismiss_cb(w, c);
                })
                .on_mouse_down(MouseButton::Right, move |ev, w, c| {
                    c.stop_propagation();
                    if let Some(ref handler) = right_click_outside {
                        handler(ev, w, c);
                    } else {
                        dismiss_right(w, c);
                    }
                })
            })
            .child(card);

        if self.interactive {
            overlay
                .focus_trap("workbench-dialog", &self.focus)
                .into_any_element()
        } else {
            overlay.into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{clamp_popover_above, clamp_popover_origin};
    use gpui_kit::{point, px, size};

    #[::core::prelude::v1::test]
    fn popover_clamps_within_viewport_bounds() {
        let viewport = size(px(960.), px(640.));
        // Far right / bottom should clamp cleanly inside window margins
        let clamped = clamp_popover_origin(point(px(950.), px(600.)), 304.0, 248.0, viewport);
        assert_eq!(clamped.x, px(648.0));
        assert_eq!(clamped.y, px(392.0));

        // Negative / above titlebar should clamp to minimum safe insets
        let top_left = clamp_popover_origin(point(px(-20.), px(10.)), 208.0, 248.0, viewport);
        assert_eq!(top_left.x, px(8.0));
        assert_eq!(top_left.y, px(48.0));
    }

    #[::core::prelude::v1::test]
    fn popover_above_anchors_bottom_and_respects_titlebar_clearance() {
        let viewport = size(px(960.), px(640.));
        let (left, bottom_inset, max_height) =
            clamp_popover_above(point(px(8.), px(566.)), 320.0, viewport);
        assert_eq!(left, px(8.0));
        assert_eq!(bottom_inset, px(74.0));
        assert_eq!(max_height, px(518.0));

        // Horizontal clamping on far right and minimum bottom margin near window floor
        let (clamped_left, clamped_bottom, _) =
            clamp_popover_above(point(px(900.), px(639.)), 320.0, viewport);
        assert_eq!(clamped_left, px(632.0));
        assert_eq!(clamped_bottom, px(12.0));

        // Short viewport still keeps popover top edge clear of the 48px titlebar band
        let short_vp = size(px(640.), px(220.));
        let (_, short_bottom, short_max_h) =
            clamp_popover_above(point(px(8.), px(150.)), 320.0, short_vp);
        assert_eq!(short_bottom, px(70.0));
        assert_eq!(short_max_h, px(102.0));
        assert!(
            f32::from(short_vp.height) - f32::from(short_bottom) - f32::from(short_max_h) >= 48.0
        );
    }
}
