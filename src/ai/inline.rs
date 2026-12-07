//! Pure-Rust state machines for In-Editor Inline AI (`InlineAiSession`) and
//! Ghost Ink inline continuation (`GhostInkSession`).
//!
//! **Staging Isolation Invariant**:
//! All streaming and reviewable text lives exclusively inside these detached
//! session structs and NEVER mutates `Document::source()` or `session` crash
//! checkpoints until the user explicitly accepts (which commits via one atomic,
//! single-undo ProseMirror transaction).

use super::{
    AbortHandle, ChatMessage,
    prompt::{
        DocumentMeta, InlinePromptInput, TargetKind, action_playbook,
        build_ghost_continuation_prompt, build_inline_prompt, recommended_temperature_cap,
        sanitize_ghost_continuation, sanitize_inline_output, strip_outer_markdown_fence,
    },
    protocol::{BlockSpec, DefaultTarget, EditOp, parse_edit_stream, streaming_preview_text},
};
use std::time::Instant;

/// Built-in editorial actions for the inline AI command bar & smart chips.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineAiAction {
    /// Autonomous Agent mode: diagnoses dirty formatting, typos, tech casing,
    /// clarity, and structure on its own and fixes them in one clean pass.
    AutoOptimize,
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
            Self::AutoOptimize,
            Self::Polish,
            Self::Condense,
            Self::Expand,
            Self::Format,
            Self::Translate,
            Self::Fix,
        ]
    }

    /// Context-aware smart quick chips (max 4) tailored to `original_text` so
    /// the unified command bar stays calm while surfacing the most relevant actions.
    pub fn smart_chips_for(original_text: &str) -> Vec<(Self, &'static str)> {
        Self::smart_chips_for_lang(original_text, crate::preferences::UiLanguage::ZhCn)
    }

    pub fn smart_chips_for_lang(
        original_text: &str,
        ui_lang: crate::preferences::UiLanguage,
    ) -> Vec<(Self, &'static str)> {
        let t = crate::i18n::t(ui_lang);
        let mut chips = vec![(Self::AutoOptimize, t.inline_ai_action_smart)];
        let has_dirty_indent = original_text.lines().any(|l| {
            l.starts_with('\u{3000}')
                || l.starts_with('\u{00A0}')
                || l.starts_with("&emsp;")
                || l.starts_with("&nbsp;")
                || l.starts_with("  ")
                || l.starts_with('\t')
        });
        let lang = super::prompt::detect_primary_language(original_text);
        let char_count = original_text.chars().count();

        if has_dirty_indent || original_text.lines().count() >= 3 {
            chips.push((Self::Format, t.inline_ai_action_format));
        }
        if lang == "en" {
            chips.push((Self::Translate, t.inline_ai_chip_to_zh));
        }
        if char_count >= 120 {
            chips.push((Self::Condense, t.inline_ai_action_condense));
        } else if chips.len() < 4 {
            chips.push((Self::Expand, t.inline_ai_action_expand));
        }
        if lang != "en" && chips.len() < 4 {
            chips.push((Self::Translate, t.inline_ai_chip_to_en));
        }
        if chips.len() < 4 {
            chips.push((Self::Condense, t.inline_ai_chip_condense_short));
        }
        if chips.len() < 4 {
            chips.push((Self::Fix, t.inline_ai_chip_fix_short));
        }
        chips.truncate(4);
        chips
    }

    pub fn label_for(&self, lang: crate::preferences::UiLanguage) -> &str {
        let t = crate::i18n::t(lang);
        match self {
            Self::AutoOptimize => t.inline_ai_action_smart,
            Self::Polish => t.inline_ai_action_polish,
            Self::Condense => t.inline_ai_action_condense,
            Self::Expand => t.inline_ai_action_expand,
            Self::Format => t.inline_ai_action_format,
            Self::Translate => t.inline_ai_action_translate,
            Self::Fix => t.inline_ai_action_fix_grammar,
            Self::Draft => t.inline_ai_action_draft,
            Self::Custom(s) => s.as_str(),
        }
    }

    pub fn label_zh(&self) -> &str {
        match self {
            Self::AutoOptimize => "智能优化",
            Self::Polish => "润色优化",
            Self::Condense => "精简提炼",
            Self::Expand => "扩写细节",
            Self::Format => "洗稿排版",
            Self::Translate => "中英互译",
            Self::Fix => "校对纠错",
            Self::Draft => "智能起草",
            Self::Custom(s) => s.as_str(),
        }
    }

    pub fn label_en(&self) -> &str {
        match self {
            Self::AutoOptimize => "Smart Optimize",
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

    /// Concrete editorial playbook sent to the model.
    pub fn directive(&self) -> String {
        action_playbook(self)
    }

    /// Recommended maximum sampling temperature for this action.
    pub fn temperature_cap(&self) -> Option<f32> {
        recommended_temperature_cap(self)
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
    /// When targeting a single direct item inside a list (`bulletList` / `orderedList` / `taskList`),
    /// holds the draggable unit index for UI highlighting and the child index inside the list.
    pub target_unit_index: Option<usize>,
    pub target_item_index: Option<usize>,
    /// Exact ProseMirror UTF-16 range when rewriting an inline selection (`None` = whole block / draft).
    pub selection_range: Option<(usize, usize)>,
    pub original_text: String,
    pub surrounding_before: String,
    pub surrounding_after: String,
    pub meta: DocumentMeta,
    /// Structured MVE-1 block specs (`b0`, `b1`, …) around the target range.
    pub block_specs: Vec<BlockSpec>,
    /// Parsed MVE-1 atomic edit operations produced when the stream finishes.
    pub edit_ops: Vec<EditOp>,
    pub temperature_cap: Option<f32>,
    pub instruction: String,
    /// Concise human-facing action label shown in the floating loading capsule
    /// (e.g. `"润色优化"`, never the full internal playbook prompt).
    pub display_label: String,
    pub phase: InlineAiPhase,
    /// Staged streaming Markdown proposal (NEVER written to `Document` until Accept).
    pub proposal: String,
    pub reasoning: String,
    /// Optional 1-line diagnosis summary emitted by `AutoOptimize` (stripped
    /// from `proposal` so it never enters the document).
    pub rationale: Option<String>,
    /// Smooth display cursor (in chars) advancing at 60/120fps over `display_proposal()`
    /// so bursty SSE chunks flow onto the paper like continuous ink.
    pub revealed_chars: f32,
    pub last_reveal_tick: Option<Instant>,
    /// Pixel height of the original targeted block range, held as `min_h` during
    /// streaming so paragraphs below never jump or collapse.
    pub locked_min_height: f32,
    pub finished_at: Option<Instant>,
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
        let target_kind = if original_text.trim().is_empty() {
            TargetKind::EmptyDraft
        } else if selection_range.is_some() {
            TargetKind::InlineSelection
        } else {
            TargetKind::Paragraph
        };
        Self {
            start_block_index: block_index,
            block_index,
            target_unit_index: None,
            target_item_index: None,
            selection_range,
            original_text,
            surrounding_before,
            surrounding_after,
            meta: DocumentMeta {
                target_kind,
                ..DocumentMeta::default()
            },
            block_specs: Vec::new(),
            edit_ops: Vec::new(),
            temperature_cap: None,
            instruction: String::new(),
            display_label: String::new(),
            phase: InlineAiPhase::Prompting,
            proposal: String::new(),
            reasoning: String::new(),
            rationale: None,
            revealed_chars: 0.0,
            last_reveal_tick: None,
            locked_min_height: 0.0,
            finished_at: None,
            abort: None,
            generation,
        }
    }

    pub fn with_meta(mut self, meta: DocumentMeta) -> Self {
        self.meta = meta;
        self
    }

    pub fn with_list_item(mut self, unit_index: usize, item_index: usize) -> Self {
        self.target_unit_index = Some(unit_index);
        self.target_item_index = Some(item_index);
        self
    }

    pub fn with_block_specs(mut self, specs: Vec<BlockSpec>) -> Self {
        self.block_specs = specs;
        self
    }

    pub fn with_locked_height(mut self, height_px: f32) -> Self {
        self.locked_min_height = height_px.max(0.0);
        self
    }

    /// Advance the smooth ink-drip reveal cursor at frame cadence (`now`).
    /// Returns `true` while more buffered characters remain to be revealed.
    pub fn advance_reveal(&mut self, now: Instant, reduced_motion: bool) -> bool {
        let target = self.display_proposal().chars().count() as f32;
        if reduced_motion {
            self.revealed_chars = target;
            self.last_reveal_tick = Some(now);
            return false;
        }
        let dt = self
            .last_reveal_tick
            .map(|t| now.saturating_duration_since(t).as_secs_f32())
            .unwrap_or(0.016)
            .clamp(0.001, 0.05);
        self.last_reveal_tick = Some(now);
        let backlog = (target - self.revealed_chars).max(0.0);
        if backlog <= 0.05 {
            self.revealed_chars = target;
            return false;
        }
        // Adaptive smooth velocity: calm editorial flow at low backlog,
        // fluidly accelerates to absorb network bursts without falling behind.
        let finish_boost = if matches!(self.phase, InlineAiPhase::Reviewing) {
            48.0
        } else {
            0.0
        };
        let speed = 44.0 + backlog * 7.8 + finish_boost;
        self.revealed_chars = (self.revealed_chars + speed * dt).min(target);
        self.revealed_chars < target - 0.05
    }

    /// Currently revealed prefix of `display_proposal()`, plus whether characters
    /// are still smoothly dripping out of the buffer.
    pub fn revealed_proposal(&self) -> (String, bool) {
        let full = self.display_proposal();
        let total = full.chars().count();
        let count = (self.revealed_chars.ceil() as usize).min(total);
        if count >= total {
            (full, false)
        } else {
            (full.chars().take(count).collect(), true)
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
        let label = summarize_display_label(&instruction);
        self.begin_thinking_with_label(instruction, label, abort);
    }

    pub fn begin_thinking_with_label(
        &mut self,
        instruction: String,
        display_label: String,
        abort: AbortHandle,
    ) {
        self.cancel_inflight();
        self.instruction = instruction;
        self.display_label = display_label;
        self.proposal.clear();
        self.reasoning.clear();
        self.rationale = None;
        self.edit_ops.clear();
        self.revealed_chars = 0.0;
        self.last_reveal_tick = None;
        self.finished_at = None;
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
        let default_target = if self.meta.target_kind == TargetKind::InlineSelection {
            DefaultTarget::Span
        } else {
            DefaultTarget::Blocks {
                start: self.start_block_index,
                end: self.block_index,
            }
        };
        let plan = parse_edit_stream(
            &self.proposal,
            default_target,
            self.meta.target_kind,
            &self.original_text,
        );
        self.rationale = plan.rationale.clone();
        let preview = plan.preview_markdown();
        self.edit_ops = plan.ops;
        self.proposal = preview;
        if self.edit_ops.is_empty() {
            self.finished_at = None;
            self.phase = InlineAiPhase::Failed("模型未返回有效文本内容，请重试".into());
        } else {
            self.finished_at = Some(Instant::now());
            self.phase = InlineAiPhase::Reviewing;
        }
    }

    /// Clean live proposal text for display during streaming (hides any MVE-1
    /// `<meta>` / `<replace>` / `</replace>` tags before they settle).
    pub fn display_proposal(&self) -> String {
        streaming_preview_text(&self.proposal)
    }

    pub fn fail(&mut self, message: String) {
        self.abort = None;
        self.phase = InlineAiPhase::Failed(message);
    }

    /// Clean, commit-ready Markdown text (sanitized per target kind).
    pub fn commit_markdown(&self) -> String {
        sanitize_inline_output(&self.proposal, self.meta.target_kind, &self.original_text)
    }

    /// Build prompt messages instructing the model to output ONLY clean Markdown ready for insertion.
    pub fn build_messages(&self, instruction: &str) -> (String, Vec<ChatMessage>) {
        let is_refining =
            matches!(self.phase, InlineAiPhase::Reviewing) && !self.proposal.trim().is_empty();
        build_inline_prompt(InlinePromptInput {
            meta: &self.meta,
            block_specs: &self.block_specs,
            original_text: &self.original_text,
            surrounding_before: &self.surrounding_before,
            surrounding_after: &self.surrounding_after,
            instruction,
            prior_instruction: is_refining.then_some(self.instruction.as_str()),
            prior_proposal: is_refining.then_some(self.proposal.as_str()),
        })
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
    pub before_caret: String,
    pub after_caret: String,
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
            before_caret: String::new(),
            after_caret: String::new(),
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

    pub fn with_context(mut self, before_caret: String, after_caret: String) -> Self {
        self.before_caret = before_caret;
        self.after_caret = after_caret;
        self
    }

    pub fn finish(&mut self) {
        self.abort = None;
        self.thinking = false;
        self.streaming = false;
        self.text = sanitize_ghost_continuation(&self.text, &self.before_caret, &self.after_caret);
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

    /// Build a focused FIM continuation prompt from the text around the caret.
    pub fn build_continuation_messages(
        before_caret: &str,
        after_caret: &str,
    ) -> (String, Vec<ChatMessage>) {
        Self::build_continuation_messages_with_meta(
            &DocumentMeta::default(),
            before_caret,
            after_caret,
        )
    }

    /// Build a focused FIM continuation prompt with structural document metadata.
    pub fn build_continuation_messages_with_meta(
        meta: &DocumentMeta,
        before_caret: &str,
        after_caret: &str,
    ) -> (String, Vec<ChatMessage>) {
        build_ghost_continuation_prompt(meta, before_caret, after_caret)
    }
}

/// Remove an accidental outer ` ```markdown ... ``` ` wrapper that some models emit.
pub fn strip_accidental_markdown_fence(raw: &str) -> &str {
    strip_outer_markdown_fence(raw)
}

fn summarize_display_label(instruction: &str) -> String {
    let first = instruction
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    let cleaned = first
        .strip_prefix("目标：")
        .or_else(|| first.strip_prefix("用户具体指令："))
        .unwrap_or(first);
    let mut out: String = cleaned.chars().take(16).collect();
    if cleaned.chars().count() > 16 {
        out.push('…');
    }
    if out.is_empty() {
        "AI 写作".into()
    } else {
        out
    }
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
