//! MarkVerse's headless structured-document editor kernel, after ProseMirror's
//! architecture: a document whose structure the app's [`model::Schema`] defines
//! (`model`), changes as invertible, mappable steps (`transform`), immutable
//! editor states that transactions advance (`state`), editing commands
//! (`commands`), extensions (`extensions`: history, keymaps, input/paste rules,
//! starter kit, typography), tables (`tables`, after prosemirror-tables) and
//! format adapters (`formats`: GFM Markdown, HTML, JSON, plain text).
//!
//! # Credits & Licenses
//!
//! Adapted from Longbridge NSH's `nsh-base::rich_editor` (Apache-2.0), which is
//! a Rust port of [ProseMirror](https://prosemirror.net) (MIT, © Marijn
//! Haverbeke and others) and [Tiptap](https://tiptap.dev) (MIT, © Tiptap GmbH).
#![allow(dead_code)]

/// Logical point measurement matching the table column-width contract.
#[derive(Debug, Clone, Copy, Default, PartialEq, PartialOrd)]
pub struct Points(pub f32);

impl Points {
    pub fn value(self) -> f32 {
        self.0
    }
}

impl From<f32> for Points {
    fn from(v: f32) -> Self {
        Self(v)
    }
}

impl From<Points> for f32 {
    fn from(p: Points) -> Self {
        p.0
    }
}

pub const fn px(value: f32) -> Points {
    Points(value)
}

pub mod commands;
pub mod extensions;
pub mod formats;
pub mod model;
pub mod state;
pub mod tables;
pub mod transform;
