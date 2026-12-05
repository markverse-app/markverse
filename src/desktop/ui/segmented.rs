use super::MOTION_FAST;
use crate::desktop::theme::Palette;
use gpui_kit::{
    base::motion::{self, Transition},
    component::button::{Button, ButtonCustomVariant, ButtonVariants},
    prelude::*,
    *,
};
use std::rc::Rc;

/// Refined segmented pill selector with recessed track, smooth per-segment
/// color interpolation, and raised active capsule across all 12 themes.
pub(crate) struct UiSegmented;

impl UiSegmented {
    pub fn render<V: 'static, T: Copy + PartialEq + 'static>(
        prefix: &'static str,
        options: &[(&'static str, T)],
        current: T,
        p: Palette,
        on_select: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + 'static,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Div {
        let on_select = Rc::new(on_select);
        let track_bg = Hsla {
            a: if p.dark { 0.88 } else { 0.72 },
            ..rgb(p.hover).into()
        };
        let track_border = Hsla {
            a: if p.dark { 0.70 } else { 0.50 },
            ..rgb(p.edge).into()
        };
        let clear = Hsla {
            a: 0.,
            ..Hsla::from(rgb(p.paper))
        };

        let mut row = div()
            .p(px(2.5))
            .rounded(px(8.5))
            .bg(track_bg)
            .border_1()
            .border_color(track_border)
            .flex()
            .items_center()
            .gap(px(2.));

        for (idx, (label, val)) in options.iter().enumerate() {
            let active = *val == current;
            let val = *val;
            let cb = on_select.clone();
            let seg_id = ElementId::NamedInteger(prefix.into(), idx as u64);
            let ch = |suffix: &str| {
                ElementId::NamedChild(seg_id.clone().into(), suffix.to_owned().into())
            };
            let bg = motion::transition(
                ch("bg"),
                if active { rgb(p.paper).into() } else { clear },
                Transition::new(MOTION_FAST),
                window,
                cx,
            );
            let fg = motion::transition(
                ch("fg"),
                rgb(if active { p.ink } else { p.muted }).into(),
                Transition::new(MOTION_FAST),
                window,
                cx,
            );
            let bd = motion::transition(
                ch("bd"),
                if active {
                    Hsla {
                        a: if p.dark { 0.75 } else { 0.55 },
                        ..rgb(p.edge).into()
                    }
                } else {
                    clear
                },
                Transition::new(MOTION_FAST),
                window,
                cx,
            );

            let hover_bg: Hsla = if active {
                rgb(p.paper).into()
            } else {
                Hsla {
                    a: if p.dark { 0.35 } else { 0.50 },
                    ..rgb(p.paper).into()
                }
            };
            let active_bg: Hsla = rgb(p.paper).into();
            row = row.child(
                Button::new((prefix, idx))
                    .h(px(25.))
                    .px(px(10.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(bd)
                    .text_size(px(12.))
                    .font_weight(FontWeight::NORMAL)
                    .custom(
                        ButtonCustomVariant::new(cx)
                            .color(bg)
                            .foreground(fg)
                            .hover(hover_bg)
                            .active(active_bg),
                    )
                    .bg(bg)
                    .when(active, |b| b.shadow_xs())
                    .label(*label)
                    .on_click(cx.listener(move |s, _, w, c| cb(s, val, w, c))),
            );
        }
        row
    }
}
