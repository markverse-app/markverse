//! MarkVerse Edit Protocol v1 (`MVE-1`): streaming-first, block-addressed
//! structured input/output protocol between the ProseMirror AST and AI models.
//!
//! Design goals:
//! 1. **Zero streaming latency**: XML-like block tags (`<meta>`, `<replace blocks="b12..b14">`,
//!    `<replace_span>`, `<insert after="b14">`, `<delete blocks="b15"/>`) stream their
//!    Markdown body character-by-character as tokens arrive—unlike JSON, we never wait
//!    for the entire response to finish before painting text onto the paper.
//! 2. **Surgical precision & source fidelity**: models address exact top-level block IDs
//!    (`b0`, `b1`, …) so untouched blocks remain 100% byte-identical, and multi-block
//!    edits never leave behind empty ghost headings.
//! 3. **Graceful fallback**: if a small or local model ignores the XML tags and outputs
//!    plain Markdown, the parser transparently falls back to replacing the active target.

use super::prompt::{TargetKind, extract_agent_rationale, sanitize_inline_output};

/// One top-level document block serialized into the `<doc>` input envelope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockSpec {
    pub index: usize,
    pub kind: &'static str,
    pub heading_level: Option<u8>,
    pub is_target: bool,
    pub markdown: String,
}

/// Default target fallback when the model emits plain Markdown without MVE-1 tags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefaultTarget {
    Blocks { start: usize, end: usize },
    Span,
    InsertAfter(usize),
}

/// One atomic structural edit operation produced by the MVE-1 parser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditOp {
    /// Replace inclusive top-level block range `start..=end` with `markdown`.
    ReplaceBlocks {
        start: usize,
        end: usize,
        markdown: String,
    },
    /// Replace the active inline selection span with `markdown`.
    ReplaceSpan { markdown: String },
    /// Insert parsed `markdown` blocks immediately after top-level block `after_block`.
    InsertAfter {
        after_block: usize,
        markdown: String,
    },
    /// Delete inclusive top-level block range `start..=end`.
    DeleteBlocks { start: usize, end: usize },
}

impl EditOp {
    pub fn markdown_body(&self) -> Option<&str> {
        match self {
            Self::ReplaceBlocks { markdown, .. }
            | Self::ReplaceSpan { markdown }
            | Self::InsertAfter { markdown, .. } => Some(markdown.as_str()),
            Self::DeleteBlocks { .. } => None,
        }
    }
}

/// Result of parsing an AI response under MVE-1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedEditPlan {
    pub rationale: Option<String>,
    pub ops: Vec<EditOp>,
    /// True when the model omitted MVE-1 tags and we fell back to plain Markdown.
    pub fallback_raw: bool,
}

impl ParsedEditPlan {
    /// Combined Markdown preview string for in-place paper rendering and diffing.
    pub fn preview_markdown(&self) -> String {
        let parts: Vec<&str> = self
            .ops
            .iter()
            .filter_map(EditOp::markdown_body)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        parts.join("\n\n")
    }
}

/// Encode structured block specs into the MVE-1 `<doc>` input envelope.
pub fn encode_document_envelope(
    title: Option<&str>,
    breadcrumb: &[String],
    blocks: &[BlockSpec],
    inline_span: Option<&str>,
    language: &str,
) -> String {
    let mut attrs = Vec::new();
    if let Some(t) = title.map(str::trim).filter(|s| !s.is_empty()) {
        attrs.push(format!("title=\"{}\"", escape_attr(t)));
    }
    if !breadcrumb.is_empty() {
        attrs.push(format!(
            "section=\"{}\"",
            escape_attr(&breadcrumb.join(" > "))
        ));
    }
    attrs.push(format!("language=\"{language}\""));

    let mut out = format!("<doc {}>\n", attrs.join(" "));
    for b in blocks {
        let mut b_attrs = vec![
            format!("id=\"b{}\"", b.index),
            format!("type=\"{}\"", b.kind),
        ];
        if let Some(lvl) = b.heading_level {
            b_attrs.push(format!("level=\"{lvl}\""));
        }
        if b.is_target {
            b_attrs.push("target=\"true\"".into());
        }
        out.push_str(&format!(
            "  <block {}>\n{}\n  </block>\n",
            b_attrs.join(" "),
            b.markdown.trim_end()
        ));
    }
    if let Some(span) = inline_span.filter(|s| !s.trim().is_empty()) {
        out.push_str(&format!("  <span_target>{}</span_target>\n", span.trim()));
    }
    out.push_str("</doc>");
    out
}

/// Extract clean, tag-free live text during streaming so raw MVE-1 tags
/// (`<meta>`, `<replace blocks="...">`, `</replace>`, or partial `<repl`)
/// NEVER flash onto the user's paper.
pub fn streaming_preview_text(raw: &str) -> String {
    // Strip any inline `<think>...</think>` / `<thinking>...</thinking>` blocks first
    // so reasoning tokens never leak onto the paper or block MVE-1 tag detection.
    let no_think = super::chat::strip_think_blocks(raw);
    // Handle legacy `<!-- markverse-agent: ... -->` comment if emitted.
    let (_, after_comment) = extract_agent_rationale(&no_think);
    let trimmed = after_comment.trim_start();
    if trimmed.is_empty() {
        return String::new();
    }

    // Check if the stream looks like it uses (or is starting to emit) MVE-1 tags.
    let looks_protocol = trimmed.starts_with('<')
        && (trimmed.starts_with("<meta")
            || trimmed.starts_with("<replace")
            || trimmed.starts_with("<insert")
            || trimmed.starts_with("<delete")
            || is_partial_protocol_prefix(trimmed));

    if !looks_protocol {
        return super::prompt::strip_leaked_protocol_tags(&after_comment);
    }

    let mut chunks: Vec<String> = Vec::new();
    let mut rest = trimmed;

    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            break;
        };
        rest = &rest[lt..];

        // Hide incomplete opening tag at the streaming tail (e.g. `<replace blo`).
        let Some(gt) = rest.find('>') else {
            break;
        };
        let tag_header = &rest[1..gt];
        let tag_trim = tag_header.trim();
        let after_open = &rest[gt + 1..];

        if tag_trim.starts_with("meta") {
            if let Some(close) = after_open.find("</meta>") {
                rest = &after_open[close + "</meta>".len()..];
            } else {
                // Still streaming <meta>: hide completely.
                break;
            }
        } else if tag_trim.starts_with("delete") {
            if tag_trim.ends_with('/') {
                rest = after_open;
            } else if let Some(close) = after_open.find("</delete>") {
                rest = &after_open[close + "</delete>".len()..];
            } else {
                break;
            }
        } else if let Some(close_tag) = content_close_tag(tag_trim) {
            if let Some(close_idx) = after_open.find(close_tag) {
                let body = after_open[..close_idx].trim();
                if !body.is_empty() {
                    chunks.push(body.to_owned());
                }
                rest = &after_open[close_idx + close_tag.len()..];
            } else {
                // Actively streaming inside this op body! Strip any partial closing
                // tag prefix at the very tail (e.g. `</repl`) so it never flashes.
                let clean_tail = strip_partial_closing_tag(after_open, close_tag);
                let body = clean_tail.trim_start_matches(['\r', '\n']);
                if !body.is_empty() {
                    chunks.push(body.to_owned());
                }
                break;
            }
        } else {
            // Unrecognized tag inside protocol stream: skip past `>`.
            rest = after_open;
        }
    }

    chunks.join("\n\n")
}

/// Parse a completed (or truncated) AI response into a structured [`ParsedEditPlan`].
/// Automatically falls back to replacing `default_target` if the model emitted plain Markdown.
pub fn parse_edit_stream(
    raw: &str,
    default_target: DefaultTarget,
    target_kind: TargetKind,
    original_text: &str,
) -> ParsedEditPlan {
    let no_think = super::chat::strip_think_blocks(raw);
    let (legacy_rationale, after_comment) = extract_agent_rationale(&no_think);
    let trimmed = after_comment.trim();
    if trimmed.is_empty() {
        return ParsedEditPlan {
            rationale: legacy_rationale,
            ops: Vec::new(),
            fallback_raw: true,
        };
    }

    let mut rationale = legacy_rationale;
    let mut ops: Vec<EditOp> = Vec::new();
    let mut rest = trimmed;
    let mut found_any_protocol_tag = false;

    while let Some(lt) = rest.find('<') {
        let candidate = &rest[lt..];
        let Some(gt) = candidate.find('>') else {
            break;
        };
        let tag_trim = candidate[1..gt].trim();
        let after_open = &candidate[gt + 1..];

        if tag_trim == "meta" || tag_trim.starts_with("meta ") {
            found_any_protocol_tag = true;
            if let Some(close) = after_open.find("</meta>") {
                let note = after_open[..close].trim();
                if !note.is_empty() {
                    rationale = Some(note.to_owned());
                }
                rest = &after_open[close + "</meta>".len()..];
            } else {
                break;
            }
        } else if tag_trim == "replace_span" || tag_trim.starts_with("replace_span ") {
            found_any_protocol_tag = true;
            let (body_raw, next_rest) = take_until_close(after_open, "</replace_span>");
            let body = sanitize_inline_output(body_raw, TargetKind::InlineSelection, original_text);
            if !body.is_empty() {
                ops.push(EditOp::ReplaceSpan { markdown: body });
            }
            rest = next_rest;
        } else if tag_trim == "replace" || tag_trim.starts_with("replace ") {
            found_any_protocol_tag = true;
            let (body_raw, next_rest) = take_until_close(after_open, "</replace>");
            let range = parse_attr(tag_trim, "blocks")
                .and_then(parse_block_range)
                .or(match default_target {
                    DefaultTarget::Blocks { start, end } => Some((start, end)),
                    _ => None,
                });
            let body = sanitize_inline_output(body_raw, target_kind, original_text);
            if let Some((start, end)) = range
                && !body.is_empty()
            {
                ops.push(EditOp::ReplaceBlocks {
                    start,
                    end,
                    markdown: body,
                });
            } else if matches!(default_target, DefaultTarget::Span) && !body.is_empty() {
                ops.push(EditOp::ReplaceSpan { markdown: body });
            }
            rest = next_rest;
        } else if tag_trim.starts_with("insert ") || tag_trim == "insert" {
            found_any_protocol_tag = true;
            let (body_raw, next_rest) = take_until_close(after_open, "</insert>");
            let after_block =
                parse_attr(tag_trim, "after")
                    .and_then(parse_block_id)
                    .or(match default_target {
                        DefaultTarget::InsertAfter(idx) => Some(idx),
                        DefaultTarget::Blocks { end, .. } => Some(end),
                        DefaultTarget::Span => None,
                    });
            let body = sanitize_inline_output(body_raw, TargetKind::EmptyDraft, "");
            if let Some(after_idx) = after_block
                && !body.is_empty()
            {
                ops.push(EditOp::InsertAfter {
                    after_block: after_idx,
                    markdown: body,
                });
            }
            rest = next_rest;
        } else if tag_trim.starts_with("delete ") {
            found_any_protocol_tag = true;
            let next_rest = if tag_trim.ends_with('/') {
                after_open
            } else if let Some(close) = after_open.find("</delete>") {
                &after_open[close + "</delete>".len()..]
            } else {
                ""
            };
            if let Some((start, end)) = parse_attr(tag_trim, "blocks").and_then(parse_block_range) {
                ops.push(EditOp::DeleteBlocks { start, end });
            }
            rest = next_rest;
        } else {
            // Not an MVE-1 tag (e.g. genuine inline HTML like `<br>` or `<span>`):
            // advance past `<` so we keep scanning cleanly.
            rest = &candidate[1..];
        }
    }

    if found_any_protocol_tag && !ops.is_empty() {
        return ParsedEditPlan {
            rationale,
            ops,
            fallback_raw: false,
        };
    }

    // Graceful fallback: model output plain Markdown without MVE-1 tags.
    let cleaned = sanitize_inline_output(trimmed, target_kind, original_text);
    let ops = if cleaned.is_empty() {
        Vec::new()
    } else {
        match default_target {
            DefaultTarget::Blocks { start, end } => vec![EditOp::ReplaceBlocks {
                start,
                end,
                markdown: cleaned,
            }],
            DefaultTarget::Span => vec![EditOp::ReplaceSpan { markdown: cleaned }],
            DefaultTarget::InsertAfter(after_block) => vec![EditOp::InsertAfter {
                after_block,
                markdown: cleaned,
            }],
        }
    };

    ParsedEditPlan {
        rationale,
        ops,
        fallback_raw: true,
    }
}

fn escape_attr(s: &str) -> String {
    s.replace('"', "'").replace(['\r', '\n'], " ")
}

fn is_partial_protocol_prefix(s: &str) -> bool {
    const TAGS: [&str; 5] = ["<meta", "<replace_span", "<replace", "<insert", "<delete"];
    !s.contains('>') && TAGS.iter().any(|tag| tag.starts_with(s))
}

fn content_close_tag(tag_trim: &str) -> Option<&'static str> {
    if tag_trim == "replace_span" || tag_trim.starts_with("replace_span ") {
        Some("</replace_span>")
    } else if tag_trim == "replace" || tag_trim.starts_with("replace ") {
        Some("</replace>")
    } else if tag_trim == "insert" || tag_trim.starts_with("insert ") {
        Some("</insert>")
    } else {
        None
    }
}

fn strip_partial_closing_tag<'a>(text: &'a str, close_tag: &str) -> &'a str {
    // Check if the tail of `text` is a partial prefix of `close_tag` (e.g. `</repl`).
    let max_len = close_tag.len().saturating_sub(1).min(text.len());
    for len in (1..=max_len).rev() {
        let start = text.len() - len;
        if text.is_char_boundary(start) && close_tag.starts_with(&text[start..]) {
            return &text[..start];
        }
    }
    text
}

fn take_until_close<'a>(after_open: &'a str, close_tag: &str) -> (&'a str, &'a str) {
    if let Some(idx) = after_open.find(close_tag) {
        (&after_open[..idx], &after_open[idx + close_tag.len()..])
    } else {
        (after_open, "")
    }
}

fn parse_attr<'a>(tag_trim: &'a str, name: &str) -> Option<&'a str> {
    let needle = format!("{name}=\"");
    let start = tag_trim.find(&needle)? + needle.len();
    let rest = &tag_trim[start..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

fn parse_block_id(raw: &str) -> Option<usize> {
    raw.trim().strip_prefix('b')?.parse::<usize>().ok()
}

fn parse_block_range(raw: &str) -> Option<(usize, usize)> {
    let t = raw.trim();
    if let Some((a, b)) = t.split_once("..") {
        let start = parse_block_id(a)?;
        let end = parse_block_id(b)?;
        Some((start.min(end), start.max(end)))
    } else {
        let idx = parse_block_id(t)?;
        Some((idx, idx))
    }
}

/// Exact byte span of a top-level Markdown block in a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkdownBlockSpan {
    pub index: usize,
    pub range: std::ops::Range<usize>,
}

/// Split a Markdown source string into non-overlapping top-level block byte spans
/// using `pulldown_cmark` so untouched blocks stay 100% byte-identical during patching.
pub fn split_markdown_blocks(source: &str) -> Vec<MarkdownBlockSpan> {
    use pulldown_cmark::{Event, Options, Parser};

    let options = Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_TABLES
        | Options::ENABLE_MATH
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS;

    let mut spans: Vec<MarkdownBlockSpan> = Vec::new();
    let mut depth = 0usize;
    let mut active_start: Option<usize> = None;

    for (event, range) in Parser::new_ext(source, options).into_offset_iter() {
        match event {
            Event::Start(_) => {
                if depth == 0 {
                    active_start = Some(range.start);
                }
                depth += 1;
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if depth == 0
                    && let Some(start) = active_start.take()
                {
                    let end = range.end.min(source.len());
                    if start < end {
                        let idx = spans.len();
                        spans.push(MarkdownBlockSpan {
                            index: idx,
                            range: start..end,
                        });
                    }
                }
            }
            Event::Rule | Event::DisplayMath(_) | Event::Html(_) if depth == 0 => {
                let start = range.start;
                let end = range.end.min(source.len());
                if start < end {
                    // Merge adjacent top-level HTML lines into the same span if contiguous.
                    if let Some(last) = spans.last_mut()
                        && matches!(event, Event::Html(_))
                        && last.range.end == start
                    {
                        last.range.end = end;
                    } else {
                        let idx = spans.len();
                        spans.push(MarkdownBlockSpan {
                            index: idx,
                            range: start..end,
                        });
                    }
                }
            }
            _ => {}
        }
    }

    spans
}

/// Annotate a Markdown document with `<block id="bN">` markers so AI Studio can emit
/// surgical `<mv_patch>` block operations without re-emitting untouched sections.
pub fn encode_numbered_blocks(source: &str) -> String {
    let blocks = split_markdown_blocks(source);
    if blocks.is_empty() {
        return source.to_owned();
    }
    let mut out = String::with_capacity(source.len() + blocks.len() * 28);
    for b in &blocks {
        let slice = source[b.range.clone()].trim_end_matches(['\r', '\n']);
        out.push_str(&format!("<block id=\"b{}\">\n{slice}\n</block>\n", b.index));
    }
    out
}

/// Apply MVE-1 block operations (`<replace blocks="bN..bM">`, `<insert after="bN">`,
/// `<delete blocks="bN"/>`) from a `<mv_patch>` body directly onto `source` byte ranges,
/// preserving exact original bytes, list markers, fences, and CRLF/LF line endings for
/// every untouched block.
pub fn apply_mv_patch(source: &str, patch_body: &str) -> Option<String> {
    let blocks = split_markdown_blocks(source);
    if blocks.is_empty() {
        return None;
    }

    let plan = parse_edit_stream(
        patch_body,
        DefaultTarget::Blocks {
            start: 0,
            end: blocks.len().saturating_sub(1),
        },
        TargetKind::MultiBlock,
        source,
    );
    if plan.fallback_raw || plan.ops.is_empty() {
        return None;
    }

    let nl = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let normalize_nl = |s: &str| -> String {
        if nl == "\r\n" {
            s.replace("\r\n", "\n").replace('\n', "\r\n")
        } else {
            s.replace("\r\n", "\n")
        }
    };

    // Convert each EditOp into a concrete byte splice `(start, end, replacement)`.
    let mut splices: Vec<(usize, usize, String)> = Vec::new();
    for op in &plan.ops {
        match op {
            EditOp::ReplaceBlocks {
                start,
                end,
                markdown,
            } => {
                if *start > *end || *end >= blocks.len() {
                    continue;
                }
                let byte_start = blocks[*start].range.start;
                let byte_end = blocks[*end].range.end;
                let orig_slice = &source[byte_start..byte_end];
                let trailing_nl = orig_slice.ends_with('\n');
                let decoded = unescape_llm_xml_entities(markdown, Some(orig_slice));
                let mut rep = normalize_nl(decoded.trim_end_matches(['\r', '\n']));
                if trailing_nl {
                    rep.push_str(nl);
                }
                splices.push((byte_start, byte_end, rep));
            }
            EditOp::InsertAfter {
                after_block,
                markdown,
            } => {
                if *after_block >= blocks.len() {
                    continue;
                }
                let anchor_end = blocks[*after_block].range.end;
                let needs_leading_nl = !source[..anchor_end].ends_with('\n');
                let mut rep = String::new();
                if needs_leading_nl {
                    rep.push_str(nl);
                }
                rep.push_str(nl);
                let decoded = unescape_llm_xml_entities(markdown, None);
                rep.push_str(&normalize_nl(decoded.trim_end_matches(['\r', '\n'])));
                rep.push_str(nl);
                splices.push((anchor_end, anchor_end, rep));
            }
            EditOp::DeleteBlocks { start, end } => {
                if *start > *end || *end >= blocks.len() {
                    continue;
                }
                let byte_start = blocks[*start].range.start;
                let mut byte_end = blocks[*end].range.end;
                // Consume one following blank separator line so deleting a block leaves no double gap.
                let rest = &source[byte_end..];
                if rest.starts_with("\r\n") {
                    byte_end += 2;
                } else if rest.starts_with('\n') {
                    byte_end += 1;
                }
                splices.push((byte_start, byte_end, String::new()));
            }
            EditOp::ReplaceSpan { .. } => {}
        }
    }

    if splices.is_empty() {
        return None;
    }

    // Sort descending by start offset (and end offset) and skip any overlapping splice.
    splices.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));

    let mut out = source.to_owned();
    let mut last_start = usize::MAX;
    for (start, end, rep) in splices {
        if end > last_start || start > end || end > out.len() {
            continue;
        }
        out.replace_range(start..end, &rep);
        last_start = start;
    }

    Some(out)
}

/// Safely undo accidental XML entity escaping (`&gt;`, `&lt;`) emitted by LLMs inside
/// `<mv_patch>` / `<mv_doc>` / `<replace>` / `<insert>` envelopes while preserving
/// legitimate HTML-entity examples when `original_block` already contained them.
pub fn unescape_llm_xml_entities(markdown: &str, original_block: Option<&str>) -> String {
    if !markdown.contains("&gt;") && !markdown.contains("&lt;") {
        return markdown.to_owned();
    }
    // If we have the original block being replaced and it contained neither `&gt;` nor `&lt;`,
    // any `&gt;` / `&lt;` in the replacement came purely from the LLM XML-escaping the body.
    if let Some(orig) = original_block
        && !orig.contains("&gt;")
        && !orig.contains("&lt;")
    {
        return markdown.replace("&lt;", "<").replace("&gt;", ">");
    }

    // Otherwise (new insert, full `<mv_doc>`, or original block itself mentions HTML entities),
    // surgically unescape unambiguous Markdown/HTML constructs:
    // 1. Line-leading blockquote markers (`&gt; ...`, `&gt;&gt; ...`)
    // 2. Escaped HTML tags (`&lt;u&gt;`, `&lt;/u&gt;`, `&lt;br/&gt;`, `&lt;kbd&gt;`, etc.)
    // 3. Common arrow operators (`--&gt;`, `-&gt;`, `=&gt;`)
    static HTML_TAG_RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let tag_re = HTML_TAG_RE.get_or_init(|| {
        regex::Regex::new(r"&lt;(/?[A-Za-z][A-Za-z0-9-]*(?:\s[^&\n<>]{0,120})?\s*/?)&gt;")
            .expect("valid html tag unescape regex")
    });

    let mut out = String::with_capacity(markdown.len());
    for line in markdown.split_inclusive('\n') {
        let trimmed_start = line.trim_start_matches([' ', '\t']);
        let indent_len = line.len() - trimmed_start.len();
        if trimmed_start.starts_with("&gt;") {
            out.push_str(&line[..indent_len]);
            let mut rest = trimmed_start;
            while let Some(after) = rest.strip_prefix("&gt;") {
                out.push('>');
                rest = after;
                if let Some(sp) = rest.strip_prefix(' ') {
                    out.push(' ');
                    rest = sp;
                }
            }
            out.push_str(rest);
        } else {
            out.push_str(line);
        }
    }

    let out = tag_re.replace_all(&out, "<$1>").into_owned();
    out.replace("--&gt;", "-->")
        .replace("-&gt;", "->")
        .replace("=&gt;", "=>")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_structured_doc_envelope_with_block_ids_and_targets() {
        let blocks = vec![
            BlockSpec {
                index: 11,
                kind: "paragraph",
                heading_level: None,
                is_target: false,
                markdown: "上文段落。".into(),
            },
            BlockSpec {
                index: 12,
                kind: "heading",
                heading_level: Some(2),
                is_target: true,
                markdown: "## 二、技术栈。".into(),
            },
        ];
        let env = encode_document_envelope(
            Some("年度复盘"),
            &["年度复盘".into(), "技术栈".into()],
            &blocks,
            None,
            "zh-CN",
        );
        assert!(
            env.contains(
                "<doc title=\"年度复盘\" section=\"年度复盘 > 技术栈\" language=\"zh-CN\">"
            )
        );
        assert!(env.contains("<block id=\"b11\" type=\"paragraph\">"));
        assert!(env.contains("<block id=\"b12\" type=\"heading\" level=\"2\" target=\"true\">"));
    }

    #[test]
    fn streaming_preview_never_leaks_raw_protocol_tags_at_any_char_boundary() {
        let full = "<meta>清除首行缩进 · 修正术语</meta>\n\
                    <replace blocks=\"b12\">\n\
                    ## 二、技术栈\n\
                    </replace>\n\
                    <replace blocks=\"b13..b14\">\n\
                    今年我们在 Java 上做了实践。\n\
                    </replace>";
        for (byte_idx, _) in full.char_indices() {
            let prefix = &full[..byte_idx];
            let preview = streaming_preview_text(prefix);
            assert!(
                !preview.contains("<meta")
                    && !preview.contains("</meta")
                    && !preview.contains("<replace")
                    && !preview.contains("</replace"),
                "protocol tag leaked at byte {byte_idx}: preview={preview:?}"
            );
        }
        assert_eq!(
            streaming_preview_text(full),
            "## 二、技术栈\n\n今年我们在 Java 上做了实践。"
        );
    }

    #[test]
    fn parses_multi_op_surgical_plan_cleanly() {
        let raw = "<meta>修正标题与列表 · 补充提示</meta>\n\
                   <replace blocks=\"b2\">\n## 技术方案\n</replace>\n\
                   <replace blocks=\"b4..b5\">\n- **Python**：数据处理\n- **Java**：高并发\n</replace>\n\
                   <insert after=\"b5\">\n> [!TIP]\n> 按场景选型\n</insert>\n\
                   <delete blocks=\"b6\"/>";
        let plan = parse_edit_stream(
            raw,
            DefaultTarget::Blocks { start: 2, end: 6 },
            TargetKind::MultiBlock,
            "",
        );
        assert!(!plan.fallback_raw);
        assert_eq!(plan.rationale.as_deref(), Some("修正标题与列表 · 补充提示"));
        assert_eq!(plan.ops.len(), 4);
        assert_eq!(
            plan.ops[0],
            EditOp::ReplaceBlocks {
                start: 2,
                end: 2,
                markdown: "## 技术方案".into()
            }
        );
        assert_eq!(
            plan.ops[1],
            EditOp::ReplaceBlocks {
                start: 4,
                end: 5,
                markdown: "- **Python**：数据处理\n- **Java**：高并发".into()
            }
        );
        assert_eq!(
            plan.ops[2],
            EditOp::InsertAfter {
                after_block: 5,
                markdown: "> [!TIP]\n> 按场景选型".into()
            }
        );
        assert_eq!(plan.ops[3], EditOp::DeleteBlocks { start: 6, end: 6 });
    }

    #[test]
    fn falls_back_gracefully_when_small_model_emits_plain_markdown() {
        let raw = "\u{3000}\u{3000}这是一段直接输出的纯 Markdown。";
        let plan = parse_edit_stream(
            raw,
            DefaultTarget::Blocks { start: 3, end: 3 },
            TargetKind::Paragraph,
            raw,
        );
        assert!(plan.fallback_raw);
        assert_eq!(
            plan.ops,
            vec![EditOp::ReplaceBlocks {
                start: 3,
                end: 3,
                markdown: "这是一段直接输出的纯 Markdown。".into()
            }]
        );
    }

    #[test]
    fn strips_inline_think_blocks_and_leaked_wrapper_tags() {
        // Streaming unclosed <think> must never leak onto paper.
        assert_eq!(streaming_preview_text("<think>先分析一下这段话"), "");
        assert_eq!(streaming_preview_text("<thi"), "");

        // <think> followed by MVE-1 protocol tags.
        let with_protocol = "<think>先思考如何润色</think>\n<meta>精简措辞</meta>\n<replace blocks=\"b2\">干净正文。</replace>";
        assert_eq!(streaming_preview_text(with_protocol), "干净正文。");
        let plan = parse_edit_stream(
            with_protocol,
            DefaultTarget::Blocks { start: 2, end: 2 },
            TargetKind::Paragraph,
            "原文",
        );
        assert_eq!(plan.rationale.as_deref(), Some("精简措辞"));
        assert_eq!(plan.preview_markdown(), "干净正文。");

        // <think> + hallucinated <mark_text> wrapper in fallback mode.
        let with_mark_text = "<think>推理中</think>\n<mark_text>润色后的内容。</mark_text>";
        assert_eq!(
            streaming_preview_text(with_mark_text).trim(),
            "润色后的内容。"
        );
        let fallback_plan = parse_edit_stream(
            with_mark_text,
            DefaultTarget::Blocks { start: 0, end: 0 },
            TargetKind::Paragraph,
            "原文",
        );
        assert_eq!(fallback_plan.preview_markdown(), "润色后的内容。");
    }

    #[test]
    fn apply_mv_patch_splices_blocks_preserving_untouched_bytes_and_crlf() {
        let src = "# Title\r\n\r\n* Keep this star list\r\n* Byte-identical\r\n\r\nOld paragraph.\r\n\r\n```rust\r\nfn ok() {}\r\n```\r\n";
        let blocks = split_markdown_blocks(src);
        assert_eq!(blocks.len(), 4);

        let patch = "<replace blocks=\"b2\">New crisp paragraph.</replace>\n\
                     <insert after=\"b2\">> [!TIP]\n> Inserted callout.</insert>";
        let patched = apply_mv_patch(src, patch).expect("patch should apply");
        assert!(patched.contains("* Keep this star list\r\n* Byte-identical\r\n"));
        assert!(patched.contains("New crisp paragraph.\r\n"));
        assert!(patched.contains("> [!TIP]\r\n> Inserted callout.\r\n"));
        assert!(patched.contains("```rust\r\nfn ok() {}\r\n```"));
        assert!(!patched.contains("Old paragraph."));
    }

    #[test]
    fn apply_mv_patch_unescapes_llm_xml_entities_in_callouts_and_html_tags() {
        let src = "> \\[!NOTE\\]\n> Original note.\n\n| `<u>underline</u>` | <u>underline</u> |\n";
        let patch = "<replace blocks=\"b0\">&gt; [!NOTE]\n&gt; Clean note.</replace>\n\
                     <replace blocks=\"b1\">| `&lt;u&gt;underline&lt;/u&gt;` | &lt;u&gt;underline&lt;/u&gt; |</replace>";
        let patched = apply_mv_patch(src, patch).expect("patch should apply");
        assert!(patched.contains("> [!NOTE]\n> Clean note."));
        assert!(patched.contains("| `<u>underline</u>` | <u>underline</u> |"));
        assert!(!patched.contains("&gt;"));
        assert!(!patched.contains("&lt;"));

        // When the original block intentionally documents HTML entities, preserve bare `&lt;`
        // while still fixing line-leading `&gt;` blockquotes and `&lt;tag&gt;`.
        let entity_doc = "Use `&lt;` for less-than.\n";
        let kept = unescape_llm_xml_entities("Use `&lt;` for less-than.\n", Some(entity_doc));
        assert_eq!(kept, "Use `&lt;` for less-than.\n");
    }
}
