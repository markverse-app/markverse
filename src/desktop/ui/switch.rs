use crate::desktop::theme::Palette;
use gpui_kit::{IntoElement, component::switch::Switch, prelude::*, *};
use std::rc::Rc;

type SwitchHandler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

/// MarkVerse toggle switch backed by GPUI Kit's native [`Switch`] component
/// (spring-animated thumb, keyboard focus traversal, ARIA role, and theme-synced colors).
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

    pub fn on_click(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for UiSwitch {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let mut sw = Switch::new(self.id)
            .cursor_pointer()
            .checked(self.checked)
            .accessibility_label(self.label)
            .color(rgb(self.palette.accent));
        if let Some(handler) = self.on_click {
            sw = sw.on_click(move |checked, w, c| handler(checked, w, c));
        }
        sw
    }
}
