//! Only top-level headings delimit sections, just as in the outline.
use crate::desktop::writer::{Changed, Writer};
use crate::prose_engine::ProseEngine;
use crate::rich_editor::model::Node;
use gpui_kit::{Context, Window};
use std::{collections::HashMap, ops::Range, time::Instant};

const EXPAND_FADE_SECS: f32 = 0.16;

// Hold the node while folded so its address cannot be recycled for another heading.
#[derive(Default)]
pub(in crate::desktop) struct HeadingFolds {
    folded: HashMap<usize, Node>,
    expand_fade: Option<(Range<usize>, Instant)>,
}

fn level(node: &Node) -> u64 {
    if node.ty().name() == "heading" {
        node.attrs()
            .get("level")
            .and_then(|v| v.as_u64())
            .unwrap_or(1)
    } else {
        u64::MAX
    }
}

pub(super) fn foldable(doc: &Node, index: usize) -> bool {
    index + 1 < doc.child_count() && level(doc.child(index)) < level(doc.child(index + 1))
}

fn body(doc: &Node, index: usize) -> Range<usize> {
    let depth = level(doc.child(index));
    let start = index + 1;
    let end = (start..doc.child_count())
        .find(|&i| level(doc.child(i)) <= depth)
        .unwrap_or(doc.child_count());
    start..end
}

impl HeadingFolds {
    pub(super) fn is_empty(&self) -> bool {
        self.folded.is_empty()
    }

    pub(super) fn contains(&self, node: &Node) -> bool {
        self.folded.contains_key(&node.as_ptr())
    }

    fn toggle(&mut self, node: &Node) {
        if self.folded.remove(&node.as_ptr()).is_none() {
            self.folded.insert(node.as_ptr(), node.clone());
        }
    }

    pub(in crate::desktop) fn has_active_expand_fade(&self, now: Instant) -> bool {
        self.expand_fade.as_ref().is_some_and(|(_, started)| {
            now.saturating_duration_since(*started).as_secs_f32() < EXPAND_FADE_SECS
        })
    }

    /// Returns `(block_range, alpha)` while a recently expanded section is fading in.
    pub(super) fn expand_fade_state(
        &mut self,
        now: Instant,
        reduced_motion: bool,
    ) -> Option<(Range<usize>, f32)> {
        if reduced_motion {
            self.expand_fade = None;
            return None;
        }
        let (range, started) = self.expand_fade.as_ref()?;
        let elapsed = now.saturating_duration_since(*started).as_secs_f32();
        if elapsed >= EXPAND_FADE_SECS {
            self.expand_fade = None;
            return None;
        }
        let t = (elapsed / EXPAND_FADE_SECS).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        let alpha = 0.15 + 0.85 * eased;
        Some((range.clone(), alpha))
    }

    // Navigation, search and selections must never leave an invisible editing target.
    // Reconcile even nested folds so expanding a parent restores the children's state.
    pub(super) fn hidden(&mut self, doc: &Node, selection: Range<usize>) -> Vec<bool> {
        let mut hidden = vec![false; doc.child_count()];
        let mut previous = std::mem::take(&mut self.folded);
        for i in 0..doc.child_count() {
            if previous.is_empty() {
                break;
            }
            let key = doc.child(i).as_ptr();
            if let Some(node) = previous.remove(&key) {
                let range = body(doc, i);
                if !range.is_empty()
                    && (range.start >= selection.end || selection.start >= range.end)
                {
                    hidden[range].fill(true);
                    self.folded.insert(key, node);
                }
            }
        }
        hidden
    }
    // The first destructive keystroke at a folded boundary reveals what would be joined.
    fn reveal_boundary(&mut self, prose: &ProseEngine, forward: bool) -> bool {
        let sel = prose.selection();
        if self.is_empty() || !sel.empty() {
            return false;
        }
        let doc = prose.doc();
        let Ok(pos) = doc.resolve(sel.head()) else {
            return false;
        };
        if pos.depth != 1 {
            return false;
        }
        let i = pos.index(0);
        if forward && sel.head() == pos.end(1) {
            return self.folded.remove(&doc.child(i).as_ptr()).is_some();
        }
        if !forward && i > 0 && sel.head() == pos.start(1) {
            for j in 0..i {
                if self.contains(doc.child(j)) && body(doc, j).end == i {
                    self.folded.remove(&doc.child(j).as_ptr());
                    return true;
                }
            }
        }
        false
    }

    fn toggle_section(&mut self, prose: &mut ProseEngine, index: usize) -> bool {
        if prose.preedit().is_some() || !foldable(prose.doc(), index) {
            return false;
        }
        let heading = prose.doc().child(index).clone();
        let range = body(prose.doc(), index);
        let was_folded = self.contains(&heading);
        if !was_folded {
            let Some((_, end)) = prose.top_block_bounds(index) else {
                return false;
            };
            let limit = prose
                .top_block_bounds(range.end)
                .map_or(prose.doc().content().size(), |(start, _)| start);
            let sel = prose.selection();
            if !sel.empty() && sel.to() > end && sel.from() < limit {
                return false;
            }
            if sel.empty() && (end..limit).contains(&sel.head()) {
                prose.set_text_selection(end - 1, end - 1);
            }
            self.expand_fade = None;
        } else {
            self.expand_fade = Some((range, Instant::now()));
        }
        self.toggle(&heading);
        true
    }
}

impl Writer {
    pub(in crate::desktop) fn unfold_before_delete(&self, forward: bool) -> bool {
        self.folded_headings
            .borrow_mut()
            .reveal_boundary(&self.prose, forward)
    }

    pub(super) fn toggle_heading(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let old_head = self.prose.selection().head();
        if !self.is_prose_mode()
            || !self
                .folded_headings
                .borrow_mut()
                .toggle_section(&mut self.prose, index)
        {
            return;
        }
        if self.prose.selection().head() != old_head {
            self.caret_placed = true;
            self.prose_overlay_dirty = true;
            cx.emit(Changed::Selection);
        }
        self.selected_image = None;
        self.focus(w, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_folds_survive_parent_toggle_and_reveal_search_targets() {
        let mut engine = ProseEngine::from_markdown("# A\n\nintro\n\n### B\n\ntext\n\n## C\n\n# D");
        let original = engine.to_markdown();
        let doc = engine.doc();
        assert_eq!(doc.child_count(), 6);
        let mut folds = HeadingFolds::default();
        folds.toggle(doc.child(2));
        folds.toggle(doc.child(0));
        assert_eq!(
            folds.hidden(doc, 0..1),
            [false, true, true, true, true, false]
        );
        folds.toggle(doc.child(0));
        assert_eq!(
            folds.hidden(doc, 0..1),
            [false, false, false, true, false, false]
        );
        folds.toggle(doc.child(0));
        assert_eq!(folds.hidden(doc, 3..4), [false; 6]);
        assert!(folds.is_empty());
        assert!(!foldable(doc, 4));
        assert!(!foldable(doc, 5));
        assert_eq!(engine.to_markdown(), original);
    }

    #[test]
    fn code_and_quoted_headings_do_not_end_sections_or_reuse_old_folds() {
        let md = "## 同名\n\n~~~md\n# code\n~~~\n\n> # quote\n\n## 同名\n\n末尾";
        let engine = ProseEngine::from_markdown(md);
        let doc = engine.doc();
        let mut folds = HeadingFolds::default();
        folds.toggle(doc.child(0));
        assert_eq!(folds.hidden(doc, 0..1), [false, true, true, false, false]);
        let replacement = ProseEngine::from_markdown(md);
        assert_eq!(folds.hidden(replacement.doc(), 0..1), [false; 5]);
        assert!(folds.is_empty());
    }

    #[test]
    fn folding_keeps_crossing_selections_and_only_relocates_hidden_carets() {
        let mut prose = ProseEngine::from_markdown("# A\n\nintro\n\n# B\n\nend");
        let mut folds = HeadingFolds::default();
        let inside = prose.top_block_bounds(1).unwrap().0 + 1;
        let outside = prose.top_block_bounds(2).unwrap().0 + 1;
        for (anchor, head) in [(inside, inside + 2), (1, outside), (outside, 1)] {
            prose.set_text_selection(anchor, head);
            assert!(!folds.toggle_section(&mut prose, 0));
            assert!(folds.is_empty());
            assert_eq!(
                (prose.selection().anchor(), prose.selection().head()),
                (anchor, head)
            );
        }
        prose.select_all();
        assert!(!folds.toggle_section(&mut prose, 0));
        prose.set_text_selection(inside, inside);
        assert!(folds.toggle_section(&mut prose, 0));
        assert_eq!(prose.selection().head(), prose.textblock_end(1));
        assert!(folds.reveal_boundary(&prose, true));
        prose.set_text_selection(outside, outside);
        assert!(folds.toggle_section(&mut prose, 0));
        assert_eq!(prose.selection().head(), outside);
        assert!(folds.reveal_boundary(&prose, false));
    }
}
