//! Pure-Rust state machines for In-Editor Inline AI (`InlineAiSession`) and
//! Ghost Ink inline continuation (`GhostInkSession`).
//!
//! **Staging Isolation Invariant**:
//! All streaming and reviewable text lives exclusively inside these detached
//! session structs and NEVER mutates `Document::source()` or `session` crash
//! checkpoints until the user explicitly accepts (which commits via one atomic,
//! single-undo ProseMirror transaction).

use super::{AbortHandle, ChatMessage};
use std::time::Instant;

/// Built-in editorial actions for the inline AI prompt bar & bubble menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineAiAction {
    Polish,
    Condense,
    Expand,
    Format,
    Translate,
    Fix,
    Draft,
    Custom(String),
}

impl InlineAiAction {
    pub fn presets_for_selection() -> &'static [InlineAiAction] {
        &[
            Self::Polish,
            Self::Condense,
            Self::Expand,
            Self::Format,
            Self::Translate,
            Self::Fix,
        ]
    }

    pub fn label_zh(&self) -> &str {
        match self {
            Self::Polish => "润色优化",
            Self::Condense => "精简提炼",
            Self::Expand => "扩写细节",
            Self::Format => "整理排版",
            Self::Translate => "中英互译",
            Self::Fix => "校对纠错",
            Self::Draft => "起草段落",
            Self::Custom(s) => s.as_str(),
        }
    }

    pub fn label_en(&self) -> &str {
        match self {
            Self::Polish => "Polish",
            Self::Condense => "Condense",
            Self::Expand => "Expand",
            Self::Format => "Format",
            Self::Translate => "Translate",
            Self::Fix => "Fix grammar",
            Self::Draft => "Draft",
            Self::Custom(s) => s.as_str(),
        }
    }

    /// Concrete editorial prompt sent to the model.
    pub fn directive(&self) -> String {
        match self {
            Self::Polish => "润色并优化这段文字的表达流畅度、用词准确性和可读性，保留原意与 Markdown 格式。".into(),
            Self::Condense => "在不丢失核心信息的前提下大幅精简这段文字，使其更凝练有力。".into(),
            Self::Expand => "围绕核心观点自然扩写更多具体细节、论据或过渡，保持与上下文一致的语气。".into(),
            Self::Format => "将这段内容整理为结构清晰的 Markdown（合理使用小标题、列表、加粗或表格），不编造事实。".into(),
            Self::Translate => "自动识别语言并做自然地道的中英互译（中文译为地道英文，英文译为自然中文），保留所有 Markdown 语法与专有名词。".into(),
            Self::Fix => "修正拼写错误、病句、标点与 Markdown 语法问题，尽量保持原句结构不变。".into(),
            Self::Draft => "根据上下文与用户要求起草一段高质量、结构清晰的 Markdown 内容。".into(),
            Self::Custom(s) => s.trim().to_owned(),
        }
    }
}

/// Lifecycle phase of an [`InlineAiSession`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineAiPhase {
    /// Prompt capsule open below target block; awaiting user quick-pick or custom instruction.
    Prompting,
    /// Request dispatched; waiting for first SSE token (Stage 1: Soft Paper Shimmer).
    Thinking { started_at: Instant },
    /// Tokens actively streaming (Stage 2: dimmed original + live rich Markdown preview below).
    Streaming { started_at: Instant },
    /// Stream finished; user can Accept (`Tab`/`Enter`), Append, Retry, Refine, or Discard (`Esc`).
    Reviewing,
    /// Request failed with a concise, redacted user-facing error.
    Failed(String),
}

/// Isolated staging session for one in-editor AI rewrite or draft.
#[derive(Clone, Debug)]
pub struct InlineAiSession {
    /// First top-level block covered by this session (equals `block_index` for single-block targets).
    pub start_block_index: usize,
    /// Last top-level block covered by this session (anchor where the floating capsule attaches).
    pub block_index: usize,
    /// Exact ProseMirror UTF-16 range when rewriting an inline selection (`None` = whole block / draft).
    pub selection_range: Option<(usize, usize)>,
    pub original_text: String,
    pub surrounding_before: String,
    pub surrounding_after: String,
    pub instruction: String,
    pub phase: InlineAiPhase,
    /// Staged streaming Markdown proposal (NEVER written to `Document` until Accept).
    pub proposal: String,
    pub reasoning: String,
    pub abort: Option<AbortHandle>,
    pub generation: u64,
}

impl InlineAiSession {
    pub fn new(
        block_index: usize,
        selection_range: Option<(usize, usize)>,
        original_text: String,
        surrounding_before: String,
        surrounding_after: String,
        generation: u64,
    ) -> Self {
        Self {
            start_block_index: block_index,
            block_index,
            selection_range,
            original_text,
            surrounding_before,
            surrounding_after,
            instruction: String::new(),
            phase: InlineAiPhase::Prompting,
            proposal: String::new(),
            reasoning: String::new(),
            abort: None,
            generation,
        }
    }

    pub fn with_start_block(mut self, start_block_index: usize) -> Self {
        self.start_block_index = start_block_index.min(self.block_index);
        self
    }

    pub fn is_draft(&self) -> bool {
        self.original_text.trim().is_empty()
    }

    pub fn is_busy(&self) -> bool {
        matches!(
            self.phase,
            InlineAiPhase::Thinking { .. } | InlineAiPhase::Streaming { .. }
        )
    }

    pub fn cancel_inflight(&mut self) {
        if let Some(handle) = self.abort.take() {
            handle.abort();
        }
    }

    pub fn begin_thinking(&mut self, instruction: String, abort: AbortHandle) {
        self.cancel_inflight();
        self.instruction = instruction;
        self.proposal.clear();
        self.reasoning.clear();
        self.abort = Some(abort);
        self.phase = InlineAiPhase::Thinking {
            started_at: Instant::now(),
        };
    }

    pub fn push_delta(&mut self, chunk: &str) {
        if chunk.is_empty() {
            return;
        }
        if matches!(self.phase, InlineAiPhase::Thinking { .. }) {
            self.phase = InlineAiPhase::Streaming {
                started_at: Instant::now(),
            };
        }
        self.proposal.push_str(chunk);
    }

    pub fn push_reasoning(&mut self, chunk: &str) {
        if !chunk.is_empty() {
            self.reasoning.push_str(chunk);
        }
    }

    pub fn finish_stream(&mut self) {
        self.abort = None;
        let cleaned = strip_accidental_markdown_fence(&self.proposal).to_owned();
        self.proposal = cleaned;
        if self.proposal.trim().is_empty() {
            self.phase = InlineAiPhase::Failed("模型未返回有效文本内容，请重试".into());
        } else {
            self.phase = InlineAiPhase::Reviewing;
        }
    }

    pub fn fail(&mut self, message: String) {
        self.abort = None;
        self.phase = InlineAiPhase::Failed(message);
    }

    /// Clean, commit-ready Markdown text (fences stripped, trimmed).
    pub fn commit_markdown(&self) -> String {
        strip_accidental_markdown_fence(&self.proposal)
            .trim()
            .to_owned()
    }

    /// Build prompt messages instructing the model to output ONLY clean Markdown ready for insertion.
    pub fn build_messages(&self, instruction: &str) -> (String, Vec<ChatMessage>) {
        let extra_system = "You are performing an in-place Markdown edit inside MarkVerse. \
Output ONLY the final Markdown text to replace or insert—no preamble, no explanations, \
and do NOT wrap the whole answer in ```markdown code fences unless the output itself is a code snippet.";

        let mut user_prompt = String::new();
        if !self.surrounding_before.trim().is_empty() {
            user_prompt.push_str("<context_before>\n");
            user_prompt.push_str(self.surrounding_before.trim());
            user_prompt.push_str("\n</context_before>\n\n");
        }
        if !self.original_text.trim().is_empty() {
            user_prompt.push_str("<target_text>\n");
            user_prompt.push_str(self.original_text.trim());
            user_prompt.push_str("\n</target_text>\n\n");
        }
        if !self.surrounding_after.trim().is_empty() {
            user_prompt.push_str("<context_after>\n");
            user_prompt.push_str(self.surrounding_after.trim());
            user_prompt.push_str("\n</context_after>\n\n");
        }
        if self.is_draft() {
            user_prompt.push_str("任务：在当前空段落位置直接起草以下内容：\n");
        } else {
            user_prompt.push_str("任务：请按以下要求改写 <target_text>：\n");
        }
        user_prompt.push_str(instruction.trim());

        // If refining an existing proposal in Reviewing state, include previous proposal as context.
        let mut msgs = Vec::new();
        if matches!(self.phase, InlineAiPhase::Reviewing) && !self.proposal.trim().is_empty() {
            msgs.push(ChatMessage::user(format!(
                "原文：\n{}\n\n请先按「{}」改写。",
                self.original_text.trim(),
                self.instruction
            )));
            msgs.push(ChatMessage::assistant(self.proposal.trim()));
            msgs.push(ChatMessage::user(format!(
                "请基于上一版继续微调（仅输出最终 Markdown 正文）：\n{}",
                instruction.trim()
            )));
        } else {
            msgs.push(ChatMessage::user(user_prompt));
        }
        (extra_system.to_owned(), msgs)
    }
}

/// Isolated staging session for inline Ghost Ink continuation (`Alt+\`).
#[derive(Clone, Debug)]
pub struct GhostInkSession {
    pub caret_pos: usize,
    pub block_index: usize,
    pub thinking: bool,
    pub streaming: bool,
    pub text: String,
    pub abort: Option<AbortHandle>,
    pub generation: u64,
    pub started_at: Instant,
}

impl GhostInkSession {
    pub fn new(caret_pos: usize, block_index: usize, abort: AbortHandle, generation: u64) -> Self {
        Self {
            caret_pos,
            block_index,
            thinking: true,
            streaming: false,
            text: String::new(),
            abort: Some(abort),
            generation,
            started_at: Instant::now(),
        }
    }

    pub fn cancel(&mut self) {
        if let Some(handle) = self.abort.take() {
            handle.abort();
        }
        self.thinking = false;
        self.streaming = false;
    }

    pub fn push_delta(&mut self, chunk: &str) {
        if chunk.is_empty() {
            return;
        }
        self.thinking = false;
        self.streaming = true;
        self.text.push_str(chunk);
    }

    pub fn finish(&mut self) {
        self.abort = None;
        self.thinking = false;
        self.streaming = false;
    }

    /// Take the next natural sentence/clause from `self.text` (`Ctrl+→` / `⌘→`),
    /// leaving any remaining ghost ink staged for further acceptance.
    pub fn take_next_sentence(&mut self) -> Option<String> {
        if self.text.is_empty() {
            return None;
        }
        let split_byte = next_sentence_boundary(&self.text);
        let head = self.text[..split_byte].to_owned();
        let rest = self.text[split_byte..].to_owned();
        self.text = rest;
        Some(head)
    }

    /// Build a focused continuation prompt from the text preceding the caret.
    pub fn build_continuation_messages(
        before_caret: &str,
        after_caret: &str,
    ) -> (String, Vec<ChatMessage>) {
        let extra_system = "You are a quiet inline writing autocomplete engine. \
Continue the text naturally from the exact cursor position in the same language and tone. \
Write 1 to 2 concise sentences ONLY. Do NOT repeat the preceding text, do NOT add quotes or explanations.";
        let mut prompt = String::from("请紧接以下上文自然续写 1~2 句（不要重复上文）：\n\n");
        prompt.push_str(before_caret);
        if !after_caret.trim().is_empty() {
            prompt.push_str("\n\n（光标后的下文供衔接参考：\n");
            prompt.push_str(after_caret.trim());
            prompt.push_str("\n）");
        }
        (extra_system.to_owned(), vec![ChatMessage::user(prompt)])
    }
}

/// Remove an accidental outer ` ```markdown ... ``` ` wrapper that some models emit.
pub fn strip_accidental_markdown_fence(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed
        .strip_prefix("```markdown\n")
        .or_else(|| trimmed.strip_prefix("```md\n"))
        .or_else(|| trimmed.strip_prefix("```markdown\r\n"))
        .or_else(|| trimmed.strip_prefix("```md\r\n"))
        && let Some(inner) = rest.strip_suffix("\n```")
    {
        return inner.trim();
    }
    trimmed
}

/// Find the byte end of the first complete sentence or clause in `text`.
pub fn next_sentence_boundary(text: &str) -> usize {
    let mut chars = text.char_indices().peekable();
    let mut seen_chars = 0usize;
    while let Some((idx, ch)) = chars.next() {
        let end = idx + ch.len_utf8();
        seen_chars += 1;
        if ch == '\n' && seen_chars > 1 {
            return end;
        }
        if matches!(ch, '。' | '！' | '？' | '；') {
            return end;
        }
        if matches!(ch, '.' | '!' | '?' | ';') {
            let next_is_space_or_eof = chars
                .peek()
                .is_none_or(|&(_, nc)| nc.is_whitespace() || nc == '\n');
            if next_is_space_or_eof {
                // Consume a single trailing space if present so next sentence starts cleanly.
                if let Some(&(nidx, nc)) = chars.peek()
                    && nc == ' '
                {
                    return nidx + nc.len_utf8();
                }
                return end;
            }
        }
        if seen_chars >= 28 && matches!(ch, '，' | ',') {
            return end;
        }
    }
    text.len()
}

/// One segment of an inline diff between the original selection and an AI proposal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffSegment {
    Equal(String),
    Removed(String),
    Added(String),
}

/// Tokenize mixed CJK/Latin Markdown text into fine-grained diff units:
/// - ASCII alphanumeric runs stay together as words
/// - Whitespace runs (spaces/tabs) stay together, newlines stay separate
/// - CJK ideographs and punctuation become individual tokens for natural Chinese diffs
fn tokenize_for_diff(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut iter = text.char_indices().peekable();
    while let Some((start, ch)) = iter.next() {
        if ch == '\n' {
            out.push(&text[start..start + 1]);
        } else if ch.is_ascii_alphanumeric() || ch == '_' {
            let mut end = start + ch.len_utf8();
            while let Some(&(i, c)) = iter.peek() {
                if c.is_ascii_alphanumeric() || c == '_' {
                    end = i + c.len_utf8();
                    iter.next();
                } else {
                    break;
                }
            }
            out.push(&text[start..end]);
        } else if ch == ' ' || ch == '\t' {
            let mut end = start + ch.len_utf8();
            while let Some(&(i, c)) = iter.peek() {
                if c == ' ' || c == '\t' {
                    end = i + c.len_utf8();
                    iter.next();
                } else {
                    break;
                }
            }
            out.push(&text[start..end]);
        } else {
            out.push(&text[start..start + ch.len_utf8()]);
        }
    }
    out
}

fn push_diff_seg(out: &mut Vec<DiffSegment>, seg: DiffSegment) {
    match (out.last_mut(), seg) {
        (Some(DiffSegment::Equal(a)), DiffSegment::Equal(b)) => a.push_str(&b),
        (Some(DiffSegment::Removed(a)), DiffSegment::Removed(b)) => a.push_str(&b),
        (Some(DiffSegment::Added(a)), DiffSegment::Added(b)) => a.push_str(&b),
        (_, seg) => out.push(seg),
    }
}

fn lcs_diff(a: &[&str], b: &[&str]) -> Vec<DiffSegment> {
    let m = a.len();
    let n = b.len();
    let cols = n + 1;
    let mut dp = vec![0u32; (m + 1) * cols];
    for i in (0..m).rev() {
        for j in (0..n).rev() {
            dp[i * cols + j] = if a[i] == b[j] {
                dp[(i + 1) * cols + (j + 1)] + 1
            } else {
                dp[(i + 1) * cols + j].max(dp[i * cols + (j + 1)])
            };
        }
    }
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < m && j < n {
        if a[i] == b[j] {
            push_diff_seg(&mut out, DiffSegment::Equal(a[i].to_owned()));
            i += 1;
            j += 1;
        } else if dp[(i + 1) * cols + j] >= dp[i * cols + (j + 1)] {
            push_diff_seg(&mut out, DiffSegment::Removed(a[i].to_owned()));
            i += 1;
        } else {
            push_diff_seg(&mut out, DiffSegment::Added(b[j].to_owned()));
            j += 1;
        }
    }
    while i < m {
        push_diff_seg(&mut out, DiffSegment::Removed(a[i].to_owned()));
        i += 1;
    }
    while j < n {
        push_diff_seg(&mut out, DiffSegment::Added(b[j].to_owned()));
        j += 1;
    }
    out
}

/// Compute a bounded inline diff between `original` and `proposal`.
/// Falls back cleanly to line-level LCS or whole-block diff for huge rewrites so UI frames never stall.
pub fn compute_inline_diff(original: &str, proposal: &str) -> Vec<DiffSegment> {
    let orig = original.trim();
    let prop = proposal.trim();
    if orig == prop {
        return if orig.is_empty() {
            Vec::new()
        } else {
            vec![DiffSegment::Equal(orig.to_owned())]
        };
    }
    if orig.is_empty() {
        return vec![DiffSegment::Added(prop.to_owned())];
    }
    if prop.is_empty() {
        return vec![DiffSegment::Removed(orig.to_owned())];
    }

    let a = tokenize_for_diff(orig);
    let b = tokenize_for_diff(prop);
    // Strip common prefix & suffix first to shrink the DP matrix dramatically.
    let prefix = a.iter().zip(b.iter()).take_while(|(x, y)| x == y).count();
    let a_rem = &a[prefix..];
    let b_rem = &b[prefix..];
    let suffix = a_rem
        .iter()
        .rev()
        .zip(b_rem.iter().rev())
        .take_while(|(x, y)| x == y)
        .count();

    let mut out = Vec::new();
    if prefix > 0 {
        let mut s = String::new();
        for tok in &a[..prefix] {
            s.push_str(tok);
        }
        push_diff_seg(&mut out, DiffSegment::Equal(s));
    }

    let a_mid = &a_rem[..a_rem.len() - suffix];
    let b_mid = &b_rem[..b_rem.len() - suffix];

    const MAX_CELLS: usize = 250_000;
    if a_mid.len().saturating_mul(b_mid.len()) <= MAX_CELLS {
        for seg in lcs_diff(a_mid, b_mid) {
            push_diff_seg(&mut out, seg);
        }
    } else {
        // Fallback for giant multi-thousand-word rewrites: line-level LCS or whole mid block.
        let a_mid_str: String = a_mid.concat();
        let b_mid_str: String = b_mid.concat();
        let a_lines: Vec<&str> = a_mid_str.split_inclusive('\n').collect();
        let b_lines: Vec<&str> = b_mid_str.split_inclusive('\n').collect();
        if a_lines.len().saturating_mul(b_lines.len()) <= MAX_CELLS {
            for seg in lcs_diff(&a_lines, &b_lines) {
                push_diff_seg(&mut out, seg);
            }
        } else {
            if !a_mid_str.is_empty() {
                push_diff_seg(&mut out, DiffSegment::Removed(a_mid_str));
            }
            if !b_mid_str.is_empty() {
                push_diff_seg(&mut out, DiffSegment::Added(b_mid_str));
            }
        }
    }

    if suffix > 0 {
        let mut s = String::new();
        for tok in &a_rem[a_rem.len() - suffix..] {
            s.push_str(tok);
        }
        push_diff_seg(&mut out, DiffSegment::Equal(s));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_diff_handles_cjk_english_and_large_fallback() {
        let segs = compute_inline_diff(
            "今天天气很好，适合写代码。",
            "今天天气极佳，适合写 Rust 代码。",
        );
        assert!(
            segs.iter()
                .any(|s| matches!(s, DiffSegment::Equal(t) if t.contains("今天天气")))
        );
        assert!(
            segs.iter()
                .any(|s| matches!(s, DiffSegment::Removed(t) if t == "很好"))
        );
        assert!(
            segs.iter()
                .any(|s| matches!(s, DiffSegment::Added(t) if t == "极佳"))
        );
        assert!(
            segs.iter()
                .any(|s| matches!(s, DiffSegment::Added(t) if t.contains("Rust")))
        );

        // Identical text collapses to one Equal segment.
        assert_eq!(
            compute_inline_diff("Hello world", "Hello world"),
            vec![DiffSegment::Equal("Hello world".into())]
        );

        // Large text exceeds token DP cap and gracefully falls back without panicking.
        let big_a = "旧段落内容测试句子。\n".repeat(120);
        let big_b = "新段落内容改写句子。\n".repeat(120);
        let big_segs = compute_inline_diff(&big_a, &big_b);
        assert!(!big_segs.is_empty());
    }

    #[test]
    fn strips_accidental_markdown_fences_only() {
        assert_eq!(
            strip_accidental_markdown_fence("```markdown\n# 标题\n正文\n```"),
            "# 标题\n正文"
        );
        // Real code blocks in other languages must be preserved untouched.
        assert_eq!(
            strip_accidental_markdown_fence("```rust\nfn main() {}\n```"),
            "```rust\nfn main() {}\n```"
        );
    }

    #[test]
    fn ghost_ink_accepts_sentence_by_sentence() {
        let mut g = GhostInkSession::new(10, 0, AbortHandle::new(), 1);
        g.push_delta("第一句写得克制。第二句更流畅！Third sentence. Fourth.");
        g.finish();

        assert_eq!(g.take_next_sentence().as_deref(), Some("第一句写得克制。"));
        assert_eq!(g.take_next_sentence().as_deref(), Some("第二句更流畅！"));
        assert_eq!(g.take_next_sentence().as_deref(), Some("Third sentence. "));
        assert_eq!(g.take_next_sentence().as_deref(), Some("Fourth."));
        assert_eq!(g.take_next_sentence(), None);
    }

    #[test]
    fn inline_session_tracks_phases_cleanly() {
        let mut s =
            InlineAiSession::new(0, None, "原始段落".into(), String::new(), String::new(), 1);
        assert_eq!(s.phase, InlineAiPhase::Prompting);
        let abort = AbortHandle::new();
        s.begin_thinking("润色优化".into(), abort.clone());
        assert!(matches!(s.phase, InlineAiPhase::Thinking { .. }));
        s.push_delta("优化后的");
        assert!(matches!(s.phase, InlineAiPhase::Streaming { .. }));
        s.push_delta("段落。");
        s.finish_stream();
        assert_eq!(s.phase, InlineAiPhase::Reviewing);
        assert_eq!(s.commit_markdown(), "优化后的段落。");
    }
}
