//! Transparent, bounded context assembly for inline rewriting and multi-file companion chat.
//!
//! Every attached item corresponds to a user-visible context chip; nothing outside
//! the explicitly attached list is silently read or transmitted.

use std::path::PathBuf;

/// What kind of context source a chip represents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContextKind {
    Selection,
    ActiveDocument,
    File,
    HeadingSection,
}

/// One user-visible context attachment ready for prompt assembly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextItem {
    pub kind: ContextKind,
    pub label: String,
    pub path: Option<PathBuf>,
    pub content: String,
}

/// Character budget policy for assembling multi-file context cleanly without
/// exceeding model context windows or splitting UTF-8 code points.
#[derive(Clone, Copy, Debug)]
pub struct ContextBudget {
    pub max_total_chars: usize,
    pub max_item_chars: usize,
}

impl Default for ContextBudget {
    fn default() -> Self {
        Self {
            max_total_chars: 32_000,
            max_item_chars: 12_000,
        }
    }
}

/// Estimate rough token count (handles mixed CJK ~1.3 char/tok and Latin ~4 char/tok).
pub fn estimate_tokens(text: &str) -> usize {
    let mut cjk = 0usize;
    let mut other = 0usize;
    for ch in text.chars() {
        if crate::editing::char_class(ch) == 1 {
            cjk += 1;
        } else {
            other += 1;
        }
    }
    ((cjk * 3) / 2) + other.div_ceil(4)
}

/// Truncate text gracefully preserving both head and tail on valid UTF-8 char boundaries.
pub fn truncate_head_tail(text: &str, max_chars: usize) -> String {
    let total = text.chars().count();
    if total <= max_chars || max_chars < 32 {
        return text.chars().take(max_chars).collect();
    }
    let head_len = (max_chars * 2) / 3;
    let tail_len = max_chars.saturating_sub(head_len + 24);
    let head: String = text.chars().take(head_len).collect();
    let tail: String = text.chars().skip(total.saturating_sub(tail_len)).collect();
    let omitted = total.saturating_sub(head_len + tail_len);
    format!("{head}\n\n[…已省略 {omitted} 字符…]\n\n{tail}")
}

/// Assemble attached [`ContextItem`]s into a structured Markdown context block
/// honoring [`ContextBudget`].
pub fn assemble_context_block(items: &[ContextItem], budget: ContextBudget) -> String {
    if items.is_empty() || budget.max_total_chars == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0usize;
    for item in items {
        if used >= budget.max_total_chars {
            break;
        }
        let remaining = budget.max_total_chars - used;
        let cap = remaining.min(budget.max_item_chars);
        if cap < 32 {
            break;
        }
        let body = truncate_head_tail(item.content.trim(), cap);
        let kind_tag = match item.kind {
            ContextKind::Selection => "selection",
            ContextKind::ActiveDocument => "active_document",
            ContextKind::File => "file",
            ContextKind::HeadingSection => "section",
        };
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!(
            "<context kind=\"{kind_tag}\" label=\"{}\">\n{}\n</context>\n",
            item.label.replace('"', "'"),
            body
        ));
        used += body.chars().count();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncates_cjk_safely_preserving_head_and_tail() {
        let long = "中文段落测试内容。".repeat(40);
        let out = truncate_head_tail(&long, 90);
        assert!(out.contains("已省略"));
        assert!(out.starts_with("中文段落"));
        assert!(out.ends_with("测试内容。"));
    }

    #[test]
    fn assembles_multiple_items_within_budget() {
        let items = vec![
            ContextItem {
                kind: ContextKind::Selection,
                label: "当前选区".into(),
                path: None,
                content: "选中了一段话".into(),
            },
            ContextItem {
                kind: ContextKind::File,
                label: "需求.md".into(),
                path: Some(PathBuf::from("需求.md")),
                content: "# 需求\n支持 S3 与 AI".into(),
            },
        ];
        let assembled = assemble_context_block(&items, ContextBudget::default());
        assert!(assembled.contains("kind=\"selection\""));
        assert!(assembled.contains("kind=\"file\""));
        assert!(assembled.contains("支持 S3 与 AI"));
        assert!(estimate_tokens(&assembled) > 10);
    }
}
