use crate::desktop::{assets::icon, theme::Palette};
use gpui_kit::{
    IntoElement,
    component::{
        Disableable, Sizable,
        button::{Button, ButtonVariants},
    },
    prelude::*,
    *,
};
use std::rc::Rc;

type StepHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Integrated bordered numeric stepper (`-  16 px  +`) using native GPUI Kit
/// ghost [`Button`] controls with fixed-width value readout and disabled bounds.
#[derive(IntoElement)]
pub(crate) struct UiStepper {
    dec_id: ElementId,
    inc_id: ElementId,
    value_text: SharedString,
    dec_label: SharedString,
    inc_label: SharedString,
    can_dec: bool,
    can_inc: bool,
    palette: Palette,
    on_dec: Option<StepHandler>,
    on_inc: Option<StepHandler>,
}

impl UiStepper {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        dec_id: impl Into<ElementId>,
        inc_id: impl Into<ElementId>,
        value_text: impl Into<SharedString>,
        dec_label: impl Into<SharedString>,
        inc_label: impl Into<SharedString>,
        can_dec: bool,
        can_inc: bool,
        palette: Palette,
    ) -> Self {
        Self {
            dec_id: dec_id.into(),
            inc_id: inc_id.into(),
            value_text: value_text.into(),
            dec_label: dec_label.into(),
            inc_label: inc_label.into(),
            can_dec,
            can_inc,
            palette,
            on_dec: None,
            on_inc: None,
        }
    }

    pub fn on_dec(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_dec = Some(Rc::new(f));
        self
    }

    pub fn on_inc(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_inc = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for UiStepper {
    fn render(self, _: &mut Window, _cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let divider = Hsla {
            a: 0.55,
            ..rgb(p.edge).into()
        };

        let make_btn = |id: ElementId,
                        glyph: &'static str,
                        label: SharedString,
                        enabled: bool,
                        is_left: bool,
                        handler: Option<StepHandler>| {
            let mut b = Button::new(id)
                .ghost()
                .w(px(28.))
                .h(px(28.))
                .p(px(0.))
                .when(is_left, |b| b.rounded_l(px(7.)).rounded_r(px(0.)))
                .when(!is_left, |b| b.rounded_r(px(7.)).rounded_l(px(0.)))
                .disabled(!enabled)
                .when(enabled, |b| b.cursor_pointer())
                .accessibility_label(label.clone())
                .tooltip(label)
                .child(icon(glyph).with_size(px(13.)));
            if let Some(cb) = handler {
                b = b.on_click(move |ev, w, c| cb(ev, w, c));
            }
            b
        };

        div()
            .h(px(30.))
            .rounded(px(8.))
            .bg(rgb(p.paper))
            .border_1()
            .border_color(rgb(p.edge))
            .shadow_xs()
            .flex()
            .items_center()
            .overflow_hidden()
            .child(make_btn(
                self.dec_id,
                "minus",
                self.dec_label,
                self.can_dec,
                true,
                self.on_dec,
            ))
            .child(div().w(px(1.)).h(px(16.)).bg(divider))
            .child(
                div()
                    .min_w(px(50.))
                    .px(px(6.))
                    .text_center()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(rgb(p.ink))
                    .child(self.value_text),
            )
            .child(div().w(px(1.)).h(px(16.)).bg(divider))
            .child(make_btn(
                self.inc_id,
                "plus",
                self.inc_label,
                self.can_inc,
                false,
                self.on_inc,
            ))
    }
}
