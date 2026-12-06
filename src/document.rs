use std::{fmt, ops::Range, sync::Arc};

/// Most undoable changes a document retains.
pub const MAX_UNDO_ENTRIES: usize = 2_000;
/// Most text (removed plus inserted bytes) undo history retains; the newest
/// change is always kept, however large.
pub const MAX_UNDO_BYTES: usize = 32 * 1024 * 1024;

/// Where `new` differs from `old`: `(start, old_end, new_end)` such that
/// replacing `old[start..old_end]` with `new[start..new_end]` turns `old`
/// into `new`. Offsets lie on UTF-8 boundaries of both strings.
pub fn changed_span(old: &str, new: &str) -> (usize, usize, usize) {
    let mut start = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(start) || !new.is_char_boundary(start) {
        start -= 1;
    }
    let max_suffix = old.len().min(new.len()) - start;
    let mut suffix = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take(max_suffix)
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(old.len() - suffix) || !new.is_char_boundary(new.len() - suffix) {
        suffix -= 1;
    }
    (start, old.len() - suffix, new.len() - suffix)
}

/// UTF-8 byte offsets into the committed source, preserving selection direction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn caret(at: usize) -> Self {
        Self {
            anchor: at,
            head: at,
        }
    }

    pub fn range(self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub source: Arc<str>,
    pub revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditError {
    InvalidRange,
    CompositionActive,
    NoComposition,
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidRange => "range must be ordered and lie on UTF-8 boundaries",
            Self::CompositionActive => "finish or cancel composition before another edit",
            Self::NoComposition => "there is no active composition",
        })
    }
}

impl std::error::Error for EditError {}

#[derive(Clone, Debug)]
struct Change {
    start: usize,
    removed: String,
    inserted: String,
    before: Selection,
    after: Selection,
}

/// Preedit is deliberately separate from source and undo history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Composition {
    pub range: Range<usize>,
    pub text: String,
    /// Selection in the staged text, in UTF-8 bytes.
    pub selection: Selection,
}

#[derive(Debug)]
pub struct Document {
    source: String,
    selection: Selection,
    revision: u64,
    undo: Vec<Change>,
    redo: Vec<Change>,
    composition: Option<Composition>,
}

impl Document {
    pub fn new(source: impl Into<String>) -> Self {
        Self {
            source: source.into(),
            selection: Selection::default(),
            revision: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            composition: None,
        }
    }

    pub fn source(&self) -> &str {
        &self.source
    }
    pub fn selection(&self) -> Selection {
        self.selection
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn composition(&self) -> Option<&Composition> {
        self.composition.as_ref()
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The UI may group a continuous burst of typing. It supplies the timing
    /// policy; the model still verifies contiguous insertions and selections.
    pub fn coalesce_typing(&mut self) {
        if self.undo.len() < 2 || self.composition.is_some() {
            return;
        }
        let last = &self.undo[self.undo.len() - 1];
        let previous = &self.undo[self.undo.len() - 2];
        if !last.removed.is_empty()
            || last.inserted.is_empty()
            || previous.inserted.is_empty()
            || last.start != previous.start + previous.inserted.len()
            || last.before != previous.after
        {
            return;
        }
        let last = self.undo.pop().unwrap();
        let previous = self.undo.last_mut().unwrap();
        previous.inserted.push_str(&last.inserted);
        previous.after = last.after;
    }

    /// Safe for save/recovery workers even while native input is composing.
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            source: Arc::from(self.source.as_str()),
            revision: self.revision,
        }
    }

    pub fn select(&mut self, selection: Selection) -> Result<(), EditError> {
        self.ensure_idle()?;
        validate_range(&self.source, &selection.range())?;
        self.selection = selection;
        Ok(())
    }

    pub fn replace(&mut self, range: Range<usize>, text: &str) -> Result<bool, EditError> {
        let after = Selection::caret(range.start.saturating_add(text.len()));
        self.replace_and_select(range, text, after)
    }

    /// Structured commands may retain text after the insertion caret. Store the
    /// final selection in the same history entry so Redo restores it precisely.
    pub fn replace_and_select(
        &mut self,
        range: Range<usize>,
        text: &str,
        after: Selection,
    ) -> Result<bool, EditError> {
        self.ensure_idle()?;
        validate_range(&self.source, &range)?;
        let inserted_end = range.start + text.len();
        let new_len = self.source.len() - range.len() + text.len();
        let valid_offset = |at| {
            if at < range.start {
                self.source.is_char_boundary(at)
            } else if at <= inserted_end {
                text.is_char_boundary(at - range.start)
            } else if at <= new_len {
                self.source.is_char_boundary(at - text.len() + range.len())
            } else {
                false
            }
        };
        if !valid_offset(after.anchor) || !valid_offset(after.head) {
            return Err(EditError::InvalidRange);
        }
        if self.source[range.clone()] == *text {
            self.selection = after;
            return Ok(false);
        }
        let change = Change {
            start: range.start,
            removed: self.source[range.clone()].to_owned(),
            inserted: text.to_owned(),
            before: self.selection,
            after,
        };
        self.source.replace_range(range, text);
        self.selection = after;
        self.revision += 1;
        self.undo.push(change);
        self.redo.clear();
        self.trim_history();
        Ok(true)
    }

    fn trim_history(&mut self) {
        let mut bytes = 0usize;
        let mut keep = 0usize;
        for change in self.undo.iter().rev() {
            bytes = bytes.saturating_add(change.removed.len() + change.inserted.len());
            if keep >= MAX_UNDO_ENTRIES || (keep > 0 && bytes > MAX_UNDO_BYTES) {
                break;
            }
            keep += 1;
        }
        let drop = self.undo.len() - keep;
        if drop > 0 {
            self.undo.drain(..drop);
        }
    }

    pub fn replace_selection(&mut self, text: &str) -> Result<bool, EditError> {
        self.replace(self.selection.range(), text)
    }

    /// Undo cancels uncommitted input first, without undoing earlier writing.
    pub fn undo(&mut self) -> bool {
        if self.cancel_composition() {
            return true;
        }
        let Some(change) = self.undo.pop() else {
            return false;
        };
        self.source.replace_range(
            change.start..change.start + change.inserted.len(),
            &change.removed,
        );
        self.selection = change.before;
        self.revision += 1;
        self.redo.push(change);
        true
    }

    pub fn redo(&mut self) -> bool {
        if self.cancel_composition() {
            return true;
        }
        let Some(change) = self.redo.pop() else {
            return false;
        };
        self.source.replace_range(
            change.start..change.start + change.removed.len(),
            &change.inserted,
        );
        self.selection = change.after;
        self.revision += 1;
        self.undo.push(change);
        true
    }

    pub fn begin_composition(&mut self, range: Range<usize>) -> Result<(), EditError> {
        self.ensure_idle()?;
        validate_range(&self.source, &range)?;
        self.composition = Some(Composition {
            range,
            text: String::new(),
            selection: Selection::default(),
        });
        Ok(())
    }

    pub fn update_composition(
        &mut self,
        text: &str,
        selection: Selection,
    ) -> Result<(), EditError> {
        validate_range(text, &selection.range())?;
        let composition = self.composition.as_mut().ok_or(EditError::NoComposition)?;
        composition.text = text.to_owned();
        composition.selection = selection;
        Ok(())
    }

    /// A platform commit is one source transaction regardless of preedit count.
    pub fn commit_composition(&mut self, text: &str) -> Result<bool, EditError> {
        let composition = self.composition.take().ok_or(EditError::NoComposition)?;
        self.replace(composition.range, text)
    }

    pub fn cancel_composition(&mut self) -> bool {
        self.composition.take().is_some()
    }

    fn ensure_idle(&self) -> Result<(), EditError> {
        if self.composition.is_some() {
            Err(EditError::CompositionActive)
        } else {
            Ok(())
        }
    }
}

pub fn validate_range(text: &str, range: &Range<usize>) -> Result<(), EditError> {
    if range.start <= range.end
        && range.end <= text.len()
        && text.is_char_boundary(range.start)
        && text.is_char_boundary(range.end)
    {
        Ok(())
    } else {
        Err(EditError::InvalidRange)
    }
}

/// Platform UTF-16 offsets may fall inside a surrogate pair. Snap down for a
/// start/caret and up for a range end, so no operation splits an emoji.
pub fn utf16_to_byte(text: &str, offset: usize, round_up: bool) -> usize {
    let mut units = 0;
    for (byte, ch) in text.char_indices() {
        if units == offset {
            return byte;
        }
        let next = units + ch.len_utf16();
        if next > offset {
            return if round_up { byte + ch.len_utf8() } else { byte };
        }
        units = next;
    }
    text.len()
}

pub fn byte_to_utf16(text: &str, byte: usize) -> Result<usize, EditError> {
    validate_range(text, &(byte..byte))?;
    Ok(text[..byte].encode_utf16().count())
}

/// Editorial document statistics following CJK + Latin writing conventions
/// (each CJK ideograph counts as 1 word; each contiguous Latin/numeric token counts as 1 word).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DocumentStats {
    pub words: usize,
    pub cjk_chars: usize,
    pub latin_words: usize,
    pub chars_no_space: usize,
    pub read_minutes: usize,
}

#[inline]
fn is_cjk_word_char(c: char) -> bool {
    matches!(
        c as u32,
        0x3040..=0x309F // Hiragana
            | 0x30A0..=0x30FF // Katakana
            | 0x3400..=0x4DBF // CJK Extension A
            | 0x4E00..=0x9FFF // CJK Unified Ideographs
            | 0xAC00..=0xD7AF // Hangul Syllables
            | 0xF900..=0xFAFF // CJK Compatibility Ideographs
            | 0x20000..=0x2EBEF // CJK Extensions B-F
    )
}

pub fn count_document_stats(text: &str) -> DocumentStats {
    let mut cjk_chars = 0usize;
    let mut latin_words = 0usize;
    let mut chars_no_space = 0usize;
    let mut in_latin = false;

    for ch in text.chars() {
        if !ch.is_whitespace() {
            chars_no_space += 1;
        }
        if is_cjk_word_char(ch) {
            cjk_chars += 1;
            in_latin = false;
        } else if ch.is_alphanumeric() {
            if !in_latin {
                latin_words += 1;
                in_latin = true;
            }
        } else if (ch == '\'' || ch == '-' || ch == '’') && in_latin {
            // Keep contractions & hyphenated words (e.g. "don't", "local-first") as one word.
        } else {
            in_latin = false;
        }
    }

    let words = cjk_chars + latin_words;
    let read_minutes = if words == 0 {
        0
    } else {
        ((cjk_chars as f32 / 300.0) + (latin_words as f32 / 220.0))
            .ceil()
            .max(1.0) as usize
    };
    DocumentStats {
        words,
        cjk_chars,
        latin_words,
        chars_no_space,
        read_minutes,
    }
}

/// Display-only CJK/Latin auto-spacing helper (inserts a delicate Unicode Hair Space
/// `U+200A` at CJK ↔ ASCII-alphanumeric boundaries for rendered display surfaces only;
/// NEVER used to mutate canonical Markdown source bytes).
pub fn format_cjk_latin_display_spacing(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev: Option<char> = None;
    for ch in text.chars() {
        if let Some(p) = prev {
            let cjk_to_ascii = is_cjk_word_char(p) && ch.is_ascii_alphanumeric();
            let ascii_to_cjk = p.is_ascii_alphanumeric() && is_cjk_word_char(ch);
            if cjk_to_ascii || ascii_to_cjk {
                out.push('\u{200A}');
            }
        }
        out.push(ch);
        prev = Some(ch);
    }
    out
}

#[cfg(test)]
mod stats_tests {
    use super::*;

    #[test]
    fn cjk_latin_display_spacing_inserts_hair_space_only_at_boundaries() {
        assert_eq!(
            format_cjk_latin_display_spacing("使用Rust编写Markdown编辑器"),
            "使用\u{200A}Rust\u{200A}编写\u{200A}Markdown\u{200A}编辑器"
        );
        // Existing spaces and pure ASCII/CJK stay untouched.
        assert_eq!(
            format_cjk_latin_display_spacing("使用 Rust 编写"),
            "使用 Rust 编写"
        );
        assert_eq!(format_cjk_latin_display_spacing("hello 123"), "hello 123");
    }

    #[test]
    fn counts_cjk_latin_and_mixed_prose_accurately() {
        assert_eq!(count_document_stats(""), DocumentStats::default());

        let mixed = count_document_stats("MarkVerse 是一款 local-first 的 Rust Markdown 编辑器。");
        assert_eq!(mixed.cjk_chars, 7); // 是 一 款 的 编 辑 器
        assert_eq!(mixed.latin_words, 4); // MarkVerse, local-first, Rust, Markdown
        assert_eq!(mixed.words, 11);
        assert_eq!(mixed.read_minutes, 1);

        let en = count_document_stats("Hello world! Don't panic — write clean Rust.");
        assert_eq!(en.cjk_chars, 0);
        assert_eq!(en.latin_words, 7);
        assert_eq!(en.words, 7);
    }
}
