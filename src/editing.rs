//! The native text-service adapter. UTF-16 belongs at the platform boundary;
//! everything below it uses validated UTF-8 source offsets.
use crate::{
    document::{Document, EditError, Selection, Snapshot, byte_to_utf16, utf16_to_byte},
    projection::Projection,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub struct Editor {
    pub document: Document,
    projection: Projection,
    source_mode: bool,
    staged: Option<Stage>,
}

struct Stage {
    original: Selection,
    text: String,
    selection: Selection,
}

impl Editor {
    pub fn new(source: impl Into<String>) -> Self {
        let document = Document::new(source);
        let projection = Projection::new(&document);
        Self {
            document,
            projection,
            source_mode: false,
            staged: None,
        }
    }
    pub fn snapshot(&self) -> Snapshot {
        self.document.snapshot()
    }
    pub fn source_mode(&self) -> bool {
        self.source_mode
    }
    pub fn can_open_slash(&self) -> bool {
        if self.source_mode || self.staged.is_some() || !self.selection().range().is_empty() {
            return false;
        }
        let source = self.document.source();
        let at = self.document.selection().head;
        let start = source[..at].rfind('\n').map_or(0, |i| i + 1);
        if !source[start..at].is_empty() {
            return false;
        }
        let options = pulldown_cmark::Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
            | pulldown_cmark::Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS;
        !pulldown_cmark::Parser::new_ext(source, options)
            .into_offset_iter()
            .any(|(event, range)| {
                matches!(
                    event,
                    pulldown_cmark::Event::Start(
                        pulldown_cmark::Tag::CodeBlock(_) | pulldown_cmark::Tag::MetadataBlock(_)
                    )
                ) && range.start <= at
                    && at < range.end
            })
    }
    pub fn projection(&self) -> &Projection {
        &self.projection
    }
    pub fn committed_display_offset(&self, at: usize, end: bool) -> usize {
        if let Some(stage) = &self.staged {
            let marked = self.marked_range().unwrap();
            let original = stage.original.range();
            if at <= marked.start {
                at
            } else if at >= marked.end {
                at - marked.len() + original.len()
            } else if end {
                original.end
            } else {
                original.start
            }
        } else {
            at
        }
    }
    pub fn heading_at(&self, at: usize) -> u8 {
        if self.source_mode {
            return 0;
        }
        let at = self.committed_display_offset(at, false);
        let lines = self.projection.lines();
        let index = lines
            .partition_point(|l| l.visible.start <= at)
            .saturating_sub(1);
        lines.get(index).map_or(0, |l| l.heading)
    }
    pub fn block_at(&self, at: usize) -> crate::markdown::Block {
        if self.source_mode {
            return crate::markdown::Block::Paragraph;
        }
        let at = self.committed_display_offset(at, false);
        let lines = self.projection.lines();
        let index = lines
            .partition_point(|l| l.visible.start <= at)
            .saturating_sub(1);
        lines.get(index).map_or_default(|l| l.block.clone())
    }
    pub fn styled_ranges(
        &self,
        range: Range<usize>,
    ) -> Vec<(Range<usize>, crate::markdown::Style)> {
        use crate::markdown::Style;
        if self.source_mode {
            return vec![(range, Style::default())];
        }
        let shown = |at: usize, end: bool| {
            if let Some(stage) = &self.staged {
                let original = stage.original.range();
                if at <= original.start {
                    at
                } else if at >= original.end {
                    at - original.len() + stage.text.len()
                } else if end {
                    original.start + stage.text.len()
                } else {
                    original.start
                }
            } else {
                at
            }
        };
        let spans = self
            .projection
            .styles_for(
                self.committed_display_offset(range.start, false)
                    ..self.committed_display_offset(range.end, true),
            )
            .filter_map(|s| {
                let r = shown(s.visible.start, false).max(range.start)
                    ..shown(s.visible.end, true).min(range.end);
                (r.start < r.end).then_some((r, &s.style))
            })
            .collect::<Vec<_>>();
        let mut cuts = vec![range.start, range.end];
        for (r, _) in &spans {
            cuts.extend([r.start, r.end]);
        }
        cuts.sort_unstable();
        cuts.dedup();
        cuts.windows(2)
            .map(|cut| {
                let mut style = Style::default();
                for (r, s) in &spans {
                    if r.start <= cut[0] && cut[0] < r.end {
                        style.bold |= s.bold;
                        style.italic |= s.italic;
                        style.strike |= s.strike;
                        style.code |= s.code;
                        style.math |= s.math;
                        if s.link.is_some() {
                            style.link = s.link.clone();
                        }
                    }
                }
                (cut[0]..cut[1], style)
            })
            .collect()
    }
    pub fn toggle_task(&mut self, range: Range<usize>) -> Result<bool, EditError> {
        self.cancel_composition();
        crate::document::validate_range(self.document.source(), &range)?;
        let checked = &self.document.source()[range.clone()] != "[ ]";
        let selection = self.document.selection();
        let result =
            self.document
                .replace_and_select(range, if checked { "[ ]" } else { "[x]" }, selection);
        self.reproject();
        result
    }
    pub fn indent(&mut self, outdent: bool) {
        self.cancel_composition();
        let selection = self.document.selection();
        let range = selection.range();
        let source = self.document.source();
        let start = source[..range.start].rfind('\n').map_or(0, |i| i + 1);
        let end = if !range.is_empty() && source[..range.end].ends_with('\n') {
            range.end - 1
        } else {
            source[range.end..]
                .find('\n')
                .map_or(source.len(), |i| range.end + i)
        };
        let quote = matches!(
            self.block_at(self.selection().head),
            crate::markdown::Block::Quote { .. }
        );
        let prefix = if quote { "> " } else { "  " };
        let mut next = String::new();
        let mut at = start;
        let mut edits = vec![];
        for line in source[start..end].split_inclusive('\n') {
            let removed = if outdent {
                if quote && line.starts_with("> ") {
                    2
                } else if line.starts_with('\t') {
                    1
                } else {
                    line.bytes().take_while(|b| *b == b' ').count().min(2)
                }
            } else {
                0
            };
            if !outdent {
                next.push_str(prefix);
            }
            next.push_str(&line[removed..]);
            edits.push((at, removed, if outdent { 0 } else { prefix.len() }));
            at += line.len();
        }
        if start == end && !outdent {
            next.push_str(prefix);
            edits.push((start, 0, prefix.len()));
        }
        let map = |at: usize| {
            let mut delta: isize = 0;
            for (pos, removed, added) in &edits {
                if at >= *pos {
                    delta += *added as isize - (at - *pos).min(*removed) as isize;
                }
            }
            (at as isize + delta).max(0) as usize
        };
        let _ = self.document.replace_and_select(
            start..end,
            &next,
            Selection {
                anchor: map(selection.anchor),
                head: map(selection.head),
            },
        );
        self.reproject();
    }
    pub fn code_language(&mut self, index: usize, language: &str) -> Result<(), String> {
        if language.len() > 40
            || !language
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_+-.#".contains(c))
        {
            return Err("语言名称只能包含字母、数字及 _ + - . #".into());
        }
        self.cancel_composition();
        let code = self
            .projection
            .syntax
            .codes
            .get(index)
            .ok_or("代码块已改变，请重新选择")?
            .clone();
        let source = self.document.source();
        let raw = &source[code.opening.clone()];
        let start = code.opening.start + raw.len() - raw.trim_start_matches(' ').len() + code.count;
        let end = code.opening.end - if raw.ends_with("\r\n") { 2 } else { 1 };
        let selection = self.document.selection();
        let map = |at: usize| {
            if at >= end {
                at - (end - start) + language.len()
            } else {
                at.min(start)
            }
        };
        self.document
            .replace_and_select(
                start..end,
                language,
                Selection {
                    anchor: map(selection.anchor),
                    head: map(selection.head),
                },
            )
            .map_err(|e| e.to_string())?;
        self.reproject();
        Ok(())
    }
    pub fn continue_code(&mut self, index: usize) {
        self.cancel_composition();
        if let Some(code) = self.projection.syntax.codes.get(index).cloned() {
            let eol = if self.document.source().contains("\r\n") {
                "\r\n"
            } else {
                "\n"
            };
            let mut at = code.full.end;
            if self.document.source()[at..].starts_with("\r\n") {
                at += 2;
            } else if self.document.source()[at..].starts_with('\n') {
                at += 1;
            }
            let text = if code.closing.is_empty() {
                format!(
                    "{eol}{}{eol}{eol}",
                    code.delimiter.to_string().repeat(code.count)
                )
            } else if self.document.source()[..at].ends_with('\n') {
                eol.into()
            } else {
                format!("{eol}{eol}")
            };
            let _ = self.document.replace(at..at, &text);
            self.reproject();
        }
    }
    pub fn select_native(&mut self, selection: Selection) -> Result<(), EditError> {
        crate::document::validate_range(&self.text(), &selection.range())?;
        if let Some(marked) = self.marked_range()
            && selection.range().start >= marked.start
            && selection.range().end <= marked.end
        {
            let stage = self.staged.as_mut().unwrap();
            stage.selection = Selection {
                anchor: selection.anchor - marked.start,
                head: selection.head - marked.start,
            };
            self.document
                .update_composition(&stage.text, stage.selection)?;
            return Ok(());
        }
        let original = Selection {
            anchor: self.committed_display_offset(selection.anchor, false),
            head: self.committed_display_offset(selection.head, true),
        };
        self.select(original)
    }
    pub fn committed_text(&self) -> &str {
        if self.source_mode {
            self.document.source()
        } else {
            self.projection.text()
        }
    }
    pub fn text(&self) -> String {
        let mut text = self.committed_text().to_owned();
        if let Some(stage) = &self.staged {
            text.replace_range(stage.original.range(), &stage.text);
        }
        text
    }
    pub fn selection(&self) -> Selection {
        if let Some(stage) = &self.staged {
            let start = stage.original.range().start;
            return Selection {
                anchor: start + stage.selection.anchor,
                head: start + stage.selection.head,
            };
        }
        let source = self.document.selection();
        if self.source_mode {
            source
        } else {
            Selection {
                anchor: self.projection.visible_offset(source.anchor).unwrap_or(0),
                head: self.projection.visible_offset(source.head).unwrap_or(0),
            }
        }
    }
    pub fn marked_range(&self) -> Option<Range<usize>> {
        self.staged
            .as_ref()
            .map(|s| s.original.range().start..s.original.range().start + s.text.len())
    }
    pub fn utf16_range(&self, range: Range<usize>) -> Range<usize> {
        let text = self.text();
        byte_to_utf16(&text, range.start).unwrap_or(0)..byte_to_utf16(&text, range.end).unwrap_or(0)
    }
    pub fn byte_range(&self, range: Range<usize>) -> Range<usize> {
        let text = self.text();
        utf16_to_byte(&text, range.start, false)..utf16_to_byte(&text, range.end, true)
    }
    pub fn select(&mut self, selection: Selection) -> Result<(), EditError> {
        self.cancel_composition();
        self.document.select(if self.source_mode {
            selection
        } else {
            self.projection.source_selection(selection)?
        })
    }
    pub fn replace(&mut self, selection: Selection, text: &str) -> Result<bool, EditError> {
        self.cancel_composition();
        let result = if self.source_mode {
            self.document.select(selection)?;
            self.document.replace_selection(text)
        } else {
            self.projection
                .replace(&mut self.document, selection, text)
                .map_err(|e| match e {
                    crate::projection::ProjectionError::Edit(e) => e,
                    crate::projection::ProjectionError::Stale => EditError::InvalidRange,
                })
        };
        self.reproject();
        result
    }
    pub fn insert(&mut self, text: &str) -> Result<bool, EditError> {
        self.replace(self.selection(), text)
    }
    pub fn set_source_mode(&mut self, source: bool) {
        self.cancel_composition();
        self.source_mode = source;
    }
    pub fn cancel_composition(&mut self) -> bool {
        self.staged.take().is_some() | self.document.cancel_composition()
    }
    pub fn commit_composition(&mut self, text: Option<&str>) -> Result<bool, EditError> {
        let Some(stage) = self.staged.take() else {
            return Ok(false);
        };
        self.document.cancel_composition();
        self.replace(stage.original, text.unwrap_or(&stage.text))
    }
    /// Native ranges refer to the current displayed text, including preedit.
    /// Replacements inside preedit remain staged; expansion also stages the
    /// surrounding committed bytes, leaving save/recovery snapshots untouched.
    pub fn mark(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
    ) -> Result<(), EditError> {
        let shown = self.text();
        let range = range.unwrap_or_else(|| {
            self.marked_range()
                .unwrap_or_else(|| self.selection().range())
        });
        crate::document::validate_range(&shown, &range)?;
        let mut original = Selection {
            anchor: range.start,
            head: range.end,
        };
        let mut staged_text = text.to_owned();
        let mut inserted_at = 0;
        if let Some(stage) = &self.staged {
            let marked = self.marked_range().unwrap();
            let start = range.start.min(marked.start);
            let end = range.end.max(marked.end);
            let map = |at: usize, end_affinity: bool| {
                if at <= marked.start {
                    at
                } else if at >= marked.end {
                    at - marked.len() + stage.original.range().len()
                } else if end_affinity {
                    stage.original.range().end
                } else {
                    stage.original.range().start
                }
            };
            original = Selection {
                anchor: map(start, false),
                head: map(end, true),
            };
            staged_text = shown[start..end].to_owned();
            staged_text.replace_range(range.start - start..range.end - start, text);
            inserted_at = range.start - start;
        }
        let local = selection.unwrap_or(text.len()..text.len());
        crate::document::validate_range(text, &local)?;
        let selection = Selection {
            anchor: inserted_at + local.start,
            head: inserted_at + local.end,
        };
        let source = if self.source_mode {
            original
        } else {
            self.projection.source_selection(original)?
        };
        self.document.cancel_composition();
        self.document.begin_composition(source.range())?;
        self.document.update_composition(&staged_text, selection)?;
        self.staged = Some(Stage {
            original,
            text: staged_text,
            selection,
        });
        Ok(())
    }
    pub fn replace_native(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
    ) -> Result<bool, EditError> {
        if self.staged.is_some() {
            self.mark(range, text, None)?;
            self.commit_composition(None)
        } else {
            let range = range.unwrap_or_else(|| self.selection().range());
            self.replace(
                Selection {
                    anchor: range.start,
                    head: range.end,
                },
                text,
            )
        }
    }
    pub fn undo(&mut self) {
        if !self.cancel_composition() {
            self.document.undo();
        }
        self.reproject();
    }
    pub fn redo(&mut self) {
        if !self.cancel_composition() {
            self.document.redo();
        }
        self.reproject();
    }
    pub fn reproject(&mut self) {
        self.projection = Projection::new(&self.document);
    }
    pub fn horizontal(&mut self, forward: bool, extend: bool) {
        self.cancel_composition();
        let selection = self.selection();
        let text = self.committed_text();
        let next = if !extend && !selection.range().is_empty() {
            if forward {
                selection.range().end
            } else {
                selection.range().start
            }
        } else if forward {
            text.grapheme_indices(true)
                .map(|(i, _)| i)
                .find(|&i| i > selection.head)
                .unwrap_or(text.len())
        } else {
            text.grapheme_indices(true)
                .map(|(i, _)| i)
                .take_while(|&i| i < selection.head)
                .last()
                .unwrap_or(0)
        };
        let _ = self.select(Selection {
            anchor: if extend { selection.anchor } else { next },
            head: next,
        });
    }
    /// Word classes for selection and word-wise moves: CJK characters group
    /// with their own run, so 双击选中整段中文而不是单个字。
    pub fn word_move(&mut self, forward: bool, extend: bool) {
        self.cancel_composition();
        let selection = self.selection();
        let text = self.committed_text().to_owned();
        let next = word_edge(&text, selection.head, forward);
        let _ = self.select(Selection {
            anchor: if extend { selection.anchor } else { next },
            head: next,
        });
    }
    pub fn delete_word(&mut self, forward: bool) {
        if self.cancel_composition() {
            return;
        }
        if self.selection().range().is_empty() {
            let text = self.committed_text().to_owned();
            let edge = word_edge(&text, self.selection().head, forward);
            let anchor = self.selection().anchor;
            let _ = self.select(Selection {
                anchor: if forward { anchor } else { edge },
                head: if forward { edge } else { anchor },
            });
        }
        let _ = self.insert("");
    }
    pub fn delete(&mut self, forward: bool) {
        if self.cancel_composition() {
            return;
        }
        if !forward && !self.source_mode && self.selection().range().is_empty() {
            let caret = self.selection().head;
            let source = self.document.source();
            if let Some(line) = self
                .projection
                .lines()
                .iter()
                .find(|line| {
                    let structured = line.heading > 0
                        || matches!(
                            line.block,
                            crate::markdown::Block::List { .. }
                                | crate::markdown::Block::Quote { .. }
                        );
                    structured
                        && line.visible.start == caret
                        && line.content.start > line.source_start
                })
                .cloned()
            {
                // Backspace at the start of a structured block peels one level
                // of hidden structure instead of trapping the caret: a nested
                // item outdents, a nested quote drops one marker, and a
                // top-level block becomes an ordinary paragraph.
                let prefix = &source[line.source_start..line.content.start];
                let remove = match &line.block {
                    crate::markdown::Block::List { .. } if prefix.starts_with([' ', '\t']) => {
                        if prefix.starts_with('\t') {
                            1
                        } else {
                            prefix.chars().take_while(|ch| *ch == ' ').count().min(2)
                        }
                    }
                    crate::markdown::Block::Quote { .. } if prefix.matches('>').count() > 1 => {
                        let after = prefix.find('>').unwrap() + 1;
                        after + usize::from(prefix[after..].starts_with(' '))
                    }
                    _ => prefix.len(),
                };
                let caret = line.source_start + prefix.len() - remove;
                let _ = self.document.replace_and_select(
                    line.source_start..line.source_start + remove,
                    "",
                    Selection::caret(caret),
                );
                self.reproject();
                return;
            }
        }
        // At the start of a code body, Backspace takes the generic path: it
        // consumes the newline above and the fence becomes literal text, as
        // in Typora. No special-casing is needed.
        if self.selection().range().is_empty() {
            self.horizontal(forward, true);
        }
        let _ = self.insert("");
    }
    pub fn format_inline(&mut self, marker: &str) {
        self.cancel_composition();
        let range = self.document.selection().range();
        let selected = &self.document.source()[range.clone()];
        if selected.len() >= 2 * marker.len()
            && selected.starts_with(marker)
            && selected.ends_with(marker)
        {
            let body = selected[marker.len()..selected.len() - marker.len()].to_owned();
            let selection = Selection {
                anchor: range.start,
                head: range.start + body.len(),
            };
            let _ = self.document.replace_and_select(range, &body, selection);
            self.reproject();
            return;
        }
        let source = self.document.source();
        if !range.is_empty()
            && range.start >= marker.len()
            && source[..range.start].ends_with(marker)
            && source[range.end..].starts_with(marker)
        {
            let body = selected.to_owned();
            let start = range.start - marker.len();
            let end = range.end + marker.len();
            let _ = self.document.replace_and_select(
                start..end,
                &body,
                Selection {
                    anchor: start,
                    head: start + body.len(),
                },
            );
            self.reproject();
            return;
        }
        let replacement = format!("{marker}{selected}{marker}");
        let selection = Selection {
            anchor: range.start + marker.len(),
            head: range.end + marker.len(),
        };
        let _ = self
            .document
            .replace_and_select(range, &replacement, selection);
        self.reproject();
    }
    pub fn block(&mut self, prefix: &str, suffix: &str) {
        self.cancel_composition();
        let source = self.document.source();
        let head = self.document.selection().head;
        let start = source[..head].rfind('\n').map_or(0, |at| at + 1);
        let end = source[head..]
            .find('\n')
            .map_or(source.len(), |at| head + at);
        let body = self
            .projection
            .lines()
            .iter()
            .find(|l| {
                l.source_start == start && !matches!(l.block, crate::markdown::Block::Code { .. })
            })
            .map_or(&source[start..end], |l| &source[l.content.clone()]);
        let body = if body.starts_with('/') { "" } else { body };
        let ending = if source.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let prefix = prefix.replace('\n', ending);
        let suffix = suffix.replace('\n', ending);
        let cr = if end < source.len() && source[start..end].ends_with('\r') {
            "\r"
        } else {
            ""
        };
        let replacement = format!("{prefix}{}{suffix}{cr}", body.trim_end_matches('\r'));
        let _ = self.document.replace_and_select(
            start..end,
            &replacement,
            Selection::caret(start + prefix.len() + body.len()),
        );
        self.reproject();
    }

    /// The table containing source offset `at`, as an index into
    /// `syntax.tables`. Table operations are ordinary source transactions.
    pub fn table_at(&self, at: usize) -> Option<usize> {
        self.projection
            .syntax
            .tables
            .iter()
            .position(|t| t.full.start <= at && at <= t.full.end)
    }
    /// The body row (`None` on the header or delimiter line) and column of
    /// the table cell holding source offset `at`.
    pub fn table_cell_at(&self, index: usize, at: usize) -> Option<(Option<usize>, usize)> {
        let table = self.projection.syntax.tables.get(index)?;
        let source = self.document.source();
        let column = |line: &Range<usize>| {
            let raw = &source[line.start..at.clamp(line.start, line.end)];
            let leading = raw.trim_start_matches([' ', '\t']).starts_with('|');
            let mut pipes: usize = 0;
            let mut escape = false;
            for ch in raw.chars() {
                if escape {
                    escape = false;
                } else if ch == '\\' {
                    escape = true;
                } else if ch == '|' {
                    pipes += 1;
                }
            }
            pipes.saturating_sub(usize::from(leading))
        };
        if table.head.start <= at && at < table.head.end {
            return Some((None, column(&table.head)));
        }
        if table.delimiter.start <= at && at < table.delimiter.end {
            return Some((None, column(&table.delimiter)));
        }
        for (row, range) in table.rows.iter().enumerate() {
            if range.start <= at && at <= range.end {
                return Some((Some(row), column(range)));
            }
        }
        None
    }
    /// Insert an empty body row after `after` (`None`: as the first body row).
    pub fn table_insert_row(
        &mut self,
        index: usize,
        after: Option<usize>,
    ) -> Result<bool, EditError> {
        self.cancel_composition();
        let Some(table) = self.projection.syntax.tables.get(index) else {
            return Ok(false);
        };
        let source = self.document.source();
        let (reference, at) = match after {
            Some(row) => {
                let Some(r) = table.rows.get(row) else {
                    return Ok(false);
                };
                (r.clone(), r.end)
            }
            None => (
                table.rows.first().unwrap_or(&table.head).clone(),
                table.delimiter.end,
            ),
        };
        let raw = &source[reference];
        let (body, ending) = split_ending(raw);
        let (leading, cells, trailing) = split_row(body);
        let empty: Vec<String> = cells.iter().map(|_| " ".to_owned()).collect();
        let eol = if !ending.is_empty() {
            ending
        } else if source.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let needs_leading_eol = at > 0 && !source[..at].ends_with('\n');
        let line = if needs_leading_eol {
            format!("{eol}{}", join_row(&leading, &empty, &trailing))
        } else {
            format!("{}{eol}", join_row(&leading, &empty, &trailing))
        };
        let result = self.document.replace(at..at, &line);
        self.reproject();
        result
    }
    pub fn table_delete_row(&mut self, index: usize, row: usize) -> Result<bool, EditError> {
        self.cancel_composition();
        let Some(table) = self.projection.syntax.tables.get(index) else {
            return Ok(false);
        };
        let Some(range) = table.rows.get(row).cloned() else {
            return Ok(false);
        };
        let result = self.document.replace(range, "");
        self.reproject();
        result
    }
    /// Insert a column so it becomes index `at` (`at == columns` appends).
    pub fn table_insert_column(&mut self, index: usize, at: usize) -> Result<bool, EditError> {
        self.cancel_composition();
        let Some(table) = self.projection.syntax.tables.get(index).cloned() else {
            return Ok(false);
        };
        let source = self.document.source().to_owned();
        let mut lines = vec![(table.head.clone(), " ".to_owned())];
        lines.push((table.delimiter.clone(), " --- ".to_owned()));
        lines.extend(table.rows.iter().map(|r| (r.clone(), " ".to_owned())));
        let replacement = splice_columns(&source, &lines, |cells, cell| {
            cells.insert(at.min(cells.len()), cell);
        });
        let result = self.replace_table(&table.full, &replacement);
        self.reproject();
        result
    }
    pub fn table_delete_column(&mut self, index: usize, column: usize) -> Result<bool, EditError> {
        self.cancel_composition();
        let Some(table) = self.projection.syntax.tables.get(index).cloned() else {
            return Ok(false);
        };
        if table.alignments.len() <= 1 {
            return Ok(false);
        }
        let source = self.document.source().to_owned();
        let lines: Vec<_> = [(table.head.clone(), ())]
            .into_iter()
            .chain([(table.delimiter.clone(), ())])
            .chain(table.rows.iter().map(|r| (r.clone(), ())))
            .collect();
        let replacement = splice_columns(&source, &lines, |cells, ()| {
            if cells.len() > column {
                cells.remove(column);
            }
        });
        let result = self.replace_table(&table.full, &replacement);
        self.reproject();
        result
    }
    pub fn table_align(
        &mut self,
        index: usize,
        column: usize,
        align: crate::markdown::Align,
    ) -> Result<bool, EditError> {
        self.cancel_composition();
        let Some(table) = self.projection.syntax.tables.get(index).cloned() else {
            return Ok(false);
        };
        if column >= table.alignments.len() {
            return Ok(false);
        }
        let source = self.document.source().to_owned();
        let raw = &source[table.delimiter.clone()];
        let (body, ending) = split_ending(raw);
        let (leading, mut cells, trailing) = split_row(body);
        while cells.len() < table.alignments.len() {
            cells.push(" --- ".to_owned());
        }
        let dashes = cells[column].matches('-').count().max(3);
        let rule = match align {
            crate::markdown::Align::Left => format!(":{}", "-".repeat(dashes)),
            crate::markdown::Align::Right => format!("{}:", "-".repeat(dashes)),
            crate::markdown::Align::Center => format!(":{}:", "-".repeat(dashes)),
            crate::markdown::Align::None => "-".repeat(dashes),
        };
        cells[column] = format!(" {rule} ");
        let line = format!("{}{ending}", join_row(&leading, &cells, &trailing));
        let result = self.replace_table(&table.delimiter, &line);
        self.reproject();
        result
    }
    /// Replace a table part, keeping a caret inside it on a boundary.
    fn replace_table(&mut self, range: &Range<usize>, text: &str) -> Result<bool, EditError> {
        let selection = self.document.selection();
        let map = |at: usize| {
            if at <= range.start {
                at
            } else if at >= range.end {
                at + text.len() - range.len()
            } else {
                let mut at = range.start + (at - range.start).min(text.len());
                while at > range.start && !text.is_char_boundary(at - range.start) {
                    at -= 1;
                }
                at
            }
        };
        self.document.replace_and_select(
            range.clone(),
            text,
            Selection {
                anchor: map(selection.anchor),
                head: map(selection.head),
            },
        )
    }

    /// Move selection to a specific cell of `table` (`row == None` is the header).
    pub fn table_select_cell(&mut self, table: usize, row: Option<usize>, column: usize) -> bool {
        let Some(t) = self.projection.syntax.tables.get(table).cloned() else {
            return false;
        };
        let line_range = match row {
            None => t.head,
            Some(i) => match t.rows.get(i) {
                Some(r) => r.clone(),
                None => return false,
            },
        };
        let line = &self.document.source()[line_range.clone()];
        let cells = crate::markdown::table_cells(line);
        let Some((cell_range, _)) = cells.get(column).or_else(|| cells.last()) else {
            return false;
        };
        let abs = line_range.start + cell_range.start..line_range.start + cell_range.end;
        let _ = self.document.select(Selection {
            anchor: abs.start,
            head: abs.end,
        });
        true
    }
    /// Typora-style `Tab` / `Shift+Tab` cell navigation inside a pipe table.
    /// Pressing `Tab` on the very last cell inserts a new row below and focuses
    /// its first cell.
    pub fn table_tab(&mut self, reverse: bool) -> bool {
        let head = self.document.selection().head;
        let Some(table) = self.table_at(head) else {
            return false;
        };
        let Some(t) = self.projection.syntax.tables.get(table).cloned() else {
            return false;
        };
        let cols = t.alignments.len().max(1);
        let (row, col) = self.table_cell_at(table, head).unwrap_or((None, 0));
        if reverse {
            if col > 0 {
                return self.table_select_cell(table, row, col - 1);
            }
            match row {
                None => return false,
                Some(0) => return self.table_select_cell(table, None, cols - 1),
                Some(r) => return self.table_select_cell(table, Some(r - 1), cols - 1),
            }
        }
        if col + 1 < cols {
            return self.table_select_cell(table, row, col + 1);
        }
        match row {
            None => {
                if t.rows.is_empty() {
                    let _ = self.table_insert_row(table, None);
                    self.table_select_cell(table, Some(0), 0)
                } else {
                    self.table_select_cell(table, Some(0), 0)
                }
            }
            Some(r) if r + 1 < t.rows.len() => self.table_select_cell(table, Some(r + 1), 0),
            Some(r) => {
                let _ = self.table_insert_row(table, Some(r));
                self.table_select_cell(table, Some(r + 1), 0)
            }
        }
    }
    pub fn enter(&mut self) -> Result<bool, EditError> {
        self.cancel_composition();
        let source = self.document.source();
        let eol = if source.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        if !self.selection().range().is_empty() {
            return self.insert(eol);
        }
        let head = self.document.selection().head;
        // Enter inside a table never splits a row: it appends a row below and
        // lands the caret in its first cell.
        if !self.source_mode
            && let Some(index) = self.table_at(head)
            && let Some((row, _)) = self.table_cell_at(index, head)
        {
            self.table_insert_row(index, row)?;
            let created = row.map_or(0, |row| row + 1);
            if let Some(row_range) = self
                .projection
                .syntax
                .tables
                .get(index)
                .and_then(|table| table.rows.get(created))
            {
                let start = row_range.start;
                let raw = &self.document.source()[start..];
                // Land after the leading pipe and its padding space.
                let caret = raw
                    .find('|')
                    .map(|i| start + i + 1 + usize::from(raw[i + 1..].starts_with(' ')))
                    .unwrap_or(start);
                let _ = self.document.select(Selection::caret(caret));
                self.reproject();
            }
            return Ok(true);
        }
        let line = self
            .projection
            .lines()
            .iter()
            .find(|l| l.source_start <= head && head <= l.source_end)
            .cloned();
        if !self.source_mode
            && let Some(line) = line
            && line.heading > 0
        {
            let tail = &source[head.min(line.content.end)..line.content.end];
            let closing = &source[line.content.end..line.source_end];
            let replacement = format!("{closing}{eol}{tail}");
            let caret = head + closing.len() + eol.len();
            let result = self.document.replace_and_select(
                head..line.source_end,
                &replacement,
                Selection::caret(caret),
            );
            self.reproject();
            return result;
        }
        let start = source[..head].rfind('\n').map_or(0, |i| i + 1);
        let end = source[head..].find('\n').map_or(source.len(), |i| head + i);
        let raw = &source[start..end].trim_end_matches('\r');
        if self
            .projection
            .syntax
            .codes
            .iter()
            .any(|code| code.body.start <= head && head <= code.body.end)
        {
            let indent = &raw[..raw.len() - raw.trim_start_matches([' ', '\t']).len()];
            return self.insert(&format!("{eol}{indent}"));
        }
        let options = pulldown_cmark::Options::ENABLE_TASKLISTS
            | pulldown_cmark::Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
        let mut literal = false;
        let mut structured = false;
        for (event, range) in pulldown_cmark::Parser::new_ext(source, options).into_offset_iter() {
            if range.start <= head && head <= range.end {
                match event {
                    pulldown_cmark::Event::Start(
                        pulldown_cmark::Tag::CodeBlock(_) | pulldown_cmark::Tag::MetadataBlock(_),
                    ) => literal = true,
                    pulldown_cmark::Event::Start(
                        pulldown_cmark::Tag::Item | pulldown_cmark::Tag::BlockQuote(_),
                    ) => structured = true,
                    _ => {}
                }
            }
        }
        if structured
            && !literal
            && let Some((prefix, body)) = continuation(raw)
        {
            if body.trim().is_empty() {
                let indent = raw.len() - raw.trim_start_matches([' ', '\t']).len();
                let replacement = if indent >= 2 {
                    raw[2..].to_owned()
                } else if let Some(quote) = raw.strip_prefix("> ") {
                    quote.to_owned()
                } else {
                    String::new()
                };
                let result = self
                    .document
                    .replace(start..start + raw.len(), &replacement);
                self.reproject();
                return result;
            }
            return self.insert(&format!("{eol}{prefix}"));
        }
        self.insert(eol)
    }
}

fn continuation(line: &str) -> Option<(String, &str)> {
    let trimmed = line.trim_start_matches([' ', '\t']);
    let indent = &line[..line.len() - trimmed.len()];
    let (marker, body) = if trimmed.starts_with("> ") {
        let mut body = trimmed;
        let mut marker = String::new();
        while let Some(rest) = body.strip_prefix("> ") {
            marker.push_str("> ");
            body = rest;
        }
        (marker, body)
    } else if ["- ", "* ", "+ "].iter().any(|p| trimmed.starts_with(p)) {
        (trimmed[..2].to_owned(), &trimmed[2..])
    } else {
        let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
        let number = trimmed.get(..digits)?.parse::<u64>().ok()?;
        let rest = trimmed.get(digits..)?;
        if !rest.starts_with(". ") && !rest.starts_with(") ") {
            return None;
        }
        (
            format!("{}{} ", number.checked_add(1)?, &rest[..1]),
            &rest[2..],
        )
    };
    let (task, body) =
        if body.starts_with("[ ] ") || body.starts_with("[x] ") || body.starts_with("[X] ") {
            ("[ ] ", &body[4..])
        } else {
            ("", body)
        };
    Some((format!("{indent}{marker}{task}"), body))
}

/// Word classes for selection and word-wise moves:
/// - `0`: whitespace (including fullwidth `\u{3000}`)
/// - `1`: CJK ideographs, Hiragana, Katakana, Hangul (excluding CJK punctuation)
/// - `2`: Latin/alphanumeric letters, digits, and `_` identifiers
/// - `3`: ASCII and CJK/fullwidth punctuation & symbols (`，。、；：！？（）【】《》“”` etc.)
pub fn char_class(ch: char) -> u8 {
    if ch.is_whitespace() {
        0
    } else if matches!(
        ch,
        '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{20000}'..='\u{2CEAF}'
            | '\u{3040}'..='\u{309F}'
            | '\u{30A0}'..='\u{30FF}'
            | '\u{AC00}'..='\u{D7AF}'
    ) {
        1
    } else if ch.is_alphanumeric() || ch == '_' {
        2
    } else {
        3
    }
}

/// Byte range of the word or symbol run at `byte_idx` for double-click selection.
///
/// Punctuation (`char_class == 3`) groups only identical consecutive symbols (so
/// `...` or `——` select together while `），` or `”。` select only the clicked mark).
pub fn word_range_at(text: &str, byte_idx: usize) -> Option<Range<usize>> {
    if text.is_empty() {
        return None;
    }
    let clamped = byte_idx.min(text.len());
    let probe = if clamped == text.len() {
        text.char_indices().next_back().map_or(0, |(i, _)| i)
    } else {
        let mut p = clamped;
        while p > 0 && !text.is_char_boundary(p) {
            p -= 1;
        }
        p
    };
    let (at, ch) = text
        .char_indices()
        .find(|(i, c)| *i <= probe && probe < i + c.len_utf8())?;
    let cls = char_class(ch);
    let matches_run = |other: char| -> bool {
        if cls == 3 {
            other == ch
        } else {
            char_class(other) == cls
        }
    };
    let mut start = at;
    while start > 0 {
        let (prev, c) = text[..start].char_indices().next_back().unwrap();
        if !matches_run(c) {
            break;
        }
        start = prev;
    }
    let mut end = at + ch.len_utf8();
    while end < text.len() {
        let c = text[end..].chars().next().unwrap();
        if !matches_run(c) {
            break;
        }
        end += c.len_utf8();
    }
    Some(start..end)
}

/// The caret position a word-wise move lands on: past the current run and
/// any whitespace ahead, or before the run and whitespace behind.
pub fn word_edge(text: &str, at: usize, forward: bool) -> usize {
    let mut end = at;
    if forward {
        let class = text[end..].chars().next().map(char_class);
        if let Some(class) = class {
            while end < text.len() {
                let ch = text[end..].chars().next().unwrap();
                if char_class(ch) != class {
                    break;
                }
                end += ch.len_utf8();
            }
        }
        while end < text.len() {
            let ch = text[end..].chars().next().unwrap();
            if char_class(ch) != 0 {
                break;
            }
            end += ch.len_utf8();
        }
        end
    } else {
        while end > 0 {
            let (start, ch) = text[..end].char_indices().next_back().unwrap();
            if char_class(ch) != 0 {
                break;
            }
            end = start;
        }
        let class = text[..end].char_indices().next_back().map(|(_, ch)| ch);
        if let Some(class) = class {
            while end > 0 {
                let (start, ch) = text[..end].char_indices().next_back().unwrap();
                if char_class(ch) != char_class(class) {
                    break;
                }
                end = start;
            }
        }
        end
    }
}

/// Split off a line's ending; a table at end of file may have none.
fn split_ending(raw: &str) -> (&str, &str) {
    if let Some(body) = raw.strip_suffix("\r\n") {
        (body, "\r\n")
    } else if let Some(body) = raw.strip_suffix('\n') {
        (body, "\n")
    } else {
        (raw, "")
    }
}

/// Split a pipe-table row into its leading pipe, raw cells (padding kept) and
/// trailing pipe, so column operations rebuild it without changing the
/// spelling of untouched cells. Escaped pipes stay inside their cell.
fn split_row(line: &str) -> (String, Vec<String>, String) {
    let (leading, rest) = match line.find('|') {
        Some(i) if line[..i].trim().is_empty() => (&line[..=i], &line[i + 1..]),
        _ => ("", line),
    };
    let trimmed = rest.trim_end();
    let (rest, trailing) = if trimmed.ends_with('|') && !trimmed.ends_with("\\|") {
        (&rest[..trimmed.len() - 1], "|")
    } else {
        (rest, "")
    };
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut escape = false;
    for ch in rest.chars() {
        if escape {
            cell.push(ch);
            escape = false;
        } else if ch == '\\' {
            cell.push(ch);
            escape = true;
        } else if ch == '|' {
            cells.push(std::mem::take(&mut cell));
        } else {
            cell.push(ch);
        }
    }
    cells.push(cell);
    (leading.to_string(), cells, trailing.to_string())
}

fn join_row(leading: &str, cells: &[String], trailing: &str) -> String {
    format!("{leading}{}{trailing}", cells.join("|"))
}

/// Rebuild a table line by line, running `splice` on each line's cells.
fn splice_columns<T: Clone>(
    source: &str,
    lines: &[(Range<usize>, T)],
    mut splice: impl FnMut(&mut Vec<String>, T),
) -> String {
    let mut replacement = String::new();
    for (range, value) in lines {
        let (body, ending) = split_ending(&source[range.clone()]);
        let (leading, mut cells, trailing) = split_row(body);
        splice(&mut cells, value.clone());
        replacement.push_str(&join_row(&leading, &cells, &trailing));
        replacement.push_str(ending);
    }
    replacement
}

#[cfg(test)]
mod word_selection_tests {
    use super::*;

    #[test]
    fn cjk_punctuation_splits_clauses_cleanly() {
        let s = "DynamicClass对象，用于后续处理。";
        // Clicking after the fullwidth comma selects only the clause after it,
        // never crossing `，` or `。`.
        let after_comma = s.find("用于").unwrap();
        let range = word_range_at(s, after_comma).unwrap();
        assert_eq!(&s[range], "用于后续处理");

        // Clicking on `对象` stops at Latin `DynamicClass` and fullwidth `，`.
        let on_obj = s.find("对象").unwrap();
        assert_eq!(&s[word_range_at(s, on_obj).unwrap()], "对象");

        // Clicking on `DynamicClass` selects only the English identifier.
        assert_eq!(&s[word_range_at(s, 3).unwrap()], "DynamicClass");

        // Clicking on `，` selects only `，`.
        let on_comma = s.find('，').unwrap();
        assert_eq!(&s[word_range_at(s, on_comma).unwrap()], "，");

        // Clicking at end of line selects only `。`, never the whole sentence.
        assert_eq!(&s[word_range_at(s, s.len()).unwrap()], "。");
    }

    #[test]
    fn adjacent_punctuation_and_identifiers() {
        let s = "测试（my_var_name）。。。";
        let on_var = s.find("var").unwrap();
        assert_eq!(&s[word_range_at(s, on_var).unwrap()], "my_var_name");

        let on_paren = s.find('）').unwrap();
        assert_eq!(&s[word_range_at(s, on_paren).unwrap()], "）");

        let on_dots = s.find('。').unwrap();
        assert_eq!(&s[word_range_at(s, on_dots).unwrap()], "。。。");
    }

    #[test]
    fn enter_in_header_only_table_at_eof_without_trailing_newline_inserts_clean_row() {
        let mut editor = Editor::new("| a | b |\n| --- | --- |");
        editor.document.select(Selection::caret(2)).unwrap();
        assert!(editor.enter().unwrap());
        assert_eq!(editor.document.source(), "| a | b |\n| --- | --- |\n| | |");
        assert_eq!(editor.projection().syntax.tables.len(), 1);
        assert_eq!(editor.projection().syntax.tables[0].rows.len(), 1);

        // Out-of-bounds table indices fail safely without panicking.
        assert!(!editor.table_insert_row(99, None).unwrap());
        assert!(!editor.table_delete_row(99, 0).unwrap());
        assert!(!editor.table_insert_column(99, 0).unwrap());
        assert!(!editor.table_delete_column(99, 0).unwrap());
    }
}
