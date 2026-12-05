use super::{MOTION_FAST, UiTextField};
use crate::desktop::{
    assets::icon,
    theme::{Palette, mix_rgb},
};
use gpui_kit::{
    base::motion::{self, Transition},
    component::{
        Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        input::InputState,
        scroll::ScrollableElement,
    },
    prelude::*,
    *,
};
use std::{cell::Cell, rc::Rc};

pub(crate) type SelectCallback = Rc<dyn Fn(&mut Window, &mut App)>;
type ToggleCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub(crate) enum SelectEntry {
    Section(SharedString),
    Item {
        label: SharedString,
        hint: Option<SharedString>,
        preview_font: Option<SharedString>,
        selected: bool,
        on_select: SelectCallback,
    },
    Hint(SharedString),
}

/// Anchored trigger button for `UiSelectPopover`. Records its painted bounds
/// into `anchor_bounds` so the floating popover aligns cleanly without ever
/// pushing layout or being clipped by parent scroll containers.
#[derive(IntoElement)]
pub(crate) struct UiSelectTrigger {
    id: ElementId,
    label: SharedString,
    preview_font: Option<SharedString>,
    open: bool,
    width: f32,
    palette: Palette,
    anchor_bounds: Rc<Cell<Bounds<Pixels>>>,
    on_toggle: Option<ToggleCallback>,
}

impl UiSelectTrigger {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        open: bool,
        anchor_bounds: Rc<Cell<Bounds<Pixels>>>,
        palette: Palette,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            preview_font: None,
            open,
            width: 244.,
            palette,
            anchor_bounds,
            on_toggle: None,
        }
    }

    pub fn preview_font(mut self, family: SharedString) -> Self {
        self.preview_font = Some(family);
        self
    }

    pub fn width(mut self, w: f32) -> Self {
        self.width = w;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for UiSelectTrigger {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let ch = |name: &str| ElementId::NamedChild(self.id.clone().into(), name.to_owned().into());
        let hover_state = window.use_keyed_state(ch("hov"), cx, |_, _| false);
        let hovered = *hover_state.read(cx);

        let border_target: Hsla = if self.open {
            rgb(p.accent).into()
        } else if hovered {
            rgb(mix_rgb(p.edge, p.muted, 0.28)).into()
        } else {
            rgb(p.edge).into()
        };
        let halo_target: Hsla = if self.open {
            p.accent_soft(if p.dark { 0.24 } else { 0.15 })
        } else {
            Hsla {
                a: 0.,
                ..rgb(p.accent).into()
            }
        };
        let bg_target: Hsla = if hovered && !self.open {
            rgb(p.hover).into()
        } else {
            rgb(p.paper).into()
        };

        let border = motion::transition(
            ch("bd"),
            border_target,
            Transition::new(MOTION_FAST),
            window,
            cx,
        );
        let halo = motion::transition(
            ch("halo"),
            halo_target,
            Transition::new(MOTION_FAST),
            window,
            cx,
        );
        let bg = motion::transition(
            ch("bg"),
            bg_target,
            Transition::new(MOTION_FAST),
            window,
            cx,
        );

        let bounds_cell = self.anchor_bounds.clone();
        let bounds_probe = canvas(
            move |bounds, _, _| {
                bounds_cell.set(bounds);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();

        let mut btn = Button::new(self.id.clone())
            .w(px(self.width))
            .h(px(32.))
            .px(px(10.))
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .shadow_xs()
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(bg)
                    .foreground(rgb(p.ink).into())
                    .hover(bg)
                    .active(rgb(p.pressed).into()),
            )
            .bg(bg)
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .when_some(self.preview_font, |d, fam| d.font_family(fam))
                            .text_size(px(12.5))
                            .font_weight(FontWeight::NORMAL)
                            .child(self.label),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(rgb(if self.open { p.accent } else { p.muted }))
                            .child(icon("chevron").with_size(px(13.))),
                    ),
            );
        if let Some(cb) = self.on_toggle {
            btn = btn.on_click(move |ev, w, c| cb(ev, w, c));
        }

        div()
            .id(ch("wrap"))
            .relative()
            .p(px(2.))
            .rounded(px(10.))
            .bg(halo)
            .on_hover(move |is_hovered, w, c| {
                hover_state.update(c, |s, _| *s = *is_hovered);
                w.refresh();
            })
            .child(bounds_probe)
            .child(btn)
    }
}

/// Floating, anchored, searchable select popover rendered at the modal overlay layer.
/// Never clipped by parent scroll containers, completely scroll-isolated, and supports
/// keyboard navigation (`Up`/`Down`/`Enter`/`Esc`) plus click-outside dismissal.
#[derive(IntoElement)]
pub(crate) struct UiSelectPopover {
    id: ElementId,
    anchor: Bounds<Pixels>,
    width: f32,
    palette: Palette,
    search: Option<Entity<InputState>>,
    scroll: ScrollHandle,
    highlighted: usize,
    entries: Vec<SelectEntry>,
    empty_text: SharedString,
    on_dismiss: SelectCallback,
}

impl UiSelectPopover {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: impl Into<ElementId>,
        anchor: Bounds<Pixels>,
        palette: Palette,
        scroll: ScrollHandle,
        highlighted: usize,
        entries: Vec<SelectEntry>,
        empty_text: impl Into<SharedString>,
        on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            anchor,
            width: 288.,
            palette,
            search: None,
            scroll,
            highlighted,
            entries,
            empty_text: empty_text.into(),
            on_dismiss: Rc::new(on_dismiss),
        }
    }

    pub fn width(mut self, w: f32) -> Self {
        self.width = w;
        self
    }

    pub fn search(mut self, state: &Entity<InputState>) -> Self {
        self.search = Some(state.clone());
        self
    }
}

impl RenderOnce for UiSelectPopover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let viewport = window.viewport_size();
        let pop_w = self.width.max(f32::from(self.anchor.size.width));
        let max_list_h = 248.0_f32;
        let header_h = if self.search.is_some() {
            46.0_f32
        } else {
            8.0_f32
        };
        let est_total_h = max_list_h + header_h + 16.0;

        // Right-align to trigger when popover is wider than trigger, clamped safely inside viewport.
        let desired_left = f32::from(self.anchor.right()) - pop_w;
        let left = desired_left.clamp(16.0, (f32::from(viewport.width) - pop_w - 16.0).max(16.0));

        let space_below = f32::from(viewport.height) - f32::from(self.anchor.bottom()) - 20.0;
        let space_above = f32::from(self.anchor.top()) - 20.0;
        let open_above = space_below < est_total_h && space_above > space_below;
        let avail_list_h = if open_above {
            (space_above - header_h - 22.0).clamp(110.0, max_list_h)
        } else {
            (space_below - header_h - 22.0).clamp(110.0, max_list_h)
        };
        let top = if open_above {
            (f32::from(self.anchor.top()) - 6.0 - (avail_list_h + header_h + 16.0)).max(16.0)
        } else {
            (f32::from(self.anchor.bottom()) + 4.0).min(f32::from(viewport.height) - 140.0)
        };

        let mut list = div()
            .id("select-popover-list")
            .w_full()
            .max_h(px(avail_list_h))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .pr(px(6.))
            .flex()
            .flex_col()
            .gap(px(1.));

        let mut item_index = 0usize;
        for entry in self.entries {
            match entry {
                SelectEntry::Section(title) => {
                    list = list.child(
                        div()
                            .pt(px(7.))
                            .pb(px(3.))
                            .px(px(10.))
                            .text_size(px(11.))
                            .text_color(Hsla {
                                a: 0.65,
                                ..rgb(p.muted).into()
                            })
                            .child(title),
                    );
                }
                SelectEntry::Hint(text) => {
                    list = list.child(
                        div()
                            .py(px(6.))
                            .px(px(10.))
                            .text_size(px(11.))
                            .text_color(Hsla {
                                a: 0.65,
                                ..rgb(p.muted).into()
                            })
                            .child(text),
                    );
                }
                SelectEntry::Item {
                    label,
                    hint,
                    preview_font,
                    selected,
                    on_select,
                } => {
                    let is_highlighted = item_index == self.highlighted;
                    let idx = item_index;
                    item_index += 1;
                    let row_bg: Hsla = if selected {
                        p.accent_soft(if p.dark { 0.22 } else { 0.11 })
                    } else if is_highlighted {
                        rgb(p.hover).into()
                    } else {
                        transparent_black()
                    };
                    let hover_bg: Hsla = if selected {
                        p.accent_soft(if p.dark { 0.28 } else { 0.16 })
                    } else {
                        rgb(p.hover).into()
                    };
                    list = list.child(
                        Button::new(("select-opt", idx))
                            .h(px(32.))
                            .w_full()
                            .px(px(9.))
                            .rounded(px(6.5))
                            .justify_start()
                            .custom(
                                ButtonCustomVariant::new(cx)
                                    .color(row_bg)
                                    .foreground(rgb(p.ink).into())
                                    .hover(hover_bg)
                                    .active(rgb(p.pressed).into()),
                            )
                            .bg(row_bg)
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(div().w(px(14.)).flex_shrink_0().when(selected, |d| {
                                        d.text_color(rgb(p.accent))
                                            .child(icon("check").with_size(px(13.)))
                                    }))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_ellipsis()
                                            .when_some(preview_font, |d, fam| d.font_family(fam))
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::NORMAL)
                                            .child(label),
                                    )
                                    .when_some(hint, |d, h| {
                                        d.child(
                                            div()
                                                .flex_shrink_0()
                                                .text_size(px(11.))
                                                .text_color(Hsla {
                                                    a: 0.68,
                                                    ..rgb(p.muted).into()
                                                })
                                                .child(h),
                                        )
                                    }),
                            )
                            .on_click(move |_, w, c| on_select(w, c)),
                    );
                }
            }
        }

        if item_index == 0 {
            list = list.child(
                div()
                    .py(px(18.))
                    .text_center()
                    .text_size(px(12.))
                    .text_color(rgb(p.muted))
                    .child(self.empty_text),
            );
        }

        let dismiss_cb = self.on_dismiss.clone();
        let card = div()
            .id(self.id)
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
            .on_scroll(|_, _, c| c.stop_propagation())
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(pop_w))
            .p(px(8.))
            .rounded(px(12.))
            .bg(rgb(p.paper))
            .border_1()
            .border_color(rgb(p.edge))
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(px(6.))
            .when_some(self.search, |d, search| {
                d.child(
                    UiTextField::new("select-search-field", &search, p)
                        .icon("search")
                        .height(30.)
                        .clearable()
                        .recessed(),
                )
            })
            .child(
                div()
                    .relative()
                    .w_full()
                    .child(list)
                    .vertical_scrollbar(&self.scroll),
            );

        // Full-viewport transparent catcher above the Settings modal: clicking outside
        // closes ONLY the select popover and never dismisses the Settings modal beneath.
        div()
            .id("select-popover-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(MouseButton::Left, move |_, w, c| {
                c.stop_propagation();
                dismiss_cb(w, c);
            })
            .on_scroll(|_, _, c| c.stop_propagation())
            .child(card)
    }
}
