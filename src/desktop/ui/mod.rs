//! MarkVerse native UI component kit (`src/desktop/ui/`).
//!
//! Wraps low-level `gpui_kit` primitives into cohesive, tactile, 16-palette-aware
//! controls with consistent motion curves, focus halos, and keyboard ergonomics.

pub(crate) mod button;
pub(crate) mod dialog;
pub(crate) mod input;
pub(crate) mod kbd;
pub(crate) mod menu;
pub(crate) mod notice;
pub(crate) mod segmented;
pub(crate) mod select;
pub(crate) mod stepper;
pub(crate) mod switch;

pub(crate) use button::{ButtonScale, ButtonTone, UiButton};
pub(crate) use dialog::{DialogTone, UiDialog, UiPopover};
pub(crate) use input::{UiTextArea, UiTextField};
pub(crate) use kbd::UiKbd;
pub(crate) use menu::{UiMenu, UiMenuLabel, UiMenuRow};
pub(crate) use notice::{FeedbackTone, UiInlineNotice, UiToast};
pub(crate) use segmented::UiSegmented;
pub(crate) use select::{SelectEntry, UiSelectPopover, UiSelectTrigger};
pub(crate) use stepper::UiStepper;
pub(crate) use switch::UiSwitch;

use std::time::Duration;

pub(crate) const MOTION_FAST: Duration = Duration::from_millis(100);
pub(crate) const MOTION_UI: Duration = Duration::from_millis(140);
