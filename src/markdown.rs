//! Parser-confirmed presentation ranges. Source bytes remain authoritative.
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::ops::Range;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub math: bool,
    pub link: Option<String>,
}
#[derive(Clone, Debug)]
pub struct Inline {
    pub full: Range<usize>,
    pub body: Range<usize>,
    pub style: Style,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Block {
    #[default]
    Paragraph,
    List {
        depth: usize,
        marker: String,
        task: Option<(Range<usize>, bool)>,
    },
    Quote {
        depth: usize,
    },
    Code {
        index: usize,
        language: String,
        first: bool,
    },
}
#[derive(Clone, Debug)]
pub struct Code {
    pub full: Range<usize>,
    pub body: Range<usize>,
    pub opening: Range<usize>,
    pub closing: Range<usize>,
    pub language: String,
    pub delimiter: char,
    pub count: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    None,
    Left,
    Center,
    Right,
}

/// A pipe table, as line ranges (newline included) so row operations preserve
/// the original spelling of every other line.
#[derive(Clone, Debug)]
pub struct Table {
    pub full: Range<usize>,
    pub head: Range<usize>,
    pub delimiter: Range<usize>,
    pub rows: Vec<Range<usize>>,
    pub alignments: Vec<Align>,
}
#[derive(Clone, Debug)]
pub struct Image {
    pub full: Range<usize>,
    pub alt: String,
    pub url: String,
}
#[derive(Clone, Debug, Default)]
pub struct Syntax {
    pub inlines: Vec<Inline>,
    pub codes: Vec<Code>,
    pub items: Vec<(Range<usize>, usize, String)>,
    pub quotes: Vec<Range<usize>>,
    pub tasks: Vec<(Range<usize>, bool)>,
    pub tables: Vec<Table>,
    pub images: Vec<Image>,
    /// Top-level headings by line start, captured during the single parse so
    /// consumers never parse twice.
    pub headings: Vec<(usize, u8)>,
    item_ends: Vec<usize>,
    quote_ends: Vec<usize>,
}
pub fn options() -> Options {
    Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_TABLES
        | Options::ENABLE_MATH
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS
}

fn url_pattern() -> &'static regex::Regex {
    static PATTERN: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    PATTERN.get_or_init(|| regex::Regex::new(r"(?i)(?:https?://|www\.)[^\s<]+").unwrap())
}

/// A bare URL ends where CJK prose starts, and GFM trailing punctuation is
/// trimmed, so `https://example.com。下一句` links the URL only.
fn url_len(text: &str) -> usize {
    let mut end = text.len();
    for (at, ch) in text.char_indices() {
        if matches!(
            ch,
            '\u{3000}'..='\u{303F}'
                | '\u{FF00}'..='\u{FFEF}'
                | '\u{3400}'..='\u{4DBF}'
                | '\u{4E00}'..='\u{9FFF}'
                | '\u{3040}'..='\u{30FF}'
                | '\u{AC00}'..='\u{D7AF}'
                | '\u{2018}'..='\u{201D}'
        ) {
            end = at;
            break;
        }
    }
    while let Some(ch) = text[..end].chars().next_back() {
        if ".,:;!?'\"*~_".contains(ch) {
            end -= ch.len_utf8();
        } else {
            break;
        }
    }
    while text[..end].ends_with(')')
        && text[..end].matches(')').count() > text[..end].matches('(').count()
    {
        end -= 1;
    }
    while text[..end].ends_with('(')
        && text[..end].matches('(').count() > text[..end].matches(')').count()
    {
        end -= 1;
    }
    end
}
impl Syntax {
    pub fn parse(source: &str) -> Self {
        let mut result = Self::default();
        let mut lists = Vec::<Option<u64>>::new();
        let mut depth: usize = 0;
        let mut linked: usize = 0;
        let mut literal: usize = 0;
        let mut table: Option<Table> = None;
        for (event, range) in Parser::new_ext(source, options()).into_offset_iter() {
            match event {
                Event::Start(tag) => {
                    match tag {
                        Tag::List(number) => lists.push(number),
                        Tag::Item => {
                            let level = lists.len().saturating_sub(1);
                            let marker = match lists.last_mut() {
                                Some(Some(n)) => {
                                    let s = format!("{n}.");
                                    *n = n.saturating_add(1);
                                    s
                                }
                                _ => "•".into(),
                            };
                            result.items.push((range, level, marker));
                        }
                        Tag::BlockQuote(_) => result.quotes.push(range),
                        Tag::Table(alignments) => {
                            table = Some(Table {
                                full: range.clone(),
                                head: 0..0,
                                delimiter: 0..0,
                                rows: Vec::new(),
                                alignments: alignments
                                    .iter()
                                    .map(|a| match a {
                                        pulldown_cmark::Alignment::Left => Align::Left,
                                        pulldown_cmark::Alignment::Center => Align::Center,
                                        pulldown_cmark::Alignment::Right => Align::Right,
                                        pulldown_cmark::Alignment::None => Align::None,
                                    })
                                    .collect(),
                            });
                        }
                        Tag::TableHead => {
                            if let Some(t) = &mut table {
                                t.head = range.clone();
                            }
                        }
                        Tag::TableRow => {
                            if let Some(t) = &mut table {
                                t.rows.push(range.clone());
                            }
                        }
                        Tag::CodeBlock(CodeBlockKind::Fenced(info)) if depth == 0 => {
                            literal += 1;
                            if let Some(code) = code_range(source, range, info.to_string()) {
                                result.codes.push(code);
                            }
                        }
                        Tag::Strong | Tag::Emphasis | Tag::Strikethrough => {
                            let raw = &source[range.clone()];
                            let count = if matches!(tag, Tag::Emphasis) {
                                1
                            } else if matches!(tag, Tag::Strikethrough) {
                                if raw.starts_with("~~") && raw.ends_with("~~") && raw.len() >= 4 {
                                    2
                                } else {
                                    1
                                }
                            } else {
                                2
                            };
                            if raw.len() >= 2 * count {
                                let body_start = range.start + count;
                                let body_end = range.end - count;
                                if source.is_char_boundary(body_start)
                                    && source.is_char_boundary(body_end)
                                {
                                    result.inlines.push(Inline {
                                        body: body_start..body_end,
                                        full: range,
                                        style: Style {
                                            bold: matches!(tag, Tag::Strong),
                                            italic: matches!(tag, Tag::Emphasis),
                                            strike: matches!(tag, Tag::Strikethrough),
                                            ..Style::default()
                                        },
                                    });
                                }
                            }
                        }
                        Tag::Link { dest_url, .. } => {
                            linked += 1;
                            let raw = &source[range.clone()];
                            // Angle-bracket autolinks hide only the brackets.
                            let body = if raw.starts_with('[') {
                                label_end(raw).map(|end| range.start + 1..range.start + end)
                            } else if raw.starts_with('<') && raw.len() >= 2 {
                                Some(range.start + 1..range.end - 1)
                            } else {
                                Some(range.clone())
                            };
                            if let Some(body) = body {
                                result.inlines.push(Inline {
                                    body,
                                    full: range,
                                    style: Style {
                                        link: Some(dest_url.to_string()),
                                        ..Style::default()
                                    },
                                });
                            }
                        }
                        Tag::Image { dest_url, .. } => {
                            linked += 1;
                            let raw = &source[range.clone()];
                            let alt = raw
                                .strip_prefix("![")
                                .and_then(|rest| {
                                    label_end(&raw[1..]).map(|end| &rest[..end.saturating_sub(1)])
                                })
                                .unwrap_or("")
                                .to_owned();
                            result.images.push(Image {
                                full: range,
                                alt,
                                url: dest_url.to_string(),
                            });
                        }
                        Tag::Heading { level, .. } if depth == 0 => {
                            let line_start = source[..range.start].rfind('\n').map_or(0, |i| i + 1);
                            result.headings.push((line_start, level as u8));
                        }
                        Tag::CodeBlock(_) | Tag::MetadataBlock(_) => literal += 1,
                        _ => {}
                    }
                    depth += 1;
                }
                Event::End(tag) => {
                    depth = depth.saturating_sub(1);
                    if matches!(tag, TagEnd::List(_)) {
                        lists.pop();
                    }
                    if matches!(tag, TagEnd::Link | TagEnd::Image) {
                        linked = linked.saturating_sub(1);
                    }
                    if matches!(tag, TagEnd::CodeBlock | TagEnd::MetadataBlock(_)) {
                        literal = literal.saturating_sub(1);
                    }
                    if matches!(tag, TagEnd::Table)
                        && let Some(mut t) = table.take()
                    {
                        // The delimiter row lies between the header and the
                        // first body row (or the table end when body-less).
                        let end = t.rows.first().map_or(t.full.end, |r| r.start);
                        t.delimiter = t.head.end..end;
                        result.tables.push(t);
                    }
                }
                Event::Text(_) if linked == 0 && literal == 0 => {
                    let raw = &source[range.clone()];
                    for found in url_pattern().find_iter(raw) {
                        let len = url_len(found.as_str());
                        if len == 0 {
                            continue;
                        }
                        let url = &found.as_str()[..len];
                        let dest = if url.to_ascii_lowercase().starts_with("http") {
                            url.to_owned()
                        } else {
                            format!("http://{url}")
                        };
                        let full = range.start + found.start()..range.start + found.start() + len;
                        result.inlines.push(Inline {
                            body: full.clone(),
                            full,
                            style: Style {
                                link: Some(dest),
                                ..Style::default()
                            },
                        });
                    }
                }
                Event::Code(_) => {
                    let raw = &source[range.clone()];
                    let count = raw.bytes().take_while(|b| *b == b'`').count();
                    if count > 0 && raw.len() > count * 2 {
                        result.inlines.push(Inline {
                            body: range.start + count..range.end - count,
                            full: range,
                            style: Style {
                                code: true,
                                ..Style::default()
                            },
                        });
                    }
                }
                Event::InlineMath(_) | Event::DisplayMath(_) => {
                    let count = if matches!(event, Event::DisplayMath(_)) {
                        2
                    } else {
                        1
                    };
                    if range.len() > count * 2 {
                        result.inlines.push(Inline {
                            body: range.start + count..range.end - count,
                            full: range,
                            style: Style {
                                math: true,
                                ..Style::default()
                            },
                        });
                    }
                }
                Event::TaskListMarker(checked) => result.tasks.push((range, checked)),
                _ => {}
            }
        }
        result.inlines.sort_by_key(|inline| inline.full.start);
        let mut end = 0;
        result.item_ends = result
            .items
            .iter()
            .map(|(r, _, _)| {
                end = end.max(r.end);
                end
            })
            .collect();
        let mut end = 0;
        result.quote_ends = result
            .quotes
            .iter()
            .map(|r| {
                end = end.max(r.end);
                end
            })
            .collect();
        result
    }
    pub fn block(&self, source: &str, start: usize, end: usize) -> (Block, usize) {
        // Code ranges never overlap: the last code whose body starts at or
        // before `start` is the only candidate. Binary search keeps this
        // per-line query out of the hot loop's linear scans.
        let past = self.codes.partition_point(|code| code.body.start <= start);
        if past > 0 {
            let (index, code) = (past - 1, &self.codes[past - 1]);
            if start >= code.body.start
                && (start < code.closing.start.max(code.full.end) || start == code.body.start)
                && start <= code.body.end
            {
                return (
                    Block::Code {
                        index,
                        language: code.language.clone(),
                        first: start == code.body.start,
                    },
                    start,
                );
            }
        }
        let raw = &source[start..end];
        let first = self.item_ends.partition_point(|at| *at <= start);
        let last = self
            .items
            .partition_point(|(r, _, _)| r.start <= end)
            .max(first);
        if let Some((range, depth, marker)) = self.items[first..last]
            .iter()
            .rev()
            .find(|(r, _, _)| r.start <= end && start < r.end)
        {
            let trimmed = raw.trim_start_matches([' ', '\t']);
            let indent = raw.len() - trimmed.len();
            let first = range.start >= start && range.start <= end;
            let mut offset = start + indent;
            if first {
                let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
                let n = if ["- ", "* ", "+ "].iter().any(|p| trimmed.starts_with(p)) {
                    2
                } else if digits > 0
                    && trimmed
                        .get(digits..)
                        .is_some_and(|s| s.starts_with(". ") || s.starts_with(") "))
                {
                    digits + 2
                } else {
                    0
                };
                offset += n;
            }
            let task = self
                .tasks
                .get(self.tasks.partition_point(|(r, _)| r.start < start))
                .filter(|(r, _)| r.end <= end)
                .cloned();
            if let Some((r, _)) = &task {
                offset = r.end;
                while offset < end && source.as_bytes()[offset] == b' ' {
                    offset += 1;
                }
            }
            return (
                Block::List {
                    depth: *depth,
                    marker: if first { marker.clone() } else { String::new() },
                    task,
                },
                offset,
            );
        }
        let first = self.quote_ends.partition_point(|at| *at <= start);
        if self
            .quotes
            .get(first)
            .is_some_and(|r| r.start <= end && start < r.end)
        {
            let mut offset = start;
            let mut depth = 0;
            let mut spaced = false;
            loop {
                while offset < end && source.as_bytes()[offset] == b' ' {
                    offset += 1;
                }
                if offset >= end || source.as_bytes()[offset] != b'>' {
                    break;
                }
                depth += 1;
                offset += 1;
                if offset < end && source.as_bytes()[offset] == b' ' {
                    offset += 1;
                    spaced = true;
                }
            }
            // A bare `>` (markers only, no trailing space) stays literal while
            // typed, as `#` waits for its space; it converts once spaced, or
            // when it continues an adjacent quote line.
            if offset == end && !spaced && !quote_continues(source, start, end) {
                return (Block::Paragraph, start);
            }
            return (
                Block::Quote {
                    depth: depth.max(1),
                },
                offset,
            );
        }
        (Block::Paragraph, start)
    }
}
/// Whether an adjacent source line starts with a quote marker, so a bare `>`
/// line typed inside a quote still continues it.
fn quote_continues(source: &str, start: usize, end: usize) -> bool {
    let quote_like = |line: &str| {
        line.trim_end_matches('\r')
            .trim_start_matches([' ', '\t'])
            .starts_with('>')
    };
    if start > 0 {
        let prev_end = start - 1;
        let prev_start = source[..prev_end].rfind('\n').map_or(0, |i| i + 1);
        if quote_like(&source[prev_start..prev_end]) {
            return true;
        }
    }
    let after = end + usize::from(end < source.len());
    if after < source.len() {
        let next_end = source[after..]
            .find('\n')
            .map_or(source.len(), |i| after + i);
        return quote_like(&source[after..next_end]);
    }
    false
}

/// Byte ranges (relative to `line`) and trimmed text for every cell of a pipe
/// table row, preserving escaped pipes inside cells.
pub fn table_cells(line: &str) -> Vec<(Range<usize>, String)> {
    let trimmed_end = line.trim_end_matches(['\r', '\n']);
    let mut start = 0;
    if let Some(i) = trimmed_end.find('|')
        && trimmed_end[..i].trim().is_empty()
    {
        start = i + 1;
    }
    let trimmed_ws = trimmed_end.trim_end();
    let end = if trimmed_ws.ends_with('|') && !trimmed_ws.ends_with("\\|") {
        trimmed_ws.len() - 1
    } else {
        trimmed_end.len()
    };
    if start > end {
        return Vec::new();
    }
    let slice = &trimmed_end[start..end];
    let mut out = Vec::new();
    let mut cell_start = 0usize;
    let mut escape = false;
    for (idx, ch) in slice.char_indices() {
        if escape {
            escape = false;
        } else if ch == '\\' {
            escape = true;
        } else if ch == '|' {
            let raw = &slice[cell_start..idx];
            let trim_l = raw.len() - raw.trim_start().len();
            let trim_r = raw.trim_end().len();
            let content_start = start + cell_start + trim_l;
            let content_end = (start + cell_start + trim_r).max(content_start);
            out.push((content_start..content_end, raw.trim().replace("\\|", "|")));
            cell_start = idx + 1;
        }
    }
    let raw = &slice[cell_start..];
    let trim_l = raw.len() - raw.trim_start().len();
    let trim_r = raw.trim_end().len();
    let content_start = start + cell_start + trim_l;
    let content_end = (start + cell_start + trim_r).max(content_start);
    out.push((content_start..content_end, raw.trim().replace("\\|", "|")));
    out
}

fn label_end(raw: &str) -> Option<usize> {
    if !raw.starts_with('[') {
        return None;
    }
    let mut depth = 0;
    let mut escape = false;
    for (i, ch) in raw.char_indices() {
        if escape {
            escape = false;
            continue;
        }
        if ch == '\\' {
            escape = true;
            continue;
        }
        if ch == '[' {
            depth += 1;
        }
        if ch == ']' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}
fn code_range(source: &str, full: Range<usize>, language: String) -> Option<Code> {
    let end = source[full.start..]
        .find('\n')
        .map(|i| full.start + i + 1)?;
    let opening = full.start..end;
    let raw = source[opening.clone()].trim_start();
    let delimiter = raw.chars().next()?;
    if delimiter != '`' && delimiter != '~' {
        return None;
    }
    let count = raw.chars().take_while(|c| *c == delimiter).count();
    let trimmed_end = source[..full.end].trim_end_matches(['\r', '\n']).len();
    let last_start = source[..trimmed_end]
        .rfind('\n')
        .map_or(end, |i| i + 1)
        .max(end);
    let last = source[last_start..trimmed_end].trim();
    let closed = last.len() >= count && last.chars().all(|c| c == delimiter);
    let closing = if closed {
        last_start..full.end
    } else {
        full.end..full.end
    };
    let body_end = if closed && last_start > end {
        last_start
            - if source[..last_start].ends_with("\r\n") {
                2
            } else {
                1
            }
    } else {
        closing.start
    };
    Some(Code {
        full,
        body: end..body_end.max(end),
        opening,
        closing,
        language,
        delimiter,
        count,
    })
}

#[cfg(test)]
mod tests {
    use crate::{document::Document, projection::Projection};

    #[test]
    fn single_and_double_tilde_strikethrough_preserve_utf8_boundaries() {
        for (source, expected) in [
            ("~中~", "中"),
            ("~hello~", "hello"),
            ("~~hello~~", "hello"),
            ("~~中文~~", "中文"),
        ] {
            let doc = Document::new(source);
            let proj = Projection::new(&doc);
            assert_eq!(proj.text(), expected, "source={source:?}");
            assert_eq!(proj.styles.len(), 1, "source={source:?}");
            assert!(proj.styles[0].style.strike, "source={source:?}");
            assert_eq!(proj.styles[0].visible, 0..expected.len());
        }
    }
}
