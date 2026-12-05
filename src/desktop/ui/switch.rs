use super::MOTION_UI;
use crate::desktop::theme::{Palette, mix_rgb};
use gpui_kit::{
    base::motion::{self, Transition},
    component::button::{Button, ButtonCustomVariant, ButtonVariants},
    prelude::*,
    *,
};
use std::rc::Rc;

type SwitchHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Tactile, animated toggle switch with smooth thumb glide (`motion::transition`),
/// press stretch micro-feedback, and full 16-palette contrast harmony.
#[derive(IntoElement)]
pub(crate) struct UiSwitch {
    id: ElementId,
    checked: bool,
    label: SharedString,
    palette: Palette,
    on_click: Option<SwitchHandler>,
}

impl UiSwitch {
    pub fn new(
        id: impl Into<ElementId>,
        checked: bool,
        label: impl Into<SharedString>,
        palette: Palette,
    ) -> Self {
        Self {
            id: id.into(),
            checked,
            label: label.into(),
            palette,
            on_click: None,
        }
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for UiSwitch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let ch = |name: &str| ElementId::NamedChild(self.id.clone().into(), name.to_owned().into());
        let pointer = window.use_keyed_state(ch("ptr"), cx, |_, _| (false, false));
        let (hovered, pressed) = *pointer.read(cx);

        // Checked: rich solid accent fill at rest; gentle hover/press modulation.
        // Unchecked: calm recessed neutral track; slightly richer neutral on hover.
        let off_rest = mix_rgb(p.rail, p.edge, if p.dark { 0.65 } else { 0.72 });
        let off_hover = mix_rgb(p.rail, p.muted, if p.dark { 0.28 } else { 0.24 });
        let off_pressed = mix_rgb(p.rail, p.muted, if p.dark { 0.36 } else { 0.34 });

        let track_target: Hsla = if self.checked {
            if pressed {
                rgb(p.accent_pressed()).into()
            } else if hovered {
                rgb(p.accent_hover()).into()
            } else {
                rgb(p.accent).into()
            }
        } else if pressed {
            rgb(off_pressed).into()
        } else if hovered {
            rgb(off_hover).into()
        } else {
            rgb(off_rest).into()
        };

        let track_bg = motion::transition(
            ch("track"),
            track_target,
            Transition::new(MOTION_UI),
            window,
            cx,
        );

        let thumb_w = motion::transition(
            ch("thumb-w"),
            if pressed && !cx.reduce_motion() {
                19.0_f32
            } else {
                16.0_f32
            },
            Transition::new(std::time::Duration::from_millis(90)),
            window,
            cx,
        );
        // Track width = 38px, border = 1px each side -> 36px inner, inset = 2px:
        // Off: left = 2px; On: left = 36 - 2 - thumb_w
        let target_x = if self.checked { 34.0 - thumb_w } else { 2.0 };
        let thumb_x = motion::transition(
            ch("thumb-x"),
            target_x,
            Transition::new(MOTION_UI),
            window,
            cx,
        );

        let thumb_bg = if self.checked {
            rgb(p.on_accent())
        } else if p.dark {
            rgb(p.ink)
        } else {
            rgb(0xffffff)
        };
        let track_border: Hsla = if self.checked {
            track_bg
        } else {
            Hsla {
                a: if p.dark { 0.90 } else { 0.85 },
                ..rgb(p.edge).into()
            }
        };

        // Note: apply `.bg(track_bg)` directly on Button (bypassing gpui-component's
        // `ButtonVariant::Custom::bg_color`, which washes normal state to 20% opacity).
        let mut btn = Button::new(self.id.clone())
            .accessibility_label(self.label)
            .w(px(38.))
            .h(px(22.))
            .p(px(0.))
            .rounded_full()
            .border_1()
            .border_color(track_border)
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(track_bg)
                    .foreground(thumb_bg.into())
                    .hover(track_bg)
                    .active(track_bg),
            )
            .bg(track_bg)
            .child(
                div().relative().size_full().child(
                    div()
                        .absolute()
                        .top(px(2.))
                        .left(px(thumb_x))
                        .w(px(thumb_w))
                        .h(px(16.))
                        .rounded_full()
                        .bg(thumb_bg)
                        .shadow_xs(),
                ),
            );

        if let Some(handler) = self.on_click {
            btn = btn.on_click(move |ev, w, c| handler(ev, w, c));
        }

        div()
            .id(ch("wrap"))
            .flex_shrink_0()
            .on_hover({
                let pointer = pointer.clone();
                move |is_hovered, w, c| {
                    pointer.update(c, |s, _| {
                        s.0 = *is_hovered;
                        if !is_hovered {
                            s.1 = false;
                        }
                    });
                    w.refresh();
                }
            })
            .on_mouse_down(MouseButton::Left, {
                let pointer = pointer.clone();
                move |_, w, c| {
                    pointer.update(c, |s, _| s.1 = true);
                    w.refresh();
                }
            })
            .on_mouse_up(MouseButton::Left, {
                let pointer = pointer.clone();
                move |_, w, c| {
                    pointer.update(c, |s, _| s.1 = false);
                    w.refresh();
                }
            })
            .on_mouse_up_out(MouseButton::Left, move |_, w, c| {
                pointer.update(c, |s, _| s.1 = false);
                w.refresh();
            })
            .child(btn)
    }
}
