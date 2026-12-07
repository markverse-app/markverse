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
    // Handle legacy `<!-- markverse-agent: ... -->` comment if emitted.
    let (_, after_comment) = extract_agent_rationale(raw);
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
        return after_comment;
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
    let (legacy_rationale, after_comment) = extract_agent_rationale(raw);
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
}
