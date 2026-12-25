use super::UiTextField;
use crate::desktop::{assets::icon, theme::Palette};
use gpui_kit::{
    IntoElement,
    component::{
        ActiveTheme, Selectable, Sizable, button::Button, input::InputState,
        scroll::ScrollableElement,
    },
    prelude::*,
    *,
};
use std::{cell::Cell, rc::Rc};

pub(crate) type SelectCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub(crate) type SelectHoverCallback = Rc<dyn Fn(bool, &mut Window, &mut App)>;
type ToggleCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub(crate) enum SelectEntry {
    Section {
        title: SharedString,
        icon: Option<(&'static str, Option<u32>)>,
    },
    Item {
        label: SharedString,
        hint: Option<SharedString>,
        icon: Option<(&'static str, Option<u32>)>,
        preview_font: Option<SharedString>,
        selected: bool,
        on_select: SelectCallback,
        on_hover: Option<SelectHoverCallback>,
    },
    Hint(SharedString),
}

/// Anchored trigger button for `UiSelectPopover` backed by GPUI Kit's native
/// outline [`Button`] with `.open(open)` state. Records its painted bounds
/// into `anchor_bounds` so the floating popover aligns cleanly without ever
/// pushing layout or being clipped by parent scroll containers.
#[derive(IntoElement)]
pub(crate) struct UiSelectTrigger {
    id: ElementId,
    label: SharedString,
    icon: Option<(&'static str, Option<u32>)>,
    preview_font: Option<SharedString>,
    open: bool,
    placeholder: bool,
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
            icon: None,
            preview_font: None,
            open,
            placeholder: false,
            width: 244.,
            palette,
            anchor_bounds,
            on_toggle: None,
        }
    }

    pub fn icon(mut self, name: &'static str, color: Option<u32>) -> Self {
        self.icon = Some((name, color));
        self
    }

    pub fn preview_font(mut self, family: SharedString) -> Self {
        self.preview_font = Some(family);
        self
    }

    pub fn placeholder(mut self, placeholder: bool) -> Self {
        self.placeholder = placeholder;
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
        let chev_id = ElementId::NamedChild(self.id.clone().into(), "chev".into());
        let chev_t = gpui_kit::base::spring(
            chev_id,
            if self.open { 1.0_f32 } else { 0.0_f32 },
            cx.theme().motion_tokens().spring_control,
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

        let mut btn = Button::new(self.id)
            .outline()
            .cursor_pointer()
            .accessibility_label(self.label.clone())
            .open(self.open)
            .w(px(self.width))
            .h(px(32.))
            .px(px(10.))
            .rounded(px(8.))
            .shadow_xs()
            .when(self.open, |b| b.border_color(rgb(p.accent)))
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
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .when_some(self.icon, |d, (ic, col)| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .text_color(rgb(col.unwrap_or(p.ink)))
                                        .child(icon(ic).with_size(px(14.))),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_ellipsis()
                                    .when_some(self.preview_font, |d, fam| d.font_family(fam))
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::NORMAL)
                                    .when(self.placeholder, |d| d.text_color(rgb(p.muted)))
                                    .child(self.label),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(rgb(if self.open { p.accent } else { p.muted }))
                            .child(icon("chevron").with_size(px(13.)).transform(
                                Transformation::rotate(radians(chev_t * std::f32::consts::PI)),
                            )),
                    ),
            );
        if let Some(cb) = self.on_toggle {
            btn = btn.on_click(move |ev, w, c| cb(ev, w, c));
        }

        div().relative().child(bounds_probe).child(btn)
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
    highlighted: Option<usize>,
    entries: Vec<SelectEntry>,
    empty_text: SharedString,
    on_dismiss: SelectCallback,
    on_hover_leave: Option<SelectCallback>,
}

impl UiSelectPopover {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: impl Into<ElementId>,
        anchor: Bounds<Pixels>,
        palette: Palette,
        scroll: ScrollHandle,
        highlighted: Option<usize>,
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
            on_hover_leave: None,
        }
    }

    pub fn on_hover_leave(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_hover_leave = Some(Rc::new(f));
        self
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
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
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
                SelectEntry::Section {
                    title,
                    icon: sec_icon,
                } => {
                    list = list.child(
                        div()
                            .pt(px(7.))
                            .pb(px(3.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .when_some(sec_icon, |d, (ic, col)| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .text_color(rgb(col.unwrap_or(p.muted)))
                                        .child(icon(ic).with_size(px(13.))),
                                )
                            })
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(Hsla {
                                        a: 0.65,
                                        ..rgb(p.muted).into()
                                    })
                                    .child(title),
                            ),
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
                    icon: item_icon,
                    preview_font,
                    selected,
                    on_select,
                    on_hover,
                } => {
                    let is_highlighted = self.highlighted == Some(item_index);
                    let idx = item_index;
                    item_index += 1;
                    let row = div()
                        .id(("select-opt", idx))
                        .cursor_pointer()
                        .h(px(32.))
                        .w_full()
                        .px(px(9.))
                        .rounded(px(6.5))
                        .flex()
                        .items_center()
                        .text_color(rgb(p.ink))
                        .when(selected, |d| {
                            d.bg(p.accent_soft(if p.dark { 0.24 } else { 0.12 }))
                        })
                        .when(is_highlighted && !selected, |d| d.bg(rgb(p.hover)))
                        .when(!selected, |d| {
                            d.hover(move |s| s.bg(rgb(p.hover)))
                                .active(move |s| s.bg(rgb(p.pressed)))
                        })
                        .when_some(on_hover, |d, cb| {
                            d.on_hover(move |hovered, w, c| cb(*hovered, w, c))
                        })
                        .on_click(move |_, w, c| on_select(w, c))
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
                                .when_some(item_icon, |d, (ic, col)| {
                                    d.child(
                                        div()
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .text_color(rgb(col.unwrap_or(p.ink)))
                                            .child(icon(ic).with_size(px(15.))),
                                    )
                                })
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
                        );
                    list = list.child(row);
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
            .when_some(self.on_hover_leave, |d, cb| {
                d.on_hover(move |hovered, w, c| {
                    if !*hovered {
                        cb(w, c);
                    }
                })
            })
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
