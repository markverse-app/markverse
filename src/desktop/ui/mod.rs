//! MarkVerse native UI component kit (`src/desktop/ui/`).
//!
//! Thin semantic wrappers around `gpui_kit` native components (`Button`, `Switch`,
//! `Input`, `Textarea`, `Alert`, `Kbd`, `TabBar`, `Separator`, `FocusTrapElement`)
//! harmonized with MarkVerse's 16 theme palettes.

pub(crate) mod button;
pub(crate) mod dialog;
pub(crate) mod input;
pub(crate) mod kbd;
pub(crate) mod menu;
pub(crate) mod notice;
pub(crate) mod rich_text;
pub(crate) mod segmented;
pub(crate) mod select;
pub(crate) mod stepper;
pub(crate) mod switch;

pub(crate) use button::{ButtonScale, ButtonTone, UiButton};
pub(crate) use dialog::{DialogTone, UiDialog, UiPopover};
pub(crate) use input::{UiTextArea, UiTextField};
pub(crate) use kbd::UiKbd;
pub(crate) use menu::{UiMenu, UiMenuLabel, UiMenuRow};
pub(crate) use notice::{FeedbackTone, UiInlineNotice, UiLoading, UiToast};
pub(crate) use rich_text::{
    UiRichText, paint_wrapped_line_range_highlight, paint_wrapped_line_range_selection,
};
pub(crate) use segmented::UiSegmented;
pub(crate) use select::{SelectEntry, UiSelectPopover, UiSelectTrigger};
pub(crate) use stepper::UiStepper;
pub(crate) use switch::UiSwitch;
