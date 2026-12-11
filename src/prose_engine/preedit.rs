//! IME composition (preedit) staging without polluting undo history or saved snapshots.

use super::ProseEngine;
use crate::rich_editor::{
    model::{Node, Slice, utf16_len},
    state::{AllSelection, TextSelection},
};

#[derive(Clone, Debug)]
pub struct Preedit {
    pub from: usize,
    pub to: usize,
    pub text: String,
}

pub(super) struct PreeditSaved {
    anchor: usize,
    head: usize,
    is_all: bool,
    replaced: Option<Slice>,
    pub(super) doc_before: Node,
}

impl ProseEngine {
    /// Stage IME composition text without polluting undo history until committed.
    pub fn set_preedit(&mut self, text: &str) {
        if text.is_empty() {
            self.cancel_preedit();
            return;
        }
        if let Some(prev) = self.preedit.take() {
            let mut tr = self.state.tr();
            tr.set_add_to_history(false);
            let doc_size = tr.doc().content().size();
            let from = prev.from.min(doc_size);
            let to = prev.to.min(doc_size);
            tr.insert_text(text, Some(from), Some(to));
            let new_to = (from + utf16_len(text)).min(tr.doc().content().size());
            let sel = TextSelection::create(tr.doc(), new_to, Some(new_to));
            tr.set_selection(sel);
            if self.apply(tr) {
                self.preedit = Some(Preedit {
                    from,
                    to: new_to,
                    text: text.to_owned(),
                });
            } else {
                self.preedit = Some(prev);
            }
            return;
        }
        let doc_before = self.state.doc().clone();
        let sel = self.state.selection();
        let anchor = sel.anchor();
        let head = sel.head();
        let sel_from = sel.from();
        let sel_to = sel.to();
        let is_all = sel_from == 0 && sel_to == doc_before.content().size() && sel_to > 0;
        let replaced = if sel_from < sel_to {
            doc_before.slice(sel_from, sel_to, false).ok()
        } else {
            None
        };
        let mut tr = self.state.tr();
        tr.set_add_to_history(false);
        tr.insert_text(text, None, None);
        let new_to = tr.selection().to();
        let from = new_to.saturating_sub(utf16_len(text));
        if self.apply(tr) {
            self.preedit = Some(Preedit {
                from,
                to: new_to,
                text: text.to_owned(),
            });
            self.preedit_saved = Some(PreeditSaved {
                anchor,
                head,
                is_all,
                replaced,
                doc_before,
            });
        }
    }

    /// Commit IME composition text as a single undoable input transaction.
    pub fn commit_preedit(&mut self, text: &str) -> bool {
        if self.preedit.is_some() {
            self.cancel_preedit();
            self.close_history();
        }
        if text.is_empty() {
            return true;
        }
        self.insert_text(text)
    }

    pub fn cancel_preedit(&mut self) {
        let prev = self.preedit.take();
        let saved = self.preedit_saved.take();
        let Some(prev) = prev else {
            return;
        };
        let mut tr = self.state.tr();
        tr.set_add_to_history(false);
        let doc_size = tr.doc().content().size();
        let from = prev.from.min(doc_size);
        let to = prev.to.min(doc_size);
        if let Some(saved) = saved {
            if let Some(slice) = saved.replaced {
                let same_shape = !saved.is_all
                    && slice.open_start == 0
                    && slice.open_end == 0
                    && (0..slice.content.child_count()).all(|i| slice.content.child(i).is_inline())
                    && tr.doc().child_count() == saved.doc_before.child_count();
                if !same_shape || tr.replace(from, to, slice).is_err() {
                    let _ = tr.replace_with(0, doc_size, saved.doc_before.content().clone());
                }
            } else if from < to {
                let _ = tr.delete(from, to);
            }
            let max = tr.doc().content().size();
            let sel = if saved.is_all {
                AllSelection::new(tr.doc()).into()
            } else {
                TextSelection::create(tr.doc(), saved.anchor.min(max), Some(saved.head.min(max)))
            };
            tr.set_selection(sel);
        } else if from < to {
            let _ = tr.delete(from, to);
        }
        let _ = self.apply(tr);
    }
}
