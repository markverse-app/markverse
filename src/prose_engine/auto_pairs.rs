//! Empty-caret auto-pairing, selection auto-wrapping, overtype/step-out-to-render,
//! and paired Backspace deletion for [`ProseEngine`].

use super::{ProseEngine, selection::pm_offset_to_text_byte};
use crate::rich_editor::{
    model::utf16_len,
    state::{TextSelection, TransactionOrigin},
};
use serde_json::Value;

const BRACKET_PAIRS: &[(char, char)] = &[
    ('(', ')'),
    ('[', ']'),
    ('{', '}'),
    ('"', '"'),
    ('（', '）'),
    ('「', '」'),
    ('【', '】'),
    ('《', '》'),
    ('“', '”'),
];

pub(super) enum AutoPairOutcome {
    /// Auto-pair handled the input completely; caller should return `true`.
    Handled,
    /// Caller should proceed with normal InputRules and text insertion.
    Continue,
}

fn can_open_pair(next: Option<char>) -> bool {
    match next {
        None => true,
        Some(c) => {
            c.is_whitespace()
                || matches!(
                    c,
                    ')' | ']'
                        | '}'
                        | '"'
                        | '\''
                        | '*'
                        | '~'
                        | '='
                        | '`'
                        | '）'
                        | '」'
                        | '】'
                        | '》'
                        | '”'
                        | ','
                        | '.'
                        | ';'
                        | ':'
                        | '!'
                        | '?'
                        | '，'
                        | '。'
                        | '；'
                        | '：'
                        | '！'
                        | '？'
                )
        }
    }
}

fn is_empty_star_prefix(before: &str) -> bool {
    if !before.ends_with('*') || before.ends_with("**") {
        return false;
    }
    let prefix = &before[..before.len() - 1];
    !has_unclosed_delim(prefix, "**")
}

fn is_matching_pair(prev: char, next: char, in_code: bool) -> bool {
    if !in_code
        && matches!(
            (prev, next),
            ('*', '*') | ('`', '`') | ('~', '~') | ('=', '=')
        )
    {
        return true;
    }
    BRACKET_PAIRS.contains(&(prev, next))
}

fn has_unclosed_delim(before: &str, delim: &str) -> bool {
    let Some(pos) = before.rfind(delim) else {
        return false;
    };
    let inner = &before[pos + delim.len()..];
    if inner.is_empty() || inner.trim().is_empty() {
        return false;
    }
    if delim == "*" {
        // Don't treat `**bold` as an unclosed single-star italic when stepping out over `*`.
        if pos > 0 && before.as_bytes()[pos - 1] == b'*' {
            return false;
        }
        if inner.contains('*') {
            return false;
        }
    }
    true
}

impl ProseEngine {
    pub fn auto_pairs(&self) -> bool {
        self.auto_pairs
    }

    pub fn set_auto_pairs(&mut self, enabled: bool) {
        self.auto_pairs = enabled;
    }

    /// Wrap a non-empty selection when `auto_pairs` is enabled.
    pub(super) fn try_auto_wrap_selection(&mut self, text: &str) -> bool {
        let sel = self.state.selection();
        let (from, to) = (sel.from(), sel.to());
        if from >= to {
            return false;
        }
        let in_code = self.in_code_block();
        if !in_code {
            match text {
                "*" => return self.run_command("toggleItalic", Value::Null),
                "`" => return self.run_command("toggleCode", Value::Null),
                "~" => return self.run_command("toggleStrike", Value::Null),
                "=" => return self.run_command("toggleHighlight", Value::Null),
                _ => {}
            }
        }
        if !self.auto_pairs {
            return false;
        }
        let mut chars = text.chars();
        let (Some(open), None) = (chars.next(), chars.next()) else {
            return false;
        };
        let Some(&(_, close)) = BRACKET_PAIRS.iter().find(|&&(o, _)| o == open) else {
            return false;
        };
        let (Ok(from_r), Ok(to_r)) = (self.state.doc().resolve(from), self.state.doc().resolve(to))
        else {
            return false;
        };
        if !from_r.parent().inline_content() || from_r.start(from_r.depth) != to_r.start(to_r.depth)
        {
            return false;
        }
        let open_s = open.to_string();
        let close_s = close.to_string();
        let open_len = utf16_len(&open_s);
        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::Input);
        tr.insert_text(&close_s, Some(to), Some(to));
        tr.insert_text(&open_s, Some(from), Some(from));
        let next_sel = TextSelection::create(tr.doc(), from + open_len, Some(to + open_len));
        tr.set_selection(next_sel);
        self.apply(tr)
    }

    /// Insert a pair `inserted` at `from` and place the caret at `from + caret_offset`.
    fn insert_pair_at(&mut self, from: usize, inserted: &str, caret_offset: usize) -> bool {
        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::Input);
        tr.insert_text(inserted, None, None);
        let pos = (from + caret_offset).min(tr.doc().content().size());
        let sel = TextSelection::create(tr.doc(), pos, Some(pos));
        tr.set_selection(sel);
        self.apply(tr)
    }

    /// Delete `len_u16` UTF-16 code units immediately after `from`, keeping caret at `from`.
    fn delete_right_chars(&mut self, from: usize, len_u16: usize) -> bool {
        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::Input);
        let to = (from + len_u16).min(tr.doc().content().size());
        let _ = tr.delete(from, to);
        let sel = TextSelection::create(tr.doc(), from, Some(from));
        tr.set_selection(sel);
        self.apply(tr)
    }

    /// Handle empty-caret auto-pairing and overtype before normal InputRules run.
    pub(super) fn try_auto_pair_insert(&mut self, text: &str) -> AutoPairOutcome {
        if !self.auto_pairs || !self.state.selection().empty() {
            return AutoPairOutcome::Continue;
        }
        let mut chars = text.chars();
        let (Some(ch), None) = (chars.next(), chars.next()) else {
            return AutoPairOutcome::Continue;
        };
        let from = self.state.selection().from();
        let Ok(rpos) = self.state.doc().resolve(from) else {
            return AutoPairOutcome::Continue;
        };
        if !rpos.parent().inline_content() {
            return AutoPairOutcome::Continue;
        }
        let in_code = self.in_code_block();
        let parent = rpos.parent();
        let full = parent.text_content();
        let byte_pos = pm_offset_to_text_byte(parent, rpos.parent_offset).min(full.len());
        let before = &full[..byte_pos];
        let after = &full[byte_pos..];
        let prev_char = before.chars().next_back();
        let next_char = after.chars().next();
        let escaped = prev_char == Some('\\');

        if escaped {
            return AutoPairOutcome::Continue;
        }

        // 0. Typing Space right after a closed raw inline-style pair (e.g. `**bold**|`
        // after mouse-clicking or jumping past the closing delimiter) commits it first.
        if ch == ' ' && !in_code {
            let matched = ["**", "~~", "==", "*", "`"].into_iter().find(|&delim| {
                before.strip_suffix(delim).is_some_and(|prefix| {
                    has_unclosed_delim(prefix, delim) && !prefix.ends_with(delim)
                })
            });
            if let Some(delim) = matched {
                let delim_u16 = utf16_len(delim);
                if from >= delim_u16 && self.delete_right_chars(from - delim_u16, delim_u16) {
                    let prev_auto = self.auto_pairs;
                    self.auto_pairs = false;
                    for dch in delim.chars() {
                        let mut buf = [0u8; 4];
                        let _ = self.insert_text(dch.encode_utf8(&mut buf));
                    }
                    self.auto_pairs = prev_auto;
                }
            }
            return AutoPairOutcome::Continue;
        }

        // 1. Markdown inline delimiters (prose only, never inside code blocks).
        if !in_code {
            match ch {
                ' ' => {
                    // Typing `* ` at start of paragraph after `*` auto-paired to `*|*`:
                    // strip the auto-paired trailing `*` so the bullet-list InputRule fires.
                    if before == "*" && after.starts_with('*') {
                        self.delete_right_chars(from, 1);
                    }
                    return AutoPairOutcome::Continue;
                }
                '*' => {
                    if is_empty_star_prefix(before) && after.starts_with('*') {
                        // `*|*` + `*` -> `**|**`
                        if self.insert_pair_at(from, "**", 1) {
                            return AutoPairOutcome::Handled;
                        }
                    } else if after.starts_with("**")
                        && prev_char.is_some_and(|c| c != '*' && !c.is_whitespace())
                    {
                        // `**bold|**` + 1st `*` -> step over 1st closing `*` to `**bold*|*`
                        if self.set_text_selection_raw(from + 1, from + 1) {
                            return AutoPairOutcome::Handled;
                        }
                    } else if after.starts_with('*') && prev_char.is_some() {
                        // `*italic|*` or `**bold*|*` + `*` -> consume trailing `*` and let
                        // InputRules fire bold/italic immediately.
                        if self.delete_right_chars(from, 1) {
                            return AutoPairOutcome::Continue;
                        }
                    } else if can_open_pair(next_char) && prev_char != Some('*') {
                        // Fresh `*` -> `*|*`
                        if self.insert_pair_at(from, "**", 1) {
                            return AutoPairOutcome::Handled;
                        }
                    }
                    return AutoPairOutcome::Continue;
                }
                '`' => {
                    if before == "`" && after == "`" {
                        // Empty `` `|` `` at start of paragraph + 2nd `` ` `` -> collapse right
                        // backtick so typing a 3rd `` ` `` forms a fenced code block cleanly.
                        self.delete_right_chars(from, 1);
                        return AutoPairOutcome::Continue;
                    } else if after.starts_with('`') {
                        if prev_char.is_some_and(|c| c != '`') {
                            // `` `code|` `` + `` ` `` -> consume trailing `` ` `` and let
                            // inline-code InputRule fire.
                            if self.delete_right_chars(from, 1) {
                                return AutoPairOutcome::Continue;
                            }
                        } else if self.set_text_selection_raw(from + 1, from + 1) {
                            return AutoPairOutcome::Handled;
                        }
                    } else if can_open_pair(next_char)
                        && prev_char != Some('`')
                        && self.insert_pair_at(from, "``", 1)
                    {
                        return AutoPairOutcome::Handled;
                    }
                    return AutoPairOutcome::Continue;
                }
                '~' | '=' => {
                    let double = if ch == '~' { "~~" } else { "==" };
                    if after.starts_with(double) && prev_char.is_some_and(|c| c != ch) {
                        // `~~del|~~` + 1st `~` -> `~~del~|~`
                        if self.set_text_selection_raw(from + 1, from + 1) {
                            return AutoPairOutcome::Handled;
                        }
                    } else if after.starts_with(ch) {
                        if prev_char == Some(ch) && !before.ends_with(double) {
                            // `~~del~|~` + 2nd `~` -> consume trailing `~` and let InputRule fire
                            if self.delete_right_chars(from, 1) {
                                return AutoPairOutcome::Continue;
                            }
                        } else if self.set_text_selection_raw(from + 1, from + 1) {
                            return AutoPairOutcome::Handled;
                        }
                    } else if prev_char == Some(ch)
                        && !before.ends_with(double)
                        && can_open_pair(next_char)
                    {
                        // 2nd `~` or `=` -> `~~|~~` / `==|==`
                        let triple = if ch == '~' { "~~~" } else { "===" };
                        if self.insert_pair_at(from, triple, 1) {
                            return AutoPairOutcome::Handled;
                        }
                    }
                    return AutoPairOutcome::Continue;
                }
                _ => {}
            }
        }

        // 2. Bracket & quote pairs (both prose and code blocks).
        // Overtype closing delimiter if caret sits directly before it.
        if BRACKET_PAIRS.iter().any(|&(_, close)| close == ch) && next_char == Some(ch) {
            let step = ch.len_utf16();
            if self.set_text_selection_raw(from + step, from + step) {
                return AutoPairOutcome::Handled;
            }
        }

        // Auto-open matching pair.
        if let Some(&(_, close)) = BRACKET_PAIRS.iter().find(|&&(open, _)| open == ch)
            && can_open_pair(next_char)
        {
            if ch == '"' && prev_char.is_some_and(char::is_alphanumeric) {
                return AutoPairOutcome::Continue;
            }
            let mut pair = String::with_capacity(ch.len_utf8() + close.len_utf8());
            pair.push(ch);
            pair.push(close);
            if self.insert_pair_at(from, &pair, ch.len_utf16()) {
                return AutoPairOutcome::Handled;
            }
        }

        AutoPairOutcome::Continue
    }

    /// When Backspace is pressed directly between an empty auto-pair (e.g. `*|*`, `**|**`,
    /// `(|)`, `[|]`, `` `|` ``), delete both delimiters in one undoable transaction.
    pub(super) fn try_delete_auto_pair(&mut self) -> bool {
        if !self.auto_pairs || !self.state.selection().empty() {
            return false;
        }
        let from = self.state.selection().from();
        let Ok(rpos) = self.state.doc().resolve(from) else {
            return false;
        };
        if !rpos.parent().inline_content() {
            return false;
        }
        let parent = rpos.parent();
        let full = parent.text_content();
        let byte_pos = pm_offset_to_text_byte(parent, rpos.parent_offset).min(full.len());
        let prev = full[..byte_pos].chars().next_back();
        let next = full[byte_pos..].chars().next();
        let (Some(p), Some(n)) = (prev, next) else {
            return false;
        };
        if !is_matching_pair(p, n, self.in_code_block()) {
            return false;
        }
        let del_from = from.saturating_sub(p.len_utf16());
        let del_to = (from + n.len_utf16()).min(self.state.doc().content().size());
        let mut tr = self.state.tr();
        tr.set_origin(TransactionOrigin::User);
        let _ = tr.delete(del_from, del_to);
        let sel = TextSelection::create(tr.doc(), del_from, Some(del_from));
        tr.set_selection(sel);
        self.apply(tr)
    }

    /// When pressing Right Arrow right before the closing delimiter of an auto-paired
    /// Markdown inline span (`**bold|**`, `*italic|*`, `` `code|` ``, `~~del|~~`, `==hi|==`),
    /// step out and trigger the inline-style InputRule immediately.
    pub(super) fn try_commit_auto_pair_on_step_out(&mut self) -> bool {
        if !self.auto_pairs || self.in_code_block() || !self.state.selection().empty() {
            return false;
        }
        let from = self.state.selection().from();
        let Ok(rpos) = self.state.doc().resolve(from) else {
            return false;
        };
        if !rpos.parent().inline_content() {
            return false;
        }
        let parent = rpos.parent();
        let full = parent.text_content();
        let byte_pos = pm_offset_to_text_byte(parent, rpos.parent_offset).min(full.len());
        let before = &full[..byte_pos];
        let after = &full[byte_pos..];

        let matched = ["**", "~~", "==", "*", "`"]
            .into_iter()
            .find(|&delim| after.starts_with(delim) && has_unclosed_delim(before, delim));
        let Some(delim) = matched else {
            return false;
        };
        let delim_u16 = utf16_len(delim);
        if !self.delete_right_chars(from, delim_u16) {
            return false;
        }
        // Re-insert the delimiter characters via `insert_text` (temporarily disabling
        // auto_pairs so we don't re-open a pair) so ProseMirror's InputRule converts
        // the span and clears `stored_marks`.
        let prev_auto = self.auto_pairs;
        self.auto_pairs = false;
        let mut ok = true;
        for ch in delim.chars() {
            let mut buf = [0u8; 4];
            ok &= self.insert_text(ch.encode_utf8(&mut buf));
        }
        self.auto_pairs = prev_auto;
        ok
    }

    /// Key-independent commit-on-leave: when the caret is inside a non-empty
    /// auto-paired inline Markdown span (e.g. `**重点|**` or `**重|点**`) and the
    /// next selection leaves the inner span (via End, Up/Down, Left/Right, mouse
    /// click, etc.), commit the span to a real ProseMirror mark and return the
    /// mapped `(anchor, head)` positions in the updated document.
    pub(super) fn try_commit_auto_pair_on_leave(
        &mut self,
        next_anchor: usize,
        next_head: usize,
    ) -> Option<(usize, usize)> {
        if !self.auto_pairs || self.in_code_block() || !self.state.selection().empty() {
            return None;
        }
        let old_pos = self.state.selection().from();
        let rpos = self.state.doc().resolve(old_pos).ok()?;
        if !rpos.parent().inline_content() {
            return None;
        }
        let parent = rpos.parent();
        let block_start = rpos.start(rpos.depth);
        let full = parent.text_content();
        let byte_pos = pm_offset_to_text_byte(parent, rpos.parent_offset).min(full.len());

        let (delim, open_byte, open_end_byte, close_byte, close_end_byte) =
            find_enclosing_raw_pair(&full, byte_pos)?;

        let span_start = block_start + utf16_len(&full[..open_byte]);
        let open_end = block_start + utf16_len(&full[..open_end_byte]);
        let close_start = block_start + utf16_len(&full[..close_byte]);
        let span_end = block_start + utf16_len(&full[..close_end_byte]);

        // Still editing strictly inside the inner content -> do not commit yet.
        if next_anchor == next_head && next_head >= open_end && next_head <= close_start {
            return None;
        }

        let delim_u16 = utf16_len(delim);
        let prev_rev = self.committed_revision();
        // Position caret right before the closing delimiter and commit via InputRule.
        if !self.set_text_selection_raw(close_start, close_start) {
            return None;
        }
        if !self.delete_right_chars(close_start, delim_u16) {
            return None;
        }
        let prev_auto = self.auto_pairs;
        self.auto_pairs = false;
        for ch in delim.chars() {
            let mut buf = [0u8; 4];
            let _ = self.insert_text(ch.encode_utf8(&mut buf));
        }
        self.auto_pairs = prev_auto;

        // Only remap target positions if the InputRule actually stripped both delimiters.
        if self.committed_revision() == prev_rev {
            return None;
        }
        let map_pos = |pos: usize| -> usize {
            if pos >= span_end {
                pos.saturating_sub(2 * delim_u16)
            } else if pos > close_start {
                close_start.saturating_sub(delim_u16)
            } else if pos >= open_end {
                pos.saturating_sub(delim_u16)
            } else if pos > span_start {
                span_start
            } else {
                pos
            }
        };
        Some((map_pos(next_anchor), map_pos(next_head)))
    }
}

/// Find a non-empty raw inline Markdown pair (`delim + inner + delim`) whose
/// inner content `[open_end..=close_start]` contains `byte_pos`.
fn find_enclosing_raw_pair(
    full: &str,
    byte_pos: usize,
) -> Option<(&'static str, usize, usize, usize, usize)> {
    let before = &full[..byte_pos];
    let after = &full[byte_pos..];
    for delim in ["**", "~~", "==", "*", "`"] {
        let Some(open_byte) = find_last_matching_delim(before, delim) else {
            continue;
        };
        // Ensure `before` actually has an odd (unclosed) count of `delim`.
        if !has_unclosed_delim(before, delim) {
            continue;
        }
        let Some(close_rel) = find_first_matching_delim(after, delim) else {
            continue;
        };
        let open_end = open_byte + delim.len();
        let close_byte = byte_pos + close_rel;
        let close_end = close_byte + delim.len();
        if close_byte <= open_end {
            continue;
        }
        let inner = &full[open_end..close_byte];
        if inner.contains('\n') {
            continue;
        }
        if delim != "`"
            && (inner.starts_with(char::is_whitespace) || inner.ends_with(char::is_whitespace))
        {
            continue;
        }
        return Some((delim, open_byte, open_end, close_byte, close_end));
    }
    None
}

fn find_last_matching_delim(s: &str, delim: &str) -> Option<usize> {
    let mut search_end = s.len();
    while let Some(idx) = s[..search_end].rfind(delim) {
        if is_exact_delim_at(s, idx, delim) {
            return Some(idx);
        }
        search_end = idx;
    }
    None
}

fn find_first_matching_delim(s: &str, delim: &str) -> Option<usize> {
    let mut start = 0;
    while let Some(rel) = s[start..].find(delim) {
        let idx = start + rel;
        if is_exact_delim_at(s, idx, delim) {
            return Some(idx);
        }
        start = idx + delim.len();
    }
    None
}

fn is_exact_delim_at(s: &str, idx: usize, delim: &str) -> bool {
    let bytes = s.as_bytes();
    if idx > 0 && bytes[idx - 1] == b'\\' {
        return false;
    }
    match delim {
        "*" => {
            let prev_star = idx > 0 && bytes[idx - 1] == b'*';
            let next_star = bytes.get(idx + 1) == Some(&b'*');
            !prev_star && !next_star
        }
        "`" => {
            let prev_bt = idx > 0 && bytes[idx - 1] == b'`';
            let next_bt = bytes.get(idx + 1) == Some(&b'`');
            !prev_bt && !next_bt
        }
        _ => true,
    }
}
