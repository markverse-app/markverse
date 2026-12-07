//! MarkVerse's source-preserving native model and optional GPUI desktop client.
//! Source/history and text-service contracts can be tested without a renderer.

rust_i18n::i18n!("locales", fallback = "en");

pub mod ai;
pub mod document;
pub mod editing;
pub mod export;
pub mod i18n;
pub mod markdown;
pub(crate) mod mdast_tree;
pub mod media;
pub mod preferences;
pub mod projection;
pub mod prose_engine;
pub mod rich_editor;
pub mod search;
pub mod secrets;
pub mod session;
pub(crate) mod sort;
pub mod storage;
pub mod updater;

#[cfg(feature = "desktop")]
extern crate gpui_kit as gpui;
#[cfg(feature = "desktop")]
pub mod desktop;
