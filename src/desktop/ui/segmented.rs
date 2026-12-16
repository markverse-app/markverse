use crate::desktop::theme::Palette;
use gpui_kit::{
    component::tab::{Tab, TabBar},
    prelude::*,
    *,
};
use std::rc::Rc;

/// Segmented pill selector backed by GPUI Kit's native [`TabBar::segmented()`]
/// (spring-animated sliding active pill, keyboard tab navigation, and theme-synced track).
pub(crate) struct UiSegmented;

impl UiSegmented {
    pub fn render<V: 'static, T: Copy + PartialEq + 'static>(
        prefix: &'static str,
        options: &[(&'static str, T)],
        current: T,
        _p: Palette,
        on_select: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + 'static,
        _window: &mut Window,
        cx: &mut Context<V>,
    ) -> Div {
        let on_select = Rc::new(on_select);
        let values: Vec<T> = options.iter().map(|(_, v)| *v).collect();
        let active_idx = values.iter().position(|v| *v == current).unwrap_or(0);

        let bar = TabBar::new(prefix)
            .segmented()
            .selected_index(active_idx)
            .children(options.iter().map(|(label, _)| {
                Tab::new()
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .label(*label)
            }))
            .on_click(cx.listener(move |s, &idx, w, c| {
                if let Some(&val) = values.get(idx) {
                    on_select(s, val, w, c);
                }
            }));

        div().flex_shrink_0().child(bar)
    }
}
