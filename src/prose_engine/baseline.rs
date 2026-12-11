//! Block-level source baseline tracking so untouched blocks remain byte-identical on save.

use crate::rich_editor::{
    formats::{BlockSpan, MarkdownFormat},
    model::Node,
};

/// The source the document was read from, block by block, so writing the
/// document back keeps the exact bytes of every block left untouched.
#[derive(Default)]
pub(super) struct Baseline {
    pub(super) source: String,
    pub(super) entries: Vec<BaselineEntry>,
    pub(super) by_key: std::collections::HashMap<String, Vec<usize>>,
    pub(super) trailing: std::ops::Range<usize>,
}

pub(super) struct BaselineEntry {
    pub(super) node: Option<Node>,
    pub(super) range: std::ops::Range<usize>,
    pub(super) gap: std::ops::Range<usize>,
}

impl Baseline {
    pub(super) fn new(
        markdown: &MarkdownFormat,
        doc: &Node,
        spans: &[BlockSpan],
        normalized: &str,
        raw_source: String,
        norm_to_orig: &[usize],
    ) -> Self {
        let map = |idx: usize| norm_to_orig[idx.min(normalized.len())];
        let mut entries = Vec::with_capacity(spans.len());
        let mut by_key: std::collections::HashMap<String, Vec<usize>> = Default::default();
        let mut index = 0;
        let mut prev_end = 0;
        for span in spans {
            let start = span.range.start.max(prev_end);
            let mut end = span.range.end.clamp(start, normalized.len());
            while end > start && normalized.as_bytes()[end - 1] == b'\n' {
                end -= 1;
            }
            let node =
                (span.nodes == 1 && index < doc.child_count()).then(|| doc.child(index).clone());
            if let Some(node) = &node {
                by_key
                    .entry(markdown.serialize_block(node, false))
                    .or_default()
                    .push(entries.len());
            }
            entries.push(BaselineEntry {
                node,
                range: map(start)..map(end),
                gap: map(prev_end)..map(start),
            });
            index += span.nodes;
            prev_end = end;
        }
        let trailing = map(prev_end)..raw_source.len();
        Self {
            source: raw_source,
            entries,
            by_key,
            trailing,
        }
    }

    pub(super) fn find(
        &self,
        markdown: &MarkdownFormat,
        node: &Node,
        expected: usize,
    ) -> Option<usize> {
        for e in [expected, expected + 1] {
            if self.entries.get(e).and_then(|x| x.node.as_ref()) == Some(node) {
                return Some(e);
            }
        }
        let candidates = self.by_key.get(&markdown.serialize_block(node, false))?;
        candidates
            .iter()
            .copied()
            .find(|&e| e >= expected)
            .or_else(|| candidates.first().copied())
    }
}

pub(super) fn is_spacing(gap: &str) -> bool {
    gap.chars().all(|c| c.is_whitespace() || c == '\u{feff}')
}

pub(super) fn is_empty_paragraph(node: &Node) -> bool {
    node.ty().name() == "paragraph" && node.content().size() == 0
}

pub(super) fn same_blocks(a: &Node, b: &Node) -> bool {
    let blocks = |doc: &Node| -> Vec<Node> {
        (0..doc.child_count())
            .map(|i| doc.child(i).clone())
            .filter(|n| !is_empty_paragraph(n))
            .collect()
    };
    blocks(a) == blocks(b)
}

pub(super) fn normalize_line_endings_with_map(source: &str) -> (String, Vec<usize>, bool) {
    let bytes = source.as_bytes();
    let mut crlf_count = 0usize;
    let mut lf_count = 0usize;
    let mut normalized = String::with_capacity(source.len());
    let mut norm_to_orig = Vec::with_capacity(source.len() + 1);

    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
            crlf_count += 1;
            lf_count += 1;
            norm_to_orig.push(i);
            normalized.push('\n');
            i += 2;
        } else {
            let ch = source[i..].chars().next().unwrap();
            let ch_len = ch.len_utf8();
            if ch == '\n' {
                lf_count += 1;
            }
            for k in 0..ch_len {
                norm_to_orig.push(i + k);
            }
            normalized.push(ch);
            i += ch_len;
        }
    }
    norm_to_orig.push(bytes.len());
    let mostly_crlf = crlf_count > 0 && crlf_count * 2 >= lf_count;
    (normalized, norm_to_orig, mostly_crlf)
}
